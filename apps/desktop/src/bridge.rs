//! GPUI awaits events on its own executor. Only the worker owns the runtime
//! and access to its database, processes and network clients.
use agent_core::{Control, Event, Mode, SessionSummary, ToolSpec};
use anyhow::{Context, Result};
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
    ExportFile(String, std::path::PathBuf),
    Schedule(ScheduleRequest),
    Open {
        config: Box<Config>,
        session: Option<String>,
        save: bool,
    },
    Diagnose,
    History(String),
    Fork(String, Option<u64>),
    Export(String),
    Delete(String),
    Refresh,
    Restore(String),
    Turn {
        session: Option<String>,
        prompt: String,
        mode: Mode,
    },
}

pub enum Update {
    Exported(String),
    Schedule(Snapshot),
    Opened(Box<Config>),
    Specs(Vec<ToolSpec>),
    Export(String),
    Deleted,
    Sessions(Vec<SessionSummary>),
    History(String, Vec<Event>),
    Diagnosis(String),
    Restored(String),
    Started(String, Control),
    Event(Event),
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

async fn serve(
    mut jobs: mpsc::Receiver<Job>,
    events: mpsc::Sender<Update>,
    stop: CancellationToken,
) {
    let mut runtime = None;
    loop {
        let job = tokio::select! {
            _ = stop.cancelled() => break,
            job = jobs.recv() => match job { Some(job) => job, None => break },
        };
        if let Err(err) = process(job, &mut runtime, &events).await {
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
    events: &mpsc::Sender<Update>,
) -> Result<()> {
    let send = |update| async move {
        events
            .send(update)
            .await
            .map_err(|_| anyhow::anyhow!("창이 닫혔습니다."))
    };
    let token = job.token;
    let request = job.request;
    if let Request::Open {
        config,
        session,
        save,
    } = request
    {
        let next = Runtime::open((*config).clone())?;
        let sessions = next.sessions()?;
        let specs = next.specs();
        let history = session
            .map(|id| next.history(&id).map(|log| Update::History(id, log)))
            .transpose()?;
        if save {
            config.save()?;
        }
        if let Some(old) = active.replace(next) {
            old.shutdown().await;
        }
        send(Update::Specs(specs)).await?;
        send(Update::Opened(config)).await?;
        send(Update::Sessions(sessions)).await?;
        if let Some(history) = history {
            send(history).await?;
        }
        return Ok(());
    }
    let runtime = active
        .as_ref()
        .context("먼저 설정에서 프로젝트와 러너를 지정하세요.")?;
    match request {
        Request::Schedule(request) => {
            send(Update::Schedule(schedule(runtime.config.clone(), request)?)).await?;
            send(Update::Sessions(runtime.sessions()?)).await?;
        }
        Request::Open { .. } => unreachable!(),
        Request::History(id) => {
            let log = runtime.history(&id)?;
            send(Update::History(id, log)).await?;
        }
        Request::Fork(id, through) => {
            let branch = runtime.fork(&id, through)?;
            let log = runtime.history(&branch)?;
            send(Update::History(branch, log)).await?;
            send(Update::Sessions(runtime.sessions()?)).await?;
        }
        Request::Delete(id) => {
            runtime.delete(&id)?;
            send(Update::Deleted).await?;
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
        Request::Refresh => send(Update::Sessions(runtime.sessions()?)).await?,
        Request::Diagnose => {
            let report = tokio::select! {
                _ = token.cancelled() => return Ok(()),
                report = runtime.diagnose() => report?,
            };
            send(Update::Diagnosis(report)).await?;
            send(Update::Specs(runtime.specs())).await?;
        }
        Request::Restore(id) => {
            send(Update::Restored(runtime.restore(&id)?)).await?;
        }
        Request::Turn {
            session,
            prompt,
            mode,
        } => {
            let mut handle = tokio::select! {
                _ = token.cancelled() => anyhow::bail!("시작을 취소했습니다."),
                started = runtime.start(session, prompt, mode) => started?,
            };
            if send(Update::Started(handle.session_id, handle.control.clone()))
                .await
                .is_err()
            {
                handle.control.cancel();
                return Ok(());
            }
            send(Update::Specs(runtime.specs())).await?;
            let mut cancelled = false;
            loop {
                tokio::select! {
                    _ = token.cancelled(), if !cancelled => {
                        handle.control.cancel();
                        cancelled = true;
                    },
                    event = handle.events.recv() => match event {
                        Some(event) => {
                            if send(Update::Event(event)).await.is_err() {
                                handle.control.cancel();
                                break;
                            }
                        },
                        None => break,
                    }
                }
            }
            send(Update::Sessions(runtime.sessions()?)).await?;
        }
    }
    Ok(())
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
