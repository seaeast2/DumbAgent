#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod agenda;
mod bridge;
mod input;
#[cfg(test)]
mod interop;
mod settings;
mod smoke;
mod theme;
mod timeline;
mod view;

use agent_core::{Control, Event, EventData, Mode, SessionSummary, ToolSpec};
use bridge::{Bridge, Request, Update};
use dumbagent_runtime::Config;
use gpui::{
    App, Bounds, ClipboardItem, Entity, Focusable, PathPromptOptions, QuitMode, ScrollHandle,
    TitlebarOptions, Window, WindowBounds, WindowOptions, prelude::*, px, size,
};
use input::{Input, Submit};
use settings::Settings;
use std::path::PathBuf;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

fn main() -> anyhow::Result<()> {
    let probe = smoke::Probe::from_args()?;
    let loaded = probe
        .as_ref()
        .map_or_else(Config::load, |test| Ok(test.config.clone()));
    let outcome = probe.as_ref().map(|test| test.outcome.clone());
    let (bridge, updates, worker) = Bridge::launch()?;
    let stop = bridge.shutdown();
    let quit = stop.clone();
    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            cx.on_app_quit(move |_| {
                quit.cancel();
                async {}
            })
            .detach();
            let bounds = Bounds::centered(None, size(px(1220.), px(810.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(970.), px(630.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("DumbAgent".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            let opened = cx.open_window(options, move |window, cx| {
                cx.new(move |cx| {
                    if let Some(outcome) = outcome {
                        smoke::run(window, cx, outcome);
                    }
                    Desktop::new(loaded, bridge, updates, window, cx)
                })
            });
            cx.spawn(async move |cx| {
                if let Err(err) = opened.await {
                    eprintln!("창 생성 실패 · {err:#}");
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
            cx.activate(true);
        });
    stop.cancel();
    worker
        .join()
        .map_err(|_| anyhow::anyhow!("작업 스레드가 종료되었습니다."))?;
    if let Some(probe) = probe {
        probe.verify()?;
    }
    Ok(())
}

#[derive(Default, PartialEq, Eq)]
enum Pane {
    #[default]
    Closed,
    Session,
    Tools,
    Event(u64),
    Restore(String),
    Delete,
}

enum Pick {
    Workspace,
    Attachment,
    Field(Entity<Input>),
}

struct Desktop {
    bridge: Bridge,
    config: Config,
    setup: Option<Settings>,
    agenda: Option<agenda::Agenda>,
    diagnosis: Option<String>,
    test_after_save: bool,
    ready: bool,
    sessions: Vec<SessionSummary>,
    session: Option<String>,
    log: Vec<Event>,
    visible_events: usize,
    specs: Vec<ToolSpec>,
    pane: Pane,
    expanded: bool,
    scroll: ScrollHandle,
    composer: Entity<Input>,
    submitted: Option<String>,
    attachment: Option<String>,
    mode: Mode,
    job: Option<CancellationToken>,
    control: Option<Control>,
    approval: Option<(String, u64)>,
    question: Option<String>,
    status: String,
    message: Option<(String, bool)>,
}

impl Desktop {
    fn new(
        loaded: anyhow::Result<Config>,
        bridge: Bridge,
        mut updates: mpsc::Receiver<Update>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let composer = cx.new(|cx| {
            Input::new(
                String::new(),
                "무엇을 할까요?  Shift + Enter로 줄바꿈",
                true,
                cx,
            )
        });
        cx.subscribe_in(&composer, window, |this, _, _: &Submit, window, cx| {
            this.submit(window, cx);
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            while let Some(update) = updates.recv().await {
                if this
                    .update_in(cx, |this, window, cx| this.receive(update, window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        window.focus(&composer.focus_handle(cx), cx);
        let mut app = Self {
            bridge,
            config: loaded.as_ref().cloned().unwrap_or_default(),
            setup: None,
            agenda: None,
            diagnosis: None,
            test_after_save: false,
            ready: false,
            sessions: vec![],
            session: None,
            log: vec![],
            visible_events: 100,
            specs: vec![],
            pane: Pane::Closed,
            expanded: true,
            scroll: ScrollHandle::default(),
            composer,
            submitted: None,
            attachment: None,
            mode: Mode::ReadOnly,
            job: None,
            control: None,
            approval: None,
            question: None,
            status: String::new(),
            message: None,
        };
        if let Err(error) = loaded {
            app.message = Some((format!("설정 읽기 실패 · {error:#}"), true));
            app.settings(cx);
        } else {
            app.open(app.config.clone(), None, false, cx);
        }
        app
    }

    fn busy(&self) -> bool {
        self.job.is_some()
    }

    fn request(&mut self, request: Request, status: &str, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        self.message = None;
        match self.bridge.send(request) {
            Ok(job) => {
                self.job = Some(job);
                self.status = status.to_string();
            }
            Err(err) => self.message = Some((err.to_string(), true)),
        }
        cx.notify();
    }

    fn open(
        &mut self,
        config: Config,
        session: Option<String>,
        save: bool,
        cx: &mut Context<Self>,
    ) {
        self.request(
            Request::Open {
                config: Box::new(config),
                session,
                save,
            },
            "프로젝트 여는 중",
            cx,
        );
    }

    fn receive(&mut self, update: Update, window: &mut Window, cx: &mut Context<Self>) {
        match update {
            Update::Schedule(snapshot) => self.agenda = Some(agenda::Agenda::show(snapshot)),
            Update::Exported(path) => self.message = Some((format!("저장 완료 · {path}"), false)),
            Update::Opened(config) => {
                if config.workspace != self.config.workspace {
                    self.attachment = None;
                    self.draft("", window, cx);
                }
                self.config = *config;
                self.ready = true;
                self.reset();
                self.diagnosis = None;
                if self.setup.is_some() {
                    self.setup = Some(Settings::new(&self.config, cx));
                    self.message = Some(("설정을 저장했습니다.".into(), false));
                }
            }
            Update::Sessions(sessions) => self.sessions = sessions,
            Update::Specs(specs) => self.specs = specs,
            Update::History(id, events) => {
                self.reset();
                self.session = Some(id);
                self.log = events;
                self.scroll.scroll_to_bottom();
            }
            Update::Diagnosis(report) => self.diagnosis = Some(report),
            Update::Started(id, control) => {
                self.session = Some(id);
                self.control = Some(control);
                self.status = "작업 진행 중".into();
                if let Some(draft) = self.submitted.take() {
                    if draft == self.composer.read(cx).text() {
                        self.draft("", window, cx);
                    }
                    self.attachment = None;
                }
                self.pane = Pane::Closed;
            }
            Update::Export(json) => {
                cx.write_to_clipboard(ClipboardItem::new_string(json));
                self.message = Some(("세션 기록을 JSON으로 복사했습니다.".into(), false));
            }
            Update::Deleted => {
                self.reset();
                self.message = Some(("세션을 삭제했습니다.".into(), false));
            }
            Update::Restored(text) => {
                self.pane = Pane::Closed;
                self.message = Some((text, false));
            }
            Update::Event(event) => self.record(event),
            Update::Failed(error) => {
                self.message = Some((error, true));
                self.test_after_save = false;
            }
            Update::Idle => {
                self.submitted = None;
                self.job = None;
                self.control = None;
                self.approval = None;
                self.question = None;
                self.status.clear();
                if self.test_after_save {
                    self.test_after_save = false;
                    self.request(Request::Diagnose, "러너 연결 및 시험 추론 중", cx);
                }
            }
        }
        cx.notify();
    }

    fn record(&mut self, event: Event) {
        if self.session.as_ref() != Some(&event.session_id)
            || self.log.last().is_some_and(|last| last.seq >= event.seq)
        {
            return;
        }
        match &event.data {
            EventData::ModelStarted { model } => self.status = format!("{model} · 응답 생성 중"),
            EventData::ApprovalRequested { approval_id, .. } => {
                self.approval = Some((approval_id.clone(), event.seq));
                self.status = "사용자 승인 대기 중".into();
                self.pane = Pane::Event(event.seq);
            }
            EventData::ApprovalResolved { .. } => self.approval = None,
            EventData::QuestionAsked { question_id, .. } => {
                self.question = Some(question_id.clone());
                self.status = "아래 입력창에서 질문에 답해주세요.".into();
            }
            EventData::ToolStarted { call, .. } => self.status = format!("{} 실행 중", call.name),
            EventData::ToolFinished { .. } => self.pane = Pane::Event(event.seq),
            EventData::TurnEnded { .. } => {
                self.control = None;
                self.approval = None;
                self.question = None;
                self.status = "기록 저장 중".into();
            }
            _ => {}
        }
        self.log.push(event);
        self.scroll.scroll_to_bottom();
    }

    fn reset(&mut self) {
        self.agenda = None;
        self.session = None;
        self.log.clear();
        self.visible_events = 100;
        self.pane = Pane::Closed;
        self.attachment = None;
        self.mode = Mode::ReadOnly;
        self.expanded = true;
    }

    fn draft(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.composer
            .update(cx, |field, cx| field.set(text, window, cx));
        window.focus(&self.composer.focus_handle(cx), cx);
    }

    fn start_blank(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        self.setup = None;
        self.message = None;
        self.reset();
        self.draft("", window, cx);
        cx.notify();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.setup.is_some()
            || self.agenda.is_some()
            || self.approval.is_some()
            || self
                .job
                .as_ref()
                .is_some_and(CancellationToken::is_cancelled)
        {
            return;
        }
        let mut prompt = self.composer.read(cx).text().trim().to_string();
        if prompt.is_empty() {
            return;
        }
        if let Some(path) = &self.attachment {
            if self.mode == Mode::Chat {
                self.message = Some((
                    "파일을 읽으려면 조회 또는 승인 후 편집 모드를 선택하세요.".into(),
                    true,
                ));
                cx.notify();
                return;
            }
            if prompt.starts_with("/tool ") {
                self.message = Some((
                    "직접 도구 실행 시 파일 경로를 JSON 인자에 넣고 첨부를 해제하세요.".into(),
                    true,
                ));
                cx.notify();
                return;
            }
            prompt.push_str(&format!("\n참조 파일 (프로젝트 상대 경로) · {path}"));
        }
        if let Some(control) = &self.control {
            if let Some(id) = self.question.take() {
                control.answer(id, prompt);
                self.status = "답변 전달 중".into();
            } else {
                control.steer(prompt);
                self.status = "추가 지시 전달 중".into();
            }
            self.draft("", window, cx);
            self.attachment = None;
            cx.notify();
        } else if !self.ready {
            self.settings(cx);
        } else if !self.busy() {
            self.submitted = Some(self.composer.read(cx).text().to_owned());
            let request = Request::Turn {
                session: self.session.clone(),
                prompt,
                mode: self.mode,
            };
            self.request(request, "작업 준비 중", cx);
        }
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if let Some(token) = &self.job {
            token.cancel();
        }
        if let Some(control) = &self.control {
            control.cancel();
        }
        self.approval = None;
        self.question = None;
        self.status = "취소 요청 전송됨".into();
        cx.notify();
    }

    fn resolve(&mut self, seq: u64, allow: bool, cx: &mut Context<Self>) {
        if self.approval.as_ref().map(|(_, active)| *active) != Some(seq) {
            return;
        }
        if let (Some((id, _)), Some(control)) = (self.approval.take(), &self.control) {
            control.approve(id, allow);
            self.status = "승인 결과 전달 중".into();
        }
        cx.notify();
    }

    fn choose_session(&mut self, id: String, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        self.setup = None;
        let Some(session) = self.sessions.iter().find(|session| session.id == id) else {
            return;
        };
        let stored = session.workspace.to_string_lossy();
        let active = self.config.workspace.to_string_lossy();
        if stored.trim_start_matches(r"\\?\") == active.trim_start_matches(r"\\?\") {
            self.request(Request::History(id), "이전 대화 여는 중", cx);
        } else {
            let mut cfg = self.config.clone();
            cfg.workspace = session.workspace.clone();
            self.open(cfg, Some(id), false, cx);
        }
    }

    fn export_file(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let filename = format!(
            "dumbagent-{}.json",
            chrono::Local::now().format("%Y%m%d-%H%M%S")
        );
        let selected = cx.prompt_for_new_path(&self.config.data_dir, Some(&filename));
        cx.spawn(async move |this, cx| {
            let choice = selected.await;
            let _ = this.update(cx, |this, cx| match choice {
                Ok(Ok(Some(path))) => {
                    this.request(Request::ExportFile(session, path), "내보내는 중", cx)
                }
                Ok(Err(error)) => {
                    this.message = Some((error.to_string(), true));
                    cx.notify();
                }
                _ => {}
            });
        })
        .detach();
    }

    fn pick(&mut self, target: Pick, window: &Window, cx: &mut Context<Self>) {
        if self.busy() && !matches!(target, Pick::Attachment) {
            return;
        }
        let folder = matches!(target, Pick::Workspace);
        let paths = cx.prompt_for_paths(PathPromptOptions {
            directories: folder,
            files: !folder,
            multiple: false,
            prompt: Some("선택".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let selection = paths.await;
            let _ = this.update_in(cx, move |this, window, cx| {
                match selection {
                    Ok(Ok(Some(paths))) if !paths.is_empty() => {
                        this.apply_path(target, paths[0].clone(), window, cx)
                    }
                    Ok(Ok(_)) => return,
                    Ok(Err(err)) => this.message = Some((err.to_string(), true)),
                    Err(_) => return,
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_path(
        &mut self,
        target: Pick,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            Pick::Workspace => {
                self.setup = None;
                let mut cfg = self.config.clone();
                cfg.workspace = path;
                self.open(cfg, None, true, cx);
            }
            Pick::Field(field) => field.update(cx, |field, cx| {
                field.set(&path.to_string_lossy(), window, cx)
            }),
            Pick::Attachment => {
                let raw = self.config.workspace.to_string_lossy();
                let workspace = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
                match path
                    .strip_prefix(workspace)
                    .or_else(|_| path.strip_prefix(&self.config.workspace))
                {
                    Ok(relative) => {
                        self.attachment = Some(relative.to_string_lossy().replace('\\', "/"))
                    }
                    Err(_) => {
                        self.message =
                            Some(("프로젝트 안에서 참조할 파일을 선택하세요.".into(), true))
                    }
                }
            }
        }
    }
}
