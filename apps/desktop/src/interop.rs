//! Run with trusted, absolute DUMBAGENT_TEST_NODE and DUMBAGENT_TEST_CLI paths.
//! This only approves the in-tree echo fixture inside an isolated temporary project.
use crate::bridge::{Bridge, Request, Update};
use agent_core::{EventData, Mode, Status};
use anyhow::{Context, Result, bail, ensure};
use dumbagent_runtime::{Config, Program};
use std::{env, fs, path::PathBuf, process::Stdio, time::Duration};
use tokio::{io::AsyncWriteExt, process::Command, sync::mpsc, time::timeout};

fn binary(variable: &str) -> Result<PathBuf> {
    let path = PathBuf::from(env::var_os(variable).with_context(|| format!("Set {variable}"))?);
    ensure!(path.is_absolute() && path.is_file(), "Check {variable}");
    Ok(path)
}

async fn next(updates: &mut mpsc::Receiver<Update>) -> Result<Update> {
    let message = timeout(Duration::from_secs(60), updates.recv())
        .await?
        .context("Desktop channel closed")?;
    if let Update::Failed(reason) = message {
        bail!(reason);
    }
    Ok(message)
}

#[tokio::test]
#[ignore = "Requires DUMBAGENT_TEST_NODE and DUMBAGENT_TEST_CLI"]
async fn desktop_mcp_cli_resume() -> Result<()> {
    let cli = binary("DUMBAGENT_TEST_CLI")?;
    let node = binary("DUMBAGENT_TEST_NODE")?;
    let root = tempfile::tempdir()?;
    let mut config = Config {
        workspace: root.path().join("demo"),
        data_dir: root.path().join("state"),
        ..Config::default()
    };
    fs::create_dir(&config.workspace)?;
    fs::write(config.workspace.join("resume.txt"), "same session")?;
    let fixture = root.path().join("echo.cjs");
    fs::write(
        &fixture,
        include_bytes!("../../../tests/fixtures/mcp-echo.cjs"),
    )?;
    config.mcp.insert(
        "fixture".into(),
        Program {
            executable: node,
            args: vec![fixture.display().to_string()],
        },
    );

    let (bridge, mut updates, worker) = Bridge::launch()?;
    bridge.send(Request::Open {
        config: Box::new(config.clone()),
        session: None,
        save: false,
    })?;
    while !matches!(next(&mut updates).await?, Update::Idle) {}

    let args = serde_json::json!({
        "server":"fixture", "tool":"echo", "arguments":{"text":"desktop-mcp-ok"}
    });
    bridge.send(Request::Turn {
        session: None,
        prompt: format!("/tool mcp_call {args}"),
        mode: Mode::Edit,
    })?;
    let mut session = None;
    let mut control = None;
    let mut approved = false;
    let mut echoed = false;
    let mut previous_seq = 0;
    loop {
        match next(&mut updates).await? {
            Update::Started(id, handle) => {
                session = Some(id);
                control = Some(handle);
            }
            Update::Event(event) => {
                previous_seq = event.seq;
                match event.data {
                    EventData::ApprovalRequested {
                        approval_id, call, ..
                    } => {
                        ensure!(!approved && call.name == "mcp_call" && call.args == args);
                        control
                            .as_ref()
                            .context("missing control")?
                            .approve(approval_id, true);
                        approved = true;
                    }
                    EventData::ToolFinished { result, .. } => {
                        ensure!(result.success, "{}", result.output);
                        echoed = result.output.contains("desktop-mcp-ok");
                    }
                    EventData::TurnEnded { status, message } => {
                        ensure!(status == Status::Success, "{message}");
                    }
                    _ => {}
                }
            }
            Update::Idle => break,
            _ => {}
        }
    }
    ensure!(approved && echoed, "MCP echo was not observed");
    let id = session.context("missing session id")?;
    let mut child = Command::new(cli)
        .current_dir(&config.workspace)
        .env("DUMBAGENT_HOME", &config.data_dir)
        .args(["resume", &id, "--json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    child
        .stdin
        .take()
        .context("CLI stdin")?
        .write_all(b"/read\n/tool list_files {}\n/exit\n")
        .await?;
    let output = timeout(Duration::from_secs(60), child.wait_with_output()).await??;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    ensure!(String::from_utf8(output.stdout)?.contains("desktop-mcp-ok"));
    bridge.send(Request::History(id.clone()))?;
    let mut resumed = false;
    loop {
        match next(&mut updates).await? {
            Update::Idle => break,
            Update::History(session, events) => {
                ensure!(session == id);
                resumed = events.iter().any(|event| {
                    event.seq > previous_seq && event.session_id == id && matches!(
                        &event.data,
                        EventData::ToolFinished { name, result, .. }
                            if name == "list_files" && result.success && result.output.contains("resume.txt")
                    )
                });
            }
            _ => {}
        }
    }
    drop(bridge);
    worker.join().unwrap();
    ensure!(resumed, "CLI turn was not visible to desktop");
    Ok(())
}
