//! The desktop holds the workspace lease while reviewing the local mock.
//! A concurrent CLI must be refused before approval. After release a fresh
//! CLI can reconcile the same content, but must not submit it again.
use super::*;
use agent_core::{Risk, ToolResult};
use serde_json::json;
use tokio::io::{AsyncBufReadExt, BufReader};

const DELIVERY: &str = "simulate_delivery";
const REQUEST: &[u8] = b"/tool simulate_delivery {\"id\":\"trial\"}\n";

async fn cli_contends(config: &Config) -> Result<()> {
    let mut child = Command::new(binary("DUMBAGENT_TEST_CLI")?)
        .current_dir(&config.workspace)
        .env("DUMBAGENT_HOME", &config.data_dir)
        .args(["chat", "--edit", "--json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let mut input = child.stdin.take().context("CLI input")?;
    input.write_all(REQUEST).await?;
    input.write_all(b"/exit\n").await?;
    drop(input);
    let output = timeout(CLIENT_LIMIT, child.wait_with_output()).await??;
    ensure!(
        output.status.success() && output.stdout.is_empty(),
        "CLI entered a leased workspace"
    );
    ensure!(
        String::from_utf8(output.stderr)?.contains("다른 실행이 사용 중입니다"),
        "missing workspace lock error"
    );
    Ok(())
}

async fn cli_delivery(config: &Config, expected: &str) -> Result<ToolResult> {
    let mut child = cli_process(config)?;
    let mut input = child.stdin.take().context("CLI stdin")?;
    let mut output = BufReader::new(child.stdout.take().context("CLI stdout")?).lines();
    input.write_all(REQUEST).await?;
    let mut approved = false;
    let mut done = None;
    let mut ended = false;
    while let Some(line) = timeout(CLIENT_LIMIT, output.next_line()).await?? {
        match serde_json::from_str::<agent_core::Event>(&line)?.data {
            EventData::ApprovalRequested {
                call,
                risk,
                preview,
                ..
            } => {
                ensure!(!approved && call.name == DELIVERY && call.args == json!({"id":"trial"}));
                ensure!(
                    risk == Risk::Write && preview == expected,
                    "different delivery previews"
                );
                approved = true;
                input.write_all(b"y\n/exit\n").await?;
            }
            EventData::ToolStarted { call, .. } => ensure!(approved && call.name == DELIVERY),
            EventData::ToolFinished { result, .. } => ensure!(done.replace(result).is_none()),
            EventData::TurnEnded { status, .. } => {
                let result = done.as_ref().context("CLI result")?;
                ensure!((status == Status::Success) == result.success);
                ended = true;
            }
            _ => {}
        }
    }
    ensure!(approved && ended && timeout(CLIENT_LIMIT, child.wait()).await??.success());
    done.context("CLI missing delivery")
}

#[tokio::test]
#[ignore = "Requires DUMBAGENT_TEST_CLI built from the same sources"]
async fn simultaneous_mock_delivery() -> Result<()> {
    let root = tempfile::tempdir()?;
    let config = project(root.path(), "two clients")?;
    let (bridge, mut updates, worker) = Bridge::launch()?;
    bridge.send(Request::Open {
        config: Box::new(config.clone()),
        session: None,
        save: false,
    })?;
    while !matches!(next(&mut updates).await?, Update::Idle) {}
    let mut previewed = None;
    let steps = [
        json!({"id":"trial","status":"editing","draft":{
            "kind":"email","to":["test@example.org"],"subject":"local","body":"synthetic"
        }}),
        json!({"id":"trial","status":"review"}),
        json!({"id":"trial","status":"confirmed"}),
        json!({"id":"trial"}),
    ];
    for (step, args) in steps.into_iter().enumerate() {
        let name = if step < 3 { "save_draft" } else { DELIVERY };
        bridge.send(Request::Turn {
            session: None,
            prompt: format!("/tool {name} {args}"),
            mode: Mode::Edit,
        })?;
        let mut control = None;
        let mut approved = false;
        let mut done: Option<ToolResult> = None;
        let mut ended = false;
        loop {
            match next(&mut updates).await? {
                Update::Started(_, _, handle) => control = Some(handle),
                Update::Event(event) => match event.data {
                    EventData::ApprovalRequested {
                        approval_id,
                        call,
                        risk,
                        preview,
                        ..
                    } => {
                        ensure!(
                            !approved
                                && risk == Risk::Write
                                && call.name == name
                                && call.args == args
                        );
                        ensure!(preview.contains("외부 전송 없음"));
                        let handle = control.as_ref().context("desktop control")?;
                        if step == 3 {
                            cli_contends(&config).await?;
                            previewed = Some(preview);
                        }
                        handle.approve(approval_id, true);
                        approved = true;
                    }
                    EventData::ToolStarted { call, .. } => ensure!(approved && call.name == name),
                    EventData::ToolFinished { result, .. } => {
                        ensure!(done.replace(result).is_none())
                    }
                    EventData::TurnEnded { status, .. } => {
                        let result = done.as_ref().context("desktop result")?;
                        ensure!((status == Status::Success) == result.success);
                        ended = true;
                    }
                    _ => {}
                },
                Update::Idle => break,
                _ => {}
            }
        }
        ensure!(approved && ended);
        let result = done.context("desktop missing result")?;
        ensure!(result.success);
        if step == 3 {
            ensure!(result.output.contains("로컬 반영 1건"));
        }
    }
    let lookup = cli_delivery(&config, previewed.as_deref().context("desktop preview")?).await?;
    ensure!(lookup.success && lookup.output.contains("추가 반영 없음"));
    drop(bridge);
    worker
        .join()
        .map_err(|_| anyhow::anyhow!("desktop worker failed"))?;
    Ok(())
}
