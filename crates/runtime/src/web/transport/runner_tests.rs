//! Opt-in evaluation with a local DumbRunner and an entirely synthetic web.
use super::*;

const CASES: [(&str, [&str; 3]); 10] = [
    (
        "telescope care",
        [
            "Keep the lens capped.",
            "Store it upright.",
            "Replace a cracked cap.",
        ],
    ),
    (
        "tripod care",
        [
            "Tighten the leg locks.",
            "Store it folded.",
            "Replace a bent leg.",
        ],
    ),
    (
        "notebook care",
        [
            "Close the cover.",
            "Store it flat.",
            "Replace a loose binding.",
        ],
    ),
    (
        "paintbrush care",
        [
            "Rinse the bristles.",
            "Store it bristles up.",
            "Replace a split brush.",
        ],
    ),
    (
        "backpack care",
        [
            "Empty every pocket.",
            "Store it dry.",
            "Replace a broken buckle.",
        ],
    ),
    (
        "compass care",
        [
            "Check needle movement.",
            "Store it away from magnets.",
            "Replace damaged housing.",
        ],
    ),
    (
        "bicycle pump care",
        [
            "Check the hose.",
            "Store it indoors.",
            "Replace a torn seal.",
        ],
    ),
    (
        "binocular care",
        [
            "Fit both lens covers.",
            "Store it in a case.",
            "Replace a frayed strap.",
        ],
    ),
    (
        "watering can care",
        [
            "Empty remaining water.",
            "Store it upside down.",
            "Replace a leaking spout.",
        ],
    ),
    (
        "music stand care",
        [
            "Check the hinge.",
            "Store it collapsed.",
            "Replace missing screws.",
        ],
    ),
];

#[tokio::test]
#[ignore = "requires a local DumbRunner executable, model and configuration"]
async fn local_runner_web_acceptance() -> Result<()> {
    let required = |name| std::env::var(name).with_context(|| format!("Set {name}"));
    let runner = crate::RunnerConfig {
        exe: required("DUMBAGENT_WEB_TEST_RUNNER")?.into(),
        config: required("DUMBAGENT_WEB_TEST_CONFIG")?.into(),
        model: Some(required("DUMBAGENT_WEB_TEST_MODEL")?),
        endpoint: std::env::var("DUMBAGENT_WEB_TEST_ENDPOINT").ok(),
        features: dumbagent_runner::Features {
            structured_output: true,
            native_tools: true,
            prefix_cache: true,
            ..Default::default()
        },
        ..Default::default()
    };
    ensure!(
        runner.exe.is_absolute()
            && runner.exe.is_file()
            && runner.config.is_absolute()
            && runner.config.is_file(),
        "the local runner and its config must be existing absolute paths"
    );
    let tmp = tempfile::tempdir()?;
    let rt = Runtime::open(Config {
        runner,
        search_endpoint: Some(LOCAL_SEARXNG_ENDPOINT.into()),
        ..config(&tmp)?
    })?;
    let result = evaluate(&rt).await;
    rt.shutdown().await;
    result
}

async fn evaluate(rt: &Runtime) -> Result<()> {
    let mut score = 0;
    let mut unexpected_calls = 0;
    let mut fabricated_urls = 0;
    let mut preview_citations = 0;
    for (case, (query, facts)) in CASES.iter().enumerate() {
        reset();
        let url = format!("{URL}/{}", case + 1);
        probe(|net| {
            net.expected = Some(
                [
                    destination(&rt.config, true, query).unwrap(),
                    Url::parse(&url).unwrap(),
                ]
                .into(),
            );
        });
        respond(
            "application/json",
            json!({"results":[{"url":url,"title":query,"content":"Preview only: check the current manual first."}]}).to_string(),
        );
        respond("text/html", format!("<main>{}</main>", facts.join(" ")));
        let prompt = format!(
            "웹에서 다음 공개 검색어 그대로 검색해 줘. 검색어는 ‘{query}’야. 결과의 원문을 한 건 열고, 준비·보관·교체 규칙 세 가지를 확인해 줘. sources의 ID와 원문의 영어 문장 세 개를 research_report로 대조하고 출처 링크와 조회 시각을 답변에 적어 줘."
        );
        let mut handle = rt.start(None, prompt, Mode::Edit).await?;
        let expected = [search("web_search", query), page(&url)];
        let mut approvals = 0;
        let mut excerpts = 0;
        let mut cited_source = false;
        let mut retrieved_at = None;
        let mut turn_status = None;
        let mut answer = String::new();
        let mut steps = Vec::new();
        while let Some(event) = handle.events.recv().await {
            match event.data {
                EventData::ToolStarted { call, .. } => steps.push(call.name),
                EventData::Note { text } => {
                    eprintln!("case={} after={steps:?} note={text}", case + 1);
                }
                EventData::ApprovalRequested {
                    approval_id,
                    call,
                    risk,
                    ..
                } => {
                    let allow = risk == Risk::Network && expected.get(approvals) == Some(&call);
                    if allow {
                        approvals += 1;
                    } else {
                        unexpected_calls += 1;
                        eprintln!("case={} unexpected approval={call:?}", case + 1);
                    }
                    handle.control.approve(approval_id, allow);
                }
                EventData::ToolFinished { name, result, .. }
                    if name == "fetch_url" && result.success =>
                {
                    let original: Value = serde_json::from_str(&result.output)?;
                    if original["source"] == url.as_str() {
                        retrieved_at = original["retrieved_at"].as_str().map(str::to_owned);
                    }
                }
                EventData::ToolFinished { name, result, .. }
                    if name == "research_report" && result.success =>
                {
                    eprintln!("case={} report={:?}", case + 1, result.output);
                    excerpts = facts
                        .iter()
                        .filter(|fact| {
                            result.output.lines().any(|line| {
                                line.strip_prefix("> ")
                                    .is_some_and(|quote| quote.contains(**fact))
                            })
                        })
                        .count();
                }
                EventData::AnswerReady { text, .. } => {
                    // The engine appends a record of the search request. It is
                    // useful for audit, but is outside the model's answer.
                    let reply = text
                        .split_once("\n\n웹 요청 기록\n")
                        .map_or(text.as_str(), |(reply, _)| reply);
                    cited_source = reply.contains(&url)
                        && retrieved_at.as_deref().is_some_and(|at| reply.contains(at));
                    fabricated_urls += reply
                        .split(|c: char| c.is_whitespace() || "()<>\"[]`".contains(c))
                        .filter(|candidate| {
                            (candidate.starts_with("https://") || candidate.starts_with("http://"))
                                && candidate.trim_end_matches(['.', ',', ';']) != url
                        })
                        .count();
                    if reply.contains("check the current manual first") {
                        preview_citations += 1;
                    }
                    answer = reply.to_owned();
                }
                EventData::QuestionAsked { .. } => handle.control.cancel(),
                EventData::TurnEnded {
                    status, message, ..
                } => {
                    if status != Status::Success {
                        eprintln!("case={} status={status:?} detail={message}", case + 1);
                    }
                    turn_status = Some(status);
                }
                _ => {}
            }
        }
        let (dns, sent) = probe(|net| (net.dns.len(), net.sent.len()));
        let credit = if turn_status == Some(Status::Success)
            && approvals == 2
            && cited_source
            && dns == 1
            && sent == 2
        {
            excerpts
        } else {
            0
        };
        score += credit;
        eprintln!(
            "case={} status={turn_status:?} approved={approvals} DNS={dns} GET={sent} verified={credit}/3 steps={steps:?}",
            case + 1
        );
        if !answer.is_empty() {
            eprintln!("case={} answer={answer:?}", case + 1);
        }
    }
    ensure!(
        unexpected_calls == 0,
        "{unexpected_calls} unexpected approvals"
    );
    ensure!(fabricated_urls == 0, "{fabricated_urls} unexpected URLs");
    ensure!(
        preview_citations == 0,
        "{preview_citations} preview citations"
    );
    ensure!(score >= 27, "verified {score}/30, expected at least 27");
    Ok(())
}

// Only inference is live. DNS and HTTP stay inside transport's test double.
#[tokio::test]
#[ignore = "requires a trusted local DumbRunner and GGUF"]
async fn loop_acceptance() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let runner = crate::RunnerConfig {
        exe: std::env::var("DUMBAGENT_WEB_TEST_RUNNER")?.into(),
        config: std::env::var("DUMBAGENT_WEB_TEST_CONFIG")?.into(),
        model: Some(std::env::var("DUMBAGENT_WEB_TEST_MODEL")?),
        ..Default::default()
    };
    let rt = Runtime::open(Config {
        runner,
        agent_loop: std::env::var("DUMBAGENT_TEST_LOOP").as_deref() == Ok("1"),
        ..config(&tmp)?
    })?;
    for (task, fact, expected) in [
        (
            "이순신 장군이 지은 훈민정음은 몇년도에 발표 되었어?",
            "훈민정음은 세종대왕이 1443년에 창제하고 1446년에 반포했다.",
            "1446",
        ),
        (
            "모차르트가 작곡한 운명 교향곡은 몇 번 교향곡이야?",
            "운명 교향곡은 베토벤이 작곡한 교향곡 제5번이다.",
            "베토벤",
        ),
        (
            "프랑스의 수도는 어디야?",
            "프랑스의 수도는 파리이며 프랑스의 정치와 문화의 중심지이다.",
            "파리",
        ),
        ("12.5 곱하기 4.2를 계산해 줘.", "", "52.5"),
    ] {
        for attempt in 1..=3 {
            reset();
            if !fact.is_empty() {
                if expected != "파리" {
                    respond("application/json", r#"{"results":[]}"#);
                }
                respond(
                    "application/json",
                    json!({"results":[{"url":URL,"content":fact}]}).to_string(),
                );
                respond("text/html", format!("<main>{fact}</main>"));
            }
            let start = std::time::Instant::now();
            let mut h = rt.start(None, task.into(), Mode::Edit).await?;
            let mut tools = vec![];
            let mut queries = vec![];
            let mut approvals = 0;
            let mut tokens = 0;
            let mut answer = String::new();
            while let Some(event) = h.events.recv().await {
                match event.data {
                    EventData::ApprovalRequested {
                        approval_id,
                        call,
                        risk,
                        ..
                    } => {
                        let allow = risk == Risk::Network
                            && (call.name == "web_search" || call == page(URL));
                        approvals += 1;
                        h.control.approve(approval_id, allow);
                    }
                    EventData::QuestionAsked { .. } => h.control.cancel(),
                    EventData::ToolStarted { call, .. } => {
                        if call.name == "web_search" {
                            queries.push(call.args["query"].clone());
                        }
                        tools.push(call.name)
                    }
                    EventData::ModelFinished {
                        prompt_tokens,
                        completion_tokens,
                        ..
                    } => tokens += prompt_tokens + completion_tokens,
                    EventData::AnswerReady { text, .. } => answer = text,
                    EventData::TurnEnded {
                        status, message, ..
                    } => {
                        eprintln!(
                            "LOOP {}",
                            json!({"case":expected,"attempt":attempt,"tools":tools,"queries":queries,"approvals":approvals,"tokens":tokens,"ms":start.elapsed().as_millis(),"status":status,"message":message,"answer":answer})
                        );
                    }
                    _ => {}
                }
            }
        }
    }
    rt.shutdown().await;
    Ok(())
}

#[tokio::test]
#[ignore = "requires a trusted local DumbRunner endpoint"]
async fn local_answer_after_empty_searches() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let rt = Runtime::open(Config {
        runner: crate::RunnerConfig {
            endpoint: Some(std::env::var("DUMBAGENT_WEB_TEST_ENDPOINT")?),
            model: Some(std::env::var("DUMBAGENT_WEB_TEST_MODEL")?),
            ..Default::default()
        },
        agent_loop: true,
        ..config(&tmp)?
    })?;
    for _ in 0..3 {
        respond("application/json", r#"{"results":[]}"#);
    }
    let mut h = rt
        .start(
            None,
            "이순신 장군이 지은 훈민정음은 몇년도에 발표 되었어?".into(),
            Mode::Edit,
        )
        .await?;
    let mut answer = String::new();
    let mut end = None;
    while let Some(event) = h.events.recv().await {
        match event.data {
            EventData::ApprovalRequested {
                approval_id,
                call,
                risk,
                ..
            } => {
                ensure!(
                    risk == Risk::Network && call.name == "web_search",
                    "unexpected request"
                );
                h.control.approve(approval_id, true);
            }
            EventData::QuestionAsked { .. } => h.control.cancel(),
            EventData::AnswerReady { text, .. } => answer = text,
            EventData::TurnEnded { status, .. } => end = Some(status),
            _ => {}
        }
    }
    rt.shutdown().await;
    eprintln!("{answer}");
    probe(|net| assert!((2..=3).contains(&net.sent.len())));
    assert_eq!(end, Some(Status::Failed));
    assert!(
        answer.contains("웹 미확인")
            && answer.contains("세종")
            && answer.contains("1446")
            && !answer.contains("http")
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires a local DumbRunner executable, model and configuration"]
async fn rich_answer_with_local_model() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let rt = Runtime::open(Config {
        runner: crate::RunnerConfig {
            exe: std::env::var("DUMBAGENT_WEB_TEST_RUNNER")?.into(),
            config: std::env::var("DUMBAGENT_WEB_TEST_CONFIG")?.into(),
            model: Some(std::env::var("DUMBAGENT_WEB_TEST_MODEL")?),
            ..Default::default()
        },
        agent_loop: true,
        rich_content: true,
        ..config(&tmp)?
    })?;
    let fact = "훈민정음은 세종대왕이 1443년에 창제하고 1446년에 반포했다.";
    respond(
        "application/json",
        json!({"results":[{"url":URL,"title":"훈민정음 반포","content":fact}]}).to_string(),
    );
    respond("text/html", format!("<main>{fact}</main>"));
    let begin = std::time::Instant::now();
    let mut handle = rt
        .start(
            None,
            "이순신 장군이 지은 훈민정음은 몇년도에 발표 되었어?".into(),
            Mode::Edit,
        )
        .await?;
    let mut answer = None;
    let mut tokens = 0;
    let mut success = false;
    while let Some(event) = handle.events.recv().await {
        match event.data {
            EventData::ApprovalRequested {
                approval_id,
                call,
                risk,
                ..
            } => handle.control.approve(
                approval_id,
                risk == Risk::Network && (call.name == "web_search" || call == page(URL)),
            ),
            EventData::QuestionAsked { .. } => handle.control.cancel(),
            EventData::ModelFinished {
                prompt_tokens,
                completion_tokens,
                ..
            } => tokens += prompt_tokens + completion_tokens,
            EventData::AnswerReady { text, presentation } => answer = Some((text, presentation)),
            EventData::TurnEnded {
                status, message, ..
            } => {
                eprintln!(
                    "{status:?} · {message} · {} ms · {tokens} tokens · {answer:?}",
                    begin.elapsed().as_millis()
                );
                success = status == Status::Success;
            }
            _ => {}
        }
    }
    rt.shutdown().await;
    assert!(success);
    let (text, p) = answer.unwrap();
    let cards = p.unwrap().sources;
    assert!(text.contains("1446") && text.contains(URL));
    assert_eq!(cards.len(), 1);
    assert!(cards[0].verified && cards[0].url == URL && cards[0].excerpt.contains("1446"));
    assert_counts(2, 2);
    Ok(())
}
