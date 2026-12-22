//! Durable per-user session log. Lock files coordinate separate desktop and CLI processes.
#[cfg(test)]
mod artifact_tests;
mod artifacts;
mod pages;
mod photos;
use agent_core::{Event, EventData, SessionLease, SessionStore, SessionSummary, Status, id};
use anyhow::{Context, Result, ensure};
use artifacts::Artifacts;
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub struct Store {
    db: Mutex<Connection>,
    locks: PathBuf,
    artifacts: Artifacts,
    _usage: File,
}

/// All local stores, workers and configuration writers hold a shared lease.
/// A cold backup requires exclusive access before inspecting any mutable data.
pub fn data_lease(dir: &Path, exclusive: bool) -> Result<File> {
    let locks = dir.join("locks");
    fs::create_dir_all(&locks)?;
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(locks.join("maintenance.lock"))?;
    if exclusive {
        fs2::FileExt::try_lock_exclusive(&file)
            .context("앱 또는 예약 워커가 데이터 폴더를 사용 중입니다")?;
    } else {
        fs2::FileExt::try_lock_shared(&file).context("데이터 백업 중입니다")?;
    }
    Ok(file)
}
struct Lease {
    _session: File,
    _workspace: File,
}
impl SessionLease for Lease {}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
fn validate(session: &str) -> Result<()> {
    ensure!(
        uuid::Uuid::parse_str(session).is_ok_and(|v| v.to_string() == session),
        "잘못된 세션 ID"
    );
    Ok(())
}

impl Store {
    pub fn open(dir: &Path) -> Result<Self> {
        let locks = dir.join("locks");
        let usage = data_lease(dir, false)?;
        let mut db = Connection::open(dir.join("sessions.sqlite3"))?;
        db.busy_timeout(Duration::from_secs(5))?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON; PRAGMA secure_delete=ON;",
        )?;
        let version: i32 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        ensure!(version <= 2, "새 버전의 세션 저장소입니다");
        if version < 2 {
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            tx.execute_batch("CREATE TABLE IF NOT EXISTS sessions(
                id TEXT PRIMARY KEY, workspace TEXT NOT NULL, title TEXT NOT NULL, updated_ms INTEGER NOT NULL);
                CREATE TABLE IF NOT EXISTS events(
                session TEXT REFERENCES sessions(id) ON DELETE CASCADE,
                seq INTEGER NOT NULL, turn TEXT NOT NULL, body TEXT NOT NULL, PRIMARY KEY(session,seq));
                CREATE INDEX IF NOT EXISTS recent_sessions ON sessions(updated_ms DESC);
                CREATE INDEX IF NOT EXISTS event_artifact ON events(json_extract(body,'$.artifact.sha256'));
                PRAGMA user_version=2;")?;
            tx.commit()?;
        }
        photos::init(&db)?;
        Ok(Self {
            db: Mutex::new(db),
            locks,
            artifacts: Artifacts::open(dir)?,
            _usage: usage,
        })
    }
    fn db(&self) -> Result<std::sync::MutexGuard<'_, Connection>> {
        self.db
            .lock()
            .map_err(|_| anyhow::anyhow!("세션 데이터베이스 잠금 오류"))
    }
    fn lock_file(&self, name: &str) -> Result<File> {
        let file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.locks.join(name))?;
        fs2::FileExt::try_lock_exclusive(&file)
            .context("다른 실행이 사용 중입니다. 지금은 기록만 볼 수 있습니다")?;
        Ok(file)
    }
    pub fn workspace_lock(&self, workspace: &Path) -> Result<File> {
        let path = workspace.canonicalize()?;
        let key = path.to_string_lossy().to_lowercase();
        self.lock_file(&format!("{:x}.workspace", Sha256::digest(key.as_bytes())))
    }
    pub fn sessions(&self) -> Result<Vec<SessionSummary>> {
        let db = self.db()?;
        let mut q=db.prepare("SELECT id,title,workspace,updated_ms FROM sessions ORDER BY updated_ms DESC,rowid DESC")?;
        Ok(q.query_map([], |row| {
            Ok(SessionSummary {
                id: row.get(0)?,
                title: agent_core::redact(&row.get::<_, String>(1)?),
                workspace: PathBuf::from(row.get::<_, String>(2)?),
                updated_ms: row.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
    }
    pub fn delete(&self, session: &str) -> Result<()> {
        validate(session)?;
        let _guard = self.lock_file(session)?;
        let db = self.db()?;
        let _files = self.artifacts.lock(true)?;
        let hashes = db
            .prepare(
                "SELECT DISTINCT json_extract(body,'$.artifact.sha256') FROM events
            WHERE session=?1 AND json_extract(body,'$.artifact.sha256') IS NOT NULL",
            )?
            .query_map([session], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        ensure!(
            db.execute("DELETE FROM sessions WHERE id=?1", [session])? == 1,
            "세션 없음"
        );
        self.artifacts
            .remove_unused(&db, hashes)
            .context("세션은 삭제했으나 산출물 정리를 완료하지 못했습니다")
    }
    pub fn fork(&self, session: &str, through: Option<u64>) -> Result<String> {
        validate(session)?;
        let _guard = self.lock_file(session)?;
        let log = self.history(session, 0)?;
        let end = log
            .iter()
            .rev()
            .find(|e| {
                through.is_none_or(|s| s >= e.seq) && matches!(e.data, EventData::TurnEnded { .. })
            })
            .context("분기할 완료 작업이 없습니다")?
            .seq;
        let key = id();
        let mut db = self.db()?;
        let _files = self.artifacts.lock(true)?;
        let tx = db.transaction()?;
        tx.execute("INSERT INTO sessions SELECT ?1,workspace,'분기 · '||title,?2 FROM sessions WHERE id=?3",params![key,now(),session])?;
        tx.execute(
            "INSERT INTO events SELECT ?1,seq,turn,json_set(body,'$.session_id',?1)
            FROM events WHERE session=?2 AND seq<=?3",
            params![key, session, end],
        )?;
        tx.execute("INSERT INTO photo_refs SELECT ?1,seq,ordinal,digest FROM photo_refs WHERE session=?2 AND seq<=?3",params![key,session,end])?;
        tx.commit()?;
        Ok(key)
    }
}

impl SessionStore for Store {
    fn recent(&self, session: &str, limit: usize) -> Result<Vec<Event>> {
        self.history_tail(session, limit)
    }
    fn acquire(&self, session: &str, workspace: &Path) -> Result<Box<dyn SessionLease>> {
        validate(session)?;
        let lease = Lease {
            _session: self.lock_file(session)?,
            _workspace: self.workspace_lock(workspace)?,
        };
        let workspace = workspace.canonicalize()?;
        let path = workspace.to_str().context("지원하지 않는 작업 경로")?;
        {
            let db = self.db()?;
            let existing: Option<String> = db
                .query_row(
                    "SELECT workspace FROM sessions WHERE id=?1",
                    [session],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(original) = existing {
                ensure!(
                    path == original,
                    "세션의 작업 폴더와 다릅니다. 원래 작업 폴더를 선택하세요"
                );
            } else {
                db.execute(
                    "INSERT INTO sessions VALUES(?1,?2,'새 대화',?3)",
                    params![session, path, now()],
                )?;
            }
        }
        // A crashed process loses both OS locks. Do not replay effects.
        if let Some(last) = self.history_tail(session, 1)?.last()
            && !matches!(last.data, EventData::TurnEnded { .. })
        {
            let warning = "이전 실행이 중단되었습니다. 미완료 도구 결과는 불명입니다. 재실행 전에 실제 변경을 확인하세요.";
            self.append(
                session,
                &last.turn_id,
                EventData::TurnEnded {
                    outcome: Some(agent_core::TaskOutcome {
                        state: "unknown".into(),
                        outstanding: vec![warning.into()],
                        ..Default::default()
                    }),
                    status: Status::Failed,
                    message: warning.into(),
                },
            )?;
        }
        Ok(Box::new(lease))
    }
    fn append(&self, session: &str, turn: &str, data: EventData) -> Result<Event> {
        let data = agent_core::durable(data);
        let mut db = self.db()?;
        let _files = self.artifacts.lock(true)?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let prev: Option<String> = tx
            .query_row(
                "SELECT body FROM events WHERE session=?1 ORDER BY seq DESC LIMIT 1",
                [session],
                |r| r.get(0),
            )
            .optional()?;
        let previous = prev.map(|body| self.artifacts.decode(&body)).transpose()?;
        let seq = previous.as_ref().map_or(1, |e| e.seq + 1);
        if let EventData::TurnStarted { prompt, .. } = &data {
            ensure!(
                previous.is_none_or(|e| matches!(e.data, EventData::TurnEnded { .. })),
                "세션에 완료되지 않은 작업이 있습니다"
            );
            if seq == 1 {
                tx.execute(
                    "UPDATE sessions SET title=?1 WHERE id=?2",
                    params![
                        prompt
                            .lines()
                            .next()
                            .unwrap_or_default()
                            .chars()
                            .take(60)
                            .collect::<String>(),
                        session
                    ],
                )?;
            }
        } else {
            ensure!(
                previous.is_some_and(
                    |e| e.turn_id == turn && !matches!(e.data, EventData::TurnEnded { .. })
                ),
                "종료되었거나 유효하지 않은 작업"
            );
        }
        let event = Event {
            session_id: session.to_owned(),
            turn_id: turn.to_owned(),
            seq,
            schema_version: 1,
            timestamp_ms: now(),
            data,
        };
        let (body, pending) = self.artifacts.encode(&event)?;
        tx.execute(
            "INSERT INTO events VALUES(?1,?2,?3,?4)",
            params![session, seq, turn, body],
        )?;
        tx.execute(
            "UPDATE sessions SET updated_ms=?1 WHERE id=?2",
            params![event.timestamp_ms, session],
        )?;
        photos::attach(&tx, &event)?;
        tx.commit()?;
        pending.commit();
        Ok(event)
    }
    fn history(&self, session: &str, after: u64) -> Result<Vec<Event>> {
        validate(session)?;
        let db = self.db()?;
        let _files = self.artifacts.lock(false)?;
        let mut statement =
            db.prepare("SELECT body FROM events WHERE session=?1 AND seq>?2 ORDER BY seq")?;
        let mut events = Vec::new();
        for body in statement.query_map(params![session, after], |r| r.get::<_, String>(0))? {
            events.push(self.artifacts.decode(&body?)?);
        }
        Ok(events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_core::{Mode, ToolCall};
    #[test]
    fn crash_recovery_fork_and_locking() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let db = Store::open(dir.path())?;
        let second = Store::open(dir.path())?;
        let key = id();
        let lease = db.acquire(&key, dir.path())?;
        assert!(second.acquire(&key, dir.path()).is_err());
        assert!(second.acquire(&id(), dir.path()).is_err());
        assert!(second.delete(&key).is_err());
        db.append(
            &key,
            "a",
            EventData::TurnStarted {
                contract: None,
                prompt: "저장".into(),
                mode: Mode::Edit,
            },
        )?;
        db.append(
            &key,
            "a",
            EventData::ToolStarted {
                call_id: "unknown".into(),
                call: ToolCall {
                    name: "create_file".into(),
                    args: serde_json::json!({}),
                },
            },
        )?;
        drop(lease);
        let lease = second.acquire(&key, dir.path())?;
        let after = second.history(&key, 2)?;
        assert_eq!(after.len(), 1);
        assert!(matches!(
            after[0].data,
            EventData::TurnEnded {
                status: Status::Failed,
                ..
            }
        ));
        assert!(db.append(&key, "a", after[0].data.clone()).is_err());
        drop(lease);
        let fork = db.fork(&key, None)?;
        assert!(db.history(&fork, 0)?.iter().all(|e| e.session_id == fork));
        db.delete(&key)?;
        assert_eq!(db.sessions()?.len(), 1);
        assert!(db.history(&key, 0)?.is_empty());
        Ok(())
    }
}
