use super::*;
use crate::{Config, schedule::Scheduler};
use agent_core::{EventData, Mode, SessionStore, Status, id};
use dumbagent_store::Store;
use rusqlite::params;
use serde_json::json;

#[test]
fn retention_groups_sidecars_and_redacts_disposable_cache_paths() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    fs::write(home.join("config.toml"), "web_cache_days = 7")?;
    fs::write(home.join("memory.sqlite3"), b"1234")?;
    fs::write(home.join("memory.sqlite3-wal"), b"56")?;
    fs::create_dir(home.join("notes"))?;
    fs::write(home.join("notes/private-title"), b"123")?;
    let scope = "a".repeat(64);
    fs::write(home.join(format!("web-{scope}.sqlite3")), b"12345")?;
    fs::write(home.join(format!("web-{scope}.sqlite3-wal")), b"67")?;
    fs::write(home.join("web-private.sqlite3"), b"ignored")?;
    let report = inspect(home)?;
    assert_eq!(report.retention["memory"].bytes, 6);
    assert_eq!(report.retention["notes"].bytes, 3);
    assert_eq!(report.retention["web_cache"].bytes, 7);
    assert_eq!(report.retention["web_cache"].configured_days, Some(7));
    assert!(!report.retention["web_cache"].included_in_backup);
    assert_eq!(report.retention["checkpoints"].bytes, 0);
    assert_eq!(report.retention["schedules"].bytes, 0);
    assert!(report.retention["artifacts"].policy.contains("마지막 참조"));
    assert_eq!(
        report
            .retention
            .values()
            .filter(|r| r.included_in_backup)
            .map(|r| r.bytes)
            .sum::<u64>(),
        report.bytes
    );
    let text = serde_json::to_string(&report)?;
    assert!(!text.contains(&scope) && !text.contains("private"));
    assert!(!home.join("locks").exists());
    Ok(())
}

#[test]
fn inspect_is_read_only_and_corruption_never_publishes_partial_data() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let data = dir.path().join("app");
    let to = dir.path().join("snapshot");
    fs::create_dir(&data)?;
    fs::write(data.join("sessions.sqlite3"), b"invalid sqlite file")?;
    assert_eq!(inspect(&data)?.databases, 1);
    assert!(!data.join("locks").exists());
    assert!(create(&data, &to).is_err());
    assert!(!to.exists());
    assert_eq!(
        fs::read(data.join("sessions.sqlite3"))?,
        b"invalid sqlite file"
    );
    assert!(staging(&to, &[&data], u64::MAX).is_err());
    let interrupted = dir.path().join(".partial-interrupted");
    fs::create_dir_all(interrupted.join("data"))?;
    assert!(restore(&interrupted, &to).is_err());
    assert!(!to.exists());
    Ok(())
}

#[test]
fn leases_and_shared_payloads_survive_verified_round_trip() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path().join("profile");
    fs::create_dir(&home)?;
    let state = dir.path().join("state");
    let to = dir.path().join("snapshot");
    let restored = dir.path().join("복원");
    let config = Config {
        workspace: dir.path().into(),
        data_dir: state.clone(),
        ..Default::default()
    };
    fs::write(home.join("config.toml"), toml::to_string(&config)?)?;
    let store = Store::open(&state)?;
    assert!(create(&home, &to).is_err());
    let session = id();
    let lease = store.acquire(&session, dir.path())?;
    store.append(
        &session,
        "a",
        EventData::TurnStarted {
            prompt: "a".into(),
            mode: Mode::ReadOnly,
            contract: None,
        },
    )?;
    store.append(
        &session,
        "a",
        EventData::Note {
            text: "기록".repeat(5000),
        },
    )?;
    store.append(
        &session,
        "a",
        EventData::TurnEnded {
            status: Status::Success,
            message: String::new(),
            outcome: None,
        },
    )?;
    drop(lease);
    let branch = store.fork(&session, None)?;
    drop(store);
    let scheduler = Scheduler::open(config)?;
    assert!(create(&home, &to).is_err());
    drop(scheduler);
    for db in ["memory.sqlite3", "drafts.sqlite3"] {
        Connection::open(state.join(db))?
            .execute_batch("CREATE TABLE fixture(n INTEGER);INSERT INTO fixture VALUES (42)")?;
    }
    for folder in ["notes", "checkpoints", "mcp-pins"] {
        fs::create_dir_all(state.join(folder))?;
        fs::write(state.join(folder).join("item"), "fixture")?;
    }
    fs::write(state.join("desktop-history.json"), b"{}")?;
    fs::write(state.join("web-private.sqlite3"), b"temporary page")?;
    let report = create(&home, &to)?;
    assert_eq!(report.databases, 4);
    assert!(create(&home, &to).is_err());
    restore(&to, &restored)?;
    assert_eq!(fs::read(restored.join("desktop-history.json"))?, b"{}");
    assert!(!restored.join("web-private.sqlite3").exists());
    assert_eq!(data_root(&restored)?, restored.canonicalize()?);
    assert_eq!(fs::read_dir(restored.join("artifacts"))?.count(), 1);
    for db in ["memory.sqlite3", "drafts.sqlite3"] {
        let n: i64 =
            Connection::open(restored.join(db))?
                .query_row("SELECT n FROM fixture", [], |row| row.get(0))?;
        assert_eq!(n, 42);
    }
    for folder in ["notes", "checkpoints", "mcp-pins"] {
        assert_eq!(
            fs::read_to_string(restored.join(folder).join("item"))?,
            "fixture"
        );
    }
    let store = Store::open(&restored)?;
    store.delete(&session)?;
    assert!(
        matches!(&store.history(&branch,0)?[1].data,EventData::Note{text} if *text=="기록".repeat(5000))
    );
    assert!(restore(&to, &restored).is_err());
    fs::write(to.join("data/notes/item"), b"tampered")?;
    let other = dir.path().join("invalid");
    assert!(restore(&to, &other).is_err());
    assert!(!other.exists());
    let artifact = fs::read_dir(state.join("artifacts"))?
        .next()
        .unwrap()?
        .path();
    fs::write(&artifact, b"bad")?;
    assert!(create(&home, &other).is_err());
    assert!(!other.exists());
    Ok(())
}

#[test]
fn legacy_session_and_json_schedule_upgrade_only_after_restore() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path().join("legacy");
    let path = home.join("schedule");
    fs::create_dir_all(&path)?;
    let key = id();
    let job = id();
    let workspace = dir.path().canonicalize()?;
    {
        let db = Connection::open(home.join("sessions.sqlite3"))?;
        db.execute_batch("CREATE TABLE sessions(id TEXT PRIMARY KEY,workspace TEXT NOT NULL,title TEXT NOT NULL,updated_ms INTEGER NOT NULL);
        CREATE TABLE events(session TEXT REFERENCES sessions(id) ON DELETE CASCADE,seq INTEGER NOT NULL,turn TEXT NOT NULL,body TEXT NOT NULL,PRIMARY KEY(session,seq));PRAGMA user_version=1;")?;
        db.execute(
            "INSERT INTO sessions VALUES(?1,?2,'legacy',0)",
            params![key, workspace.to_str()],
        )?;
        for (seq, event) in [
            (
                1,
                json!({"type":"turn_started","mode":"read_only","prompt":"첫 요청"}),
            ),
            (
                2,
                json!({"type":"turn_ended","status":"success","message":"legacy"}),
            ),
        ] {
            let mut env = json!({"schema_version":1,"session_id":key,"turn_id":"a","seq":seq,"timestamp_ms":0});
            env.as_object_mut()
                .unwrap()
                .extend(event.as_object().unwrap().clone());
            db.execute(
                "INSERT INTO events VALUES(?1,?2,'a',?3)",
                params![key, seq, env.to_string()],
            )?;
        }
    }
    fs::write(
        path.join("jobs.json"),
        json!([{"id":job,"workspace":workspace,"prompt":"check","due":"2100-01-01T00:00:00+09:00",
        "every_secs":null,"until":null,"max_runs":1,"runs":0,"state":"ready","session_id":null}])
        .to_string(),
    )?;
    fs::write(
        path.join("runs.jsonl"),
        json!({"timestamp":"2026-12-01T00:00:00+09:00","id":job,"runs":0,
        "state":"ready","session_id":null,"message":"registered"})
        .to_string(),
    )?;
    let snap = dir.path().join("copy");
    let restored = dir.path().join("new");
    create(&home, &snap)?;
    restore(&snap, &restored)?;
    let db = Store::open(&restored)?;
    assert_eq!(db.history(&key, 0)?.len(), 2);
    assert_eq!(db.history(&db.fork(&key, None)?, 0)?.len(), 2);
    let config = Config {
        workspace,
        data_dir: restored,
        ..Default::default()
    };
    for _ in 0..2 {
        let scheduler = Scheduler::open(config.clone())?;
        assert_eq!(scheduler.list()?.len(), 1);
        assert_eq!(scheduler.logs(Some(&job), 10)?.len(), 1);
    }
    let version: i32 = Connection::open(home.join("sessions.sqlite3"))?.query_row(
        "PRAGMA user_version",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(version, 1);
    assert!(!path.join("ledger.sqlite3").exists());
    Ok(())
}
