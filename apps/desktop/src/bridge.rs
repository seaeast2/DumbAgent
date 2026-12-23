//! GPUI awaits events on its own executor. Only the worker owns the runtime
//! and access to its database, processes and network clients.
use crate::history::{self, Cursor, PAGE};
use agent_core::{Control, Event, Mode, SessionSummary, ToolSpec};
use anyhow::{Context, Result};
use dumbagent_runtime::AttachmentReview;
use dumbagent_runtime::schedule::{Entry, Job as ScheduledJob, Scheduler};
use dumbagent_runtime::{Config, Runtime};
use std::thread;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

pub enum ScheduleRequest {
    List(Option<String>),
    Add {
        prompt: String,
        at: String,
        interval: Option<u32>,
        count: Option<u32>,
        until: Option<String>,
    },
    Cancel(String),
    Pause(String, bool),
}

pub struct Snapshot {
    pub jobs: Vec<ScheduledJob>,
    pub selected: Option<String>,
    pub entries: Vec<Entry>,
}

fn schedule(config: Config, request: ScheduleRequest) -> Result<Snapshot> {
    let worker = Scheduler::open(config)?;
    let selected = match request {
        ScheduleRequest::List(id) => id,
        ScheduleRequest::Add {
            prompt,
            at,
            interval,
            count,
            until,
        } => Some(
            worker
                .add(prompt, &at, interval, count, until.as_deref())?
                .id,
        ),
        ScheduleRequest::Cancel(id) => {
            worker.cancel(&id)?;
            Some(id)
        }
        ScheduleRequest::Pause(id, paused) => {
            worker.change(&id, Some(paused), None, None)?;
            Some(id)
        }
    };
    let entries = match selected.as_deref() {
        Some(id) => worker.logs(Some(id), 100)?,
        None => vec![],
    };
    Ok(Snapshot {
        jobs: worker.list()?,
        selected,
        entries,
    })
}

pub enum Request {
    #[cfg(target_os = "linux")]
    Voice(crate::voice::Action),
    Worker(crate::worker::Action),
    ExportFile(String, std::path::PathBuf),
    Schedule(ScheduleRequest),
    Open {
        config: Box<Config>,
        session: Option<String>,
        save: bool,
    },
    Configure {
        config: Box<Config>,
        session: Option<String>,
        models: Option<serde_json::Value>,
        test: bool,
    },
    Earlier(String, u64),
    Detail(String, u64),
    Metadata(String, String, bool),
    Directory(String),
    Attachment(std::path::PathBuf),
    Import(AttachmentReview, Mode),
    Source {
        path: String,
        line: usize,
        recorded: Option<String>,
    },
    PreviewRestore(String),
    History(String),
    Fork(String, Option<u64>),
    Export(String),
    Delete(String),
    Refresh,
    Restore(String),
    PhotoTurn {
        session: Option<String>,
        prompt: String,
        mode: Mode,
        files: Vec<std::path::PathBuf>,
        persist: bool,
        gallery_only: bool,
    },
    Turn {
        session: Option<String>,
        prompt: String,
        mode: Mode,
    },
}

pub enum Update {
    #[cfg(target_os = "linux")]
    Voice(crate::voice::Phase),
    #[cfg(target_os = "linux")]
    Dictated(String),
    #[cfg(target_os = "linux")]
    ListenAgain,
    Worker(Box<crate::worker::Report>),
    Exported(String),
    Schedule(Snapshot),
    Opened(Box<Config>, dumbagent_runtime::photos::PhotoReader),
    Specs(Vec<ToolSpec>),
    Export(String),
    Deleted,
    Sessions(Vec<SessionSummary>),
    History(String, Vec<Event>),
    Diagnosis(String),
    ModelInfo(Option<agent_core::ModelInfo>),
    DesktopStop(Option<CancellationToken>),
    RestoreFinished(Result<String, String>),
    Started(String, String, Control),
    Replay(String, Vec<Event>),
    Earlier(String, u64, Vec<Event>),
    Detail(Event, bool),
    Preferences(history::Preferences),
    Directory(String, Vec<String>),
    Attachment(String),
    Import(AttachmentReview),
    Source(String, String, Option<bool>),
    PreviewRestore(String, String),
    Delta(String),
    Terminal(String),
    Event(Event),
    SourcePhoto {
        session: String,
        seq: u64,
        url: String,
        photo: agent_core::Photo,
    },
    Failed(String),
    Idle,
}

struct Job {
    request: Request,
    token: CancellationToken,
}

pub struct Bridge {
    commands: mpsc::Sender<Job>,
    stop: CancellationToken,
}

impl Bridge {
    pub fn launch() -> Result<(Self, mpsc::Receiver<Update>, thread::JoinHandle<()>)> {
        let (commands, requests) = mpsc::channel(4);
        let (events, updates) = mpsc::channel(64);
        let stop = CancellationToken::new();
        let shutdown = stop.clone();
        let executor = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .worker_threads(2)
            .build()?;
        let worker = thread::Builder::new()
            .name("desktop-worker".into())
            .spawn(move || {
                executor.block_on(serve(requests, events, shutdown));
            })?;
        Ok((Self { commands, stop }, updates, worker))
    }

    pub fn send(&self, request: Request) -> Result<CancellationToken> {
        let token = self.stop.child_token();
        self.commands
            .try_send(Job {
                request,
                token: token.clone(),
            })
            .map_err(|_| anyhow::anyhow!("작업 스레드에 요청을 전달하지 못했습니다."))?;
        Ok(token)
    }
    pub fn shutdown(&self) -> CancellationToken {
        self.stop.clone()
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

// The receiver can still be alive when GPUI stops polling it. In that case
// waiting for space in the bounded queue must not block the worker join.
struct WindowUpdates {
    tx: mpsc::Sender<Update>,
    shutdown: CancellationToken,
}

impl WindowUpdates {
    async fn while_open<T>(&self, delivery: impl Future<Output = Result<T>>) -> Result<T> {
        tokio::select! {
            biased;
            _ = self.shutdown.cancelled() => anyhow::bail!("창이 닫혔습니다."),
            _ = self.tx.closed() => anyhow::bail!("창이 닫혔습니다."),
            result = delivery => result,
        }
    }

    async fn send(&self, update: Update) -> Result<()> {
        self.while_open(async {
            self.tx
                .send(update)
                .await
                .map_err(|_| anyhow::anyhow!("창이 닫혔습니다."))
        })
        .await
    }
}

async fn serve(
    mut jobs: mpsc::Receiver<Job>,
    events: mpsc::Sender<Update>,
    stop: CancellationToken,
) {
    let mut runtime = None;
    let mut cursor = Cursor::default();
    let events = WindowUpdates {
        tx: events,
        shutdown: stop.clone(),
    };
    loop {
        let job = tokio::select! {
            biased;
            _ = stop.cancelled() => break,
            _ = events.tx.closed() => break,
            job = jobs.recv() => match job { Some(job) => job, None => break },
        };
        if let Err(err) = process(job, &mut runtime, &events, &mut cursor).await {
            let _ = events.send(Update::Failed(format!("{err:#}"))).await;
        }
        if events.send(Update::Idle).await.is_err() {
            break;
        }
    }
    if let Some(runtime) = runtime {
        runtime.shutdown().await;
    }
}

async fn process(
    job: Job,
    active: &mut Option<Runtime>,
    events: &WindowUpdates,
    cursor: &mut Cursor,
) -> Result<()> {
    let send = |update| events.send(update);
    let token = job.token;
    let mut staged = None;
    let mut configure = false;
    let request = match job.request {
        Request::Configure {
            mut config,
            session,
            models,
            test,
        } => {
            configure = test;
            if let Some(models) = models {
                let cancel = token.clone();
                let path = tokio::task::spawn_blocking(move || {
                    let dir = Config::path().with_file_name("runner");
                    crate::settings::catalog::stage(models, &dir, &cancel)
                })
                .await??;
                config.runner.config = path.to_path_buf();
                staged = Some(path);
            }
            Request::Open {
                config,
                session,
                save: true,
            }
        }
        other => other,
    };
    if let Request::Open {
        config,
        session,
        save,
    } = request
    {
        let mut next = Runtime::open((*config).clone())?;
        let sessions = next.sessions()?;
        let prefs = history::preferences(&next, None)?;
        let mut new_cursor = Cursor::default();
        let history = if let Some(id) = session {
            anyhow::ensure!(
                sessions
                    .iter()
                    .any(|s| s.id == id && s.workspace == next.config.workspace),
                "다른 프로젝트의 세션입니다."
            );
            let log = next.history_heads(&id, None, PAGE)?;
            new_cursor.open(id.clone(), &log)?;
            Some(Update::History(id, log))
        } else {
            None
        };
        let mut report = None;
        if configure {
            // Avoid keeping two sets of weights in VRAM during a local probe.
            if config.runner.endpoint.is_none()
                && let Some(old) = active.as_mut()
            {
                old.release_models().await;
            }
            let result = tokio::select! {
                _ = token.cancelled() => Err(anyhow::anyhow!("연결 시험을 취소했습니다.")),
                report = next.diagnose_with(Some(180),token.clone()) => report,
            };
            match result {
                Ok(value) => report = Some(value),
                Err(err) => {
                    next.shutdown().await;
                    return Err(err.context("설정을 적용하지 않았습니다"));
                }
            }
        }
        if token.is_cancelled() {
            next.shutdown().await;
            return Ok(());
        }
        if let Some(path) = staged {
            path.keep()
                .context("모델 설정 파일을 저장하지 못했습니다.")?;
        }
        if save && let Err(err) = config.save() {
            next.shutdown().await;
            return Err(err);
        }
        *cursor = new_cursor;
        let registration = next.enable_desktop().err();
        let desktop_stop = next.desktop_stop();
        let specs = next.specs();
        let info = next.model_info();
        let reader = next.photo_reader();
        if let Some(old) = active.replace(next) {
            old.shutdown().await;
        }
        send(Update::Specs(specs)).await?;
        send(Update::Opened(config, reader)).await?;
        send(Update::DesktopStop(desktop_stop)).await?;
        if let Some(error) = registration {
            send(Update::Failed(error.to_string())).await?;
        }
        send(Update::ModelInfo(info)).await?;
        send(Update::Preferences(prefs)).await?;
        if let Some(report) = report {
            send(Update::Diagnosis(report)).await?;
        }
        send(Update::Sessions(sessions)).await?;
        if let Some(history) = history {
            send(history).await?;
        }
        return Ok(());
    }
    let runtime = active
        .as_ref()
        .context("먼저 설정에서 프로젝트와 러너를 지정하세요.")?;
    #[cfg(target_os = "linux")]
    let mut spoken = false;
    #[cfg(target_os = "linux")]
    let request = match request {
        Request::Voice(crate::voice::Action::Read(text)) => {
            let mut reader = crate::voice::Speaker::start(events.tx.clone(), token.clone());
            reader.answer(&text);
            return events.while_open(reader.finish()).await;
        }
        Request::Voice(crate::voice::Action::Listen {
            finish,
            dialogue,
            session,
        }) => {
            let transcript = tokio::select! {
                biased;
                _=token.cancelled()=>return Ok(()),
                result=events.while_open(crate::voice::listen(runtime,&events.tx,finish,token.clone()))=>result?,
            };
            if !dialogue {
                return send(Update::Dictated(transcript)).await;
            }
            spoken = true;
            send(Update::Voice(crate::voice::Phase::Answering)).await?;
            Request::Turn {
                session,
                prompt: transcript,
                mode: Mode::Chat,
            }
        }
        other => other,
    };
    let mut photos = vec![];
    let mut gallery_only = false;
    let request = if let Request::PhotoTurn {
        session,
        prompt,
        mode,
        files,
        persist,
        gallery_only: offline,
    } = request
    {
        anyhow::ensure!(
            (1..=8).contains(&files.len()),
            "사진은 한 번에 1~8장까지 선택하세요."
        );
        gallery_only = offline;
        let rt = runtime.clone();
        let cancel = token.clone();
        photos = tokio::task::spawn_blocking(move || -> Result<Vec<agent_core::Photo>> {
            let mut selected = Vec::new();
            let mut total = 0;
            for path in files {
                anyhow::ensure!(!cancel.is_cancelled(), "사진 선택을 취소했습니다.");
                match rt.select_photo(&path, persist) {
                    Ok(photo) => {
                        total += photo.bytes.as_ref().map_or(0, |b| b.len());
                        anyhow::ensure!(
                            total <= 32 * 1024 * 1024,
                            "한 번에 32 MiB까지 선택하세요."
                        );
                        selected.push(photo);
                    }
                    Err(error) if offline => {
                        // Keep valid siblings visible. No rejected path or payload
                        // is sent to the model, stored or retried automatically.
                        selected.push(agent_core::Photo {
                            name: format!(
                                "{}번째 사진 · {}",
                                selected.len() + 1,
                                agent_core::redact(&error.to_string())
                            ),
                            sha256: String::new(),
                            persist: false,
                            bytes: None,
                        });
                    }
                    Err(error) => return Err(error),
                }
            }
            Ok(selected)
        })
        .await??;
        Request::Turn {
            session,
            prompt,
            mode,
        }
    } else {
        request
    };
    match request {
        #[cfg(target_os = "linux")]
        Request::Voice(_) => unreachable!(),
        Request::Worker(action) => {
            if !token.is_cancelled() {
                let report = crate::worker::apply(runtime.config.clone(), action).await?;
                send(Update::Worker(Box::new(report))).await?;
            }
        }
        Request::Schedule(request) => {
            send(Update::Schedule(schedule(runtime.config.clone(), request)?)).await?;
            send(Update::Sessions(runtime.sessions()?)).await?;
        }
        Request::Open { .. } | Request::Configure { .. } | Request::PhotoTurn { .. } => {
            unreachable!()
        }
        Request::Earlier(id, before) => {
            let events = runtime.history_heads(&id, Some(before), PAGE)?;
            send(Update::Earlier(id, before, events)).await?;
        }
        Request::Detail(id, seq) => {
            let event = runtime.history_event(&id, seq)?;
            let changed = history::inputs_changed(runtime, &event);
            send(Update::Detail(event, changed)).await?;
        }
        Request::Directory(path) => {
            let entries = runtime.local().list_directory(&path)?;
            send(Update::Directory(path, entries)).await?;
        }
        Request::Attachment(path) => {
            if let Some(relative) = runtime.attachment_path(&path)? {
                send(Update::Attachment(relative)).await?;
            } else {
                send(Update::Import(runtime.review_import(&path)?)).await?;
            }
        }
        Request::Import(review, mode) => {
            anyhow::ensure!(!token.is_cancelled(), "첨부 복사를 취소했습니다.");
            send(Update::Attachment(
                runtime.import_attachment(&review, mode, &token).await?,
            ))
            .await?;
        }
        Request::Metadata(id, title, pinned) => {
            send(Update::Preferences(history::preferences(
                runtime,
                Some((id, Some(title), pinned)),
            )?))
            .await?
        }
        Request::PreviewRestore(id) => {
            let preview = runtime.local().preview_restore(&id)?;
            send(Update::PreviewRestore(id, preview)).await?;
        }
        Request::Source {
            path,
            line,
            recorded,
        } => {
            let bytes = runtime.local().read_attachment(&path, 1024 * 1024)?;
            let file = std::str::from_utf8(&bytes)?.trim_start_matches('\u{feff}');
            let lines: Vec<_> = file.lines().collect();
            let matches = recorded.as_deref().and_then(|previous| {
                let mut same = true;
                let mut count = 0;
                for record in previous.lines() {
                    let (n, body) = record.strip_prefix(&format!("{path}:"))?.split_once(": ")?;
                    let index = n.parse::<usize>().ok()?.checked_sub(1)?;
                    same &= lines.get(index) == Some(&body);
                    count += 1;
                }
                (count > 0).then_some(same)
            });
            let mut text = String::new();
            for (i, body) in lines
                .iter()
                .enumerate()
                .take(line.saturating_add(60))
                .skip(line.saturating_sub(12))
            {
                let marker = if i + 1 == line { "›" } else { " " };
                text.push_str(&format!("{marker} {:4}  {body}\n", i + 1));
            }
            anyhow::ensure!(
                !text.is_empty() || lines.is_empty(),
                "해당 줄을 찾을 수 없습니다."
            );
            send(Update::Source(path, text, matches)).await?;
        }
        Request::History(id) => {
            let log = runtime.history_heads(&id, None, PAGE)?;
            cursor.open(id.clone(), &log)?;
            send(Update::History(id, log)).await?;
        }
        Request::Fork(id, through) => {
            let branch = runtime.fork(&id, through)?;
            let log = runtime.history_heads(&branch, None, PAGE)?;
            cursor.open(branch.clone(), &log)?;
            send(Update::History(branch, log)).await?;
            send(Update::Sessions(runtime.sessions()?)).await?;
        }
        Request::Delete(id) => {
            runtime.delete(&id)?;
            *cursor = Cursor::default();
            send(Update::Deleted).await?;
            send(Update::Preferences(history::preferences(
                runtime,
                Some((id, None, false)),
            )?))
            .await?;
            send(Update::Sessions(runtime.sessions()?)).await?;
        }
        Request::Export(id) => send(Update::Export(runtime.export(&id)?)).await?,
        Request::ExportFile(id, destination) => {
            use std::io::Write;
            let parent = destination.parent().context("저장 위치를 확인하세요.")?;
            let mut file = tempfile::NamedTempFile::new_in(parent)?;
            file.write_all(runtime.export(&id)?.as_bytes())?;
            file.as_file().sync_all()?;
            file.persist_noclobber(&destination)
                .context("기존 파일을 덮어쓰지 않습니다. 저장할 새 이름을 선택하세요.")?;
            send(Update::Exported(destination.display().to_string())).await?;
        }
        Request::Refresh => {
            send(Update::Sessions(runtime.sessions()?)).await?;
            send(Update::Preferences(history::preferences(runtime, None)?)).await?;
            events
                .while_open(cursor.refresh(runtime, &events.tx))
                .await?;
        }
        Request::Restore(id) => {
            let result = runtime.restore(&id).map_err(|error| format!("{error:#}"));
            send(Update::RestoreFinished(result)).await?;
        }
        Request::Turn {
            session,
            prompt,
            mode,
        } => {
            let new = session.is_none();
            let mut handle = tokio::select! {
                biased;
                _ = events.tx.closed() => anyhow::bail!("창이 닫혔습니다."),
                _ = token.cancelled() => anyhow::bail!("시작을 취소했습니다."),
                started = async {
                    #[cfg(target_os="linux")]
                    if spoken{return runtime.spoken_turn(session,prompt).await;}
                    runtime.start_with_photos(session,prompt,mode,photos,gallery_only).await
                } => started?,
            };
            #[cfg(target_os = "linux")]
            let mut speaker =
                spoken.then(|| crate::voice::Speaker::start(events.tx.clone(), token.clone()));
            let delivery = forward_turn(
                runtime,
                cursor,
                &events.tx,
                &mut handle,
                new,
                token.clone(),
                #[cfg(target_os = "linux")]
                speaker.as_mut(),
            );
            if let Err(error) = events.while_open(delivery).await {
                // The agent stores TurnEnded and releases its session lease
                // before closing this channel. Keep Tokio alive until then.
                handle.control.cancel();
                while handle.events.recv().await.is_some() {}
                return Err(error);
            }
            events
                .while_open(cursor.refresh(runtime, &events.tx))
                .await?;
            send(Update::Sessions(runtime.sessions()?)).await?;
            #[cfg(target_os = "linux")]
            if let Some(speaker) = speaker
                && speaker.completed()
                && !token.is_cancelled()
            {
                events.while_open(speaker.finish()).await?;
                if !token.is_cancelled() {
                    send(Update::ListenAgain).await?;
                }
            }
        }
    }
    Ok(())
}

// Only delivery to the UI can be dropped on exit. The caller retains the
// agent handle so it can cancel and drain the turn even during startup.
async fn forward_turn(
    runtime: &Runtime,
    cursor: &mut Cursor,
    tx: &mpsc::Sender<Update>,
    handle: &mut agent_core::AgentHandle,
    new: bool,
    token: CancellationToken,
    #[cfg(target_os = "linux")] mut speaker: Option<&mut crate::voice::Speaker>,
) -> Result<()> {
    let send = |update| async move {
        tx.send(update)
            .await
            .map_err(|_| anyhow::anyhow!("창이 닫혔습니다."))
    };
    if new {
        cursor.open(handle.session_id.clone(), &[])?;
    }
    send(Update::Started(
        handle.session_id.clone(),
        handle.turn_id.clone(),
        handle.control.clone(),
    ))
    .await?;
    send(Update::Specs(runtime.specs())).await?;
    send(Update::ModelInfo(runtime.model_info())).await?;
    let mut cancelled = false;
    let mut requested = std::collections::HashSet::new();
    let stop = runtime.desktop_stop().unwrap_or_default();
    let armed = !stop.is_cancelled();
    loop {
        tokio::select! {
            _ = stop.cancelled(), if armed && !cancelled => {
                handle.control.cancel();
                cancelled = true;
            }
            _ = token.cancelled(), if !cancelled => {
                handle.control.cancel();
                cancelled = true;
            }
            Some(text) = handle.deltas.recv() => {
                #[cfg(target_os="linux")]
                if let Some(voice)=speaker.as_mut(){voice.delta(&text);}
                let _ = tx.try_send(Update::Delta(text));
            }
            Some(text) = handle.terminal.recv() => { let _ = tx.try_send(Update::Terminal(text)); }
            event = handle.events.recv() => {
                let Some(event) = event else { return Ok(()) };
                #[cfg(target_os="linux")]
                if let Some(voice)=speaker.as_mut(){
                    match &event.data{
                        agent_core::EventData::AnswerReady{text,..}=>voice.answer(text),
                        agent_core::EventData::TurnEnded{status,..} if *status!=agent_core::Status::Success=>voice.abort(),
                        _=>{}
                    }
                }
                // Never show a late chunk under a subsequent tool or model invocation.
                match event.data {
                    agent_core::EventData::ToolFinished { .. } => while handle.terminal.try_recv().is_ok() {},
                    agent_core::EventData::ModelFinished { .. } | agent_core::EventData::UserInput { .. } => while handle.deltas.try_recv().is_ok() {},
                    _ => {}
                }
                let seq = event.seq;
                let mut cards = Vec::new();
                if runtime.config.web && runtime.config.rich_content && runtime.config.web_images
                    && let agent_core::EventData::AnswerReady { presentation: Some(p), .. } = &event.data
                {
                    for source in &p.sources {
                        if requested.len() >= 3 { break; }
                        if let Some(url) = &source.image_url && requested.insert(url.clone()) {
                            cards.push(source.clone());
                        }
                    }
                }
                cursor.live(runtime, event, tx).await?;
                // Only live answers can issue requests. Never block text delivery on the CDN.
                for card in cards {
                    let tx = tx.clone();
                    let config = runtime.config.clone();
                    let session = handle.session_id.clone();
                    let cancel = token.clone();
                    tokio::spawn(async move {
                        tokio::select! {
                            biased;
                            _ = cancel.cancelled() => (),
                            _ = tx.closed() => (),
                            result = config.source_photo(&card) => {
                                if let (Ok(photo), Some(url)) = (result, card.image_url) {
                                    let _ = tx.send(Update::SourcePhoto { session, seq, url, photo }).await;
                                }
                            }
                        }
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_core::{EventData, Status};
    use std::{fs, time::Duration};

    async fn drain(
        rx: &mut mpsc::Receiver<Update>,
        cancel: &CancellationToken,
    ) -> Result<Vec<Event>> {
        let mut events = Vec::new();
        loop {
            match tokio::time::timeout(Duration::from_secs(10), rx.recv()).await? {
                Some(Update::Idle) => break,
                Some(Update::Failed(error)) => anyhow::bail!(error),
                Some(Update::Event(event)) => {
                    if matches!(event.data, EventData::ApprovalRequested { .. }) {
                        cancel.cancel();
                    }
                    events.push(event);
                }
                Some(_) => {}
                None => anyhow::bail!("작업 스레드가 중단되었습니다."),
            }
        }
        Ok(events)
    }

    #[tokio::test]
    async fn shutdown_with_full_window_queue_persists_cancelled_turn() -> Result<()> {
        closing_during_approval(true).await
    }

    #[tokio::test]
    async fn disconnected_window_cancels_pending_approval_without_another_event() -> Result<()> {
        closing_during_approval(false).await
    }

    async fn closing_during_approval(full: bool) -> Result<()> {
        use agent_core::SessionStore;
        use tokio::time::{sleep, timeout};

        let root = tempfile::tempdir()?;
        let config = Config {
            workspace: root.path().join("project"),
            data_dir: root.path().join("data"),
            ..Config::default()
        };
        fs::create_dir(&config.workspace)?;
        let (commands, jobs) = mpsc::channel(1);
        let (events, mut updates) = mpsc::channel(8);
        let stop = CancellationToken::new();
        let bridge = Bridge {
            commands,
            stop: stop.clone(),
        };
        let mut worker = tokio::spawn(serve(jobs, events.clone(), stop.clone()));
        let open = bridge.send(Request::Open {
            config: Box::new(config.clone()),
            session: None,
            save: false,
        })?;
        drain(&mut updates, &open).await?;
        if full {
            while events.try_send(Update::Idle).is_ok() {}
        }
        drop(events);
        bridge.send(Request::Turn {
            session: None,
            prompt: r#"/tool create_file {"path":"no.txt","content":"blocked"}"#.into(),
            mode: Mode::Edit,
        })?;
        let store = dumbagent_store::Store::open(&config.data_dir)?;
        let session = timeout(Duration::from_secs(10), async {
            loop {
                if let Some(session) = store.sessions()?.first()
                    && store
                        .history(&session.id, 0)?
                        .iter()
                        .any(|e| matches!(e.data, EventData::ApprovalRequested { .. }))
                {
                    break anyhow::Ok(session.id.clone());
                }
                sleep(Duration::from_millis(10)).await;
            }
        })
        .await??;
        if full {
            stop.cancel();
        } else {
            updates.close();
        }
        timeout(Duration::from_secs(3), &mut worker)
            .await
            .context("window shutdown stalled")??;
        let log = store.history(&session, 0)?;
        assert!(matches!(
            log.last().map(|e| &e.data),
            Some(EventData::TurnEnded {
                status: Status::Cancelled,
                ..
            })
        ));
        assert!(!config.workspace.join("no.txt").exists());
        let _lease = store.acquire(&session, &config.workspace.canonicalize()?)?;
        Ok(())
    }

    #[tokio::test]
    async fn failed_settings_probe_retains_active_workspace() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut config = Config {
            workspace: temp.path().join("working"),
            data_dir: temp.path().join("data"),
            ..Config::default()
        };
        fs::create_dir(&config.workspace)?;
        fs::write(config.workspace.join("kept.txt"), "kept")?;
        let (bridge, mut updates, worker) = Bridge::launch()?;
        let open = bridge.send(Request::Open {
            config: Box::new(config.clone()),
            session: None,
            save: false,
        })?;
        drain(&mut updates, &open).await?;
        config.workspace = temp.path().join("candidate");
        fs::create_dir(&config.workspace)?;
        config.runner.endpoint = Some("invalid-address".to_owned());
        bridge.send(Request::Configure {
            config: Box::new(config),
            session: None,
            models: None,
            test: true,
        })?;
        let mut failed = false;
        loop {
            match tokio::time::timeout(Duration::from_secs(10), updates.recv()).await? {
                Some(Update::Opened(..)) => anyhow::bail!("실패한 설정이 적용되었습니다."),
                Some(Update::Failed(_)) => failed = true,
                Some(Update::Idle) | None => break,
                _ => {}
            }
        }
        assert!(failed);
        let token = bridge.send(Request::Turn {
            session: None,
            mode: Mode::ReadOnly,
            prompt: r#"/tool list_files {}"#.into(),
        })?;
        let events = drain(&mut updates, &token).await?;
        assert!(events.iter().any(|event|matches!(&event.data,EventData::ToolFinished{result,..} if result.output.contains("kept.txt"))));
        drop(bridge);
        worker.join().unwrap();
        Ok(())
    }

    #[tokio::test]
    async fn read_and_cancel_during_approval_without_a_window_or_model() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let config = Config {
            workspace: temp.path().join("desktop"),
            data_dir: temp.path().join("state"),
            ..Config::default()
        };
        fs::create_dir(&config.workspace)?;
        fs::write(config.workspace.join("sample.rs"), "fn parse_config() {}")?;
        let (bridge, mut updates, worker) = Bridge::launch()?;
        let job = bridge.send(Request::Open {
            config: Box::new(config.clone()),
            session: None,
            save: false,
        })?;
        drain(&mut updates, &job).await?;
        let job = bridge.send(Request::Turn {
            session: None,
            prompt: r#"/tool search_text {"query":"parse_config"}"#.into(),
            mode: Mode::ReadOnly,
        })?;
        let log = drain(&mut updates, &job).await?;
        assert!(log.iter().any(|event| matches!(&event.data, EventData::ToolFinished { result, .. } if result.success && result.output.contains("sample.rs:1"))));
        let session = log[0].session_id.clone();
        let job = bridge.send(Request::Turn {
            session: Some(session.clone()),
            prompt: r#"/tool create_file {"path":"cancelled.txt","content":"test"}"#.into(),
            mode: Mode::Edit,
        })?;
        let next = drain(&mut updates, &job).await?;
        assert!(matches!(
            next.last().map(|event| &event.data),
            Some(EventData::TurnEnded {
                status: Status::Cancelled,
                ..
            })
        ));
        assert!(next.iter().all(|event| event.session_id == session));
        assert!(!config.workspace.join("cancelled.txt").exists());
        drop(bridge);
        worker.join().unwrap();
        Ok(())
    }
}
