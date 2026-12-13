//! Integration with the disposable WPF fixture, never a selected user app.
//! Requires a separate process: the emergency stop is permanent until exit.
use super::*;
use agent_core::{EventData, Mode, Status};
use serde_json::json;
use std::{env, time::Duration};

async fn request(rt: &Runtime, owner: &Window, call: ToolCall, allow: bool) -> Result<()> {
    let prompt = format!("/tool {} {}", call.name, call.args);
    let mut turn = rt.start(None, prompt, Mode::Edit).await?;
    let mut reviewed = None;
    let mut resolved = false;
    let mut started = false;
    let mut finished = false;
    let mut ended = false;
    while let Some(event) = turn.events.recv().await {
        ensure!(!serde_json::to_string(&event)?.contains("NeverReadThis"));
        ensure!(event.turn_id == turn.turn_id && !ended);
        match event.data {
            EventData::ApprovalRequested {
                approval_id,
                call_id,
                call: actual,
                preview,
                risk,
                ..
            } => {
                ensure!(reviewed.is_none() && actual == call && risk == Risk::External);
                ensure!(preview.contains(&format!("창 {}", owner.handle)));
                ensure!(preview.contains(&format!("PID {}", owner.pid)));
                if let Some(id) = call.args["element"].as_str() {
                    ensure!(preview.contains(id));
                }
                ensure!(
                    platform::window(owner.handle, true)? == *owner,
                    "fixture lost focus"
                );
                turn.control.approve(approval_id.clone(), allow);
                reviewed = Some((approval_id, call_id));
            }
            EventData::ApprovalResolved {
                approval_id,
                allow: granted,
                ..
            } => {
                ensure!(
                    !resolved
                        && granted == allow
                        && reviewed.as_ref().is_some_and(|(id, _)| *id == approval_id)
                );
                resolved = true;
            }
            EventData::ToolStarted {
                call_id,
                call: actual,
            } => {
                // Only the live review exposes arguments. The start event
                // uses the scrubbed form, correlated by the approved call ID.
                ensure!(allow && resolved && !started && actual.name == call.name);
                ensure!(actual.args == json!({"private":true}));
                ensure!(reviewed.as_ref().is_some_and(|(_, id)| *id == call_id));
                started = true;
            }
            EventData::ToolFinished {
                call_id,
                name,
                result,
            } => {
                ensure!(
                    started && !finished && name == call.name && result.success,
                    "operation failed: {}",
                    call.name
                );
                ensure!(reviewed.as_ref().is_some_and(|(_, id)| *id == call_id));
                finished = true;
            }
            EventData::TurnEnded { status, .. } => {
                ensure!(
                    status
                        == if allow {
                            Status::Success
                        } else {
                            Status::Denied
                        },
                    "unexpected status {status:?}"
                );
                ended = true;
            }
            EventData::TurnStarted { .. }
            | EventData::Note { .. }
            | EventData::AnswerReady { .. } => {}
            _ => anyhow::bail!("unexpected WPF event"),
        }
    }
    ensure!(ended && resolved && finished == allow);
    let exported = rt.export(&turn.session_id)?;
    ensure!(!exported.contains("NeverReadThis") && !exported.contains("demo_"));
    for event in rt.history(&turn.session_id)? {
        match event.data {
            EventData::ApprovalRequested { call, preview, .. } => {
                ensure!(call.args == json!({"private":true}) && !preview.contains("PID"));
            }
            EventData::ToolStarted { call, .. } => ensure!(call.args == json!({"private":true})),
            _ => {}
        }
    }
    Ok(())
}

#[test]
#[ignore = "Only via scripts/test-desktop-observation.ps1 -Actions, in a dedicated test process"]
fn controlled_window_actions() -> Result<()> {
    let nonce = env::var("DUMBAGENT_TEST_WPF_NONCE")?;
    ensure!(nonce.len() == 32 && nonce.bytes().all(|b| b.is_ascii_hexdigit()));
    let name = format!("DumbAgent-uia-{nonce}");
    let root = tempfile::Builder::new()
        .prefix(&name)
        .rand_bytes(0)
        .tempdir()?;
    // Even a failed assertion can leave a blocking UIA worker holding the
    // session database. Drop the executor before cleaning up the fixture.
    let result = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(exercise(&root, &nonce));
    root.close().context("remove WPF test data")?;
    result
}

async fn exercise(root: &tempfile::TempDir, nonce: &str) -> Result<()> {
    let handle = env::var("DUMBAGENT_TEST_WPF_HWND")?.parse::<u64>()?;
    let pid = env::var("DUMBAGENT_TEST_WPF_PID")?.parse::<u32>()?;
    let host = PathBuf::from(env::var_os("DUMBAGENT_TEST_WPF_HOST").context("fixture host")?);
    let owner = platform::window(handle, true).context("WPF fixture must be in front")?;
    ensure!(owner.pid == pid && owner.executable == host);
    let first = format!("demo_item_{nonce}");
    let second = format!("demo_second_{nonce}");
    let blocked = format!("demo_restricted_{nonce}");
    let project = root.path().join("project");
    std::fs::create_dir(&project)?;
    let cfg = Config {
        workspace: project,
        desktop_actions: ActionPolicy {
            allowed_apps: vec![host],
            allowed_windows: vec![handle],
            allowed_elements: vec![first.clone(), second.clone(), blocked.clone()],
            ..Default::default()
        },
        ..Default::default()
    };
    ensure!(cfg.data_dir == root.path().join("home") && !cfg.data_dir.exists());
    let element = |id: &str, action: &str| ToolCall {
        name: "desktop_element".into(),
        args: json!({"window":handle,"element":id,"action":action}),
    };
    ensure!(!uia::inspect(&owner, &first)?.focused && !uia::inspect(&owner, &second)?.selected);
    ensure!(resolve(&cfg, &element(&blocked, "observe")).is_err());
    cfg.save()?;
    let mut rt = Runtime::open(cfg)?;
    rt.enable_desktop()?;
    let select = element(&second, "select");
    let scroll = ToolCall {
        name: "desktop_scroll".into(),
        args: json!({"window":handle,"direction":"down"}),
    };
    request(&rt, &owner, select.clone(), false)
        .await
        .context("deny selection")?;
    ensure!(!uia::inspect(&owner, &second)?.selected);
    let stale = prepare(&rt, &select).await?;
    let focus = ToolCall {
        name: "desktop_focus".into(),
        args: json!({"window":handle}),
    };
    for (label, call) in [
        ("foreground", focus),
        ("observe", element(&first, "observe")),
        ("focus", element(&first, "focus")),
        ("select", select),
        ("scroll", scroll.clone()),
    ] {
        request(&rt, &owner, call, true).await.context(label)?;
        eprintln!("confirmed {label}");
    }
    ensure!(uia::inspect(&owner, &second)?.selected);
    let invalidated = recheck(
        &rt.config,
        &Config::load()?,
        &stale,
        &CancellationToken::new(),
        &enabled(&rt)?.halted,
        resolve,
    );
    ensure!(matches!(invalidated, Err(error) if error.to_string().contains("승인 대상이 변경")));
    eprintln!("prior selection review expired");
    let pending = prepare(&rt, &scroll).await?;
    let stop = enabled(&rt)?;
    stop.post_test_stop()?;
    tokio::time::timeout(Duration::from_secs(2), stop.halted.cancelled()).await?;
    ensure!(
        execute(&rt, pending, CancellationToken::new())
            .await
            .is_err()
    );
    ensure!(prepare(&rt, &scroll).await.is_err());
    ensure!(rt.sessions()?.len() == 6);
    rt.shutdown().await;
    drop(rt);
    ensure!(StopGuard::acquire().is_err());
    eprintln!("one denial, five approvals, synthetic WM_HOTKEY blocked pending and new requests");
    Ok(())
}
