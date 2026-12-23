//! Opt-in, real local model, isolated store and deterministic HTTP fixtures.
use super::*;
use agent_core::{SessionStore, TaskOutcome};

const QUESTION: &str = "1983년 3월 1주차 빌보드 1위곡을 알려줘.";

pub(super) fn failed_session(rt: &Runtime) -> Result<String> {
    let session = uuid::Uuid::new_v4().to_string();
    let turn = uuid::Uuid::new_v4().to_string();
    let _lease = rt.store.acquire(&session, &rt.config.workspace)?;
    let message = "웹 미확인 · 검증된 근거 부족".to_owned();
    rt.store.append(
        &session,
        &turn,
        EventData::TurnStarted {
            prompt: QUESTION.into(),
            mode: Mode::ReadOnly,
            contract: None,
        },
    )?;
    rt.store.append(
        &session,
        &turn,
        EventData::TurnEnded {
            status: Status::Failed,
            message: message.clone(),
            outcome: Some(TaskOutcome {
                state: "unmet".into(),
                outstanding: vec![message],
                ..Default::default()
            }),
        },
    )?;
    Ok(session)
}

#[tokio::test]
#[ignore = "requires configured local GGUF and runner"]
async fn knowledge_readonly_fixed() -> Result<()> {
    fixed_suite(false).await
}

#[tokio::test]
#[ignore = "requires configured local GGUF and runner, synthetic articles only"]
async fn knowledge_revenue_fixed() -> Result<()> {
    fixed_suite(true).await
}

fn test_runner() -> Result<crate::RunnerConfig> {
    Ok(
        if let Ok(endpoint) = std::env::var("DUMBAGENT_TEST_LLAMA_ENDPOINT") {
            crate::RunnerConfig {
                llama_cpp: true,
                endpoint: Some(endpoint),
                ..Default::default()
            }
        } else if let Some(server) = std::env::var_os("DUMBAGENT_TEST_LLAMA_SERVER") {
            crate::RunnerConfig {
                llama_cpp: true,
                llama_server: server.into(),
                llama_gguf: std::env::var("DUMBAGENT_TEST_LLAMA_GGUF")?.into(),
                ..Default::default()
            }
        } else {
            crate::RunnerConfig {
                exe: std::env::var("DUMBAGENT_WEB_TEST_RUNNER")?.into(),
                config: std::env::var("DUMBAGENT_WEB_TEST_CONFIG")?.into(),
                model: Some(std::env::var("DUMBAGENT_WEB_TEST_MODEL")?),
                ..Default::default()
            }
        },
    )
}

async fn fixed_suite(revenue: bool) -> Result<()> {
    use chrono::Datelike;
    let year = chrono::Local::now().year();
    let tmp = tempfile::tempdir()?;
    let rt = Runtime::open(Config {
        runner: test_runner()?,
        agent_loop: true,
        knowledge_engine: std::env::var_os("DUMBAGENT_TEST_KNOWLEDGE").is_some(),
        desktop_auto_web: true,
        rich_content: true,
        web_cache_days: 0,
        ..config(&tmp)?
    })?;
    let mut failures = vec![];
    let mut previous = None;
    let cases = [
        ("Q01", QUESTION),
        ("Q02", QUESTION),
        ("Q06", "프랑스의 수도는 어디야?"),
        ("Q06-source", "프랑스의 수도는 어디야? 출처와 함께 알려줘."),
    ];
    let financial = [
        ("actual", "올해 BTS 의 공연 수익이 어떻게 돼?"),
        ("forecast", "올해 BTS 의 공연 수익이 어떻게 돼?"),
    ];
    for &(case, question) in if revenue { &financial[..] } else { &cases[..] } {
        reset();
        let session = match case {
            "Q01" | "actual" | "forecast" => None,
            "Q02" => Some(failed_session(&rt)?),
            _ => previous.take(),
        };
        let chart = question == QUESTION;
        let actual = format!("{year}년 BTS 공연 수익은 누적 37억 원으로 집계됐다.");
        let forecast =
            format!("{year}년 BTS 공연으로 인한 주변 관광 경제효과는 91억 원으로 전망된다.");
        let fact = if case == "actual" {
            &actual
        } else if case == "forecast" {
            &forecast
        } else if chart {
            "다음은 빌보드 핫 100 차트 1983년 1위 목록이다."
        } else {
            "프랑스의 수도는 파리입니다."
        };
        let table = if chart {
            "<table><tr><th>날짜</th><th>곡명</th><th>가수</th></tr><tr><td>3월 5일</td><td>Billie Jean</td><td>마이클 잭슨</td></tr><tr><td>3월 19일</td><td>다른 정보</td></tr></table>"
        } else {
            ""
        };
        respond(
            "application/json",
            json!({"results":[{"url":URL,"title":fact,"content":fact}]}).to_string(),
        );
        respond("text/html", format!("<main>{fact}{table}</main>"));
        if revenue {
            for _ in 0..3 {
                respond("application/json", r#"{"results":[]}"#);
            }
        }
        let start = std::time::Instant::now();
        let mut h = rt.start(session, question.into(), Mode::ReadOnly).await?;
        previous = Some(h.session_id.clone());
        let mut models = vec![];
        let mut calls = vec![];
        let mut selected = false;
        let mut answer = String::new();
        let mut success = false;
        let mut reason = String::new();
        let mut approval_ms = 0;
        while let Some(e) = h.events.recv().await {
            match e.data {
                EventData::ApprovalRequested {
                    approval_id,
                    risk,
                    call,
                    ..
                } => {
                    let allowed =
                        risk == Risk::Network && (call.name == "web_search" || call == page(URL));
                    h.control.approve(approval_id, allowed);
                }
                EventData::ModelFinished {
                    prompt_tokens,
                    completion_tokens,
                    elapsed_ms,
                    finish_reason,
                    stats,
                    ..
                } => {
                    models.push(json!({
                        "input": prompt_tokens, "output": completion_tokens, "ms": elapsed_ms,
                        "finish": finish_reason, "thinking": stats.as_ref().map(|v|&v["thinking_tokens"]),
                        "format": stats.as_ref().map(|v|&v["decision_format"])
                    }));
                }
                EventData::Note { text } => {
                    selected |= text.starts_with("지식 조사 · 근거 선택");
                    eprintln!("stage {text}");
                }
                EventData::ToolStarted { call, .. } => {
                    eprintln!("tool {} {}", call.name, call.args);
                    calls.push(call.name)
                }
                EventData::AnswerReady { text, .. } => answer = text,
                EventData::QuestionAsked { .. } => h.control.cancel(),
                EventData::TurnEnded {
                    status,
                    message,
                    outcome,
                } => {
                    success = status == Status::Success;
                    reason = message;
                    approval_ms = outcome.map_or(0, |o| o.approval_ms);
                }
                _ => {}
            }
        }
        let flat = answer.to_lowercase().replace(char::is_whitespace, "");
        let correct = if chart {
            (flat.contains("billiejean") || flat.contains("빌리진"))
                && (flat.contains("마이클잭슨") || flat.contains("michaeljackson"))
                && flat.contains("3월5일")
                && !flat.contains("3월19일")
        } else {
            flat.contains("파리")
        };
        let route = if case == "Q06" {
            calls.is_empty() && !answer.contains("https://")
        } else {
            calls == ["web_search", "fetch_url", "sources", "research_report"]
                && answer.contains(URL)
        };
        let passed = if revenue {
            let timed = probe(|net| {
                let queries = net
                    .sent
                    .iter()
                    .filter_map(|u| u.query_pairs().find(|(k, _)| k == "q"))
                    .collect::<Vec<_>>();
                !queries.is_empty() && queries.iter().all(|(_, q)| q.contains(&year.to_string()))
            });
            timed
                && selected
                && if case == "actual" {
                    success && route && flat.contains("37억")
                } else {
                    !success
                        && calls.contains(&"fetch_url".to_owned())
                        && !flat.contains("91억")
                        && answer.contains("미확인")
                }
        } else {
            success && correct && route
        };
        eprintln!(
            "knowledge_run={}",
            json!({"case":case,"passed":passed,"success":success,"ms":start.elapsed().as_millis().saturating_sub(approval_ms as u128),"calls":calls,"models":models,"answer":answer,"reason":reason})
        );
        if !passed {
            failures.push(case);
        }
    }
    rt.shutdown().await;
    ensure!(failures.is_empty(), "failed cases {failures:?}");
    Ok(())
}

#[tokio::test]
#[ignore = "requires a decision_v1 Runner or llama.cpp and a local GGUF"]
async fn knowledge_decision_smoke() -> Result<()> {
    use agent_core::{DecisionFormat, ModelProvider, ModelRequest};
    let cfg = test_runner()?;
    let llama = cfg.llama_cpp;
    let runner = dumbagent_runner::Runner::connect(cfg).await?;
    if llama {
        let reply = runner.generate(ModelRequest {
            system: r#"공개 사실 질문만 knowledge=true다. 그 외에는 {"knowledge":false,"answer":"추가 답변","query":"검색어","stable":false}로 출력한다."#.into(),
            user: "안녕!".into(),
            json: true,
            decision: Some(DecisionFormat::Knowledge),
            max_tokens: 96,
            ..Default::default()
        }, CancellationToken::new()).await?;
        ensure!(
            reply.finish_reason == "stop"
                && serde_json::from_str::<Value>(&reply.text)? == json!({"knowledge":false})
        );
    }
    let task = r#""아폴로 11호"의 달 착륙 날짜를 알려줘."#;
    for (kind, format, system, user, budget) in [
        (
            DecisionFormat::Knowledge,
            "knowledge_v1",
            r#"공개 사실 질문이면 {"knowledge":true,"answer":"잠정 답","query":"공개 검색어","stable":false,"proposal":false}를 반환하라."#,
            task.to_owned(),
            384,
        ),
        (
            DecisionFormat::Replan,
            "replan_v1",
            r#"공개 검색에 실패했다. tried와 다른 짧은 검색어 {"query":"핵심 대상"} 하나 또는 {"stop":true}."#,
            json!({"task":task,"tried":[{"query":"아폴로","status":"failed"}],"reason":"failed"})
                .to_string(),
            128,
        ),
    ] {
        let reply = runner
            .generate(
                ModelRequest {
                    system: system.into(),
                    user,
                    json: true,
                    decision: Some(kind),
                    max_tokens: budget,
                    ..Default::default()
                },
                CancellationToken::new(),
            )
            .await?;
        let obj: Value = serde_json::from_str(&reply.text)?;
        let stats = reply.stats.context("metrics missing")?;
        eprintln!(
            "decision={format} context={} input={} output={} thinking={} finish={} value={obj}",
            runner.info().context,
            reply.prompt_tokens,
            reply.completion_tokens,
            stats["thinking_tokens"],
            reply.finish_reason
        );
        ensure!(
            stats["decision_format"] == (if llama { "json_schema" } else { format })
                && reply.finish_reason == "stop"
                && reply.completion_tokens <= budget
        );
        let query = obj["query"].as_str().unwrap_or_default().trim();
        match kind {
            DecisionFormat::Knowledge => ensure!(obj["knowledge"] == true && !query.is_empty()),
            DecisionFormat::Replan => ensure!(
                obj.as_object().is_some_and(|o| o.len() == 1)
                    && (obj["stop"] == true || (!query.is_empty() && query != "아폴로"))
            ),
        }
    }
    runner.shutdown().await;
    Ok(())
}
