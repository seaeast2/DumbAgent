//! Both front ends drive Runtime::start and answer its per-turn Control.
//! Exercise that shared boundary on real temporary workspaces. This test
//! does not simulate keyboard input, window rendering, or terminal parsing.
use agent_core::{AgentHandle, EventData, Mode, Status};
use anyhow::{Context, Result};
use dumbagent_runtime::{Config, Runtime};
use serde_json::json;
use std::{fs, time::Duration};

fn fixture() -> Result<(tempfile::TempDir, Runtime)> {
    let temp = tempfile::tempdir()?;
    let workspace = temp.path().join("project");
    fs::create_dir(&workspace)?;
    fs::write(workspace.join("file.txt"), "original")?;
    fs::write(workspace.join(".env"), "SYNTHETIC_PRIVATE")?;
    fs::write(temp.path().join("outside.txt"), "outside")?;
    let rt = Runtime::open(Config {
        workspace,
        data_dir: temp.path().join("data"),
        ..Default::default()
    })?;
    Ok((temp, rt))
}

fn edit(path: &str) -> String {
    format!(
        "/tool apply_patch {}",
        json!({"path":path,"old":"original","new":"reviewed"})
    )
}

async fn next(turn: &mut AgentHandle) -> Result<EventData> {
    Ok(
        tokio::time::timeout(Duration::from_secs(30), turn.events.recv())
            .await?
            .context("event stream ended")?
            .data,
    )
}

async fn pending(turn: &mut AgentHandle) -> Result<String> {
    loop {
        match next(turn).await? {
            EventData::ApprovalRequested {
                approval_id,
                preview,
                ..
            } => {
                assert!(preview.contains("file.txt") && preview.contains("reviewed"));
                return Ok(approval_id);
            }
            EventData::ToolStarted { .. } | EventData::TurnEnded { .. } => {
                anyhow::bail!("write started or ended without approval")
            }
            _ => {}
        }
    }
}

async fn denied_without_start(turn: &mut AgentHandle) -> Result<()> {
    loop {
        match next(turn).await? {
            EventData::TurnEnded { status, .. } => {
                assert_eq!(status, Status::Denied);
                return Ok(());
            }
            EventData::ToolStarted { .. }
            | EventData::ApprovalRequested { .. }
            | EventData::ApprovalResolved { allow: true, .. } => {
                anyhow::bail!("unexpected execution or approval")
            }
            _ => {}
        }
    }
}

#[tokio::test]
#[ignore = "uses the real ten-minute approval deadline"]
async fn approval_expires_without_an_execution() -> Result<()> {
    let (_temp, rt) = fixture()?;
    let mut turn = rt.start(None, edit("file.txt"), Mode::Edit).await?;
    let key = pending(&mut turn).await?;
    let event = tokio::time::timeout(Duration::from_secs(680), turn.events.recv())
        .await?
        .context("no expiry")?;
    match event.data {
        EventData::ApprovalResolved {
            approval_id,
            allow: false,
            waited_ms,
        } => {
            assert_eq!(approval_id, key);
            assert!(
                waited_ms >= 599_000,
                "approval expired after {waited_ms} ms"
            );
        }
        other => anyhow::bail!("unexpected event {other:?}"),
    }
    denied_without_start(&mut turn).await?;
    turn.control.approve(key, true);
    assert_eq!(
        fs::read_to_string(rt.config.workspace.join("file.txt"))?,
        "original"
    );
    Ok(())
}

#[tokio::test]
async fn stale_approval_denial_steering_and_read_only_mode_block_writes() -> Result<()> {
    let (_temp, rt) = fixture()?;
    let mut turn = rt.start(None, edit("file.txt"), Mode::Edit).await?;
    let old = pending(&mut turn).await?;
    turn.control.approve("wrong-key".into(), true);
    turn.control.approve(old.clone(), false);
    denied_without_start(&mut turn).await?;

    let mut updated = rt.start(None, edit("file.txt"), Mode::Edit).await?;
    let fresh = pending(&mut updated).await?;
    assert_ne!(old, fresh);
    updated.control.approve(old, true);
    updated.control.steer("수정하지 마. 읽기 전용".into());
    updated.control.approve(fresh, true);
    // A steered direct command cannot be replanned. Its next round fails
    // explicitly, unlike a direct refusal which ends with Status::Denied.
    let mut steered = false;
    let mut revoked = false;
    loop {
        match next(&mut updated).await? {
            EventData::UserInput { .. } => steered = true,
            EventData::ApprovalResolved { allow: false, .. } => revoked = true,
            EventData::TurnEnded {
                status, message, ..
            } => {
                assert_eq!(status, Status::Failed);
                assert!(
                    steered
                        && revoked
                        && message.contains("직접 요청이 취소되었거나 변경되었습니다")
                );
                break;
            }
            EventData::ToolStarted { .. }
            | EventData::ApprovalRequested { .. }
            | EventData::ApprovalResolved { allow: true, .. } => {
                anyhow::bail!("steering reused an approval")
            }
            _ => {}
        }
    }

    for mode in [Mode::ReadOnly, Mode::Chat] {
        let mut view = rt.start(None, edit("file.txt"), mode).await?;
        denied_without_start(&mut view).await?;
    }
    assert_eq!(
        fs::read_to_string(rt.config.workspace.join("file.txt"))?,
        "original"
    );
    Ok(())
}

#[tokio::test]
async fn file_change_after_preview_invalidates_the_approved_edit() -> Result<()> {
    let (_temp, rt) = fixture()?;
    let mut turn = rt.start(None, edit("file.txt"), Mode::Edit).await?;
    let key = pending(&mut turn).await?;
    let file = rt.config.workspace.join("file.txt");
    fs::write(&file, "original plus user edits")?;
    turn.control.approve(key, true);
    let mut rejected = false;
    loop {
        match next(&mut turn).await? {
            EventData::ToolFinished { result, .. } => rejected = !result.success,
            EventData::TurnEnded { status, .. } => {
                assert_eq!(status, Status::Failed);
                break;
            }
            _ => {}
        }
    }
    assert!(rejected);
    assert_eq!(fs::read_to_string(file)?, "original plus user edits");
    Ok(())
}

#[tokio::test]
async fn private_aliases_and_escaping_paths_never_reach_approval() -> Result<()> {
    let (temp, rt) = fixture()?;
    for path in [
        "../outside.txt",
        "..\\outside.txt",
        ".env",
        ".ENV",
        "file.txt:payload",
        "FILE~1.TXT",
        "C:\\outside.txt",
    ] {
        for prompt in [
            edit(path),
            format!("/tool read_file {}", json!({"path":path})),
        ] {
            let mut turn = rt.start(None, prompt, Mode::Edit).await?;
            loop {
                match next(&mut turn).await? {
                    EventData::TurnEnded { status, .. } => {
                        assert_ne!(status, Status::Success, "{path}");
                        break;
                    }
                    EventData::ApprovalRequested { .. } => {
                        anyhow::bail!("invalid path reached approval: {path}")
                    }
                    EventData::ToolFinished { result, .. } => {
                        assert!(!result.success && !result.output.contains("SYNTHETIC_PRIVATE"))
                    }
                    _ => {}
                }
            }
        }
    }
    assert_eq!(
        fs::read_to_string(temp.path().join("outside.txt"))?,
        "outside"
    );
    Ok(())
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn microphone_rejects_commands_and_invalid_audio_before_connecting() -> Result<()> {
    let (_temp, rt) = fixture()?;
    let error = rt
        .spoken_turn(None, format!("  {}", edit("file.txt")))
        .await
        .err()
        .context("accepted a direct command")?;
    assert!(error.to_string().contains("명령"));
    assert!(rt.sessions()?.is_empty());
    assert_eq!(
        fs::read_to_string(rt.config.workspace.join("file.txt"))?,
        "original"
    );
    for size in [6398, 6401, 960002] {
        let error = rt
            .dictate(vec![0; size], tokio_util::sync::CancellationToken::new())
            .await
            .unwrap_err();
        assert!(error.to_string().contains("30초"));
    }
    Ok(())
}
