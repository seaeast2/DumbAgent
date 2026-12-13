//! Explicit per-user worker controls. No process starts on opening settings.
use crate::{Desktop, Request, theme::*};
use anyhow::Result;
use dumbagent_runtime::{
    Config,
    schedule::{Scheduler, WorkerStatus},
};
use gpui::{Context, Div, prelude::*, px};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Refresh,
    Stop,
    Idle(u32),
    Register,
    Unregister,
}

pub struct Report {
    status: WorkerStatus,
    login: Result<Option<String>>,
}

#[cfg(windows)]
fn cli() -> Result<std::path::PathBuf> {
    Ok(std::env::current_exe()?.with_file_name("dumbagent.exe"))
}

#[cfg(windows)]
async fn login(action: Action) -> Result<Option<String>> {
    use anyhow::{Context, ensure};
    use std::{
        ffi::OsString, io::Write, os::windows::ffi::OsStringExt, path::PathBuf, time::Duration,
    };
    let name = match action {
        Action::Register => "Enable",
        Action::Unregister => "Disable",
        _ => "Status",
    };
    let mut dir = vec![0u16; 32768];
    // SAFETY: the API receives a valid UTF-16 buffer and its length.
    let n = unsafe {
        windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW(
            dir.as_mut_ptr(),
            dir.len() as u32,
        )
    } as usize;
    ensure!(
        n > 0 && n < dir.len(),
        "시스템 디렉터리를 확인할 수 없습니다."
    );
    let program = PathBuf::from(OsString::from_wide(&dir[..n]))
        .join(r"WindowsPowerShell\v1.0\powershell.exe");
    ensure!(program.is_file(), "Windows PowerShell 5.1이 필요합니다.");
    let cli = cli()?;
    if action == Action::Register {
        ensure!(
            cli.is_file()
                && cli.canonicalize()?
                    == std::env::current_exe()?
                        .canonicalize()?
                        .with_file_name("dumbagent.exe"),
            "앱과 같은 폴더에 dumbagent.exe가 필요합니다."
        );
    }
    // Execute the reviewed, embedded script. Do not search a project or PATH
    // for an executable or script. User-controlled paths are separate argv.
    let mut script = tempfile::Builder::new().suffix(".ps1").tempfile()?;
    script.write_all(b"\xef\xbb\xbf")?;
    script.write_all(include_bytes!("../../../scripts/schedule-login.ps1"))?;
    script.flush()?;
    let script = script.into_temp_path();
    let mut command = tokio::process::Command::new(&program);
    command.current_dir(program.parent().context("PowerShell 경로 오류")?)
        .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
        .kill_on_drop(true).args(["-NoLogo", "-NoProfile", "-NonInteractive"])
        .env("DUMBAGENT_LOGIN_SCRIPT", script.as_os_str())
        .env("DUMBAGENT_LOGIN_ACTION", name)
        .env("DUMBAGENT_LOGIN_CLI", &cli)
        .args(["-Command", "[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false); & $env:DUMBAGENT_LOGIN_SCRIPT -Action $env:DUMBAGENT_LOGIN_ACTION -Cli $env:DUMBAGENT_LOGIN_CLI -Json -Confirm:$false"]);
    let output = tokio::time::timeout(Duration::from_secs(12), command.output()).await??;
    ensure!(
        output.status.success(),
        "로그인 등록 정보를 확인할 수 없습니다. 사용자 바로 가기, 실행 정책과 DUMBAGENT_HOME을 확인하세요."
    );
    let result: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    let registered = result["Registered"].as_bool().context("잘못된 등록 응답")?;
    ensure!(
        !matches!(
            (action, registered),
            (Action::Register, false) | (Action::Unregister, true)
        ),
        "등록 상태를 다시 확인하세요."
    );
    Ok(if registered {
        Some(
            result["Command"]
                .as_str()
                .context("등록 대상 없음")?
                .to_owned(),
        )
    } else {
        None
    })
}

pub async fn apply(config: Config, action: Action) -> Result<Report> {
    let scheduler = Scheduler::open(config)?;
    match action {
        Action::Stop => {
            scheduler.request_stop()?;
        }
        Action::Idle(seconds) => scheduler.set_idle_seconds(seconds)?,
        _ => (),
    }
    #[cfg(windows)]
    let login = login(action).await;
    #[cfg(not(windows))]
    let login = Err(anyhow::anyhow!("Windows에서만 등록할 수 있습니다."));
    Ok(Report {
        status: scheduler.worker_status()?,
        login,
    })
}

impl Desktop {
    fn worker_action(&mut self, action: Action, confirm: bool, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        let Some(settings) = &mut self.setup else {
            return;
        };
        if matches!(action, Action::Register | Action::Unregister | Action::Stop) {
            if !confirm {
                settings.review = Some(action);
                cx.notify();
                return;
            }
            if settings.review != Some(action) {
                return;
            }
        }
        settings.review = None;
        self.request(Request::Worker(action), "예약 워커 확인 중", cx);
    }

    pub fn worker_panel(&self, cx: &mut Context<Self>) -> Div {
        let mut panel = column()
            .gap(px(8.))
            .pt(px(12.))
            .border_t_1()
            .border_color(rgb(BORDER))
            .child(row().justify_between().child("예약 워커").child(
                button("worker-refresh", "상태 확인").on_click(
                    cx.listener(|this, _, _, cx| this.worker_action(Action::Refresh, false, cx)),
                ),
            ))
            .child(label(
                "기본은 수동 전경 실행입니다. 로그인 등록은 다음 Windows 로그인부터 적용됩니다.",
            ));
        let Some(settings) = &self.setup else {
            return panel;
        };
        let Some(report) = &settings.worker else {
            return panel;
        };
        let status = &report.status;
        let state = if status.stopping {
            "중지 요청됨"
        } else if status.running {
            "실행 중"
        } else {
            "중지됨"
        };
        panel = panel
            .child(
                row()
                    .justify_between()
                    .child(label(format!(
                        "워커 {state} · 유휴 러너 유지 {}초",
                        status.idle_seconds
                    )))
                    .when(status.running && !status.stopping, |r| {
                        r.child(button("worker-stop", "중지").on_click(cx.listener(
                            |this, _, _, cx| this.worker_action(Action::Stop, false, cx),
                        )))
                    }),
            )
            .child(label(format!("실행 기록 · {}", status.ledger.display())))
            .child(label(if let Some(err) = &status.last_error {
                format!(
                    "최근 오류 {} · {}",
                    err.timestamp,
                    ellipsis(&crate::panels::plain(&err.message), 220)
                )
            } else {
                "최근 오류 없음".to_owned()
            }))
            .child(label(
                "워커가 직접 실행한 러너만 해제합니다. 기존 서버에는 적용되지 않습니다.",
            ))
            .child(
                row().children(
                    [
                        (0, "즉시 해제"),
                        (300, "5분"),
                        (1800, "30분"),
                        (3600, "1시간"),
                    ]
                    .into_iter()
                    .map(|(seconds, name)| {
                        button(("worker-idle", seconds as usize), name)
                            .when(status.idle_seconds == seconds, |b| {
                                b.bg(rgb(TINT)).text_color(rgb(MINT))
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.worker_action(Action::Idle(seconds), false, cx)
                            }))
                    }),
                ),
            );
        panel = match &report.login {
            Err(err) => panel.child(label(err.to_string()).text_color(rgb(GOLD))),
            Ok(Some(exe)) => {
                panel
                    .child(label(format!("로그인 등록됨 · {exe}")))
                    .child(
                        row().child(button("disable-login", "로그인 등록 해제").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.worker_action(Action::Unregister, false, cx)
                            }),
                        )),
                    )
            }
            Ok(None) => panel.child(row().child(
                button("enable-login", "로그인 시 자동 시작 등록").on_click(
                    cx.listener(|this, _, _, cx| this.worker_action(Action::Register, false, cx)),
                ),
            )),
        };
        if let Some(action) = settings.review {
            let explanation = match action {
                Action::Stop => "진행 중인 조회를 중단하고 워커를 종료합니다. 로그인 등록은 유지합니다.".into(),
                Action::Unregister => "현재 사용자의 시작 프로그램에서 해당 바로 가기만 제거합니다. 실행 중인 워커는 유지합니다.".into(),
                Action::Register => format!("현재 사용자의 시작 프로그램에 바로 가기를 추가합니다. 다음 로그인부터 조회 전용 워커를 실행합니다.\n{} schedule worker", std::env::current_exe().unwrap_or_default().with_file_name("dumbagent.exe").display()),
                _ => return panel,
            };
            panel = panel.child(label(explanation).text_color(rgb(GOLD))).child(
                row()
                    .child(button("clear-review", "취소").on_click(cx.listener(
                        |this, _, _, cx| {
                            if let Some(settings) = &mut this.setup {
                                settings.review = None;
                            }
                            cx.notify();
                        },
                    )))
                    .child(primary("confirm-worker", "확인 후 적용").on_click(
                        cx.listener(move |this, _, _, cx| this.worker_action(action, true, cx)),
                    )),
            );
        }
        panel
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "Read-only inspection of the current user's startup shortcut"]
    async fn login_status_does_not_register() -> Result<()> {
        let before = login(Action::Refresh).await?;
        assert_eq!(before, login(Action::Refresh).await?);
        Ok(())
    }
}
