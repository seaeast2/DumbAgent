use super::*;
use agent_core::{Mode, ToolResult};
use serde_json::Value;

fn start() -> EventData {
    EventData::TurnStarted {
        contract: None,
        prompt: "도구 결과 저장".into(),
        mode: Mode::ReadOnly,
    }
}

fn result() -> EventData {
    EventData::ToolFinished {
        call_id: "test".into(),
        name: "read_file".into(),
        result: ToolResult::ok("가나다라".repeat(2048)),
    }
}

fn end() -> EventData {
    EventData::TurnEnded {
        outcome: None,
        status: Status::Success,
        message: "완료".into(),
    }
}

fn files(dir: &Path) -> Result<Vec<PathBuf>> {
    Ok(fs::read_dir(dir.join("artifacts"))?
        .map(|entry| entry.map(|item| item.path()))
        .collect::<std::io::Result<_>>()?)
}

#[test]
fn forks_share_verified_payload_until_last_session_is_deleted() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let key = id();
    let store = Store::open(root)?;
    let lease = store.acquire(&key, root)?;
    store.append(&key, "a", start())?;
    let event = store.append(&key, "a", result())?;
    store.append(&key, "a", end())?;
    drop(lease);

    let body: String = store.db()?.query_row(
        "SELECT body FROM events WHERE session=?1 AND seq=2",
        [&key],
        |r| r.get(0),
    )?;
    assert!(!body.contains("가나다라"));
    let metadata: Value = serde_json::from_str(&body)?;
    let payload = serde_json::to_vec(&event.data)?;
    assert_eq!(
        metadata["artifact"]["sha256"],
        format!("{:x}", Sha256::digest(&payload))
    );
    assert_eq!(metadata["artifact"]["bytes"], payload.len());
    assert!(
        metadata["artifact"]["summary"]
            .as_str()
            .unwrap()
            .contains("read_file")
    );
    assert_eq!(files(root)?.len(), 1);
    let branch = store.fork(&key, Some(3))?;
    store.delete(&key)?;
    assert_eq!(files(root)?.len(), 1);

    let reopened = Store::open(root)?;
    let restored = reopened.history(&branch, 1)?;
    assert_eq!(restored[0].session_id, branch);
    assert_eq!(serde_json::to_vec(&restored[0].data)?, payload);
    reopened.delete(&branch)?;
    assert!(files(root)?.is_empty());
    Ok(())
}

#[test]
fn damaged_or_missing_payload_is_not_silently_replaced() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let db = Store::open(dir.path())?;
    let key = id();
    let _lease = db.acquire(&key, dir.path())?;
    db.append(&key, "a", start())?;
    db.append(&key, "a", result())?;
    let path = files(dir.path())?.remove(0);
    let mut data = fs::read(&path)?;
    data[0] ^= 1;
    fs::write(&path, data)?;
    let error = db.history(&key, 0).unwrap_err();
    assert!(error.to_string().contains("SHA-256"));
    fs::remove_file(path)?;
    assert!(db.history(&key, 0).is_err());
    Ok(())
}

#[test]
fn capacity_failure_keeps_the_turn_available_for_an_inline_end_event() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let db = Store::open(dir.path())?;
    let key = id();
    let _lease = db.acquire(&key, dir.path())?;
    db.append(&key, "a", start())?;
    File::create(dir.path().join("artifacts/quota.bin"))?.set_len(artifacts::CAPACITY)?;
    let error = db.append(&key, "a", result()).unwrap_err();
    assert!(error.to_string().contains("256 MiB"));
    assert_eq!(db.append(&key, "a", end())?.seq, 2);
    assert_eq!(files(dir.path())?.len(), 1);
    Ok(())
}

#[test]
fn version_one_inline_events_are_still_readable() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let key = id();
    {
        let db = Store::open(dir.path())?;
        let lease = db.acquire(&key, dir.path())?;
        let mut event = db.append(&key, "a", start())?;
        event.data = EventData::TurnStarted {
            contract: None,
            prompt: "legacy".repeat(5000),
            mode: Mode::Chat,
        };
        db.db()?.execute(
            "UPDATE events SET body=?1",
            [serde_json::to_string(&event)?],
        )?;
        db.db()?
            .execute_batch("DROP INDEX event_artifact; PRAGMA user_version=1;")?;
        drop(lease);
    }
    let upgraded = Store::open(dir.path())?;
    let history = upgraded.history(&key, 0)?;
    assert!(
        matches!(&history[0].data, EventData::TurnStarted {prompt, ..} if prompt == &"legacy".repeat(5000))
    );
    assert!(files(dir.path())?.is_empty());
    Ok(())
}
