//! Windows-only, single-action requests. No window enumeration, keyboard input,
//! clipboard access, global mouse events or page inspection.
use crate::{Config, Runtime};
use agent_core::{Prepared, Risk, ToolCall, ToolResult, ToolSpec};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct ActionPolicy {
    pub allowed_hosts: Vec<String>,
    pub allowed_apps: Vec<PathBuf>,
    pub allowed_windows: Vec<u64>,
}

pub(crate) fn specs() -> Vec<ToolSpec> {
    [
        ("desktop_open_url", r#"Open an approved HTTPS URL in the default browser {"url":"https://example.org/"}"#),
        ("desktop_focus", r#"Bring a user-selected window forward {"window":12345}"#),
        ("desktop_scroll", r#"Request one line of scrolling in a selected foreground window {"window":12345,"direction":"down"} (up or down)"#),
    ].into_iter().map(|(name, description)| ToolSpec {
        name: name.into(), description: description.into(), risk: Risk::External,
    }).collect()
}

#[derive(Deserialize)]
#[serde(tag = "name", content = "args", deny_unknown_fields)]
enum Request {
    #[serde(rename = "desktop_open_url")]
    Open { url: String },
    #[serde(rename = "desktop_focus")]
    Focus { window: u64 },
    #[serde(rename = "desktop_scroll")]
    Scroll { window: u64, direction: Direction },
}

#[derive(Debug, Copy, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Direction {
    Up,
    Down,
}

#[derive(Serialize)]
struct Window {
    handle: u64,
    pid: u32,
    thread_id: u32,
    created: u64,
    executable: PathBuf,
}

#[derive(Serialize)]
enum Target {
    Browser(String),
    Window {
        owner: Window,
        scroll: Option<Direction>,
    },
}

impl Target {
    fn preview(&self) -> String {
        match self {
            Self::Browser(url) => format!(
                "기본 브라우저에서 열기\n{url}\n브라우저의 로그인 상태가 적용될 수 있습니다. 이후 이동은 브라우저가 처리합니다."
            ),
            Self::Window { owner, scroll } => {
                let action = match scroll {
                    None => "창을 앞으로 가져오기",
                    Some(Direction::Up) => "현재 창을 위로 한 줄 스크롤",
                    Some(Direction::Down) => "현재 창을 아래로 한 줄 스크롤",
                };
                format!(
                    "{action}\n{}\n창 {} · PID {}",
                    owner.executable.display(),
                    owner.handle,
                    owner.pid
                )
            }
        }
    }
}

fn resolve(cfg: &Config, call: &ToolCall) -> Result<Target> {
    let policy = &cfg.desktop_actions;
    let request: Request = serde_json::from_value(serde_json::to_value(call)?)?;
    let (handle, scroll) = match request {
        Request::Open { url } => {
            let url = crate::web::destination(cfg, false, &url)?;
            let host = url.host_str().context("호스트 누락")?;
            ensure!(
                policy
                    .allowed_hosts
                    .iter()
                    .any(|s| host.eq_ignore_ascii_case(s)),
                "허용한 HTTPS 호스트가 아닙니다"
            );
            return Ok(Target::Browser(url.into()));
        }
        Request::Focus { window } => (window, None),
        Request::Scroll { window, direction } => (window, Some(direction)),
    };
    ensure!(
        handle > 0
            && handle <= u32::MAX as u64
            && handle != 0xffff
            && policy.allowed_windows.contains(&handle)
            && policy.allowed_apps.iter().any(|app| app.is_absolute()),
        "사용자가 지정한 앱과 창만 조작할 수 있습니다"
    );
    let owner = platform::window(handle, scroll.is_some())?;
    ensure!(
        policy.allowed_apps.contains(&owner.executable),
        "허용한 실행 파일과 다릅니다"
    );
    Ok(Target::Window { owner, scroll })
}

pub(crate) async fn prepare(rt: &Runtime, call: &ToolCall) -> Result<Prepared> {
    ensure!(cfg!(windows), "데스크톱 조작은 Windows에서만 지원합니다");
    let target = resolve(&rt.config, call)?;
    Ok(Prepared {
        call: call.clone(),
        preview: target.preview(),
        state: serde_json::to_value(target)?,
    })
}

fn verify(target: &Target, prepared: &Prepared, cancel: &CancellationToken) -> Result<()> {
    ensure!(
        serde_json::to_value(target)? == prepared.state && target.preview() == prepared.preview,
        "승인 대상이 변경되었습니다"
    );
    ensure!(!cancel.is_cancelled(), "작업 중단");
    Ok(())
}

pub(crate) async fn execute(
    rt: &Runtime,
    prepared: Prepared,
    cancel: CancellationToken,
) -> Result<ToolResult> {
    ensure!(!cancel.is_cancelled(), "작업 중단");
    let cfg = rt.config.clone();
    tokio::task::spawn_blocking(move || {
        // An approval cannot outlive a policy edit or be reused for a new
        // process that happens to own the same numeric window handle.
        let current = Config::load()?;
        ensure!(
            cfg.desktop_actions == current.desktop_actions && cfg.web == current.web,
            "사용자 설정이 변경되었습니다. 새 설정으로 다시 요청하세요"
        );
        let target = resolve(&current, &prepared.call)?;
        verify(&target, &prepared, &cancel)?;
        platform::dispatch(target, &cancel)
    })
    .await?
}

#[cfg(not(windows))]
mod platform {
    use super::*;
    pub(super) fn window(_: u64, _: bool) -> Result<Window> {
        anyhow::bail!("Windows에서만 지원합니다")
    }
    pub(super) fn dispatch(_: Target, _: &CancellationToken) -> Result<ToolResult> {
        anyhow::bail!("Windows에서만 지원합니다")
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::{
        ffi::OsString,
        os::windows::{
            ffi::OsStringExt,
            io::{AsRawHandle, FromRawHandle, OwnedHandle},
        },
        ptr::{null, null_mut},
    };
    use windows_sys::Win32::{
        Foundation::{FILETIME, HWND},
        System::{
            Com::{
                COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
            },
            Threading::{
                GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
                QueryFullProcessImageNameW,
            },
        },
        UI::{
            Shell::ShellExecuteW,
            WindowsAndMessaging::{
                GA_ROOT, GetAncestor, GetForegroundWindow, GetWindowThreadProcessId,
                IsWindowVisible, SB_LINEDOWN, SB_LINEUP, SMTO_ABORTIFHUNG, SMTO_BLOCK,
                SW_SHOWNORMAL, SendMessageTimeoutW, SetForegroundWindow, WM_VSCROLL,
            },
        },
    };

    pub(super) fn window(handle: u64, require_focus: bool) -> Result<Window> {
        let hwnd = handle as HWND;
        let mut pid = 0;
        // SAFETY: the HWND is only passed to Win32 for validation. Its owner is
        // queried via a limited handle, which is closed exactly once.
        unsafe {
            ensure!(
                GetAncestor(hwnd, GA_ROOT) == hwnd && IsWindowVisible(hwnd) != 0,
                "보이는 최상위 창이 아닙니다"
            );
            ensure!(
                !require_focus || GetForegroundWindow() == hwnd,
                "현재 활성 창만 스크롤할 수 있습니다"
            );
            let thread_id = GetWindowThreadProcessId(hwnd, &mut pid);
            ensure!(thread_id != 0 && pid != 0, "대상 창이 사라졌습니다");
            let raw = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            ensure!(!raw.is_null(), "창 소유자를 확인할 수 없습니다");
            let process = OwnedHandle::from_raw_handle(raw);
            let mut path = vec![0u16; 32768];
            let mut len = path.len() as u32;
            ensure!(
                QueryFullProcessImageNameW(process.as_raw_handle(), 0, path.as_mut_ptr(), &mut len)
                    != 0,
                "앱 경로를 확인할 수 없습니다"
            );
            let executable = PathBuf::from(OsString::from_wide(&path[..len as usize]));
            ensure!(executable.is_absolute(), "앱의 절대 경로가 필요합니다");
            let mut times = [FILETIME::default(); 4];
            let [creation, exit, kernel, user] = &mut times;
            ensure!(
                GetProcessTimes(process.as_raw_handle(), creation, exit, kernel, user) != 0,
                "앱 시작 시각을 확인할 수 없습니다"
            );
            let created =
                ((creation.dwHighDateTime as u64) << 32) | u64::from(creation.dwLowDateTime);
            Ok(Window {
                handle,
                pid,
                thread_id,
                created,
                executable,
            })
        }
    }

    pub(super) fn dispatch(target: Target, cancel: &CancellationToken) -> Result<ToolResult> {
        match target {
            Target::Browser(url) => {
                let address: Vec<u16> = url.encode_utf16().chain([0]).collect();
                ensure!(!cancel.is_cancelled(), "작업 중단");
                // SAFETY: COM setup/cleanup share this worker thread. Both UTF-16
                // strings remain NUL-terminated and live until the shell returns.
                let code = unsafe {
                    ensure!(
                        CoInitializeEx(
                            null(),
                            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32
                        ) >= 0,
                        "브라우저 연결 초기화 실패"
                    );
                    let code = ShellExecuteW(
                        null_mut(),
                        windows_sys::core::w!("open"),
                        address.as_ptr(),
                        null(),
                        null(),
                        SW_SHOWNORMAL,
                    );
                    CoUninitialize();
                    code as isize
                };
                ensure!(code > 32, "브라우저 호출 실패 ({code})");
                Ok(ToolResult::ok(
                    "기본 브라우저에 열기 요청을 보냈습니다. 페이지 로드는 확인하지 않았습니다.",
                ))
            }
            Target::Window { owner, scroll } => {
                let hwnd = owner.handle as HWND;
                let mut pid = 0;
                // SAFETY: send a fixed, pointer-free message only to the same owner.
                // Never fall back to global keyboard or mouse input.
                unsafe {
                    ensure!(
                        GetWindowThreadProcessId(hwnd, &mut pid) == owner.thread_id
                            && pid == owner.pid,
                        "창 소유자가 변경되었습니다"
                    );
                    ensure!(!cancel.is_cancelled(), "작업 중단");
                    if let Some(direction) = scroll {
                        let code = match direction {
                            Direction::Up => SB_LINEUP,
                            Direction::Down => SB_LINEDOWN,
                        };
                        ensure!(GetForegroundWindow() == hwnd, "활성 창이 변경되었습니다");
                        let mut result = 0;
                        ensure!(
                            SendMessageTimeoutW(
                                hwnd,
                                WM_VSCROLL,
                                code as usize,
                                0,
                                SMTO_ABORTIFHUNG | SMTO_BLOCK,
                                300,
                                &mut result
                            ) != 0,
                            "스크롤 전달 여부를 확인할 수 없습니다"
                        );
                        Ok(ToolResult::ok(
                            "창에 한 줄 스크롤을 요청했습니다. 실제 이동 여부는 앱에 따라 다릅니다.",
                        ))
                    } else {
                        ensure!(
                            SetForegroundWindow(hwnd) != 0 && GetForegroundWindow() == hwnd,
                            "Windows에서 창 활성화를 허용하지 않았습니다"
                        );
                        Ok(ToolResult::ok("선택한 창을 활성화했습니다."))
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn url(s: &str) -> ToolCall {
        ToolCall {
            name: "desktop_open_url".into(),
            args: json!({"url":s}),
        }
    }

    #[test]
    fn only_an_exact_opted_in_host_can_be_proposed() {
        let mut cfg = Config::default();
        let good = url("https://docs.example.org/rust");
        assert!(resolve(&cfg, &good).is_err());
        cfg.web = true;
        assert!(resolve(&cfg, &good).is_err());
        cfg.desktop_actions
            .allowed_hosts
            .push("docs.example.org".into());
        assert!(resolve(&cfg, &good).is_ok());
        for address in [
            "http://docs.example.org",
            "https://docs.example.org.other.org",
            "https://x.docs.example.org",
            "https://docs.example.org:444",
            "https://a:b@docs.example.org",
            "file:///x",
        ] {
            assert!(resolve(&cfg, &url(address)).is_err());
        }
        assert!(specs().iter().all(|s| s.risk == Risk::External));
    }

    #[test]
    fn malformed_or_unconfigured_requests_fail_before_any_os_call() {
        for args in [
            json!({"window":12345,"direction":"up"}),
            json!({"window":65535,"direction":"down"}),
            json!({"window":0,"direction":"down"}),
            json!({"window":1,"direction":"left"}),
            json!({"window":1,"direction":"down","keys":"x"}),
        ] {
            let call = ToolCall {
                name: "desktop_scroll".into(),
                args,
            };
            assert!(resolve(&Config::default(), &call).is_err());
        }
    }

    #[test]
    fn stale_identity_and_cancellation_prevent_dispatch() {
        let target = |created| Target::Window {
            owner: Window {
                handle: 12345,
                pid: 42,
                thread_id: 7,
                created,
                executable: "example.exe".into(),
            },
            scroll: None,
        };
        let prepared = Prepared {
            call: ToolCall {
                name: "desktop_focus".into(),
                args: json!({"window":12345}),
            },
            preview: target(1).preview(),
            state: serde_json::to_value(target(1)).unwrap(),
        };
        let cancel = CancellationToken::new();
        assert!(verify(&target(1), &prepared, &cancel).is_ok());
        assert!(verify(&target(2), &prepared, &cancel).is_err());
        cancel.cancel();
        assert!(verify(&target(1), &prepared, &cancel).is_err());
    }
}
