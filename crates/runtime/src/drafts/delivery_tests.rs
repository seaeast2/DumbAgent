//! Drive the same approval, streaming, and turn-completion path as both apps.
//! All data is synthetic and only the local provider is available.
use super::*;
use agent_core::{EventData, Mode, Status};

async fn deliver(rt: &Runtime, id: &str, expected: Status) -> Result<Option<ToolResult>> {
    let mut turn = rt
        .start(
            None,
            format!("/tool simulate_delivery {}", json!({"id":id})),
            Mode::Edit,
        )
        .await?;
    let allow = expected != Status::Denied;
    let mut approved = None;
    let mut tool = None;
    let mut ended = false;
    while let Some(event) = turn.events.recv().await {
        match event.data {
            EventData::ApprovalRequested {
                approval_id,
                preview,
                ..
            } => {
                assert!(preview.contains("외부 전송 없음"));
                turn.control.approve(approval_id.clone(), allow);
                // A second click must not start a second submission.
                if allow {
                    turn.control.approve(approval_id, true);
                }
            }
            EventData::ApprovalResolved { allow, .. } => assert!(approved.replace(allow).is_none()),
            EventData::ToolStarted { .. } => assert_eq!(approved, Some(true)),
            EventData::ToolFinished { result, .. } => {
                assert_eq!(result.success, expected == Status::Success);
                assert!(tool.replace(result).is_none());
            }
            EventData::TurnEnded {
                status, outcome, ..
            } => {
                ended = true;
                assert_eq!(status, expected);
                if expected != Status::Success {
                    assert_ne!(outcome.context("missing outcome")?.state, "achieved");
                }
            }
            _ => {}
        }
    }
    assert!(ended);
    assert_eq!(approved, Some(allow));
    assert_eq!(tool.is_some(), allow);
    Ok(tool)
}

fn counts(rt: &Runtime) -> Result<(u32, u32)> {
    Ok(db(rt)?.query_row(
        "SELECT (SELECT count(*) FROM delivery), (SELECT count(*) FROM mock_receipts)",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?)
}

fn confirm(rt: &Runtime, draft: &Value) -> Result<Prepared> {
    for args in [
        json!({"id":"sample","draft":draft,"status":"editing"}),
        json!({"id":"sample","status":"review"}),
        json!({"id":"sample","status":"confirmed"}),
    ] {
        let save = ToolCall {
            name: "save_draft".into(),
            args,
        };
        execute(rt, prepare(rt, &save)?, CancellationToken::new())?;
    }
    prepare(
        rt,
        &ToolCall {
            name: "simulate_delivery".into(),
            args: json!({"id":"sample"}),
        },
    )
}

#[tokio::test]
async fn reconfirmation_expires_preview_without_resetting_deduplication() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let cfg = crate::Config {
        workspace: temp.path().join("project"),
        data_dir: temp.path().join("data"),
        ..Default::default()
    };
    std::fs::create_dir(&cfg.workspace)?;
    let rt = Runtime::open(cfg.clone())?;
    let second = Runtime::open(cfg)?;
    let event = json!({"kind":"event","account":"calendar-a","attendees":[],"title":"demo",
        "start":"2026-12-12T12:00:00+09:00","end":"2026-12-12T13:00:00+09:00","timezone":"Asia/Seoul"});
    let first = confirm(&rt, &event)?;
    // Recreate an identical preview even when the save timestamps collide.
    let db = db(&rt)?;
    let snapshot = || -> Result<Value> {
        let raw: String = db.query_row("SELECT body FROM drafts", [], |row| row.get(0))?;
        Ok(serde_json::from_str(&raw)?)
    };
    let old = snapshot()?;
    confirm(&second, &event)?;
    let mut new = snapshot()?;
    assert_ne!(old["revision"], new["revision"]);
    new["confirmed_at"] = old["confirmed_at"].clone();
    db.execute("UPDATE drafts SET body=?1", [new.to_string()])?;
    let current = prepare(&rt, &first.call)?;
    assert_ne!(current.state["revision"], first.state["revision"]);
    assert_eq!(current.state["digest"], first.state["digest"]);
    assert!(execute(&rt, first, CancellationToken::new()).is_err());
    for (field, value) in [("account", "calendar-b"), ("timezone", "Asia/Tokyo")] {
        let approved = confirm(&rt, &event)?;
        let mut changed = event.clone();
        changed[field] = json!(value);
        let fresh = confirm(&second, &changed)?;
        assert_ne!(approved.state["digest"], fresh.state["digest"]);
        assert!(execute(&rt, approved, CancellationToken::new()).is_err());
        assert_eq!(counts(&rt)?, (0, 0));
    }
    confirm(&rt, &event)?;
    deliver(&rt, "sample", Status::Success).await?;
    let after = confirm(&second, &event)?;
    assert_eq!(current.state["digest"], after.state["digest"]);
    assert!(
        deliver(&second, "sample", Status::Success)
            .await?
            .unwrap()
            .output
            .contains("추가 반영 없음")
    );
    assert_eq!(counts(&rt)?, (1, 1));
    Ok(())
}

#[tokio::test]
async fn legacy_confirmation_survives_read_and_cannot_authorize_a_new_revision() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let cfg = crate::Config {
        workspace: temp.path().join("project"),
        data_dir: temp.path().join("data"),
        ..Default::default()
    };
    std::fs::create_dir(&cfg.workspace)?;
    let rt = Runtime::open(cfg)?;
    let email = json!({"kind":"email","to":["test@example.org"],"body":"older","subject":"demo"});
    let legacy = json!({"draft":email,"status":"confirmed","files":{},"id":"sample",
        "confirmed_at":"20261212T130000Z"})
    .to_string();
    let conn = db(&rt)?;
    conn.execute(
        "INSERT INTO drafts(project,id,body) VALUES(?1,'sample',?2)",
        params![scope(&rt), legacy],
    )?;
    let export_call = ToolCall {
        name: "export_draft".into(),
        args: json!({"id":"sample","path":"copy.md"}),
    };
    let export = prepare_export(&rt, &export_call).await?;
    let approval = prepare(
        &rt,
        &ToolCall {
            name: "simulate_delivery".into(),
            args: json!({"id":"sample"}),
        },
    )?;
    deliver(&rt, "sample", Status::Success).await?;
    let stored: String = conn.query_row("SELECT body FROM drafts", [], |row| row.get(0))?;
    assert_eq!(stored, legacy);
    let reconfirmed = confirm(&rt, &email)?;
    assert_eq!(reconfirmed.state["digest"], approval.state["digest"]);
    assert!(execute(&rt, approval, CancellationToken::new()).is_err());
    assert!(
        execute_export(&rt, export, CancellationToken::new())
            .await
            .is_err()
    );
    assert!(!rt.config.workspace.join("copy.md").exists());
    assert!(
        execute(&rt, reconfirmed, CancellationToken::new())?
            .output
            .contains("추가 반영 없음")
    );
    assert_eq!(counts(&rt)?, (1, 1));
    Ok(())
}

#[tokio::test]
async fn legacy_desktop_intent_follows_key_reordering_and_late_receipt() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let cfg = crate::Config {
        workspace: temp.path().join("project"),
        data_dir: temp.path().join("data"),
        ..Default::default()
    };
    std::fs::create_dir(&cfg.workspace)?;
    let rt = Runtime::open(cfg.clone())?;
    let email = json!({"kind":"email","to":["test@example.org"],"subject":"sample","body":"memo"});
    let approved = confirm(&rt, &email)?;
    // Reconstruct the two historical byte sequences independently.
    let prior = hash(
        json!({"provider":"local-mock","project":scope(&rt),"status":"confirmed",
        "draft":email,"files":{}})
        .to_string(),
    );
    let sorted = hash(
        json!({"draft":{"body":"memo","kind":"email","subject":"sample","to":["test@example.org"]},
        "files":{},"project":scope(&rt),"provider":"local-mock","status":"confirmed"})
        .to_string(),
    );
    assert_ne!(prior, sorted);
    assert_eq!(approved.state["digest"], sorted);
    assert_eq!(approved.state["legacy"], prior);
    db(&rt)?.execute("INSERT INTO delivery VALUES(?1,'unknown')", [&prior])?;
    let reordered =
        json!({"body":"memo","kind":"email","to":["test@example.org"],"subject":"sample"});
    let current = confirm(&rt, &reordered)?;
    assert_ne!(current.state["legacy"], prior);
    assert_eq!(current.state["digest"], sorted);
    drop(rt);
    let rt = Runtime::open(cfg)?;
    let unresolved = execute(&rt, current.clone(), CancellationToken::new())?;
    assert!(!unresolved.success && unresolved.output.contains("결과 불명"));
    assert_eq!(counts(&rt)?, (1, 0));
    db(&rt)?.execute("INSERT INTO mock_receipts VALUES(?1)", [&prior])?;
    assert!(
        execute(&rt, current, CancellationToken::new())?
            .output
            .contains("추가 반영 없음")
    );
    assert_eq!(counts(&rt)?, (1, 1));
    // An orphaned canonical intent cannot borrow the legacy receipt.
    db(&rt)?.execute("INSERT INTO delivery VALUES(?1,'unknown')", [&sorted])?;
    assert_eq!(reconcile_mock(&db(&rt)?, &sorted)?, Delivery::Unknown);
    Ok(())
}

#[tokio::test]
async fn changed_attachment_and_cancelled_preview_never_reserve_an_intent() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let cfg = crate::Config {
        workspace: temp.path().join("project"),
        data_dir: temp.path().join("data"),
        ..Default::default()
    };
    std::fs::create_dir(&cfg.workspace)?;
    let path = cfg.workspace.join("agenda.txt");
    std::fs::write(&path, "first")?;
    let rt = Runtime::open(cfg)?;
    let email = json!({"kind":"email","to":["test@example.org"],"subject":"sample",
        "body":"fixture","attachments":["agenda.txt"]});
    let approved = confirm(&rt, &email)?;
    std::fs::write(&path, "other")?;
    assert!(execute(&rt, approved.clone(), CancellationToken::new()).is_err());
    let fresh = confirm(&rt, &email)?;
    assert_ne!(fresh.state["digest"], approved.state["digest"]);
    let token = CancellationToken::new();
    token.cancel();
    assert!(execute(&rt, fresh, token).is_err());
    assert_eq!(counts(&rt)?, (0, 0));
    Ok(())
}

#[test]
fn reservation_rechecks_before_commit_and_never_overwrites_a_receipt() -> Result<()> {
    let mut conn = Connection::open_in_memory()?;
    conn.execute_batch(
        "CREATE TABLE delivery(request TEXT PRIMARY KEY,state TEXT);
                        CREATE TABLE mock_receipts(request TEXT PRIMARY KEY);
                        CREATE TABLE mock_aliases(canonical TEXT, legacy TEXT);",
    )?;
    let payload = json!({"status":"confirmed"});
    let key = hash(payload.to_string());
    let err = dispatch_once(
        &mut conn,
        &payload,
        &key,
        |tx| {
            assert!(!tx.is_autocommit());
            anyhow::bail!("stale")
        },
        |_| panic!("unexpected submission"),
    )
    .unwrap_err();
    assert_eq!(err.to_string(), "stale");
    assert_eq!(reconcile_mock(&conn, &key)?, Delivery::New);
    conn.execute("INSERT INTO mock_receipts VALUES(?1)", [&key])?;
    assert!(
        dispatch_once(
            &mut conn,
            &payload,
            &key,
            |_| Ok(()),
            |_| panic!("receipt must block resubmission")
        )
        .is_err()
    );
    assert_eq!(reconcile_mock(&conn, &key)?, Delivery::Unknown);
    Ok(())
}

#[tokio::test]
async fn two_clients_reserve_the_same_delivery_only_once() -> Result<()> {
    use std::sync::{
        Barrier,
        atomic::{AtomicUsize, Ordering},
    };
    let temp = tempfile::tempdir()?;
    let cfg = crate::Config {
        workspace: temp.path().join("project"),
        data_dir: temp.path().join("data"),
        ..Default::default()
    };
    std::fs::create_dir(&cfg.workspace)?;
    let rt = Runtime::open(cfg)?;
    let pending = confirm(
        &rt,
        &json!({"kind":"email","to":["test@example.org"],
        "body":"sample","subject":"concurrent"}),
    )?;
    let payload = &pending.state["payload"];
    let key = pending.state["digest"].as_str().unwrap();
    let clients = [db(&rt)?, db(&rt)?];
    let start = Barrier::new(2);
    let submitted = AtomicUsize::new(0);
    let attempt = |mut conn: Connection| {
        start.wait();
        dispatch_once(
            &mut conn,
            payload,
            key,
            |_| Ok(()),
            |db| {
                assert!(db.is_autocommit());
                submitted.fetch_add(1, Ordering::SeqCst);
                db.execute("INSERT INTO mock_receipts VALUES(?1)", [key])?;
                Ok(())
            },
        )
    };
    let results = std::thread::scope(|scope| {
        let workers = clients.map(|conn| scope.spawn(|| attempt(conn)));
        workers.map(|join| join.join().unwrap())
    });
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    let failure = results.into_iter().find_map(Result::err).unwrap();
    assert!(failure.to_string().contains("이미 접수"), "{failure}");
    assert_eq!(submitted.load(Ordering::SeqCst), 1);
    assert_eq!(counts(&rt)?, (1, 1));
    assert_eq!(reconcile_mock(&db(&rt)?, key)?, Delivery::Confirmed);
    Ok(())
}

#[tokio::test]
async fn unconfirmed_delivery_is_not_successful_and_reconciliation_never_resends() -> Result<()> {
    for draft in [
        json!({"kind":"email","to":["test@example.org"],"body":"sample","subject":"fixture"}),
        json!({"kind":"event","account":"local","attendees":[],"title":"fixture",
            "start":"2026-12-12T12:00:00+09:00","end":"2026-12-12T13:00:00+09:00","timezone":"Asia/Seoul"}),
    ] {
        let temp = tempfile::tempdir()?;
        let cfg = crate::Config {
            workspace: temp.path().join("project"),
            data_dir: temp.path().join("data"),
            ..Default::default()
        };
        std::fs::create_dir(&cfg.workspace)?;
        let rt = Runtime::open(cfg.clone())?;
        for args in [
            json!({"id":"sample","draft":draft,"status":"editing"}),
            json!({"id":"sample","status":"review"}),
            json!({"id":"sample","status":"confirmed"}),
        ] {
            let save = ToolCall {
                name: "save_draft".into(),
                args,
            };
            execute(&rt, prepare(&rt, &save)?, CancellationToken::new())?;
        }
        deliver(&rt, "sample", Status::Denied).await?;
        assert_eq!(counts(&rt)?, (0, 0));
        let pending = prepare(
            &rt,
            &ToolCall {
                name: "simulate_delivery".into(),
                args: json!({"id":"sample"}),
            },
        )?;
        let key = pending.state["digest"].as_str().unwrap();
        // Persist the intent and lose the response before any receipt arrives.
        let lost = dispatch_once(
            &mut db(&rt)?,
            &pending.state["payload"],
            key,
            |_| Ok(()),
            |_| anyhow::bail!("lost response"),
        );
        assert_eq!(lost.unwrap_err().to_string(), "lost response");
        drop(rt);
        for _ in 0..2 {
            let reopened = Runtime::open(cfg.clone())?;
            let result = deliver(&reopened, "sample", Status::Failed).await?.unwrap();
            assert!(result.output.contains("결과 불명"));
            assert_eq!(counts(&reopened)?, (1, 0));
            assert_eq!(reconcile_mock(&db(&reopened)?, key)?, Delivery::Unknown);
        }
        // A late provider receipt changes the result, never the submission count.
        let reopened = Runtime::open(cfg)?;
        db(&reopened)?.execute("INSERT INTO mock_receipts VALUES(?1)", [key])?;
        let confirmed = deliver(&reopened, "sample", Status::Success)
            .await?
            .unwrap();
        assert!(confirmed.output.contains("추가 반영 없음"));
        assert_eq!(counts(&reopened)?, (1, 1));
        assert_eq!(reconcile_mock(&db(&reopened)?, key)?, Delivery::Confirmed);
    }
    Ok(())
}
