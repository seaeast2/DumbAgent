//! Foreground, read-only scheduler. A separate worker lease protects against
//! concurrent workers. A persisted Running state prevents replay after a crash.
use std::{
    collections::VecDeque,
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    time::Duration,
};

use agent_core::{EventData, Mode, Status};
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, FixedOffset, TimeDelta, Utc};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use tokio::time::{sleep, timeout};
use tokio_util::sync::CancellationToken;

use crate::{Config, Runtime};

type Time = DateTime<FixedOffset>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Ready,
    Running,
    Waiting,
    Cancelled,
    Completed,
    Expired,
    Failed,
    Interrupted,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    pub workspace: PathBuf,
    pub prompt: String,
    pub due: Time,
    pub every_secs: Option<u32>,
    pub until: Option<Time>,
    pub max_runs: Option<u32>,
    pub runs: u32,
    pub state: State,
    pub session_id: Option<String>,
}

impl Job {
    fn advance(&mut self, now: Time) {
        self.state = State::Completed;
        let Some(seconds) = self.every_secs else {
            return;
        };
        if self.max_runs.is_some_and(|limit| self.runs >= limit) {
            return;
        }
        // Retain the original cadence, coalescing missed ticks into one run.
        let elapsed = (now - self.due).num_seconds().max(0);
        let seconds = i64::from(seconds);
        let delta = TimeDelta::seconds((elapsed / seconds + 1) * seconds);
        if let Some(next) = self.due.checked_add_signed(delta)
            && self.until.is_none_or(|end| next <= end)
        {
            self.due = next;
            self.state = State::Ready;
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub timestamp: Time,
    pub id: String,
    pub runs: u32,
    pub state: State,
    pub session_id: Option<String>,
    pub message: String,
}

pub struct Scheduler {
    dir: PathBuf,
    config: Config,
}

impl Scheduler {
    pub fn open(config: Config) -> Result<Self> {
        ensure!(
            config.data_dir.is_absolute(),
            "예약 데이터 경로는 절대 경로여야 합니다"
        );
        let dir = config.data_dir.join("schedule");
        fs::create_dir_all(&dir)?;
        Ok(Self { dir, config })
    }

    fn lock(&self, name: &str) -> Result<File> {
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.dir.join(name))?;
        if name == "worker.lock" {
            FileExt::try_lock_exclusive(&file).context("이미 예약 워커가 실행 중입니다")?;
        } else {
            FileExt::lock_exclusive(&file)?;
        }
        Ok(file)
    }

    fn read(&self) -> Result<Vec<Job>> {
        match File::open(self.dir.join("jobs.json")) {
            Ok(file) => {
                let jobs: Vec<Job> = serde_json::from_reader(BufReader::new(file))?;
                ensure!(
                    jobs.iter().all(|j| j.every_secs != Some(0)),
                    "잘못된 반복 간격"
                );
                Ok(jobs)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn list(&self) -> Result<Vec<Job>> {
        let _guard = self.lock("state.lock")?;
        self.read()
    }

    fn save(&self, jobs: &[Job], job: &Job, message: &str) -> Result<Entry> {
        let mut file = tempfile::NamedTempFile::new_in(&self.dir)?;
        serde_json::to_writer(&mut file, jobs)?;
        file.as_file().sync_all()?;
        file.persist(self.dir.join("jobs.json"))?;
        let entry = Entry {
            timestamp: Utc::now().fixed_offset(),
            id: job.id.clone(),
            runs: job.runs,
            state: job.state,
            session_id: job.session_id.clone(),
            message: message.chars().take(500).collect(),
        };
        let mut log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join("runs.jsonl"))?;
        writeln!(log, "{}", serde_json::to_string(&entry)?)?;
        log.sync_data()?;
        Ok(entry)
    }

    pub fn add(
        &self,
        prompt: String,
        at: &str,
        every_secs: Option<u32>,
        max_runs: Option<u32>,
        until: Option<&str>,
    ) -> Result<Job> {
        let due = Time::parse_from_rfc3339(at)
            .context("--at에는 시간대가 있는 RFC3339 시각이 필요합니다")?;
        let until = until
            .map(Time::parse_from_rfc3339)
            .transpose()
            .context("--until에는 시간대가 있는 RFC3339 시각이 필요합니다")?;
        ensure!(
            !prompt.trim().is_empty() && prompt.len() <= 65536,
            "예약할 작업은 1~65536바이트로 입력하세요"
        );
        ensure!(
            every_secs != Some(0) && max_runs != Some(0),
            "반복 간격과 횟수는 양수여야 합니다"
        );
        ensure!(
            every_secs.is_some() || max_runs.unwrap_or(1) == 1,
            "여러 번 실행하려면 --every-secs가 필요합니다"
        );
        ensure!(
            until.is_none_or(|end| end >= due),
            "종료 시각이 시작 시각보다 이릅니다"
        );
        let workspace = self.config.workspace.canonicalize()?;
        ensure!(
            workspace.is_dir() && !self.dir.canonicalize()?.starts_with(&workspace),
            "예약 작업 폴더는 앱 데이터 폴더를 포함할 수 없습니다"
        );
        let job = Job {
            id: agent_core::id(),
            workspace,
            prompt,
            due,
            every_secs,
            until,
            max_runs,
            runs: 0,
            state: State::Ready,
            session_id: None,
        };
        let _guard = self.lock("state.lock")?;
        let mut jobs = self.read()?;
        jobs.push(job.clone());
        self.save(&jobs, &job, "예약 등록")?;
        Ok(job)
    }

    pub fn cancel(&self, id: &str) -> Result<Entry> {
        let _guard = self.lock("state.lock")?;
        let mut jobs = self.read()?;
        let job = jobs
            .iter_mut()
            .find(|j| j.id == id)
            .context("예약을 찾을 수 없습니다")?;
        ensure!(
            matches!(job.state, State::Ready | State::Running | State::Waiting),
            "이미 종료된 예약입니다"
        );
        job.state = State::Cancelled;
        let snapshot = job.clone();
        self.save(&jobs, &snapshot, "사용자 취소")
    }

    pub fn logs(&self, id: Option<&str>, limit: usize) -> Result<Vec<Entry>> {
        ensure!((1..=1000).contains(&limit), "표시 개수는 1~1000입니다");
        let _guard = self.lock("state.lock")?;
        let path = self.dir.join("runs.jsonl");
        if !path.exists() {
            return Ok(Vec::new());
        }
        let mut entries = VecDeque::new();
        for line in BufReader::new(File::open(path)?).lines() {
            let entry: Entry = serde_json::from_str(&line?)?;
            if id.is_none_or(|id| entry.id == id) {
                if entries.len() == limit {
                    entries.pop_front();
                }
                entries.push_back(entry);
            }
        }
        Ok(entries.into())
    }

    fn claim(&self, id: &str, now: Time) -> Result<Option<(Job, Entry)>> {
        let _guard = self.lock("state.lock")?;
        let mut jobs = self.read()?;
        let Some(job) = jobs.iter_mut().find(|j| j.id == id) else {
            return Ok(None);
        };
        let message = match job.state {
            State::Running => {
                // Only the process holding worker.lock may claim work. A Running
                // entry found at the beginning of a cycle was abandoned.
                job.state = State::Interrupted;
                "이전 실행이 중단되어 자동 재실행을 보류했습니다"
            }
            State::Ready if job.due <= now => {
                if job.until.is_some_and(|end| now > end) {
                    job.state = State::Expired;
                    "종료 시각 경과"
                } else {
                    job.runs = job.runs.checked_add(1).context("실행 횟수 범위 초과")?;
                    job.state = State::Running;
                    job.session_id = None;
                    "조회 전용 작업 시작"
                }
            }
            _ => return Ok(None),
        };
        let snapshot = job.clone();
        let entry = self.save(&jobs, &snapshot, message)?;
        Ok(Some((snapshot, entry)))
    }

    fn finish(&self, run: &Job, state: State, message: &str) -> Result<Entry> {
        let _guard = self.lock("state.lock")?;
        let mut jobs = self.read()?;
        let job = jobs
            .iter_mut()
            .find(|j| j.id == run.id && j.runs == run.runs)
            .context("예약 상태 불일치")?;
        job.session_id.clone_from(&run.session_id);
        let message = if job.state == State::Cancelled {
            "예약 작업 취소됨"
        } else {
            ensure!(job.state == State::Running, "예약 실행 상태 불일치");
            job.state = state;
            if state == State::Completed {
                job.advance(Utc::now().fixed_offset());
            }
            message
        };
        let snapshot = job.clone();
        self.save(&jobs, &snapshot, message)
    }

    /// Only a foreground CLI process holds this lease. Both the worker and
    /// another CLI can cancel a running turn without answering its prompts.
    pub async fn worker(
        &self,
        once: bool,
        stop: CancellationToken,
        mut report: impl FnMut(&Entry),
    ) -> Result<()> {
        let _worker = self.lock("worker.lock")?;
        loop {
            let now = Utc::now().fixed_offset();
            for candidate in self.list()? {
                if stop.is_cancelled() {
                    return Ok(());
                }
                if candidate.state != State::Running
                    && (candidate.state != State::Ready || candidate.due > now)
                {
                    continue;
                }
                let Some((mut job, entry)) =
                    self.claim(&candidate.id, Utc::now().fixed_offset())?
                else {
                    continue;
                };
                report(&entry);
                if job.state != State::Running {
                    continue;
                }
                let (state, message) = self
                    .execute(&mut job, &stop)
                    .await
                    .unwrap_or_else(|err| (State::Failed, err.to_string()));
                report(&self.finish(&job, state, &message)?);
            }
            if once {
                return Ok(());
            }
            tokio::select! {
                _ = stop.cancelled() => return Ok(()),
                _ = sleep(Duration::from_secs(1)) => (),
            }
        }
    }

    async fn execute(&self, job: &mut Job, stop: &CancellationToken) -> Result<(State, String)> {
        let mut config = self.config.clone();
        config.workspace.clone_from(&job.workspace);
        ensure!(
            config.workspace.canonicalize()? == job.workspace,
            "예약한 작업 폴더가 변경되었습니다"
        );
        config.web = false;
        config.hooks.clear();
        config.trusted_git.clear();
        config.desktop_actions = Default::default();
        config.mcp.clear();
        config.skills.clear();
        let runtime = Runtime::open(config)?;
        let result = self.observe(&runtime, job, stop).await;
        runtime.shutdown().await;
        result
    }

    async fn observe(
        &self,
        runtime: &Runtime,
        job: &mut Job,
        stop: &CancellationToken,
    ) -> Result<(State, String)> {
        let mut handle = tokio::select! {
            biased;
            _ = stop.cancelled() => return Ok((State::Interrupted, "워커 중지".into())),
            result = runtime.start(None, job.prompt.clone(), Mode::ReadOnly) => result?,
        };
        job.session_id = Some(handle.session_id.clone());
        let mut poll = tokio::time::interval(Duration::from_secs(1));
        let paused = loop {
            tokio::select! {
                biased;
                _ = stop.cancelled() => break (State::Interrupted, "워커 중지".into()),
                _ = poll.tick() => {
                    if !self.list()?.iter().any(|j| j.id == job.id && j.state == State::Running) {
                        break (State::Cancelled, "사용자 취소".into());
                    }
                }
                event = handle.events.recv() => {
                    match event.context("예약 작업 연결 종료")?.data {
                        EventData::ApprovalRequested {..} => break (State::Waiting, "사용자 승인 필요".into()),
                        EventData::QuestionAsked {..} => break (State::Waiting, "사용자 입력 필요".into()),
                        EventData::TurnEnded {status, message} => return Ok(match status {
                            Status::Success => (State::Completed,"조회 완료".into()),
                            Status::Denied => (State::Waiting,format!("사용자 승인 필요. {message}")),
                            _ => (State::Failed,message),
                        }),
                        _ => (),
                    }
                }
            }
        };
        handle.control.cancel();
        let _ = timeout(Duration::from_secs(3), async {
            while let Some(event) = handle.events.recv().await {
                if matches!(event.data, EventData::TurnEnded { .. }) {
                    break;
                }
            }
        })
        .await;
        Ok(paused)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAST: &str = "2020-01-01T09:00:00+09:00";

    fn setup() -> (tempfile::TempDir, Scheduler) {
        let dir = tempfile::tempdir().unwrap();
        let config = Config {
            workspace: dir.path().join("workspace"),
            data_dir: dir.path().join("state"),
            ..Default::default()
        };
        fs::create_dir(&config.workspace).unwrap();
        (dir, Scheduler::open(config).unwrap())
    }

    #[test]
    fn fixed_offset_and_cadence_skip_missed_ticks() {
        let (_dir, scheduler) = setup();
        assert!(
            scheduler
                .add("x".into(), "2026-12-13T09:00:00", None, None, None)
                .is_err()
        );
        assert!(
            scheduler
                .add("x".into(), PAST, Some(0), None, None)
                .is_err()
        );
        scheduler
            .add("x".into(), PAST, Some(60), Some(2), None)
            .unwrap();
        let mut job = scheduler.list().unwrap().remove(0);
        assert_eq!(job.due.to_rfc3339(), PAST);
        job.runs = 1;
        job.advance(Time::parse_from_rfc3339("2020-01-01T00:12:45Z").unwrap());
        assert_eq!(job.due.to_rfc3339(), "2020-01-01T09:13:00+09:00");
        assert_eq!(job.state, State::Ready);
        job.runs = 2;
        job.advance(job.due);
        assert_eq!(job.state, State::Completed);
    }

    #[tokio::test]
    async fn worker_lock_expiry_and_interrupted_runs_are_not_replayed() {
        let (_dir, scheduler) = setup();
        let stop = CancellationToken::new();
        let lease = scheduler.lock("worker.lock").unwrap();
        assert!(scheduler.worker(true, stop.clone(), |_| {}).await.is_err());
        let interrupted = scheduler
            .add("unused".into(), PAST, None, None, None)
            .unwrap();
        scheduler
            .claim(&interrupted.id, Utc::now().fixed_offset())
            .unwrap();
        drop(lease);
        scheduler
            .add("unused".into(), PAST, Some(60), None, Some(PAST))
            .unwrap();
        let cancelled = scheduler
            .add("unused".into(), PAST, None, None, None)
            .unwrap();
        scheduler.cancel(&cancelled.id).unwrap();
        scheduler.worker(true, stop, |_| {}).await.unwrap();
        let jobs = scheduler.list().unwrap();
        assert_eq!(jobs[0].state, State::Interrupted);
        assert_eq!(jobs[0].runs, 1);
        assert_eq!(jobs[1].state, State::Expired);
        assert_eq!(jobs[2].state, State::Cancelled);
        assert!(jobs.iter().all(|j| j.session_id.is_none()));
    }

    #[tokio::test]
    async fn direct_read_runs_once_and_sensitive_actions_pause() {
        let (_dir, scheduler) = setup();
        scheduler
            .add("/tool list_files {}".into(), PAST, None, None, None)
            .unwrap();
        scheduler
            .add("/tool run_process {}".into(), PAST, None, None, None)
            .unwrap();
        for _ in 0..2 {
            scheduler
                .worker(true, CancellationToken::new(), |_| {})
                .await
                .unwrap();
        }
        let jobs = scheduler.list().unwrap();
        assert_eq!(jobs[0].state, State::Completed);
        assert_eq!(jobs[1].state, State::Waiting);
        assert!(jobs.iter().all(|j| j.runs == 1 && j.session_id.is_some()));
        let history = scheduler.logs(Some(&jobs[0].id), 10).unwrap();
        assert_eq!(history.len(), 3);
        assert_eq!(history[1].state, State::Running);
        assert_eq!(history[2].state, State::Completed);
    }
}
