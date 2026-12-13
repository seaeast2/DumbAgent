//! Explicit, interactive one-shot operations. No keyboard injection, global
//! mouse, personal browser attachment, clipboard or screen capture.
mod browser;
#[cfg(test)]
mod safety_tests;
mod stop;
#[cfg(windows)]
mod uia;
#[cfg(all(test, windows))]
mod wpf_tests;
use crate::{Config, Runtime};
use agent_core::{Prepared, Risk, ToolCall, ToolResult, ToolSpec};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
pub(crate) use stop::StopGuard;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct ActionPolicy {
    pub allowed_hosts: Vec<String>,
    pub allowed_apps: Vec<PathBuf>,
    pub allowed_windows: Vec<u64>,
    /// Exact identifiers for controlled, non-sensitive test controls.
    pub allowed_elements: Vec<String>,
    /// User-supplied local WebDriver. Only create a new, private test session.
    pub driver_port: Option<u16>,
    /// Existing observation-only configurations must not enable browser input.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub browser_scroll: bool,
}

impl Runtime {
    pub fn enable_desktop(&mut self) -> Result<()> {
        let policy = &self.config.desktop_actions;
        if !policy.allowed_apps.is_empty() || !policy.allowed_hosts.is_empty() {
            self.desktop = Some(StopGuard::acquire()?);
        }
        Ok(())
    }

    pub fn desktop_stop(&self) -> Option<CancellationToken> {
        self.desktop.as_ref().map(|guard| guard.halted.clone())
    }

    pub async fn close_browser(&self) {
        if let Some(guard) = &self.desktop {
            browser::close(guard).await;
        }
    }
}

fn enabled(rt: &Runtime) -> Result<&StopGuard> {
    let guard = rt
        .desktop
        .as_deref()
        .context("PC 조작은 중지 장치가 연결된 대화형 창에서만 가능합니다.")?;
    ensure!(
        !guard.halted.is_cancelled(),
        "전역 중지됨 · PC 조작 비활성화"
    );
    Ok(guard)
}

fn safe_id(policy: &ActionPolicy, id: &str) -> Result<()> {
    ensure!(
        (6..=64).contains(&id.len())
            && id.starts_with("demo_")
            && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            && policy.allowed_elements.iter().any(|s| s == id),
        "허용한 시험 요소만 관찰할 수 있습니다."
    );
    let lower = id.to_ascii_lowercase();
    ensure!(
        ![
            "password", "token", "email", "login", "secret", "auth", "buy", "card", "submit",
            "publish", "admin", "send", "pay", "post"
        ]
        .iter()
        .any(|s| lower.contains(s)),
        "민감한 항목은 사용자가 직접 처리하세요."
    );
    Ok(())
}

pub(crate) fn specs() -> Vec<ToolSpec> {
    [
        ("desktop_open_url", r#"Open an approved HTTPS URL in the default browser {"url":"https://example.org/"}"#),
        ("desktop_element", r#"Inspect, focus or select one approved test list item {"window":12345,"element":"demo_item","action":"observe"}"#),
        ("desktop_browser_open", r#"Start a new private test browser {"url":"https://example.org/"}"#),
        ("desktop_browser_observe", r#"Inspect one approved test page marker {"element":"demo_item"}"#),
        ("desktop_browser_scroll", r#"Scroll one approved private test container up or down by at most 40 CSS pixels {"element":"demo_item","direction":"down"}"#),
        ("desktop_browser_source", r#"Review one dynamically rendered public data-dumbagent-source attribute {"element":"demo_item"}"#),
        ("desktop_browser_close", r#"Close the private test browser {}"#),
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
    #[serde(rename = "desktop_element")]
    Element {
        window: u64,
        element: String,
        action: ElementAction,
    },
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

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum ElementAction {
    Observe,
    Focus,
    Select,
}

#[derive(Serialize, PartialEq, Eq)]
struct Element {
    id: String,
    runtime_id: Vec<i32>,
    bounds: [i32; 4],
    role: i32,
    focused: bool,
    selected: bool,
}

#[derive(Serialize, PartialEq, Eq)]
struct Window {
    bounds: [i32; 4],
    dpi: u32,
    handle: u64,
    pid: u32,
    thread_id: u32,
    created: u64,
    executable: PathBuf,
}

#[derive(Serialize)]
enum Target {
    Browser(String),
    Element {
        owner: Window,
        node: Element,
        action: ElementAction,
    },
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
            Self::Element {
                owner,
                node,
                action,
            } => format!(
                "{}\n프로그램 {} · 창 {} · PID {} · DPI {}\n시험 요소 {} · 표시됨 · 포커스 {} · 선택 {}\n암호·입력값이나 화면은 수집하지 않습니다.",
                match action {
                    ElementAction::Observe => "선택한 항목의 상태 확인",
                    ElementAction::Focus => "이 항목으로 포커스 이동",
                    ElementAction::Select => "목록 항목 한 개 선택",
                },
                owner.executable.display(),
                owner.handle,
                owner.pid,
                owner.dpi,
                node.id,
                node.focused,
                node.selected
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
    #[cfg(windows)]
    let inspect = uia::inspect;
    #[cfg(not(windows))]
    let inspect = |_: &Window, _: &str| anyhow::bail!("Windows에서만 지원합니다.");
    resolve_with(cfg, call, platform::window, inspect)
}

// Production and synthetic windows share the exact same request parser,
// allowlist and foreground requirements. The latter never invoke Win32.
fn resolve_with(
    cfg: &Config,
    call: &ToolCall,
    window: impl FnOnce(u64, bool) -> Result<Window>,
    inspect: impl FnOnce(&Window, &str) -> Result<Element>,
) -> Result<Target> {
    let policy = &cfg.desktop_actions;
    let request: Request = serde_json::from_value(serde_json::to_value(call)?)?;
    let mut element = None;
    let (handle, scroll) = match request {
        Request::Element {
            window,
            element: id,
            action,
        } => {
            safe_id(policy, &id)?;
            element = Some((id, action));
            (window, None)
        }
        Request::Open { url } => {
            let url = crate::web::destination(cfg, false, &url)?;
            ensure!(
                url.query().is_none() && url.fragment().is_none(),
                "민감 정보가 포함될 수 있는 주소입니다."
            );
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
    let owner = window(
        handle,
        scroll.is_some()
            || element
                .as_ref()
                .is_some_and(|(_, action)| *action == ElementAction::Select),
    )?;
    ensure!(
        policy.allowed_apps.contains(&owner.executable),
        "허용한 실행 파일과 다릅니다"
    );
    if let Some((id, action)) = element {
        let node = inspect(&owner, &id)?;
        return Ok(Target::Element {
            owner,
            node,
            action,
        });
    }
    Ok(Target::Window { owner, scroll })
}

pub(crate) async fn prepare(rt: &Runtime, call: &ToolCall) -> Result<Prepared> {
    ensure!(cfg!(windows), "데스크톱 조작은 Windows에서만 지원합니다");
    let guard = enabled(rt)?;
    if call.name.starts_with("desktop_browser_") {
        return browser::prepare(rt, guard, call).await;
    }
    let cfg = rt.config.clone();
    let request = call.clone();
    let target = tokio::task::spawn_blocking(move || resolve(&cfg, &request)).await??;
    enabled(rt)?;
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

fn recheck(
    cfg: &Config,
    current: &Config,
    prepared: &Prepared,
    cancel: &CancellationToken,
    stop: &CancellationToken,
    observe: impl FnOnce(&Config, &ToolCall) -> Result<Target>,
) -> Result<Target> {
    ensure!(
        !stop.is_cancelled() && !cancel.is_cancelled(),
        "PC 조작 중지됨"
    );
    ensure!(
        cfg.desktop_actions == current.desktop_actions && cfg.web == current.web,
        "사용자 설정이 변경되었습니다. 새 설정으로 다시 요청하세요"
    );
    let target = observe(current, &prepared.call)?;
    verify(&target, prepared, cancel)?;
    ensure!(!stop.is_cancelled(), "PC 조작 중지됨");
    Ok(target)
}

pub(crate) async fn execute(
    rt: &Runtime,
    prepared: Prepared,
    cancel: CancellationToken,
) -> Result<ToolResult> {
    ensure!(!cancel.is_cancelled(), "작업 중단");
    enabled(rt)?;
    if prepared.call.name.starts_with("desktop_browser_") {
        return browser::execute(rt, enabled(rt)?, prepared, cancel).await;
    }
    let cfg = rt.config.clone();
    let guard = rt.desktop.clone().context("전역 중지 장치 없음")?;
    tokio::task::spawn_blocking(move || {
        // An approval cannot outlive a policy edit or be reused for a new
        // process that happens to own the same numeric window handle.
        let current = Config::load()?;
        let target = recheck(&cfg, &current, &prepared, &cancel, &guard.halted, resolve)?;
        platform::dispatch(target, &cancel, &guard.halted)
    })
    .await?
}

#[cfg(not(windows))]
mod platform {
    use super::*;
    pub(super) fn window(_: u64, _: bool) -> Result<Window> {
        anyhow::bail!("Windows에서만 지원합니다")
    }
    pub(super) fn dispatch(
        _: Target,
        _: &CancellationToken,
        _: &CancellationToken,
    ) -> Result<ToolResult> {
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
                GA_ROOT, GetAncestor, GetForegroundWindow, GetScrollInfo, GetWindowRect,
                GetWindowThreadProcessId, IsWindowVisible, SB_LINEDOWN, SB_LINEUP, SB_VERT,
                SCROLLINFO, SIF_POS, SMTO_ABORTIFHUNG, SMTO_BLOCK, SW_SHOWNORMAL,
                SendMessageTimeoutW, SetForegroundWindow, WM_VSCROLL,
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
            {
                use windows_sys::Win32::Security::{
                    GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
                };
                use windows_sys::Win32::System::Threading::OpenProcessToken;
                let mut token = null_mut();
                ensure!(
                    OpenProcessToken(process.as_raw_handle(), TOKEN_QUERY, &mut token) != 0,
                    "대상 권한 확인 실패"
                );
                let token = OwnedHandle::from_raw_handle(token);
                let mut info = TOKEN_ELEVATION::default();
                let mut size = 0;
                ensure!(
                    GetTokenInformation(
                        token.as_raw_handle(),
                        TokenElevation,
                        (&mut info as *mut TOKEN_ELEVATION).cast(),
                        std::mem::size_of::<TOKEN_ELEVATION>() as u32,
                        &mut size
                    ) != 0
                        && info.TokenIsElevated == 0,
                    "관리자 권한이 있는 창은 직접 조작하세요."
                );
            }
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
            let mut rect = windows_sys::Win32::Foundation::RECT::default();
            let dpi = windows_sys::Win32::UI::HiDpi::GetDpiForWindow(hwnd);
            ensure!(
                GetWindowRect(hwnd, &mut rect) != 0
                    && dpi > 0
                    && rect.left < rect.right
                    && rect.top < rect.bottom,
                "창 위치 확인 실패"
            );
            Ok(Window {
                dpi,
                bounds: [rect.left, rect.top, rect.right, rect.bottom],
                handle,
                pid,
                thread_id,
                created,
                executable,
            })
        }
    }

    pub(super) fn dispatch(
        target: Target,
        cancel: &CancellationToken,
        stop: &CancellationToken,
    ) -> Result<ToolResult> {
        match target {
            Target::Element {
                owner,
                node,
                action,
            } => uia::perform(&owner, &node, action, cancel, stop),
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
                    if cancel.is_cancelled() || stop.is_cancelled() {
                        CoUninitialize();
                        anyhow::bail!("작업 중단");
                    }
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
                ensure!(
                    window(owner.handle, scroll.is_some())? == owner,
                    "승인한 창 정보가 달라졌습니다."
                );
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
                        let mut position = SCROLLINFO {
                            cbSize: std::mem::size_of::<SCROLLINFO>() as u32,
                            fMask: SIF_POS,
                            ..Default::default()
                        };
                        let before = (GetScrollInfo(hwnd, SB_VERT, &mut position) != 0)
                            .then_some(position.nPos);
                        let mut result = 0;
                        ensure!(!cancel.is_cancelled() && !stop.is_cancelled(), "작업 중단");
                        if SendMessageTimeoutW(
                            hwnd,
                            WM_VSCROLL,
                            code as usize,
                            0,
                            SMTO_ABORTIFHUNG | SMTO_BLOCK,
                            300,
                            &mut result,
                        ) == 0
                        {
                            stop.cancel();
                            anyhow::bail!("스크롤 전달 결과 불명 · 추가 PC 입력 차단");
                        }
                        let same = window(owner.handle, true).is_ok_and(|after| after == owner);
                        if same
                            && GetScrollInfo(hwnd, SB_VERT, &mut position) != 0
                            && before.is_some_and(|start| match direction {
                                Direction::Up => position.nPos < start,
                                Direction::Down => position.nPos > start,
                            })
                        {
                            return Ok(ToolResult::ok("승인한 창에서 스크롤 이동을 확인했습니다."));
                        }
                        stop.cancel();
                        Ok(ToolResult {
                            success: false,
                            output: if same {
                                "스크롤 요청 전달됨 · 실제 이동 여부 불명. 재실행 전 확인하세요."
                            } else {
                                "요청 후 창 변경 · 결과 불명. 재실행 전 확인하세요."
                            }
                            .into(),
                            ..ToolResult::default()
                        })
                    } else {
                        ensure!(!cancel.is_cancelled() && !stop.is_cancelled(), "작업 중단");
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
    #[cfg(windows)]
    #[ignore = "Run via scripts/test-desktop-observation.ps1 in the non-elevated desktop session"]
    fn wpf_observation_without_input() -> Result<()> {
        let handle = std::env::var("DUMBAGENT_TEST_WPF_HWND")?.parse::<u64>()?;
        let pid = std::env::var("DUMBAGENT_TEST_WPF_PID")?.parse::<u32>()?;
        let host = PathBuf::from(
            std::env::var_os("DUMBAGENT_TEST_WPF_HOST").context("test host missing")?,
        );
        let nonce = std::env::var("DUMBAGENT_TEST_WPF_NONCE")?;
        ensure!(
            nonce.len() == 32 && nonce.bytes().all(|b| b.is_ascii_hexdigit()),
            "잘못된 시험 ID"
        );
        let owner = platform::window(handle, false)?;
        ensure!(
            owner.pid == pid && owner.executable == host,
            "별도 시험 창에서만 실행하세요."
        );
        let item = format!("demo_item_{nonce}");
        let blocked = format!("demo_restricted_{nonce}");
        let cfg = Config {
            desktop_actions: ActionPolicy {
                allowed_apps: vec![host],
                allowed_windows: vec![handle],
                allowed_elements: vec![item.clone(), blocked.clone()],
                ..Default::default()
            },
            ..Config::default()
        };
        let observation = |marker: &str| ToolCall {
            name: "desktop_element".into(),
            args: json!({"window":handle,"element":marker,"action":"observe"}),
        };
        let call = observation(&item);
        let target = resolve(&cfg, &call)?;
        assert!(matches!(
            &target,
            Target::Element {
                action: ElementAction::Observe,
                ..
            }
        ));
        let prepared = Prepared {
            call: call.clone(),
            preview: target.preview(),
            state: serde_json::to_value(target)?,
        };
        assert!(!prepared.preview.contains("NeverReadThis"));
        assert!(!prepared.state.to_string().contains("NeverReadThis"));
        let next = resolve(&cfg, &call)?;
        let cancel = CancellationToken::new();
        verify(&next, &prepared, &cancel)?;
        cancel.cancel();
        assert!(verify(&next, &prepared, &cancel).is_err());
        assert!(resolve(&cfg, &observation(&blocked)).is_err());
        Ok(())
    }

    #[test]
    fn stale_identity_and_cancellation_prevent_dispatch() {
        let target = |created| Target::Window {
            owner: Window {
                bounds: [0, 0, 600, 480],
                dpi: 96,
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
