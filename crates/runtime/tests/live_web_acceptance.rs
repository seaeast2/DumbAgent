use agent_core::{EventData, Mode, Risk, Status};
use anyhow::{Context, Result, ensure};
use dumbagent_runtime::{Config, LOCAL_SEARXNG_ENDPOINT, RunnerConfig, Runtime};
use serde_json::Value;

const QUERIES: [(&str, &str, &[&str]); 3] = [
    (
        "Billboard Hot 100 chart date March 5, 1983 Michael Jackson Billie Jean",
        "1983년 3월 1주차 Billboard Hot 100 1위 곡과 가수",
        &["Billie Jean"],
    ),
    (
        "NASA Apollo 11 first Moon landing date NASA",
        "Apollo 11이 달에 착륙한 날짜",
        &["July 20, 1969", "1969년 7월 20일"],
    ),
    (
        "Japan official number of prefectures 47",
        "일본의 도도부현은 모두 몇 개인지",
        &["47"],
    ),
];

#[tokio::test]
#[ignore = "requires a live SearXNG endpoint, public web access, local model and Runner"]
async fn local_runner_searches_and_fetches_real_web_sources() -> Result<()> {
    evaluate(false).await
}

#[tokio::test]
#[ignore = "real SearXNG and local GGUF, natural questions with no search hints"]
async fn knowledge_readonly_live() -> Result<()> {
    evaluate(true).await
}

async fn evaluate(natural: bool) -> Result<()> {
    let required = |name| std::env::var(name).with_context(|| format!("Set {name}"));
    let runner = RunnerConfig {
        exe: required("DUMBAGENT_WEB_TEST_RUNNER")?.into(),
        config: required("DUMBAGENT_WEB_TEST_CONFIG")?.into(),
        model: Some(required("DUMBAGENT_WEB_TEST_MODEL")?),
        endpoint: std::env::var("DUMBAGENT_WEB_TEST_ENDPOINT").ok(),
        features: if natural {
            Default::default()
        } else {
            dumbagent_runner::Features {
                structured_output: true,
                native_tools: true,
                prefix_cache: true,
                ..Default::default()
            }
        },
        ..Default::default()
    };
    ensure!(runner.exe.is_absolute() && runner.exe.is_file());
    ensure!(runner.config.is_absolute() && runner.config.is_file());

    let temp = tempfile::tempdir()?;
    let workspace = temp.path().join("live-web-workspace");
    std::fs::create_dir_all(&workspace)?;
    let mut config = Config::default();
    config.runner = runner;
    config.workspace = workspace;
    config.data_dir = temp.path().join("data");
    config.web = true;
    config.agent_loop = natural;
    config.knowledge_engine = natural && std::env::var_os("DUMBAGENT_TEST_KNOWLEDGE").is_some();
    config.desktop_auto_web = natural;
    config.web_cache_days = 0;
    config.search_endpoint = Some(
        std::env::var("DUMBAGENT_WEB_TEST_SEARCH_ENDPOINT")
            .unwrap_or_else(|_| LOCAL_SEARXNG_ENDPOINT.to_owned()),
    );
    let runtime = Runtime::open(config)?;

    let offset = std::env::var("DUMBAGENT_WEB_TEST_OFFSET")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0)
        % QUERIES.len();
    let batch = std::env::var("DUMBAGENT_WEB_TEST_BATCH")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(1)
        .clamp(1, QUERIES.len());
    let mut passed = 0;

    let mut session = None;
    for step in 0..batch {
        let (query, question, expected_facts) = QUERIES[(offset + step) % QUERIES.len()];
        let case = (offset + step) % QUERIES.len();
        let prompt = if natural {
            [
                "1983년 3월 1주차 빌보드 1위곡을 알려줘.",
                "아폴로 11호의 달 착륙 날짜를 출처와 함께 알려줘.",
                "일본의 도도부현은 모두 몇 개인지 출처와 함께 알려줘.",
            ][case]
                .to_string()
        } else {
            format!(
                "실제 웹에서 다음 공개 검색어를 검색해: '{query}'. 질문: {question}. 검색 후보 요약만으로 답하지 말고 외부 원문을 직접 가져와 확인해. 가져온 원문이 질문에 필요한 사실을 직접 뒷받침하지 않으면 그 원문을 답 근거로 쓰지 말고, 검색 결과에서 질문과 정확히 맞는 원문을 더 찾아. 확인된 사실만 짧게 답하고 원문 링크와 조회 시각을 표시해."
            )
        };
        eprintln!("live case={} natural={natural}", case + 1);
        let start = std::time::Instant::now();
        let mut handle = runtime
            .start(
                session.take(),
                prompt,
                if natural { Mode::ReadOnly } else { Mode::Edit },
            )
            .await?;
        if natural {
            session = Some(handle.session_id.clone());
        }
        let mut calls = Vec::new();
        let mut approvals = 0usize;
        let mut denied = 0usize;
        let mut original_url = None::<String>;
        let mut retrieved_at = None::<String>;
        let mut report_verified = false;
        let mut quotes = String::new();
        let mut answer = None::<String>;
        let mut status = None;

        while let Some(event) = handle.events.recv().await {
            match event.data {
                EventData::ApprovalRequested {
                    approval_id,
                    call,
                    risk,
                    ..
                } => {
                    let allowed = risk == Risk::Network
                        && matches!(call.name.as_str(), "web_search" | "fetch_url")
                        && approvals < 6;
                    if allowed {
                        approvals += 1;
                        eprintln!("live approval {} args={}", call.name, call.args);
                    } else {
                        denied += 1;
                        eprintln!("live denied unexpected approval {}", call.name);
                    }
                    handle.control.approve(approval_id, allowed);
                }
                EventData::Note { text } => eprintln!("stage {text}"),
                EventData::ToolStarted { call, .. } => calls.push(call.name),
                EventData::ModelFinished {
                    prompt_tokens,
                    completion_tokens,
                    elapsed_ms,
                    finish_reason,
                    ..
                } => eprintln!(
                    "live model input={prompt_tokens} output={completion_tokens} ms={elapsed_ms} finish={finish_reason}"
                ),
                EventData::ToolFinished { name, result, .. } if name == "web_search" => {
                    eprintln!(
                        "live search results={}",
                        result.output.chars().take(6000).collect::<String>()
                    );
                }
                EventData::ToolFinished { name, result, .. }
                    if name == "fetch_url" && result.success =>
                {
                    let original: Value = serde_json::from_str(&result.output)?;
                    let url = original["source"]
                        .as_str()
                        .context("original URL missing")?;
                    ensure!(
                        url.starts_with("https://"),
                        "original source was not HTTPS: {url}"
                    );
                    ensure!(
                        !url.contains(".example") && !url.contains("127.0.0.1"),
                        "fetch did not reach a public web origin: {url}"
                    );
                    ensure!(
                        original["content"]
                            .as_str()
                            .is_some_and(|content| !content.is_empty()),
                        "fetched source has no original content: {url}"
                    );
                    let content = original["content"].as_str().unwrap_or_default();
                    for needle in [expected_facts[0], "March 5, 1983", "No. 1"] {
                        let nearby = content.find(needle).map(|start| {
                            let from = content.floor_char_boundary(start.saturating_sub(180));
                            let to = content.floor_char_boundary(
                                (start + needle.len() + 180).min(content.len()),
                            );
                            content[from..to].to_owned()
                        });
                        eprintln!("live source needle={needle:?} context={nearby:?}");
                    }
                    original_url = Some(url.to_owned());
                    retrieved_at = original["retrieved_at"].as_str().map(str::to_owned);
                    eprintln!("live original fetched url={url}");
                }
                EventData::ToolFinished { name, result, .. } if name == "research_report" => {
                    quotes = result
                        .output
                        .lines()
                        .filter_map(|s| s.strip_prefix("> "))
                        .collect::<Vec<_>>()
                        .join("\n");
                    report_verified = result.success
                        && result.output.contains(" · SHA-256 ")
                        && result.output.contains("\n> ");
                    eprintln!(
                        "live original verification success={} report={}",
                        result.success,
                        result.output.chars().take(1500).collect::<String>()
                    );
                }
                EventData::AnswerReady { text, .. } => answer = Some(text),
                EventData::QuestionAsked { .. } => handle.control.cancel(),
                EventData::TurnEnded {
                    status: ended,
                    message,
                    ..
                } => {
                    status = Some(ended);
                    if ended != Status::Success {
                        eprintln!("live case ended {ended:?}: {message}");
                    }
                }
                _ => {}
            }
        }

        let answer = answer.unwrap_or_default();
        let source_cited = original_url
            .as_deref()
            .is_some_and(|url| answer.contains(url));
        let time_cited = retrieved_at
            .as_deref()
            .is_some_and(|timestamp| answer.contains(timestamp));
        let compact = |s: &str| s.to_lowercase().replace(char::is_whitespace, "");
        let matches_fact = |text: &str| {
            let flat = compact(text);
            expected_facts
                .iter()
                .any(|fact| flat.contains(&compact(fact)))
                && (!natural
                    || case != 0
                    || (flat.contains("3월5일")
                        && (flat.contains("마이클잭슨") || flat.contains("michaeljackson"))))
                && (!natural || case != 2 || flat.contains("47개"))
        };
        let body = answer.split("\n\n확인한 원문").next().unwrap_or_default();
        let answer_has_expected_fact = matches_fact(body) && (!natural || matches_fact(&quotes));
        eprintln!("live elapsed_ms={}", start.elapsed().as_millis());
        let passes = status == Some(Status::Success)
            && calls.iter().any(|call| call == "web_search")
            && calls.iter().any(|call| call == "fetch_url")
            && calls.iter().any(|call| call == "sources")
            && calls.iter().any(|call| call == "research_report")
            && report_verified
            && source_cited
            && time_cited
            && answer_has_expected_fact
            && denied == 0;
        if passes {
            passed += 1;
        }
        eprintln!(
            "live case={} result={} tools={calls:?} approvals={approvals} source_cited={source_cited} time_cited={time_cited} expected_fact={answer_has_expected_fact}",
            (offset + step) % QUERIES.len() + 1,
            if passes { "PASS" } else { "FAIL" },
        );
        if !answer.is_empty() {
            eprintln!("live answer={answer:?}");
        }
    }

    runtime.shutdown().await;
    ensure!(passed == batch, "real-web cases passed {passed}/{batch}");
    Ok(())
}
