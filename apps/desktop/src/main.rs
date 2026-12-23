#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod agenda;
mod bridge;
mod history;
mod input;
#[cfg(test)]
mod interop;
mod manual;
mod markdown;
mod panels;
mod rich;
mod settings;
mod smoke;
#[cfg(all(test, windows))]
mod stream_window;
mod theme;
mod timeline;
mod view;
#[cfg(target_os = "linux")]
mod voice;
mod worker;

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
    let outcome = probe
        .as_ref()
        .map(|test| (test.outcome.clone(), test.long_history));
    run_desktop(loaded, move |window, cx| {
        if let Some((outcome, long_history)) = outcome {
            smoke::run(window, cx, outcome, long_history);
        }
    })?;
    if let Some(probe) = probe {
        probe.verify()?;
    }
    Ok(())
}

fn run_desktop(
    loaded: anyhow::Result<Config>,
    on_open: impl FnOnce(&Window, &mut Context<Desktop>) + 'static,
) -> anyhow::Result<()> {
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
                #[cfg(target_os = "linux")]
                app_id: Some("dumbagent".into()),
                #[cfg(target_os = "linux")]
                icon: Some(
                    image::load_from_memory(include_bytes!("../assets/dumbagent.png"))
                        .expect("invalid embedded DumbAgent icon")
                        .into_rgba8()
                        .into(),
                ),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(500.), px(530.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("DumbAgent".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            let opened = cx.open_window(options, move |window, cx| {
                cx.new(move |cx| {
                    on_open(window, cx);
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
    Files,
    Source,
    Import,
    Terminal,
}

impl Pane {
    fn process_started(&mut self, follow: bool) {
        if follow {
            *self = Self::Terminal;
        }
    }
}

#[derive(Clone)]
enum Pick {
    Model {
        path: Entity<Input>,
        id: Entity<Input>,
        hash: Entity<Input>,
    },
    Photos,
    Workspace,
    Attachment,
    Field(Entity<Input>),
}

struct Desktop {
    #[cfg(windows)]
    manual: Option<manual::View>,
    bridge: Bridge,
    config: Config,
    setup: Option<Settings>,
    agenda: Option<agenda::Agenda>,
    diagnosis: Option<String>,
    model_info: Option<agent_core::ModelInfo>,
    desktop_stop: Option<CancellationToken>,
    stop_observer: Option<gpui::Task<()>>,
    prefs: history::Preferences,
    filter: Entity<Input>,
    rename: Entity<Input>,
    locate: Entity<Input>,
    find: Entity<Input>,
    directory: (String, Vec<String>),
    source: (String, String, Option<bool>),
    restore_preview: String,
    checks: history::CheckHistory,
    import: Option<dumbagent_runtime::AttachmentReview>,
    split: bool,
    collapsed_diff: bool,
    selection_changed: bool,
    tree_visible: usize,
    selected_files: std::collections::BTreeSet<String>,
    sidebar_open: bool,
    active_turn: Option<String>,
    stream: String,
    streaming: bool,
    terminal: String,
    terminal_live: bool,
    pending_refresh: bool,
    ready: bool,
    sessions: Vec<SessionSummary>,
    session: Option<String>,
    log: Vec<Event>,
    page: history::TranscriptPage,
    specs: Vec<ToolSpec>,
    pane: Pane,
    expanded: bool,
    activity_overrides: std::collections::HashSet<String>,
    scroll: ScrollHandle,
    follow_latest: bool,
    composer: Entity<Input>,
    submitted: Option<String>,
    #[cfg(target_os = "linux")]
    voice: voice::Voice,
    rich: rich::Gallery,
    attachment: Option<String>,
    mode: Mode,
    job: Option<CancellationToken>,
    control: Option<Control>,
    approval: Option<(String, u64)>,
    question: Option<String>,
    status: String,
    message: Option<(String, bool)>,
}

#[derive(Debug, PartialEq, Eq)]
enum MediaAction {
    Transcribe,
    Analyze,
}

impl MediaAction {
    fn label(&self) -> &'static str {
        match self {
            Self::Transcribe => "음성 전사",
            Self::Analyze => "미디어 분석",
        }
    }
}

fn media_action(path: &str) -> Option<MediaAction> {
    match std::path::Path::new(path)
        .extension()?
        .to_str()?
        .to_ascii_lowercase()
        .as_str()
    {
        "wav" => Some(MediaAction::Transcribe),
        "png" | "jpg" | "jpeg" | "mp4" => Some(MediaAction::Analyze),
        _ => None,
    }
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
        cx.observe_window_activation(window, |this, window, cx| {
            #[cfg(windows)]
            if this.manual.is_some() {
                return;
            }
            #[cfg(target_os = "linux")]
            if !window.is_window_active() && this.voice.active {
                this.cancel(cx);
            }
            if window.is_window_active() && this.ready {
                if this.busy() {
                    this.pending_refresh = true;
                } else {
                    this.request(Request::Refresh, "이력 동기화 중", cx);
                }
            }
        })
        .detach();
        let filter = cx.new(|cx| Input::new(String::new(), "프로젝트·대화 검색", false, cx));
        let find = cx.new(|cx| Input::new(String::new(), "출력에서 검색", false, cx));
        for field in [&filter, &find] {
            cx.observe(field, |_, _, cx| cx.notify()).detach();
        }
        window.focus(&composer.focus_handle(cx), cx);
        let mut app = Self {
            #[cfg(windows)]
            manual: None,
            bridge,
            config: loaded.as_ref().cloned().unwrap_or_default(),
            setup: None,
            agenda: None,
            diagnosis: None,
            model_info: None,
            desktop_stop: None,
            stop_observer: None,
            prefs: Default::default(),
            filter,
            rename: cx.new(|cx| Input::new(String::new(), "대화 이름", false, cx)),
            locate: cx.new(|cx| Input::new(String::new(), "경로 또는 경로:줄", false, cx)),
            find,
            directory: Default::default(),
            source: Default::default(),
            restore_preview: String::new(),
            checks: Default::default(),
            import: None,
            split: false,
            collapsed_diff: false,
            selection_changed: false,
            tree_visible: 100,
            selected_files: Default::default(),
            sidebar_open: false,
            active_turn: None,
            stream: String::new(),
            streaming: false,
            terminal: String::new(),
            terminal_live: false,
            pending_refresh: false,
            ready: false,
            sessions: vec![],
            session: None,
            log: vec![],
            page: history::TranscriptPage::default(),
            specs: vec![],
            pane: Pane::Closed,
            expanded: false,
            activity_overrides: Default::default(),
            scroll: ScrollHandle::default(),
            follow_latest: true,
            composer,
            submitted: None,
            #[cfg(target_os = "linux")]
            voice: Default::default(),
            rich: rich::Gallery::new(cx),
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

    fn voice_active(&self) -> bool {
        #[cfg(target_os = "linux")]
        {
            self.voice.active
        }
        #[cfg(not(target_os = "linux"))]
        {
            false
        }
    }

    fn busy(&self) -> bool {
        self.job.is_some()
    }

    fn request(&mut self, request: Request, status: &str, cx: &mut Context<Self>) {
        #[cfg(windows)]
        if self.manual.is_some() {
            return;
        }
        if self.busy() {
            return;
        }
        self.message = None;
        let detail = match &request {
            Request::Detail(_, seq) => Some(*seq),
            _ => None,
        };
        match self.bridge.send(request) {
            Ok(job) => {
                self.job = Some(job);
                if let Some(seq) = detail {
                    self.page.request_detail(seq);
                }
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
            #[cfg(target_os = "linux")]
            Update::Voice(phase) => {
                if self.voice.active && self.job.as_ref().is_some_and(|job| !job.is_cancelled()) {
                    self.voice.phase = phase;
                }
            }
            #[cfg(target_os = "linux")]
            Update::ListenAgain => {
                if self.job.as_ref().is_some_and(|job| !job.is_cancelled()) {
                    self.voice.again = true;
                }
            }
            #[cfg(target_os = "linux")]
            Update::Dictated(text) => {
                if self.job.as_ref().is_some_and(|job| !job.is_cancelled()) {
                    self.dictate_text(text, window, cx);
                }
            }
            Update::Worker(report) => {
                if let Some(settings) = &mut self.setup {
                    settings.worker = Some(report);
                    settings.review = None;
                }
            }
            Update::Schedule(snapshot) => self.agenda = Some(agenda::Agenda::show(snapshot)),
            Update::Exported(path) => self.message = Some((format!("저장 완료 · {path}"), false)),
            Update::Opened(config, reader) => {
                self.rich.reader = Some(reader);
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
            Update::Preferences(prefs) => self.prefs = prefs,
            Update::Replay(id, events) => {
                if self.session.as_ref() == Some(&id) {
                    for event in events {
                        self.record(event, false);
                    }
                }
            }
            Update::Earlier(id, before, events) => {
                if self.session.as_ref() == Some(&id)
                    && self.page.prepend(&mut self.log, &id, before, events)
                {
                    self.scroll.scroll_to_bottom();
                }
            }
            Update::Detail(event, changed) => {
                if self.session.as_ref() == Some(&event.session_id)
                    && self.page.wants_detail(event.seq)
                    && let Some(old) = self.log[self.page.range()]
                        .iter_mut()
                        .find(|e| e.seq == event.seq && e.turn_id == event.turn_id)
                {
                    self.pane = Pane::Event(event.seq);
                    self.checks.inspected(event.seq, changed);
                    *old = event;
                }
            }
            Update::Directory(path, entries) => {
                self.tree_visible = 100;
                self.directory = (path, entries);
                self.pane = Pane::Files;
            }
            Update::Attachment(path) => {
                self.rich.clear_selection();
                self.attachment = Some(path);
                self.import = None;
                self.pane = Pane::Closed;
            }
            Update::Import(review) => {
                self.import = Some(review);
                self.pane = Pane::Import;
            }
            Update::Source(path, text, same) => {
                self.source = (path, text, same);
                self.pane = Pane::Source;
            }
            Update::PreviewRestore(id, text) => {
                self.restore_preview = text;
                self.pane = Pane::Restore(id);
            }
            Update::Delta(chunk) => {
                if self.streaming && self.control.is_some() && self.stream.len() < 128 * 1024 {
                    self.stream.push_str(&chunk);
                    if self.at_bottom() {
                        self.scroll.scroll_to_bottom();
                    }
                }
            }
            Update::Terminal(chunk) => {
                if self.control.is_some() && self.terminal_live && self.terminal.len() < 128 * 1024
                {
                    self.terminal.push_str(&chunk);
                }
            }
            Update::History(id, events) => {
                self.reset();
                self.session = Some(id);
                self.log = events;
                self.jump_latest();
            }
            Update::Diagnosis(report) => self.diagnosis = Some(report),
            Update::ModelInfo(info) => self.model_info = info,
            Update::DesktopStop(stop) => {
                self.desktop_stop = stop.clone();
                self.stop_observer = stop.map(|token| {
                    cx.spawn(async move |this, cx| {
                        token.cancelled().await;
                        let _ = this.update(cx, |this, cx| {
                            if this.busy() {
                                this.cancel(cx);
                            }
                            this.message = Some((
                                "전역 중지됨 · 앱을 다시 열 때까지 PC 조작이 차단됩니다.".into(),
                                true,
                            ));
                            cx.notify();
                        });
                    })
                });
            }
            Update::Started(id, turn, control) => {
                self.jump_latest();
                self.active_turn = Some(turn);
                self.stream.clear();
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
            Update::RestoreFinished(result) => {
                self.pane = Pane::Closed;
                self.restore_preview.clear();
                self.message = Some(self.checks.restore_finished(
                    &self.config.workspace,
                    chrono::Utc::now().timestamp_millis(),
                    result,
                ));
            }
            Update::Event(event) => self.record(event, true),
            Update::SourcePhoto {
                session,
                seq,
                url,
                photo,
            } => {
                if self.config.web
                    && self.config.web_images
                    && self.config.rich_content
                    && self.session.as_ref() == Some(&session)
                {
                    rich::attach_source_photo(&mut self.log, seq, &url, photo);
                }
            }
            Update::Failed(_) if self.page.abandoned_detail() => (),
            #[cfg(target_os = "linux")]
            Update::Failed(_)
                if self.voice.active && self.job.as_ref().is_some_and(|job| job.is_cancelled()) =>
            {
                ()
            }
            Update::Failed(error) => {
                if window.viewport_size().width < px(840.) && self.approval.is_none() {
                    self.sidebar_open = false;
                    self.pane = Pane::Closed;
                }
                self.message = Some((error, true));
            }
            Update::Idle => {
                self.page.finish_detail();
                self.submitted = None;
                self.job = None;
                self.control = None;
                self.approval = None;
                self.question = None;
                self.status.clear();
                self.active_turn = None;
                self.streaming = false;
                self.stream.clear();
                self.terminal_live = false;
                #[cfg(target_os = "linux")]
                if self.voice.active {
                    let repeat = self.voice.again;
                    self.voice = Default::default();
                    if repeat && window.is_window_active() {
                        self.begin_voice(true, window, cx);
                    }
                }
                if !self.busy() && std::mem::take(&mut self.pending_refresh) && self.ready {
                    self.request(Request::Refresh, "이력 동기화 중", cx);
                }
            }
        }
        cx.notify();
    }

    fn jump_latest(&mut self) {
        self.page.latest(self.log.len());
        self.follow_latest = true;
        self.scroll.scroll_to_bottom();
    }

    fn at_bottom(&self) -> bool {
        self.follow_latest && self.page.following(self.log.len())
    }

    fn at_page_bottom(&self) -> bool {
        self.scroll.max_offset().y + self.scroll.offset().y <= px(4.)
    }

    fn acknowledge_page(&mut self, cx: &mut Context<Self>) {
        let bottom = self.at_page_bottom();
        self.follow_latest = bottom && self.page.at_latest(self.log.len());
        if bottom && self.page.read_to_end() {
            cx.notify();
        }
    }

    // Only a live, uninterrupted read-only research turn can use this preference.
    fn auto_web(config: &Config, log: &[Event], turn: &str, call: &agent_core::ToolCall) -> bool {
        if !config.web || !config.desktop_auto_web || config.search_endpoint.is_none() {
            return false;
        }
        let mut candidate = false;
        for e in log.iter().rev().take_while(|e| e.turn_id == turn) {
            match &e.data {
                EventData::TurnStarted { mode, prompt, .. } => {
                    return *mode == Mode::ReadOnly
                        && !prompt.trim_start().starts_with("/tool ")
                        && (call.name == "web_search" || candidate);
                }
                EventData::UserInput { .. } => return false,
                EventData::ToolStarted { call, .. }
                    if !matches!(
                        call.name.as_str(),
                        "web_search" | "fetch_url" | "sources" | "research_report"
                    ) =>
                {
                    return false;
                }
                EventData::ToolFinished { name, result, .. }
                    if call.name == "fetch_url" && name == "web_search" && result.success =>
                {
                    if let Ok(data) = serde_json::from_str::<serde_json::Value>(&result.output)
                        && let Some(url) = call.args["url"].as_str()
                        && data["content"]
                            .as_array()
                            .is_some_and(|rows| rows.iter().any(|r| r["url"] == url))
                    {
                        candidate = true;
                    }
                }
                _ => {}
            }
        }
        false
    }

    fn record(&mut self, event: Event, live: bool) {
        if self.session.as_ref() != Some(&event.session_id) {
            return;
        }
        let last = self.log.last().map_or(0, |last| last.seq);
        if event.seq <= last {
            return;
        }
        // Cursor in the worker serializes gap recovery before live delivery.
        // Fail closed if a malformed update still reaches this surface.
        if last.checked_add(1) != Some(event.seq) {
            if let Some(control) = &self.control {
                control.cancel();
            }
            self.approval = None;
            self.question = None;
            self.message = Some((
                "기록 순번이 올바르지 않습니다. 세션을 다시 여세요.".into(),
                true,
            ));
            return;
        }
        let follow = self.at_bottom();
        let owned = live
            && self.control.is_some()
            && self.active_turn.as_ref() == Some(&event.turn_id)
            && self.job.as_ref().is_some_and(|token| !token.is_cancelled());
        if owned {
            let expanded = self.activity_expanded(&event.turn_id);
            match &event.data {
                EventData::ModelStarted { model } => {
                    self.streaming = true;
                    self.stream.clear();
                    self.status = format!("{model} · 추론 대기 중");
                }
                EventData::ModelFinished { .. } => self.streaming = false,
                EventData::UserInput { .. } | EventData::AnswerReady { .. } => {
                    self.streaming = false;
                    self.stream.clear();
                    self.question = None;
                    self.approval = None;
                }
                EventData::ApprovalRequested {
                    approval_id,
                    call,
                    risk: agent_core::Risk::Network,
                    ..
                } if Self::auto_web(&self.config, &self.log, &event.turn_id, call) => {
                    if let Some(control) = &self.control {
                        control.approve(approval_id.clone(), true);
                        self.status = format!("웹 자동 승인 · {}", call.name);
                    }
                }
                EventData::ApprovalRequested {
                    approval_id, call, ..
                } => {
                    self.selected_files = panels::selection(&call.args);
                    self.selection_changed = false;
                    self.collapsed_diff = false;
                    self.sidebar_open = false;
                    self.approval = Some((approval_id.clone(), event.seq));
                    self.status = "사용자 승인 대기 중".into();
                    self.pane = Pane::Event(event.seq);
                }
                EventData::ApprovalResolved { .. } => {
                    if let Some((_, seq)) = self.approval.take()
                        && self.pane == Pane::Event(seq)
                    {
                        self.pane = Pane::Closed;
                    }
                }
                EventData::QuestionAsked { question_id, .. } => {
                    self.pane = Pane::Closed;
                    self.sidebar_open = false;
                    self.question = Some(question_id.clone());
                    self.status = "아래 입력창에서 질문에 답해주세요.".into();
                }
                EventData::ToolStarted { call, .. } => {
                    self.status = format!("{} 실행 중", call.name);
                    if panels::process(&call.name) {
                        self.terminal.clear();
                        self.terminal_live = true;
                        self.pane.process_started(follow && expanded);
                    }
                }
                EventData::ToolFinished { name, result, .. } => {
                    if panels::process(name) {
                        self.terminal_live = false;
                        self.terminal = result.output.clone();
                    }
                    if self.pane != Pane::Terminal && follow && expanded {
                        self.pane = Pane::Event(event.seq);
                    }
                }
                EventData::TurnEnded { .. } => {
                    self.streaming = false;
                    self.stream.clear();
                    self.control = None;
                    self.approval = None;
                    self.question = None;
                    self.status = "기록 저장 중".into();
                }
                _ => {}
            }
        }
        self.log.push(event);
        if self.config.rich_content
            && matches!(
                self.log.last().map(|e| &e.data),
                Some(EventData::AnswerReady {
                    presentation: Some(_),
                    ..
                })
            )
        {
            rich::trim(&mut self.log);
        }
        self.page.appended(self.log.len(), follow);
        if follow {
            self.scroll.scroll_to_bottom();
        }
    }

    fn reset(&mut self) {
        #[cfg(windows)]
        {
            self.manual = None;
        }
        self.agenda = None;
        self.session = None;
        self.log.clear();
        self.rich.reset();
        #[cfg(target_os = "linux")]
        {
            self.voice = Default::default();
        }
        self.checks.reset_session();
        self.page = history::TranscriptPage::default();
        self.stream.clear();
        self.terminal.clear();
        self.active_turn = None;
        self.directory = Default::default();
        self.source = Default::default();
        self.import = None;
        self.sidebar_open = false;
        self.scroll = ScrollHandle::default();
        self.follow_latest = true;
        self.pane = Pane::Closed;
        self.attachment = None;
        self.mode = Mode::ReadOnly;
        self.expanded = false;
        self.activity_overrides.clear();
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
        self.submit_input(false, window, cx)
    }

    fn submit_input(&mut self, media: bool, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(windows)]
        if self.manual.is_some() {
            return;
        }
        if self.voice_active() {
            return;
        }
        if self.rich.viewer.is_some()
            || self.setup.is_some()
            || self.agenda.is_some()
            || self
                .job
                .as_ref()
                .is_some_and(CancellationToken::is_cancelled)
        {
            return;
        }
        if !self.rich.files.is_empty() {
            self.message = Some((
                "선택한 사진은 모델에 보내지 않습니다. ‘사진 보기’ 또는 ‘취소’를 누르세요.".into(),
                false,
            ));
            cx.notify();
            return;
        }
        let mut prompt = self.composer.read(cx).text().trim().to_string();
        if media {
            if self.busy() || self.control.is_some() || self.mode == Mode::Chat {
                return;
            }
            let Some(path) = &self.attachment else {
                return;
            };
            prompt = match media_action(path) {
                Some(MediaAction::Transcribe) if !prompt.is_empty() => {
                    self.message = Some(("음성 전사는 입력창을 비운 뒤 실행하세요.".into(), true));
                    cx.notify();
                    return;
                }
                Some(MediaAction::Transcribe) => {
                    format!("/tool transcribe {}", serde_json::json!({"path":path}))
                }
                Some(MediaAction::Analyze) => format!(
                    "/tool analyze {}",
                    serde_json::json!({"path":path,"prompt":prompt})
                ),
                None => return,
            };
        } else if prompt.is_empty() {
            return;
        } else if let Some(path) = &self.attachment {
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
                self.stream.clear();
                self.streaming = false;
                self.approval = None;
                control.steer(prompt);
                self.status = "추가 지시 전달 중".into();
            }
            self.jump_latest();
            self.draft("", window, cx);
            self.attachment = None;
            cx.notify();
        } else if !self.ready {
            self.settings(cx);
        } else if !self.busy() {
            self.jump_latest();
            self.submitted = Some(self.composer.read(cx).text().to_owned());
            let request = if self.config.rich_content
                && let Some(path) = self.attachment.as_ref().filter(|p| rich::supported(p))
            {
                Request::PhotoTurn {
                    session: self.session.clone(),
                    prompt,
                    mode: self.mode,
                    files: vec![self.config.workspace.join(path)],
                    persist: false,
                    gallery_only: false,
                }
            } else {
                Request::Turn {
                    session: self.session.clone(),
                    prompt,
                    mode: self.mode,
                }
            };
            self.request(request, "작업 준비 중", cx);
        }
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        #[cfg(target_os = "linux")]
        {
            self.voice.again = false;
        }
        self.page.dismiss_detail();
        self.streaming = false;
        self.stream.clear();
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
        if allow && self.selection_changed {
            self.message = Some((
                "선택한 파일이 변경되었습니다. 새 요청을 검토하세요.".into(),
                true,
            ));
            cx.notify();
            return;
        }
        if self.approval.as_ref().map(|(_, active)| *active) != Some(seq) {
            return;
        }
        if let (Some((id, _)), Some(control)) = (self.approval.take(), &self.control) {
            if self.pane == Pane::Event(seq) {
                self.pane = Pane::Closed;
            }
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
        self.sidebar_open = false;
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
        if self.busy() {
            return;
        }
        let folder = matches!(target, Pick::Workspace);
        let paths = cx.prompt_for_paths(PathPromptOptions {
            directories: folder,
            files: !folder,
            multiple: matches!(target, Pick::Photos),
            prompt: Some("선택".into()),
        });
        let generation = self.rich.generation;
        cx.spawn_in(window, async move |this, cx| {
            let selection = paths.await;
            let _ = this.update_in(cx, move |this, window, cx| {
                if this.busy() || generation != this.rich.generation {
                    return;
                }
                match selection {
                    Ok(Ok(Some(paths))) if !paths.is_empty() && matches!(target, Pick::Photos) => {
                        this.choose_photos(paths, cx)
                    }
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
            Pick::Photos => self.choose_photos(vec![path], cx),
            Pick::Workspace => {
                self.setup = None;
                let mut cfg = self.config.clone();
                cfg.workspace = path;
                self.open(cfg, None, true, cx);
            }
            Pick::Model {
                path: field,
                id,
                hash,
            } => {
                if id.read(cx).text().trim().is_empty()
                    && let Some(stem) = path.file_stem()
                {
                    id.update(cx, |input, cx| {
                        input.set(&stem.to_string_lossy(), window, cx)
                    });
                }
                if field.read(cx).text() != path.to_string_lossy() {
                    hash.update(cx, |input, cx| input.set("", window, cx));
                    field.update(cx, |input, cx| {
                        input.set(&path.to_string_lossy(), window, cx)
                    });
                }
            }
            Pick::Field(field) => field.update(cx, |field, cx| {
                field.set(&path.to_string_lossy(), window, cx)
            }),
            Pick::Attachment => {
                self.rich.clear_selection();
                self.attachment = None;
                self.request(Request::Attachment(path), "첨부 파일 확인 중", cx);
            }
        }
    }
}

#[cfg(test)]
mod pane_tests {
    use super::{MediaAction, Pane, media_action};

    #[test]
    fn automatic_web_approval_is_scoped_to_a_read_only_search() {
        use super::*;
        use agent_core::{ToolCall, ToolResult};
        use serde_json::json;
        let mut config = Config {
            web: true,
            search_endpoint: Some(dumbagent_runtime::LOCAL_SEARXNG_ENDPOINT.into()),
            ..Default::default()
        };
        let event = |data| Event {
            schema_version: 1,
            session_id: "s".into(),
            turn_id: "t".into(),
            seq: 1,
            timestamp_ms: 0,
            data,
        };
        let start = |mode| {
            event(EventData::TurnStarted {
                mode,
                prompt: "공개 질문".into(),
                contract: None,
            })
        };
        let mut log = vec![start(Mode::ReadOnly)];
        let search = ToolCall {
            name: "web_search".into(),
            args: json!({"query":"인천 부평 맛집"}),
        };
        let fetch = ToolCall {
            name: "fetch_url".into(),
            args: json!({"url":"https://example.org/a"}),
        };
        assert!(!Desktop::auto_web(&config, &log, "t", &search));
        config.desktop_auto_web = true;
        assert!(Desktop::auto_web(&config, &log, "t", &search));
        assert!(!Desktop::auto_web(&config, &log, "t", &fetch));
        log.push(event(EventData::ToolFinished {
            call_id: "1".into(),
            name: "web_search".into(),
            result: ToolResult::ok(json!({"content":[fetch.args.clone()]}).to_string()),
        }));
        assert!(Desktop::auto_web(&config, &log, "t", &fetch));
        assert!(!Desktop::auto_web(&config, &log, "other", &fetch));
        assert!(!Desktop::auto_web(
            &config,
            &log,
            "t",
            &ToolCall {
                name: "run_process".into(),
                args: json!({})
            }
        ));
        log[0] = start(Mode::Edit);
        assert!(!Desktop::auto_web(&config, &log, "t", &search));
    }

    #[test]
    fn only_supported_media_can_run_from_the_attachment_bar() {
        assert_eq!(media_action("녹음.WAV"), Some(MediaAction::Transcribe));
        for ext in ["png", "jpg", "JPEG", "mp4"] {
            assert_eq!(
                media_action(&format!("경로/video.{ext}")),
                Some(MediaAction::Analyze)
            );
        }
        assert_eq!(media_action("foo.mp4.txt"), None);
        assert_eq!(media_action("document.pdf"), None);
    }

    #[test]
    fn running_a_process_does_not_steal_a_history_inspector() {
        let mut pane = Pane::Event(42);
        pane.process_started(false);
        assert!(matches!(pane, Pane::Event(42)));
        pane = Pane::Closed;
        pane.process_started(false);
        assert!(matches!(pane, Pane::Closed));
        pane.process_started(true);
        assert!(matches!(pane, Pane::Terminal));
    }
}
