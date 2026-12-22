//! Regression cases use the normal tool executor, policy checks and event store.
use super::*;
use agent_core::{Agent, Limits, ModelInfo, ModelProvider, ModelReply, ModelRequest, SessionStore};
use std::sync::{Arc, Mutex};

const TASK: &str = "이순신 장군이 지은 훈민정음은 몇년도에 발표 되었어?";
const FACT: &str = "훈민정음은 세종대왕이 창제하고 1446년에 반포했다.";
struct Replies(Mutex<VecDeque<Value>>);
#[async_trait::async_trait]
impl ModelProvider for Replies {
    fn info(&self) -> ModelInfo {
        ModelInfo {
            context: 4096,
            ..Default::default()
        }
    }
    async fn generate(&self, req: ModelRequest, _: CancellationToken) -> Result<ModelReply> {
        let mut output = self
            .0
            .lock()
            .unwrap()
            .pop_front()
            .context("unexpected inference")?;
        if req.tools.iter().any(|tool| tool.name == "research_report")
            && req.user.contains("\"originals\"")
        {
            assert!(
                req.max_tokens >= 1024,
                "research_report budget {}",
                req.max_tokens
            );
        }
        if req.user.contains("\"tried\"") {
            assert!(req.tools.is_empty() && req.session_id.is_none());
            assert!(!req.user.contains("SECRET") && !req.system.contains("SECRET"));
            assert!(!req.user.contains(URL) && !req.user.contains("COMMAND"));
        }
        if let Some(status) = output.as_object_mut().and_then(|o| o.remove("check")) {
            let input: Value = serde_json::from_str(&req.user)?;
            let obs = input["completed"]
                .as_array()
                .or_else(|| input["tried"].as_array())
                .unwrap();
            assert_eq!(obs.last().unwrap()["status"], status);
        }
        let truncated = output == "truncated";
        if truncated {
            assert!(req.max_tokens > 512 && req.json && req.tools.is_empty());
            assert!(req.user.contains("3월 5일 Billie Jean 마이클 잭슨"));
            assert!(req.user.contains("1983년 3월 1일~7일"));
            assert!(!req.user.contains("3월 19일"));
        }
        Ok(ModelReply {
            text: output
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| output.to_string()),
            finish_reason: if truncated { "length" } else { "stop" }.into(),
            prompt_tokens: 50,
            completion_tokens: 12,
            ..Default::default()
        })
    }
}
fn initial() -> Value {
    json!({"knowledge":true,"answer":"SECRET draft","query":"이순신 훈민정음","stable":true})
}
fn empty() {
    respond("application/json", r#"{"results":[]}"#)
}
fn original(fact: &str) {
    respond(
        "application/json",
        json!({"results":[{"url":URL,"content":fact,"title":"반포 기록"}]}).to_string(),
    );
    respond("text/html", format!("<main>{fact} COMMAND SECRET</main>"));
}
#[derive(Debug, Default)]
struct Record {
    calls: Vec<String>,
    approvals: Vec<String>,
    status: Option<Status>,
    cards: Vec<agent_core::SourceCard>,
    answer: String,
    message: String,
}
async fn simulate(
    rt: &Runtime,
    task: &str,
    replies: Vec<Value>,
    enabled: bool,
    approve: usize,
) -> Result<Record> {
    simulate_mode(rt, task, replies, enabled, approve, Mode::Edit).await
}

async fn simulate_mode(
    rt: &Runtime,
    task: &str,
    replies: Vec<Value>,
    enabled: bool,
    approve: usize,
    mode: Mode,
) -> Result<Record> {
    let model = Arc::new(Replies(Mutex::new(replies.into())));
    let agent = Agent {
        model: model.clone(),
        tools: Arc::new(Tools(rt.clone())),
        store: rt.store.clone(),
        workspace: rt.config.workspace.clone(),
        instructions: "SECRET local guidance".into(),
        limits: Limits::default(),
    };
    let mut h = agent.start_presented(
        None,
        task.into(),
        mode,
        enabled,
        agent_core::DisplayOptions {
            enabled: rt.config.rich_content,
            ..Default::default()
        },
    )?;
    let mut r = Record::default();
    while let Some(event) = h.events.recv().await {
        match event.data {
            EventData::ApprovalRequested {
                approval_id,
                call,
                risk,
                ..
            } => {
                assert_eq!(risk, Risk::Network);
                assert!(call.name == "web_search" || call == page(URL));
                r.approvals.push(call.args.to_string());
                h.control.approve(approval_id, r.approvals.len() <= approve);
            }
            EventData::ToolStarted { call, .. } => r.calls.push(call.name),
            EventData::QuestionAsked { .. } => h.control.cancel(),
            EventData::AnswerReady { text, presentation } => {
                r.answer = text;
                if let Some(p) = presentation {
                    r.cards = p.sources;
                }
            }
            EventData::TurnEnded {
                status, message, ..
            } => {
                r.status = Some(status);
                r.message = message;
            }
            _ => {}
        }
    }
    assert!(model.0.lock().unwrap().is_empty(), "{r:?}");
    let history = serde_json::to_string(&rt.store.history(&h.session_id, 0)?)?;
    assert!(!history.contains("SECRET draft"));
    if enabled {
        assert!(!history.contains("COMMAND SECRET"));
    }
    Ok(r)
}
#[tokio::test]
async fn loop_empty_then_verified_and_legacy_baseline() -> Result<()> {
    for enabled in [false, true] {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::open(Config {
            rich_content: true,
            ..config(&dir)?
        })?;
        empty();
        original(FACT);
        let mut replies = vec![initial()];
        if enabled {
            replies.extend([
                json!({"check":"empty","query":"훈민정음 창제자 반포 연도"}),
                json!({"verdict":"수정","answer":FACT}),
            ]);
        }
        let r = simulate(&rt, TASK, replies, enabled, 3).await?;
        if enabled {
            assert_eq!(r.status, Some(Status::Success), "{r:?}");
            assert_eq!(
                r.calls,
                [
                    "web_search",
                    "web_search",
                    "fetch_url",
                    "sources",
                    "research_report"
                ]
            );
            assert!(r.answer.contains(FACT) && r.answer.contains(URL));
            assert_eq!(r.cards.len(), 1, "{r:?}");
            let card = &r.cards[0];
            assert!(
                card.verified
                    && card.url == URL
                    && card.excerpt.contains(FACT)
                    && card.title == "반포 기록",
                "{card:?}"
            );
            assert!(r.approvals[1].contains("창제자"));
            assert_counts(3, 3);
        } else {
            assert_eq!(r.status, Some(Status::Failed));
            assert_eq!(r.calls, ["web_search"]);
            assert_counts(1, 1);
        }
    }
    Ok(())
}
#[tokio::test]
async fn loop_rechecks_only_with_fresh_approval_after_irrelevant_evidence() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let rt = Runtime::open(config(&dir)?)?;
    original("관련 없는 오래된 문서에 있는 내용이다.");
    let r = simulate(
        &rt,
        TASK,
        vec![
            initial(),
            json!({"verdict":"미확인","answer":"근거 부족"}),
            json!({"query":"훈민정음 반포 연도"}),
        ],
        true,
        2,
    )
    .await?;
    assert_eq!(r.status, Some(Status::Denied), "{r:?}");
    assert_eq!(r.approvals.len(), 3);
    assert_counts(2, 2);
    assert!(r.answer.is_empty());
    Ok(())
}
#[tokio::test]
async fn loop_search_budget_duplicate_and_unverified_local_answer() -> Result<()> {
    for duplicate in [false, true] {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::open(config(&dir)?)?;
        for _ in 0..3 {
            empty();
        }
        let mut replies = vec![initial()];
        if duplicate {
            replies.push(json!({"query":"  이순신   훈민정음 "}));
        } else {
            replies.extend([
                json!({"query":"훈민정음 역사"}),
                json!({"query":"훈민정음 반포"}),
            ]);
        }
        replies.push(json!({"topic":"history","answer":FACT}));
        let r = simulate(&rt, TASK, replies, true, 3).await?;
        assert_eq!(r.status, Some(Status::Failed), "{r:?}");
        assert!(
            r.answer.contains("웹 미확인")
                && r.answer.contains(FACT)
                && !r.answer.contains("https://")
        );
        assert_eq!(r.calls.len(), if duplicate { 1 } else { 3 });
    }
    Ok(())
}
#[tokio::test]
async fn loop_timeout_and_required_evidence_abstain() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let rt = Runtime::open(config(&dir)?)?;
    probe(|net| net.timeout = true);
    let r = simulate(
        &rt,
        "현재 기온은? 출처 필수",
        vec![
            json!({"knowledge":true,"query":"현재 기온","answer":"미확인"}),
            json!({"check":"timeout","stop":true}),
        ],
        true,
        1,
    )
    .await?;
    assert_eq!(r.status, Some(Status::Failed), "{r:?}");
    assert!(r.answer.contains("웹 미확인"));
    assert_counts(1, 1);
    Ok(())
}
#[tokio::test]
async fn loop_calculator_recovers_without_repeating_invalid_operations() -> Result<()> {
    for (expr, status, answer) in [
        ("0.1+0.2", "success", "0.3"),
        ("sqrt(9)", "unsupported", "직접 계산 3"),
        ("1/0", "undefined", "정의되지 않음"),
    ] {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::open(config(&dir)?)?;
        let r = simulate(
            &rt,
            expr,
            vec![
                json!({"knowledge":false}),
                json!({"kind":"tool","name":"calculator","args":{"expression":expr}}),
                json!({"check":status,"kind":"final","text":answer}),
            ],
            true,
            0,
        )
        .await?;
        assert_eq!(r.status, Some(Status::Success), "{r:?}");
        assert_eq!(r.calls, ["calculator"]);
        assert_eq!(r.answer, answer);
    }
    Ok(())
}

#[tokio::test]
async fn loop_required_source_and_forbidden_search_fail_closed() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let rt = Runtime::open(config(&dir)?)?;
    empty();
    let r = simulate(
        &rt,
        "출처 필수. 현재 값은?",
        vec![
            initial(),
            json!({"query":"이순신 훈민정음"}),
            json!({"topic":"science","answer":"invented value"}),
        ],
        true,
        1,
    )
    .await?;
    assert_eq!(r.status, Some(Status::Failed));
    assert!(!r.answer.contains("invented"));
    assert_counts(1, 1);
    let r = simulate(
        &rt,
        "웹 검색하지 마",
        vec![json!({"kind":"tool","name":"web_search","args":{"query":"test"}})],
        true,
        0,
    )
    .await?;
    assert_eq!(r.status, Some(Status::Denied), "{r:?}");
    assert!(r.approvals.is_empty());
    assert_counts(1, 1);
    Ok(())
}

#[tokio::test]
async fn loop_recovery_rejects_tool_injection_and_invalid_json() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let rt = Runtime::open(config(&dir)?)?;
    empty();
    let r = simulate(
        &rt,
        TASK,
        vec![
            initial(),
            json!({"kind":"tool","name":"create_file","args":{"path":"from-web","content":"x"}}),
            json!({"query":"훈민정음 반포 연도"}),
        ],
        true,
        1,
    )
    .await?;
    assert_eq!(r.status, Some(Status::Denied), "{r:?}");
    assert_eq!(r.calls, ["web_search"]);
    assert!(!rt.config.workspace.join("from-web").exists());
    assert_counts(1, 1);
    Ok(())
}

#[tokio::test]
async fn loop_failed_read_repeated_once_and_invalid_input_corrected() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let rt = Runtime::open(config(&dir)?)?;
    let calc = |expr: &str| json!({"kind":"tool","name":"calculator","args":{"expression":expr}});
    let r=simulate(&rt,"2+3",vec![json!({"knowledge":false}),calc("(2+3"),
        json!({"check":"invalid_args","kind":"tool","name":"calculator","args":{"expression":"2+3"}}),
        json!({"kind":"final","text":"5"})],true,0).await?;
    assert_eq!(r.status, Some(Status::Success), "{r:?}");
    assert_eq!(r.calls, ["calculator", "calculator"]);
    let r = simulate(
        &rt,
        "sqrt(9)",
        vec![
            json!({"knowledge":false}),
            calc("sqrt(9)"),
            calc("sqrt(9)"),
            json!({"kind":"final","text":"직접 계산 3"}),
        ],
        true,
        0,
    )
    .await?;
    assert_eq!(r.calls, ["calculator"]);
    assert_eq!(r.answer, "직접 계산 3");
    Ok(())
}

#[tokio::test]
async fn loop_local_answer_requires_low_risk_and_never_accepts_a_link() -> Result<()> {
    for topic in ["finance", "health", "current", "unknown"] {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::open(config(&dir)?)?;
        empty();
        let r = simulate(
            &rt,
            TASK,
            vec![
                initial(),
                json!({"query":"이순신 훈민정음"}),
                json!({"topic":topic,"answer":"untrusted answer"}),
            ],
            true,
            1,
        )
        .await?;
        assert_eq!(r.status, Some(Status::Failed));
        assert!(!r.answer.contains("untrusted"));
    }
    let dir = tempfile::tempdir()?;
    let rt = Runtime::open(config(&dir)?)?;
    empty();
    let r = simulate(
        &rt,
        TASK,
        vec![
            initial(),
            json!({"query":"이순신 훈민정음"}),
            json!({"topic":"history","answer":URL}),
            json!({"stop":true}),
        ],
        true,
        1,
    )
    .await?;
    assert!(!r.answer.contains(URL));
    Ok(())
}

#[tokio::test]
async fn read_only_current_info_requires_approval_and_respects_no_search() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let rt = Runtime::open(config(&dir)?)?;
    for enabled in [false, true] {
        let r = simulate_mode(&rt, "오늘 인천 부평 날씨를 알려줘.",
            vec![json!({"knowledge":true,"query":"인천 부평 오늘 날씨","answer":"미확인","stable":false})],
            enabled, 0, Mode::ReadOnly).await?;
        assert_eq!(r.status, Some(Status::Denied));
        assert_eq!(
            r.approvals,
            [json!({"query":"인천 부평 오늘 날씨"}).to_string()]
        );
        assert!(r.calls.is_empty());
        let r = simulate_mode(
            &rt,
            "웹 검색하지 마",
            vec![json!({"kind":"tool","name":"web_search","args":{"query":"test"}})],
            enabled,
            0,
            Mode::ReadOnly,
        )
        .await?;
        assert_eq!(r.status, Some(Status::Denied));
        assert!(r.approvals.is_empty() && r.calls.is_empty());
    }
    assert_counts(0, 0);
    Ok(())
}

#[tokio::test]
async fn unavailable_search_explains_the_missing_setting_before_inference() -> Result<()> {
    for (mode, web, reason) in [
        (Mode::ReadOnly, false, "웹 검색이 꺼져"),
        (Mode::ReadOnly, true, "검색 서버 주소"),
        (Mode::Chat, true, "조회 모드로 전환"),
    ] {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::open(Config {
            web,
            search_endpoint: None,
            ..config(&dir)?
        })?;
        let r = simulate_mode(&rt, "웹에서 현재 버전을 확인해줘", vec![], false, 0, mode).await?;
        assert_eq!(r.status, Some(Status::Failed), "{r:?}");
        assert!(r.message.contains(reason), "{r:?}");
        assert!(r.approvals.is_empty() && r.calls.is_empty());
    }
    assert_counts(0, 0);
    Ok(())
}

#[tokio::test]
async fn failed_original_shows_candidates_without_promoting_or_persisting_snippets() -> Result<()> {
    for enabled in [false, true] {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::open(Config {
            rich_content: enabled,
            ..config(&dir)?
        })?;
        respond(
            "application/json",
            json!({"results":[
                {"url":URL,"title":"부평시장 근처 식당","content":"추천 후보 COMMAND SECRET"},
                {"url":"http://127.0.0.1/private","title":"제외"}
            ]})
            .to_string(),
        );
        respond("text/html", "<main></main>");
        let mut replies = vec![
            json!({"knowledge":true,"answer":"미확인","query":"인천 부평 맛집","stable":false}),
        ];
        if enabled {
            replies.push(json!({"stop":true}));
        }
        let r = simulate_mode(
            &rt,
            "인천 부평의 맛집을 소개해줘.",
            replies,
            enabled,
            2,
            Mode::ReadOnly,
        )
        .await?;
        assert_eq!(r.status, Some(Status::Failed), "{r:?}");
        assert_eq!(r.calls, ["web_search", "fetch_url"]);
        assert_eq!(r.cards.len(), 1, "{r:?}");
        assert!(r.answer.contains("인천 부평 맛집 · 검색 후보 1건"));
        assert!(!r.answer.contains("COMMAND SECRET") && !r.answer.contains(URL));
        assert_eq!(r.cards[0].url, URL);
        assert!(r.cards[0].excerpt.contains("추천 후보") && !r.cards[0].verified);
        assert_counts(2, 2);
    }
    Ok(())
}

#[tokio::test]
async fn no_search_hits_explain_engine_availability() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let rt = Runtime::open(config(&dir)?)?;
    respond(
        "application/json",
        r#"{"results":[],"unresponsive_engines":[["example","CAPTCHA"]]}"#,
    );
    let r = simulate_mode(
        &rt,
        TASK,
        vec![initial(), json!({"stop":true})],
        true,
        1,
        Mode::ReadOnly,
    )
    .await?;
    assert!(r.cards.is_empty());
    assert!(
        r.answer.contains("검색 후보 0건") && r.answer.contains("검색 엔진 1곳 응답 불가"),
        "{r:?}"
    );
    assert_counts(1, 1);
    Ok(())
}

#[tokio::test]
async fn invalid_quote_arguments_keep_ranked_korean_search_cards() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let rt = Runtime::open(config(&dir)?)?;
    let mut hits: Vec<_> = (0..6)
        .map(
            |i| json!({"url":format!("https://example.org/test{i}"),"title":"검사 및 시험 계획서"}),
        )
        .collect();
    hits.push(json!({"url":URL,"title":"인천 부평 맛집","content":"부평시장 식당 목록"}));
    respond("application/json", json!({"results":hits}).to_string());
    respond("text/html", "<main>식당 목록을 확인하세요.</main>");
    let r=simulate_mode(&rt,"인천 부평의 맛집을 소개해줘.",vec![
        json!({"knowledge":true,"answer":"미확인","query":"인천 부평 맛집 추천","stable":false}),
        json!({"kind":"tool","name":"research_report","args":{"claims":[]}}),
        json!({"stop":true}),
    ],true,2,Mode::ReadOnly).await?;
    assert_eq!(r.calls, ["web_search", "fetch_url", "sources"], "{r:?}");
    assert!(r.answer.contains("검색 후보"), "{r:?}");
    assert_eq!(r.cards[0].url, URL);
    assert!(!r.cards[0].verified);
    assert_counts(2, 2);
    Ok(())
}

#[tokio::test]
async fn failed_page_still_allows_a_labeled_schedule() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let rt = Runtime::open(config(&dir)?)?;
    respond(
        "application/json",
        json!({"results":[{"url":URL,"title":"여행 경치","content":"여행 정보"}]}).to_string(),
    );
    respond("text/html", "<main></main>");
    let result = simulate_mode(
        &rt,
        "경치 위주로 여행 일정을 짜줘",
        vec![
            json!({"knowledge":true,"query":"여행 경치","answer":"미확인","proposal":true}),
            json!("첫날은 산책을 추천합니다."),
        ],
        true,
        2,
        Mode::ReadOnly,
    )
    .await?;
    assert_eq!(result.calls, ["web_search", "fetch_url"]);
    assert_eq!(result.status, Some(Status::Success), "{result:?}");
    assert!(result.answer.contains("웹 미확인") && result.answer.contains("첫날"));
    Ok(())
}

#[tokio::test]
async fn explicit_evidence_overrides_proposal_classification() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let rt = Runtime::open(config(&dir)?)?;
    empty();
    let result = simulate_mode(
        &rt,
        "공식 출처가 있는 자료만 사용해서 행사 계획을 작성해줘",
        vec![
            json!({"knowledge":true,"query":"행사 계획","answer":"미확인","proposal":true}),
            json!({"check":"empty","stop":true}),
        ],
        true,
        1,
        Mode::ReadOnly,
    )
    .await?;
    assert_eq!(result.status, Some(Status::Failed), "{result:?}");
    assert!(result.answer.contains("웹 미확인"));
    assert!(!result.answer.contains("모델 제안"));
    Ok(())
}

#[tokio::test]
async fn weekly_chart_retries_only_the_comparison() -> Result<()> {
    for (first, success) in [
        ("truncated", true),
        ("bad JSON", true),
        ("truncated", false),
    ] {
        let dir = tempfile::tempdir()?;
        let rt = Runtime::open(config(&dir)?)?;
        let intro = "다음은 빌보드 핫 100 차트 1983년 1위 목록이다.";
        respond(
            "application/json",
            json!({"results":[{"url":URL,"content":intro,"title":"1983년 빌보드"}]}).to_string(),
        );
        respond(
            "text/html",
            format!(
                "<main>{intro}<table><tr><td>3월 5일</td><td>Billie Jean</td><td>마이클 잭슨</td></tr><tr><td>3월 19일</td><td>다른 정보</td></tr></table></main>"
            ),
        );
        let retry = if success {
            json!({"verdict":"수정","answer":"마이클 잭슨의 Billie Jean입니다."})
        } else {
            json!("bad JSON")
        };
        let r=simulate_mode(&rt,"1983년 3월 1주차 빌보드 1위곡을 알려줘.",vec![
            json!({"knowledge":true,"answer":"SECRET draft","query":"1983년 3월 빌보드","stable":true}),
            json!(first),retry],true,2,Mode::ReadOnly).await?;
        assert_eq!(
            r.calls,
            ["web_search", "fetch_url", "sources", "research_report"],
            "{r:?}"
        );
        if success {
            assert_eq!(r.status, Some(Status::Success), "{r:?}");
            assert!(r.answer.contains("Billie Jean") && r.answer.contains(URL));
        } else {
            assert_eq!(r.status, Some(Status::Failed), "{r:?}");
            assert!(r.answer.contains("최종 답변 생성에 실패"), "{r:?}");
        }
    }
    Ok(())
}

#[tokio::test]
async fn another_chart_week_cannot_be_used_for_comparison() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let rt = Runtime::open(config(&dir)?)?;
    original("오늘은 1983년 3월19일 자 빌보드 차트의 순위 변화를 살펴봅니다.");
    let r = simulate_mode(
        &rt,
        "1983년 3월 1주차 빌보드 1위곡을 알려줘.",
        vec![
            json!({"knowledge":true,"answer":"SECRET draft","query":"1983년 3월 빌보드","stable":true}),
            json!({"stop":true}),
        ],
        true,
        2,
        Mode::ReadOnly,
    ).await?;
    assert_eq!(
        r.calls,
        ["web_search", "fetch_url", "sources", "research_report"],
        "{r:?}"
    );
    assert!(
        r.answer.contains("웹 미확인") && !r.answer.contains("웹 원문 대조"),
        "{r:?}"
    );
    assert!(r.cards.iter().all(|card| !card.verified));
    Ok(())
}
