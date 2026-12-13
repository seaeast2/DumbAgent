//! Local stdio only. An MCP listing launches a child just like a call.
use super::*;
use crate::{Config, Runtime, extensions::Tools};
use agent_core::{EventData, Mode, Status, ToolCall, ToolExecutor};
use std::{fs, path::PathBuf};

fn calls() -> [ToolCall; 2] {
    [
        ToolCall {
            name: "mcp_list".into(),
            args: json!({"server":"fixture"}),
        },
        ToolCall {
            name: "mcp_call".into(),
            args: json!({"server":"fixture","tool":"echo","arguments":{"text":"local-only"}}),
        },
    ]
}

fn config(tmp: &tempfile::TempDir, program: Program) -> Result<Config> {
    let workspace = tmp.path().join("project");
    fs::create_dir(&workspace)?;
    Ok(Config {
        workspace,
        data_dir: tmp.path().join("state"),
        mcp: [("fixture".into(), program)].into(),
        ..Default::default()
    })
}

fn policies() -> [ProcessRequirements; 4] {
    [
        ProcessRequirements {
            workspace_only: true,
            ..Default::default()
        },
        ProcessRequirements {
            offline: true,
            ..Default::default()
        },
        ProcessRequirements {
            cpu_seconds: Some(30),
            ..Default::default()
        },
        ProcessRequirements {
            memory_mib: Some(256),
            ..Default::default()
        },
    ]
}

async fn direct(rt: &Runtime, call: &ToolCall, allow: bool) -> Result<()> {
    let mut turn = rt
        .start(
            None,
            format!("/tool {} {}", call.name, call.args),
            Mode::Edit,
        )
        .await?;
    let mut approvals = 0;
    let mut starts = 0;
    let mut finished = 0;
    let mut ended = false;
    while let Some(event) = turn.events.recv().await {
        match event.data {
            EventData::ApprovalRequested {
                approval_id,
                preview,
                ..
            } => {
                approvals += 1;
                assert!(allow && preview.contains("CPU·메모리 제한 없음"));
                turn.control.approve(approval_id, true);
            }
            EventData::ToolStarted { .. } => starts += 1,
            EventData::ToolFinished { result, .. } => {
                finished += 1;
                assert!(result.success, "{}", result.output);
                assert!(result.output.contains(if call.name == "mcp_list" {
                    "echo"
                } else {
                    "local-only"
                }));
            }
            EventData::TurnEnded {
                status, message, ..
            } => {
                ended = true;
                if allow {
                    assert_eq!(status, Status::Success, "{message}");
                } else {
                    assert_eq!(status, Status::Failed);
                    assert!(message.contains("로컬 MCP"), "{message}");
                }
            }
            _ => {}
        }
    }
    assert!(ended);
    assert_eq!([approvals, starts, finished], [usize::from(allow); 3]);
    Ok(())
}

#[tokio::test]
async fn required_isolation_stops_before_approval_and_invalidates_an_old_preview() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    // Only read this executable for the unrestricted preview. Even a broken
    // guard could at most ask this test harness to list its tests.
    let cfg = config(
        &tmp,
        Program {
            executable: std::env::current_exe()?,
            args: vec!["--list".into()],
        },
    )?;
    let unguarded = Tools(Runtime::open(cfg.clone())?);
    for call in calls() {
        let reviewed = unguarded.prepare(&call).await?;
        for policy in policies() {
            let rt = Runtime::open(Config {
                process_requirements: policy,
                ..cfg.clone()
            })?;
            direct(&rt, &call, false).await?;
            let changed = Tools(rt)
                .execute(reviewed.clone(), CancellationToken::new())
                .await
                .unwrap_err();
            assert!(changed.to_string().contains("로컬 MCP"));
        }
    }
    Ok(())
}

#[tokio::test]
#[ignore = "Runs the local echo fixture with a trusted absolute DUMBAGENT_TEST_NODE"]
async fn only_unrestricted_approved_hosts_write_a_start_marker() -> Result<()> {
    let node =
        PathBuf::from(std::env::var_os("DUMBAGENT_TEST_NODE").context("set DUMBAGENT_TEST_NODE")?);
    ensure!(
        node.is_absolute() && node.is_file(),
        "absolute Node path required"
    );
    let tmp = tempfile::tempdir()?;
    let script = tmp.path().join("echo.cjs");
    let marker = tmp.path().join("started");
    fs::write(
        &script,
        concat!(
            "require('node:fs').appendFileSync(__dirname + '/started', 'x');\n",
            include_str!("../../../../tests/fixtures/mcp-echo.cjs")
        ),
    )?;
    let program = Program {
        executable: node,
        args: vec![script.display().to_string()],
    };
    let cfg = config(&tmp, program.clone())?;
    for policy in policies() {
        let rt = Runtime::open(Config {
            process_requirements: policy,
            ..cfg.clone()
        })?;
        for call in calls() {
            direct(&rt, &call, false).await?;
        }
        // The launcher independently refuses a call that skips preparation.
        let error = invoke(&program, &policy, None, CancellationToken::new(), None)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("로컬 MCP"));
    }
    assert!(!marker.try_exists()?);
    let rt = Runtime::open(cfg)?;
    for (n, call) in calls().iter().enumerate() {
        direct(&rt, call, true).await?;
        assert_eq!(fs::read_to_string(&marker)?, "x".repeat(n + 1));
    }
    Ok(())
}
