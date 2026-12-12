//! Native window smoke test. The probe owns an isolated project and never
//! reads the user's settings, starts a model or grants an approval.
use crate::{Config, Desktop, EventData, Mode};
use agent_core::Status;
use anyhow::{Result, ensure};
use gpui::{Context, EntityInputHandler, Focusable, Keystroke, Window};
use std::{
    cell::Cell,
    fs,
    rc::Rc,
    time::{Duration, Instant},
};

pub struct Probe {
    pub config: Config,
    pub outcome: Rc<Cell<bool>>,
    _root: tempfile::TempDir,
}

impl Probe {
    pub fn from_args() -> Result<Option<Self>> {
        if !std::env::args_os().any(|arg| arg == "--smoke-test") {
            return Ok(None);
        }
        let root = tempfile::tempdir()?;
        let config = Config {
            workspace: root.path().join("프로젝트"),
            data_dir: root.path().join("data"),
            ..Config::default()
        };
        fs::create_dir(&config.workspace)?;
        fs::write(config.workspace.join("sample.txt"), "한글 입력 확인")?;
        Ok(Some(Self {
            config,
            outcome: Rc::default(),
            _root: root,
        }))
    }

    pub fn verify(&self) -> Result<()> {
        ensure!(self.outcome.get(), "GPUI smoke test failed");
        ensure!(
            !self.config.workspace.join("cancelled.txt").exists(),
            "취소한 쓰기 작업이 실행되었습니다."
        );
        Ok(())
    }
}

pub fn run(window: &Window, cx: &mut Context<Desktop>, outcome: Rc<Cell<bool>>) {
    let begin = Instant::now();
    let mut stage = 0;
    cx.spawn_in(window, async move |this, cx| {
        loop {
            cx.background_executor().timer(Duration::from_millis(150)).await;
            let next = this.update_in(cx, |app, window, cx| {
                if begin.elapsed().as_secs() > 30 || matches!(&app.message, Some((_, true))) {
                    eprintln!("GPUI smoke test stage {stage} failed: {:?}", app.message);
                    window.remove_window();
                    return false;
                }
                match stage {
                    0 if app.ready && !app.busy() && app.composer.focus_handle(cx).is_rendered(window) => {
                        app.composer.update(cx, |input, cx| {
                            input.replace_and_mark_text_in_range(None, "ㅎ", None, window, cx);
                            input.replace_and_mark_text_in_range(None, "하", None, window, cx);
                            input.replace_text_in_range(None, "한글", window, cx);
                        });
                        stage = 1;
                    }
                    1 if app.composer.read(cx).text() == "한글" => {
                        app.draft(r#"/tool search_text {"query":"한글"}"#, window, cx);
                        window.defer(cx, |window, cx| {
                            window.dispatch_keystroke(Keystroke::parse("enter").unwrap(), cx);
                        });
                        stage = 2;
                    }
                    2 if !app.busy() && app.log.iter().any(|event| matches!(&event.data,
                        EventData::ToolFinished { result, .. } if result.success && result.output.contains("sample.txt:1:"))) => {
                        app.mode = Mode::Edit;
                        app.draft(r#"/tool create_file {"path":"cancelled.txt","content":"test"}"#, window, cx);
                        app.submit(window, cx);
                        stage = 3;
                    }
                    3 if app.approval.is_some() => {
                        app.cancel(cx);
                        stage = 4;
                    }
                    4 if !app.busy() && matches!(app.log.last().map(|event| &event.data),
                        Some(EventData::TurnEnded { status: Status::Cancelled, .. })) => {
                        app.settings(cx);
                        stage = 5;
                    }
                    5 => {
                        outcome.set(true);
                        window.remove_window();
                        return false;
                    }
                    _ => {}
                }
                true
            });
            if !matches!(next, Ok(true)) { break; }
        }
    }).detach();
}
