//! Foreground, read-only scheduler. A separate worker lease protects against
//! concurrent workers. A persisted Running state prevents replay after a crash.
use std::{
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader},
    path::PathBuf,
    time::Duration,
};

use agent_core::{EventData, Mode, Status};
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Datelike, Days, FixedOffset, Local, Months, TimeDelta, TimeZone, Utc};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use tokio::time::{sleep, timeout};
use tokio_util::sync::CancellationToken;

use crate::{Config, Runtime};
use rusqlite::{Connection, params};

mod recovery;

type Time = DateTime<FixedOffset>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Ready,
    Paused,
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
    #[serde(default)]
    pub changed_only: bool,
    #[serde(default)]
    answer_hash: Option<String>,
    #[serde(default)]
    pub calendar: Option<String>,
    #[serde(default)]
    pub anchor: Option<Time>,
    #[serde(default = "initial_version")]
    pub version: u32,
    #[serde(default)]
    pub occurrence: Option<String>,
    #[serde(default)]
    pub failures: u32,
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
fn initial_version() -> u32 {
    1
}

impl Job {
    fn occurrence_key(&self) -> String {
        format!(
            "{}:{}:{}",
            self.id,
            self.due.to_utc().to_rfc3339(),
            self.version
        )
    }

    fn advance(&mut self, now: Time) {
        self.state = State::Completed;
        if self.max_runs.is_some_and(|limit| self.runs >= limit) {
            return;
        }
        if let Some(ref unit) = self.calendar {
            let anchor = self.anchor.unwrap_or(self.due).naive_local();
            let cutoff = now.max(self.due).with_timezone(&Local).naive_local();
            let n = match unit.as_str() {
                "daily" => (cutoff.date() - anchor.date()).num_days().max(0) as u32,
                "weekly" => (cutoff.date() - anchor.date()).num_days().max(0) as u32 / 7,
                "monthly" => ((cutoff.year() - anchor.year()) * 12 + cutoff.month() as i32
                    - anchor.month() as i32)
                    .max(0) as u32,
                _ => {
                    self.state = State::Paused;
                    return;
                }
            };
            // Recompute from the original wall-clock date to avoid drifting
            // from the 31st to the 28th after February. Skip DST gaps.
            for offset in n..=n.saturating_add(3) {
                let date = match unit.as_str() {
                    "daily" => anchor.checked_add_days(Days::new(u64::from(offset))),
                    "weekly" => anchor.checked_add_days(Days::new(u64::from(offset) * 7)),
                    _ => anchor.checked_add_months(Months::new(offset)),
                };
                if let Some(t) = date.and_then(|d| Local.from_local_datetime(&d).earliest())
                    && t > now
                    && t > self.due
                {
                    if self.until.is_none_or(|end| t <= end) {
                        self.due = t.fixed_offset();
                        self.state = State::Ready;
                    }
                    return;
                }
            }
            self.state = State::Paused;
            return;
        }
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
    #[serde(default)]
    pub occurrence: Option<String>,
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
    _usage: File,
}

#[derive(Debug, Serialize)]
pub struct WorkerStatus {
    pub running: bool,
    pub stopping: bool,
    pub idle_seconds: u32,
    pub ledger: PathBuf,
    pub last_error: Option<Entry>,
}

type Retained = Option<(Runtime, tokio::time::Instant)>;

async fn release(retained: &mut Retained) {
    if let Some((runtime, _)) = retained.take() {
        runtime.shutdown().await;
    }
}

impl Scheduler {
    pub fn open(config: Config) -> Result<Self> {
        ensure!(
            config.data_dir.is_absolute(),
            "예약 데이터 경로는 절대 경로여야 합니다"
        );
        let usage = dumbagent_store::data_lease(&config.data_dir, false)?;
        let dir = config.data_dir.join("schedule");
        fs::create_dir_all(&dir)?;
        let scheduler = Self {
            dir,
            config,
            _usage: usage,
        };
        scheduler.migrate()?;
        Ok(scheduler)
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

    fn legacy(&self) -> Result<Vec<Job>> {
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

    fn db(&self) -> Result<Connection> {
        let db = Connection::open(self.dir.join("ledger.sqlite3"))?;
        db.busy_timeout(Duration::from_secs(5))?;
        Ok(db)
    }

    // jobs and log are migrated together. The original JSON files are left intact.
    fn migrate(&self) -> Result<()> {
        let _guard = self.lock("state.lock")?;
        let mut db = self.db()?;
        let tx = db.transaction()?;
        let version: i32 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        ensure!(version <= 1, "새 버전의 예약 원장입니다");
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS worker_settings(
               id INTEGER PRIMARY KEY CHECK(id=1),
               stopping INTEGER NOT NULL DEFAULT 0 CHECK(stopping IN (0,1)),
               idle_seconds INTEGER NOT NULL DEFAULT 0 CHECK(idle_seconds BETWEEN 0 AND 86400)
             );
             INSERT OR IGNORE INTO worker_settings(id) VALUES(1);
             CREATE TABLE IF NOT EXISTS pending_turns(
               occurrence TEXT PRIMARY KEY NOT NULL,
               session TEXT UNIQUE NOT NULL
             );",
        )?;
        if version == 1 {
            tx.commit()?;
            return Ok(());
        }
        let old = self.legacy()?;
        tx.execute_batch(
            "CREATE TABLE jobs(id TEXT PRIMARY KEY, body TEXT NOT NULL);
            CREATE TABLE log(n INTEGER PRIMARY KEY, job TEXT NOT NULL, body TEXT NOT NULL);
            CREATE INDEX job_log ON log(job,n);
            CREATE TABLE claims(id TEXT PRIMARY KEY);
            PRAGMA user_version=1;",
        )?;
        for job in &old {
            tx.execute(
                "INSERT INTO jobs VALUES(?1,?2)",
                params![job.id, serde_json::to_string(job)?],
            )?;
        }
        let path = self.dir.join("runs.jsonl");
        if path.try_exists()? {
            for line in BufReader::new(File::open(path)?).lines() {
                let row = line?;
                let entry: Entry = serde_json::from_str(&row)?;
                tx.execute(
                    "INSERT INTO log(job,body) VALUES(?1,?2)",
                    params![entry.id, row],
                )?;
            }
        }
        ensure!(
            serde_json::to_value(&old)? == serde_json::to_value(Self::rows(&tx)?)?,
            "예약 이전 검증 실패"
        );
        tx.commit()?;
        Ok(())
    }
    fn rows(db: &Connection) -> Result<Vec<Job>> {
        let mut q = db.prepare("SELECT body FROM jobs ORDER BY rowid")?;
        q.query_map([], |r| r.get::<_, String>(0))?
            .map(|s| Ok(serde_json::from_str(&s?)?))
            .collect()
    }
    fn read(&self) -> Result<Vec<Job>> {
        Self::rows(&self.db()?)
    }

    pub fn list(&self) -> Result<Vec<Job>> {
        let _guard = self.lock("state.lock")?;
        self.read()
    }

    fn save(&self, _jobs: &[Job], job: &Job, message: &str) -> Result<Entry> {
        self.persist(job, job.state, message)
    }

    fn persist(&self, job: &Job, recorded_state: State, message: &str) -> Result<Entry> {
        let mut db = self.db()?;
        let tx = db.transaction()?;
        if job.state == State::Running {
            tx.execute(
                "INSERT INTO claims VALUES(?1)",
                [job.occurrence.as_ref().context("예약 회차 누락")?],
            )?;
        } else if let Some(key) = &job.occurrence {
            // Remove the recovery link only in the transaction that commits
            // the final state and log. A failed append rolls this back too.
            tx.execute("DELETE FROM pending_turns WHERE occurrence=?1", [key])?;
        }
        tx.execute(
            "INSERT INTO jobs VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET body=excluded.body",
            params![job.id, serde_json::to_string(job)?],
        )?;
        let entry = Entry {
            occurrence: job.occurrence.clone(),
            timestamp: Utc::now().fixed_offset(),
            id: job.id.clone(),
            runs: job.runs,
            state: recorded_state,
            session_id: job.session_id.clone(),
            message: message.chars().take(500).collect(),
        };
        tx.execute(
            "INSERT INTO log(job,body) VALUES(?1,?2)",
            params![job.id, serde_json::to_string(&entry)?],
        )?;
        tx.commit()?;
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
        self.add_with_calendar(prompt, at, every_secs, max_runs, until, None)
    }
    pub fn add_with_calendar(
        &self,
        prompt: String,
        at: &str,
        every_secs: Option<u32>,
        max_runs: Option<u32>,
        until: Option<&str>,
        calendar: Option<String>,
    ) -> Result<Job> {
        let due = Time::parse_from_rfc3339(at)
            .context("--at에는 시간대가 있는 RFC3339 시각이 필요합니다")?;
        if let Some(unit) = &calendar {
            ensure!(
                every_secs.is_none() && matches!(unit.as_str(), "daily" | "weekly" | "monthly"),
                "지역 반복 주기 확인"
            );
            ensure!(
                due.with_timezone(&Local).naive_local() == due.naive_local(),
                "현재 PC의 지역 시간과 일치하는 시각을 지정하세요"
            );
        }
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
            calendar.is_some() || every_secs.is_some() || max_runs.unwrap_or(1) == 1,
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
            changed_only: false,
            answer_hash: None,
            anchor: calendar.as_ref().map(|_| due),
            calendar,
            version: 1,
            occurrence: None,
            failures: 0,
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
            matches!(
                job.state,
                State::Ready | State::Running | State::Waiting | State::Paused
            ),
            "이미 종료된 예약입니다"
        );
        job.state = State::Cancelled;
        let snapshot = job.clone();
        self.save(&jobs, &snapshot, "사용자 취소")
    }

    pub fn logs(&self, id: Option<&str>, limit: usize) -> Result<Vec<Entry>> {
        ensure!((1..=1000).contains(&limit), "표시 개수는 1~1000입니다");
        let _guard = self.lock("state.lock")?;
        let db = self.db()?;
        let mut q = db.prepare(
            "SELECT body FROM log WHERE (?1 IS NULL OR job=?1) ORDER BY n DESC LIMIT ?2",
        )?;
        let mut entries = q
            .query_map(params![id, limit], |r| r.get::<_, String>(0))?
            .map(|s| Ok(serde_json::from_str(&s?)?))
            .collect::<Result<Vec<_>>>()?;
        entries.reverse();
        Ok(entries)
    }
    pub fn worker_running(&self) -> Result<bool> {
        match self.lock("worker.lock") {
            Ok(_) => Ok(false),
            Err(e)
                if e.downcast_ref::<std::io::Error>().is_some_and(|v| {
                    v.kind() == std::io::ErrorKind::WouldBlock || v.raw_os_error() == Some(33)
                }) =>
            {
                Ok(true)
            }
            Err(e) => Err(e),
        }
    }

    fn controls(&self) -> Result<(bool, u32)> {
        Ok(self.db()?.query_row(
            "SELECT stopping,idle_seconds FROM worker_settings WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    }

    pub fn worker_status(&self) -> Result<WorkerStatus> {
        use rusqlite::OptionalExtension;
        let _state = self.lock("state.lock")?;
        let running = self.worker_running()?;
        let (stopping, idle_seconds) = self.controls()?;
        let last_error = self.db()?.query_row(
            "SELECT body FROM log WHERE json_extract(body,'$.state') IN ('failed','interrupted') ORDER BY n DESC LIMIT 1",
            [], |r| r.get::<_, String>(0),
        ).optional()?.map(|body| serde_json::from_str(&body)).transpose()?;
        Ok(WorkerStatus {
            running,
            stopping: running && stopping,
            idle_seconds,
            ledger: self.dir.join("ledger.sqlite3"),
            last_error,
        })
    }

    /// The lease and reset share the same lock as stop requests. A late stop
    /// cannot be carried over to the next worker.
    pub fn request_stop(&self) -> Result<bool> {
        let _state = self.lock("state.lock")?;
        if !self.worker_running()? {
            return Ok(false);
        }
        self.db()?
            .execute("UPDATE worker_settings SET stopping=1 WHERE id=1", [])?;
        Ok(true)
    }

    pub fn set_idle_seconds(&self, seconds: u32) -> Result<()> {
        ensure!(seconds <= 86400, "유휴 시간은 0~86400초입니다");
        let _state = self.lock("state.lock")?;
        self.db()?.execute(
            "UPDATE worker_settings SET idle_seconds=?1 WHERE id=1",
            [seconds],
        )?;
        Ok(())
    }

    async fn stop_requested(&self) -> Result<()> {
        loop {
            sleep(Duration::from_millis(400)).await;
            if self.controls()?.0 {
                return Ok(());
            }
        }
    }
    pub fn notifications(&self, id: &str, changed_only: bool) -> Result<Entry> {
        let _guard = self.lock("state.lock")?;
        let mut jobs = self.read()?;
        let job = jobs
            .iter_mut()
            .find(|j| j.id == id)
            .context("예약을 찾을 수 없습니다")?;
        ensure!(
            matches!(job.state, State::Ready | State::Paused),
            "활성 예약 또는 일시정지된 예약만 변경할 수 있습니다"
        );
        job.changed_only = changed_only;
        let updated = job.clone();
        self.save(&jobs, &updated, "결과 알림 설정 변경")
    }
    pub fn change(
        &self,
        id: &str,
        paused: Option<bool>,
        at: Option<&str>,
        prompt: Option<String>,
    ) -> Result<Entry> {
        let _guard = self.lock("state.lock")?;
        let mut jobs = self.read()?;
        let job = jobs
            .iter_mut()
            .find(|j| j.id == id)
            .context("예약을 찾을 수 없습니다")?;
        ensure!(
            matches!(job.state, State::Ready | State::Paused),
            "대기 중이거나 일시정지된 예약만 수정할 수 있습니다"
        );
        ensure!(
            paused.is_some() || at.is_some() || prompt.is_some(),
            "수정할 값이 없습니다"
        );
        if let Some(value) = at {
            job.due = Time::parse_from_rfc3339(value)?;
            if job.calendar.is_some() {
                ensure!(
                    job.due.with_timezone(&Local).naive_local() == job.due.naive_local(),
                    "지역 시각 확인"
                );
                job.anchor = Some(job.due);
            }
            ensure!(
                job.until.is_none_or(|t| job.due <= t),
                "예약 종료 시각을 확인하세요"
            );
        }
        if let Some(value) = prompt {
            ensure!(
                !value.trim().is_empty() && value.len() <= 65536,
                "잘못된 예약 본문"
            );
            job.prompt = value;
            job.answer_hash = None;
        }
        if let Some(p) = paused {
            job.state = if p { State::Paused } else { State::Ready };
        }
        job.version = job.version.checked_add(1).context("예약 버전 한도")?;
        job.occurrence = None;
        let current = job.clone();
        self.save(&jobs, &current, "예약 변경")
    }
    pub fn preview(&self, id: &str, limit: u32) -> Result<Vec<Time>> {
        ensure!((1..=100).contains(&limit), "미리보기는 1~100회입니다");
        let mut job = self
            .list()?
            .into_iter()
            .find(|j| j.id == id)
            .context("예약을 찾을 수 없습니다")?;
        let mut out = vec![];
        for _ in 0..limit {
            if !matches!(job.state, State::Ready | State::Paused) {
                break;
            }
            out.push(job.due);
            job.runs = job.runs.saturating_add(1);
            job.advance(job.due);
        }
        Ok(out)
    }

    fn claim(&self, id: &str, now: Time) -> Result<Option<(Job, Entry)>> {
        let _guard = self.lock("state.lock")?;
        let mut jobs = self.read()?;
        let Some(job) = jobs.iter_mut().find(|j| j.id == id) else {
            return Ok(None);
        };
        let message = match job.state {
            State::Running => {
                // Only the worker lease holder can reach this recovery path.
                // Never dispatch a claimed occurrence a second time.
                job.session_id = None;
                if let Ok((state, message)) = self.committed_turn(job) {
                    let entry = self.record_result(job, state, message, now)?;
                    return Ok(Some((job.clone(), entry)));
                }
                job.state = State::Interrupted;
                "이전 회차의 종료를 확인할 수 없어 자동 재실행을 보류했습니다"
            }
            State::Ready if job.due <= now => {
                if job.until.is_some_and(|end| now > end) {
                    job.state = State::Expired;
                    "종료 시각 경과"
                } else if job
                    .every_secs
                    .is_some_and(|s| (now - job.due).num_seconds() >= i64::from(s))
                    || (job.calendar.is_some() && (now - job.due).num_minutes() > 5)
                {
                    job.advance(now);
                    "놓친 회차 건너뜀"
                } else {
                    job.runs = job.runs.checked_add(1).context("실행 횟수 범위 초과")?;
                    job.state = State::Running;
                    job.occurrence = Some(job.occurrence_key());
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
            .find(|j| j.id == run.id && j.runs == run.runs && j.occurrence == run.occurrence)
            .context("예약 상태 불일치")?;
        job.session_id.clone_from(&run.session_id);
        if job.state == State::Cancelled {
            return self.persist(job, State::Cancelled, "예약 작업 취소됨");
        }
        if state == State::Completed {
            job.answer_hash.clone_from(&run.answer_hash);
        }
        self.record_result(job, state, message, Utc::now().fixed_offset())
    }

    // Persist this occurrence's outcome alongside the next schedule state.
    fn record_result(
        &self,
        job: &mut Job,
        state: State,
        message: &str,
        now: Time,
    ) -> Result<Entry> {
        ensure!(job.state == State::Running, "예약 실행 상태 불일치");
        job.state = state;
        if state == State::Completed {
            job.failures = 0;
            job.advance(now);
        } else if state == State::Failed {
            job.failures = job.failures.saturating_add(1);
            if job.every_secs.is_some() || job.calendar.is_some() {
                job.advance(now);
                if job.state == State::Completed {
                    job.state = State::Failed;
                } else if job.failures >= 3 {
                    job.state = State::Paused;
                }
            }
        }
        self.persist(job, state, message)
    }

    /// Only a foreground CLI process holds this lease. Both the worker and
    /// another CLI can cancel a running turn without answering its prompts.
    pub async fn worker(
        &self,
        once: bool,
        stop: CancellationToken,
        report: impl FnMut(&Entry),
    ) -> Result<()> {
        let _worker = {
            let _state = self.lock("state.lock")?;
            let lease = self.lock("worker.lock")?;
            self.db()?
                .execute("UPDATE worker_settings SET stopping=0 WHERE id=1", [])?;
            lease
        };
        let signal = stop.child_token();
        let mut retained = None;
        let result = {
            let run = self.run_worker(once, &signal, report, &mut retained);
            tokio::pin!(run);
            tokio::select! {
                result = &mut run => result,
                requested = self.stop_requested() => {
                    signal.cancel();
                    run.await.and(requested)
                }
            }
        };
        release(&mut retained).await;
        result
    }

    async fn run_worker(
        &self,
        once: bool,
        stop: &CancellationToken,
        mut report: impl FnMut(&Entry),
        retained: &mut Retained,
    ) -> Result<()> {
        loop {
            let (stopping, idle) = self.controls()?;
            if stopping || stop.is_cancelled() {
                return Ok(());
            }
            if retained
                .as_ref()
                .is_some_and(|(_, last)| last.elapsed() >= Duration::from_secs(idle.into()))
            {
                release(retained).await;
            }
            let now = Utc::now().fixed_offset();
            for candidate in self.list()? {
                if candidate.state != State::Running
                    && (candidate.state != State::Ready || candidate.due > now)
                {
                    continue;
                }
                if stop.is_cancelled() || self.controls()?.0 {
                    return Ok(());
                }
                let Some((mut job, entry)) =
                    self.claim(&candidate.id, Utc::now().fixed_offset())?
                else {
                    continue;
                };
                if !job.changed_only || job.state != State::Running {
                    report(&entry);
                }
                if job.state != State::Running {
                    continue;
                }
                let previous = job.answer_hash.clone();
                let (state, message) = self
                    .execute(&mut job, stop, retained)
                    .await
                    .unwrap_or_else(|err| (State::Failed, err.to_string()));
                let completed = self.finish(&job, state, &message)?;
                if !job.changed_only
                    || state != State::Completed
                    || job.answer_hash.is_none()
                    || job.answer_hash != previous
                    || completed.state == State::Cancelled
                {
                    report(&completed);
                }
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

    async fn execute(
        &self,
        job: &mut Job,
        stop: &CancellationToken,
        retained: &mut Retained,
    ) -> Result<(State, String)> {
        let mut config = self.config.clone();
        config.workspace.clone_from(&job.workspace);
        ensure!(
            config.workspace.canonicalize()? == job.workspace,
            "예약한 작업 폴더가 변경되었습니다"
        );
        config.web = false;
        config.hooks.clear();
        config.after_tools.clear();
        config.language_servers.clear();
        config.trusted_git.clear();
        config.desktop_actions = Default::default();
        config.mcp.clear();
        config.skills.clear();
        let mut runtime = Runtime::open(config)?;
        let (stopping, idle) = self.controls()?;
        if stopping {
            return Ok((State::Interrupted, "워커 중지".into()));
        }
        if let Some((prior, last)) = retained.take() {
            if prior.config.workspace == runtime.config.workspace
                && last.elapsed() < Duration::from_secs(idle.into())
            {
                // Reuse only runner handles. Evidence, source registries and
                // session context always belong to a fresh task.
                runtime.runner = prior.runner;
                runtime.profiles = prior.profiles;
            } else {
                prior.shutdown().await;
            }
        }
        let result = self.observe(&runtime, job, stop).await;
        if idle != 0 && matches!(&result, Ok((State::Completed, _))) && !stop.is_cancelled() {
            *retained = Some((runtime, tokio::time::Instant::now()));
        } else {
            runtime.shutdown().await;
        }
        result
    }

    async fn observe(
        &self,
        runtime: &Runtime,
        job: &mut Job,
        stop: &CancellationToken,
    ) -> Result<(State, String)> {
        let agent = tokio::select! {
            biased;
            _ = stop.cancelled() => return Ok((State::Interrupted, "워커 중지".into())),
            result = runtime.prepare_agent(&job.prompt, Mode::ReadOnly) => result?,
        };
        let Some(mut handle) = self.start_claimed_turn(job, agent, stop)? else {
            return Ok((State::Interrupted, "예약 취소 또는 워커 중지".into()));
        };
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
                        EventData::AnswerReady{text,..}=>job.answer_hash=Some(format!("{:x}",<sha2::Sha256 as sha2::Digest>::digest(text.as_bytes()))),
                        EventData::ApprovalRequested {..} => break (State::Waiting, "사용자 승인 필요".into()),
                        EventData::QuestionAsked {..} => break (State::Waiting, "사용자 입력 필요".into()),
                        EventData::TurnEnded {status, message, ..} => return Ok(match status {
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
    fn pending(s: &Scheduler) -> Result<usize> {
        Ok(s.db()?
            .query_row("SELECT count(*) FROM pending_turns", [], |r| r.get(0))?)
    }

    #[tokio::test]
    async fn aborted_log_append_rolls_back_outcome_and_recovery_link_together() -> Result<()> {
        let (_dir, s) = setup();
        let job = s.add(
            "/tool list_files {}".into(),
            &Utc::now().to_rfc3339(),
            Some(3600),
            Some(2),
            None,
        )?;
        s.db()?.execute_batch(
            "CREATE TRIGGER simulate_crash BEFORE INSERT ON log
            WHEN json_extract(NEW.body,'$.state')='completed'
            BEGIN SELECT RAISE(ABORT,'simulated log failure'); END;",
        )?;
        let stop = CancellationToken::new();
        let err = s.worker(true, stop.clone(), |_| {}).await.unwrap_err();
        assert!(err.to_string().contains("simulated log failure"));
        let claimed = s.list()?.remove(0);
        assert_eq!(claimed.state, State::Running);
        assert_eq!(pending(&s)?, 1);
        assert_eq!(s.logs(Some(&job.id), 10)?.len(), 2);
        let rt = Runtime::open(s.config.clone())?;
        let first = rt.sessions()?.remove(0);
        // A failed recovery commit must leave exactly the same pending link.
        assert!(s.worker(true, stop.clone(), |_| {}).await.is_err());
        assert_eq!(pending(&s)?, 1);
        s.db()?.execute_batch("DROP TRIGGER simulate_crash;")?;
        let reopened = Scheduler::open(s.config.clone())?;
        reopened.worker(true, stop, |_| {}).await?;
        let next = reopened.list()?.remove(0);
        assert_eq!(next.state, State::Ready);
        assert_eq!(next.due, job.due + TimeDelta::hours(1));
        assert_eq!(next.runs, 1);
        assert_eq!(pending(&reopened)?, 0);
        let logs = reopened.logs(Some(&job.id), 10)?;
        assert_eq!(logs.len(), 3);
        assert_eq!(logs[2].occurrence, claimed.occurrence);
        assert_eq!(logs[2].session_id.as_ref(), Some(&first.id));
        assert_eq!(logs[2].state, State::Completed);
        assert_eq!(rt.sessions()?.len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn missing_foreign_or_incomplete_evidence_stays_interrupted() -> Result<()> {
        for fault in ["deleted", "foreign", "incomplete"] {
            let (dir, s) = setup();
            let job = s.add("/tool list_files {}".into(), PAST, None, None, None)?;
            let (mut run, _) = s.claim(&job.id, Utc::now().fixed_offset())?.unwrap();
            let signal = CancellationToken::new();
            let rt = Runtime::open(s.config.clone())?;
            if fault == "incomplete" {
                use agent_core::SessionStore;
                let session = agent_core::id();
                let _lease = rt.store.acquire(&session, &rt.config.workspace)?;
                rt.store.append(
                    &session,
                    &agent_core::id(),
                    EventData::TurnStarted {
                        prompt: job.prompt.clone(),
                        mode: Mode::ReadOnly,
                        contract: None,
                    },
                )?;
                s.db()?.execute(
                    "INSERT INTO pending_turns VALUES(?1,?2)",
                    params![run.occurrence, session],
                )?;
            } else {
                s.execute(&mut run, &signal, &mut None).await?;
                if fault == "deleted" {
                    rt.delete(run.session_id.as_deref().unwrap())?;
                } else {
                    let other = dir.path().join("other");
                    fs::create_dir(&other)?;
                    run.workspace = other.canonicalize()?;
                    s.db()?.execute(
                        "UPDATE jobs SET body=?1 WHERE id=?2",
                        params![serde_json::to_string(&run)?, job.id],
                    )?;
                }
            }
            let before = rt.sessions()?.len();
            for _ in 0..2 {
                s.worker(true, signal.clone(), |_| {}).await?;
            }
            let after = s.list()?.remove(0);
            assert_eq!(after.state, State::Interrupted, "{fault}");
            assert_eq!(after.runs, 1);
            assert_eq!(pending(&s)?, 0);
            assert_eq!(rt.sessions()?.len(), before);
            assert_eq!(after.session_id.is_some(), fault == "incomplete");
        }
        Ok(())
    }

    #[tokio::test]
    async fn interrupted_worker_recovers_waiting_but_never_reuses_approval() -> Result<()> {
        let (_dir, s) = setup();
        let job = s.add(
            "/tool create_file {\"path\":\"not-created.txt\",\"content\":\"no\"}".into(),
            PAST,
            None,
            None,
            None,
        )?;
        let (mut run, _) = s.claim(&job.id, Utc::now().fixed_offset())?.unwrap();
        let signal = CancellationToken::new();
        assert_eq!(
            s.execute(&mut run, &signal, &mut None).await?.0,
            State::Waiting
        );
        s.worker(true, signal, |_| {}).await?;
        let after = s.list()?.remove(0);
        assert_eq!(after.state, State::Waiting);
        assert_eq!(after.session_id, run.session_id);
        assert_eq!(after.runs, 1);
        assert!(!job.workspace.join("not-created.txt").exists());
        Ok(())
    }

    #[tokio::test]
    async fn worker_reconciles_a_finished_session_after_crash_without_replay() -> Result<()> {
        let (_dir, scheduler) = setup();
        let job = scheduler.add("/tool list_files {}".into(), PAST, None, None, None)?;
        let now = Utc::now().fixed_offset();
        let (mut run, _) = scheduler.claim(&job.id, now)?.unwrap();
        let signal = CancellationToken::new();
        let (state, _) = scheduler.execute(&mut run, &signal, &mut None).await?;
        assert_eq!(state, State::Completed);
        let session = run.session_id.clone().unwrap();
        // Simulate losing the process after the turn committed, before finish().
        let config = scheduler.config.clone();
        drop(scheduler);
        let restarted = Scheduler::open(config.clone())?;
        for _ in 0..2 {
            restarted.worker(true, signal.clone(), |_| {}).await?;
        }
        let after = restarted.list()?.remove(0);
        assert_eq!(after.state, State::Completed);
        assert_eq!(after.session_id.as_ref(), Some(&session));
        assert_eq!(after.runs, 1);
        let history = restarted.logs(Some(&job.id), 100)?;
        assert_eq!(history.len(), 3);
        assert_eq!(history[2].occurrence, run.occurrence);
        assert_eq!(history[2].state, State::Completed);
        assert_eq!(history[2].session_id, run.session_id);
        assert_eq!(Runtime::open(config)?.sessions()?.len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn cancelling_a_claim_before_dispatch_opens_no_session() -> Result<()> {
        let (_dir, scheduler) = setup();
        let job = scheduler.add("/tool list_files {}".into(), PAST, None, None, None)?;
        let (mut run, _) = scheduler
            .claim(&job.id, Utc::now().fixed_offset())?
            .unwrap();
        scheduler.cancel(&job.id)?;
        let (state, message) = scheduler
            .execute(&mut run, &CancellationToken::new(), &mut None)
            .await?;
        scheduler.finish(&run, state, &message)?;
        assert_eq!(scheduler.list()?[0].state, State::Cancelled);
        assert!(
            Runtime::open(scheduler.config.clone())?
                .sessions()?
                .is_empty()
        );
        Ok(())
    }

    #[test]
    fn successful_occurrence_is_logged_separately_from_next_ready_job() -> Result<()> {
        let (_dir, scheduler) = setup();
        let job = scheduler.add(
            "read".into(),
            &Utc::now().to_rfc3339(),
            Some(3600),
            Some(2),
            None,
        )?;
        let (run, _) = scheduler
            .claim(&job.id, Utc::now().fixed_offset())?
            .unwrap();
        scheduler.finish(&run, State::Completed, "done")?;
        let next = scheduler.list()?.remove(0);
        assert_eq!(next.state, State::Ready);
        assert!(next.due > job.due);
        let log = scheduler.logs(Some(&job.id), 3)?;
        assert_eq!(log[2].state, State::Completed);
        assert_eq!(log[2].occurrence, run.occurrence);
        Ok(())
    }

    #[test]
    fn recurring_failure_remains_visible_on_worker_status() -> Result<()> {
        let (_dir, scheduler) = setup();
        let job = scheduler.add(
            "read".into(),
            &Utc::now().to_rfc3339(),
            Some(3600),
            Some(4),
            None,
        )?;
        let (run, _) = scheduler
            .claim(&job.id, Utc::now().fixed_offset())?
            .unwrap();
        scheduler.finish(&run, State::Failed, "controlled failure")?;
        assert_eq!(scheduler.list()?[0].state, State::Ready);
        assert_eq!(
            scheduler.worker_status()?.last_error.unwrap().message,
            "controlled failure"
        );
        Ok(())
    }
    #[tokio::test]
    async fn stop_only_targets_live_worker_and_idle_is_opt_in() -> Result<()> {
        let (_dir, scheduler) = setup();
        let control = Scheduler::open(scheduler.config.clone())?;
        assert!(!control.request_stop()?);
        assert_eq!(control.worker_status()?.idle_seconds, 0);
        assert!(control.set_idle_seconds(86401).is_err());
        control.set_idle_seconds(300)?;
        assert_eq!(scheduler.worker_status()?.idle_seconds, 300);
        let signal = CancellationToken::new();
        let run = scheduler.worker(false, signal.clone(), |_| {});
        let issue = async {
            while !control.worker_running()? {
                sleep(Duration::from_millis(10)).await;
            }
            assert!(control.request_stop()?);
            assert!(control.worker_status()?.stopping);
            Ok::<_, anyhow::Error>(())
        };
        timeout(Duration::from_secs(15), async {
            tokio::try_join!(run, issue)
        })
        .await??;
        assert!(!control.worker_status()?.running);
        assert!(!signal.is_cancelled());
        scheduler.add("/tool list_files {}".into(), PAST, None, None, None)?;
        scheduler.worker(true, signal, |_| {}).await?;
        assert_eq!(scheduler.list()?[0].state, State::Completed);
        Ok(())
    }
    #[test]
    fn local_month_end_uses_original_anchor_and_missed_ticks_do_not_run() -> Result<()> {
        let (_dir, s) = setup();
        let start = Local
            .with_ymd_and_hms(2024, 1, 31, 10, 0, 0)
            .single()
            .unwrap();
        let job = s.add_with_calendar(
            "월말".into(),
            &start.to_rfc3339(),
            None,
            Some(3),
            None,
            Some("monthly".into()),
        )?;
        let dates = s.preview(&job.id, 3)?;
        assert_eq!(
            dates.iter().map(Datelike::day).collect::<Vec<_>>(),
            vec![31, 29, 31]
        );
        let now = Local
            .with_ymd_and_hms(2024, 2, 1, 10, 0, 0)
            .single()
            .unwrap()
            .fixed_offset();
        let (next, _) = s.claim(&job.id, now)?.unwrap();
        assert_eq!(next.due, dates[1]);
        assert_eq!(next.runs, 0);
        Ok(())
    }

    #[test]
    fn pause_edit_resume_ledger_and_claim_uniqueness() -> Result<()> {
        let (_dir, s) = setup();
        let job = s.add("test".into(), PAST, Some(60), Some(2), None)?;
        assert_eq!(s.preview(&job.id, 5)?.len(), 2);
        s.change(&job.id, Some(true), None, None)?;
        assert!(s.claim(&job.id, Utc::now().fixed_offset())?.is_none());
        s.change(&job.id, None, None, Some("changed".into()))?;
        s.change(&job.id, Some(false), None, None)?;
        let (run, entry) = s.claim(&job.id, job.due)?.unwrap();
        assert!(entry.occurrence.as_ref().unwrap().ends_with(":4"));
        assert_eq!(run.prompt, "changed");
        assert!(s.save(&[], &run, "duplicate").is_err());
        assert_eq!(s.logs(None, 100)?.len(), 5);
        assert!(!s.worker_running()?);
        let _guard = s.lock("worker.lock")?;
        assert!(s.worker_running()?);
        Ok(())
    }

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
