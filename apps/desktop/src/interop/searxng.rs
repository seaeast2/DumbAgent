//! Opt-in test of the desktop bridge with real search and a local runner.
use super::*;
use agent_core::Risk;
use dumbagent_runtime::{LOCAL_SEARXNG_ENDPOINT, RunnerConfig};
use serde_json::{Value, json};
use std::collections::BTreeSet;

const QUERY: &str = "Rust ownership Rust book";
const DIAGNOSIS: &str = "Rust reference";
const ORIGINAL: &str = "https://doc.rust-lang.org/book/ch04-";

enum Scenario {
    Deny,
    Diagnose,
    Research,
}

#[tokio::test]
#[ignore = "requires local SearXNG and a local DumbRunner endpoint"]
async fn desktop_searxng_live() -> Result<()> {
    let endpoint = env::var("DUMBAGENT_WEB_TEST_ENDPOINT")?;
    let model = env::var("DUMBAGENT_WEB_TEST_MODEL")?;
    let root = tempfile::tempdir()?;
    let mut runner = RunnerConfig {
        endpoint: Some(endpoint),
        model: Some(model),
        ..Default::default()
    };
    runner.features.structured_output = true;
    runner.features.native_tools = true;
    runner.features.prefix_cache = true;
    let config = Config {
        runner,
        web: true,
        search_endpoint: Some(LOCAL_SEARXNG_ENDPOINT.into()),
        workspace: root.path().join("project"),
        data_dir: root.path().join("state"),
        ..Default::default()
    };
    fs::create_dir(&config.workspace)?;
    let (bridge, mut updates, worker) = Bridge::launch()?;
    let outcome = verify(&bridge, &mut updates, config).await;
    drop(bridge);
    worker
        .join()
        .map_err(|_| anyhow::anyhow!("desktop worker panicked"))?;
    outcome
}

async fn verify(
    bridge: &Bridge,
    updates: &mut mpsc::Receiver<Update>,
    config: Config,
) -> Result<()> {
    bridge.send(Request::Open {
        config: Box::new(config),
        session: None,
        save: false,
    })?;
    while !matches!(next(updates).await?, Update::Idle) {}

    turn(bridge, updates, Scenario::Deny).await?;
    turn(bridge, updates, Scenario::Diagnose).await?;
    turn(bridge, updates, Scenario::Research).await
}

async fn turn(
    bridge: &Bridge,
    updates: &mut mpsc::Receiver<Update>,
    scenario: Scenario,
) -> Result<()> {
    let deny = matches!(scenario, Scenario::Deny);
    let prompt = match scenario {
        Scenario::Deny => format!("/tool web_search {}", json!({"query":QUERY})),
        Scenario::Diagnose => format!("/tool web_search_diagnose {}", json!({"query":DIAGNOSIS})),
        Scenario::Research => {
            "Rust의 소유권 규칙을 웹에서 찾아 공식 문서 링크와 조회 시각을 포함해 한국어로 설명해 줘."
                .to_owned()
        }
    };
    bridge.send(Request::Turn {
        session: None,
        prompt,
        mode: if matches!(scenario, Scenario::Diagnose) {
            Mode::Edit
        } else {
            Mode::ReadOnly
        },
    })?;
    let mut control = None;
    let mut approvals = 0;
    let mut denied = 0;
    let mut started = 0;
    let mut candidates = BTreeSet::new();
    let mut originals = Vec::new();
    let mut listed_originals = false;
    let mut report = false;
    let mut diagnosed = false;
    let mut answer = String::new();
    let mut ended = None;
    loop {
        let message = timeout(Duration::from_secs(240), updates.recv())
            .await?
            .context("desktop event channel closed")?;
        match message {
            Update::Started(_, _, handle) => control = Some(handle),
            Update::Failed(reason) => bail!(reason),
            Update::Idle => break,
            Update::Event(event) => {
                if matches!(
                    &event.data,
                    EventData::ApprovalRequested { .. }
                        | EventData::ApprovalResolved { .. }
                        | EventData::ToolFinished { .. }
                        | EventData::AnswerReady { .. }
                        | EventData::TurnEnded { .. }
                ) {
                    eprintln!("desktop event: {}", serde_json::to_string(&event)?);
                }
                match event.data {
                    EventData::ApprovalRequested {
                        approval_id,
                        call,
                        risk,
                        preview,
                        ..
                    } => {
                        let expected = match call.name.as_str() {
                            "web_search_diagnose" => {
                                matches!(scenario, Scenario::Diagnose)
                                    && approvals == 0
                                    && preview.contains(LOCAL_SEARXNG_ENDPOINT)
                                    && call.args == json!({"query":DIAGNOSIS})
                            }
                            "web_search" => {
                                !matches!(scenario, Scenario::Diagnose)
                                    && approvals == 0
                                    && preview.contains(LOCAL_SEARXNG_ENDPOINT)
                                    && call.args["query"].as_str().is_some_and(|query| {
                                        if deny {
                                            return query == QUERY;
                                        }
                                        let lower = query.to_lowercase();
                                        let words = lower.replace("site:doc.rust-lang.org", "");
                                        query.chars().count() <= 100
                                            && lower.split_whitespace().any(|word| word == "rust")
                                            && (lower.contains("ownership")
                                                || query.contains("소유권"))
                                            && words.chars().all(|ch| {
                                                ch.is_alphanumeric() || matches!(ch, ' ' | '-')
                                            })
                                    })
                            }
                            "fetch_url" => {
                                (1..4).contains(&approvals)
                                    && call.args["url"].as_str().is_some_and(|url| {
                                        url.starts_with(ORIGINAL) && candidates.contains(url)
                                    })
                            }
                            _ => false,
                        };
                        let allow = !deny && expected && risk == Risk::Network;
                        control
                            .as_ref()
                            .context("missing desktop control")?
                            .approve(approval_id, allow);
                        ensure!(
                            expected && risk == Risk::Network,
                            "unexpected approval proposal"
                        );
                        approvals += usize::from(allow);
                        denied += usize::from(!allow);
                    }
                    EventData::ToolStarted { .. } => started += 1,
                    EventData::ToolFinished { name, result, .. } => {
                        ensure!(result.success, "{name} failed: {}", result.output);
                        if name == "web_search_diagnose" {
                            let doc: Value = serde_json::from_str(&result.output)?;
                            diagnosed = doc["status"] == "valid_search_response"
                                && doc["originals_fetched"] == 0;
                        }
                        if name == "web_search" || name == "fetch_url" {
                            let doc: Value = serde_json::from_str(&result.output)?;
                            if name == "web_search" {
                                for hit in
                                    doc["content"].as_array().context("missing candidates")?
                                {
                                    candidates.insert(
                                        hit["url"]
                                            .as_str()
                                            .context("missing result URL")?
                                            .to_owned(),
                                    );
                                }
                            } else {
                                ensure!(
                                    doc["source_type"] == "original"
                                        && doc["sha256"].as_str().is_some()
                                );
                                originals.push((
                                    doc["source"].as_str().context("missing source")?.to_owned(),
                                    doc["retrieved_at"]
                                        .as_str()
                                        .context("missing retrieval time")?
                                        .to_owned(),
                                ));
                            }
                        }
                        if name == "sources" && !originals.is_empty() {
                            listed_originals = true;
                        }
                        if name == "research_report" {
                            report = listed_originals
                                && result.output.contains("SHA-256")
                                && result.output.contains(ORIGINAL);
                        }
                    }
                    EventData::QuestionAsked { .. } => bail!("unexpected clarification"),
                    EventData::AnswerReady { text, .. } => answer = text,
                    EventData::TurnEnded {
                        status, message, ..
                    } => ended = Some((status, message)),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    let (status, message) = ended.context("missing desktop turn result")?;
    eprintln!(
        "desktop: status={status:?}, approved={approvals}, denied={denied}, tools={started}, candidates={}, originals={}, report={report}",
        candidates.len(),
        originals.len()
    );
    if deny {
        ensure!(
            status == Status::Denied && denied == 1 && started == 0,
            "{message}"
        );
    } else if matches!(scenario, Scenario::Diagnose) {
        ensure!(status == Status::Success && approvals == 1 && started == 1 && diagnosed);
    } else {
        ensure!(
            status == Status::Success && approvals >= 2 && report,
            "{message}"
        );
        let answer = answer
            .split_once("\n\n웹 요청 기록\n")
            .map_or(answer.as_str(), |(reply, _)| reply);
        ensure!(
            originals.iter().any(|(url, at)| answer.contains(url)
                && at.get(..10).is_some_and(|date| answer.contains(date))),
            "missing verified source link or date"
        );
    }
    Ok(())
}
