use agent_core::*;
use anyhow::Result;
use async_trait::async_trait;
use dumbagent_store::Store;
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio_util::sync::CancellationToken;

#[derive(Default)]
struct Fake {
    replies: Mutex<VecDeque<ModelReply>>,
    requests: Mutex<Vec<ModelRequest>>,
    calls: AtomicUsize,
    hook: AtomicBool,
    small_context: bool,
    overflow: AtomicBool,
    fail_search: AtomicBool,
    write_timeout: AtomicBool,
}
impl Fake {
    fn push(&self, text: &str, reason: &str) {
        self.replies.lock().unwrap().push_back(ModelReply {
            text: text.into(),
            finish_reason: reason.into(),
            prompt_tokens: 51,
            completion_tokens: 17,
            queue_ms: 0,
            stats: None,
        })
    }
}
#[async_trait]
impl ModelProvider for Fake {
    fn info(&self) -> ModelInfo {
        ModelInfo {
            id: if self.small_context { "small" } else { "test" }.into(),
            context: if self.small_context { 3072 } else { 8192 },
            ..Default::default()
        }
    }
    async fn generate(&self, req: ModelRequest, cancel: CancellationToken) -> Result<ModelReply> {
        self.requests.lock().unwrap().push(req);
        if self.overflow.swap(false, Ordering::SeqCst) {
            anyhow::bail!("context_length_exceeded")
        }
        let next = self.replies.lock().unwrap().pop_front();
        if let Some(reply) = next {
            return Ok(reply);
        }
        cancel.cancelled().await;
        anyhow::bail!("cancelled")
    }
}
#[async_trait]
impl ToolExecutor for Fake {
    fn file_digest(&self, _: &str) -> Option<String> {
        Some("fixed-test-file".into())
    }
    fn specs(&self) -> Vec<ToolSpec> {
        [
            ("search_text", Risk::Read),
            ("apply_patch", Risk::Write),
            ("run_hook", Risk::Process),
            ("desktop_element", Risk::External),
        ]
        .into_iter()
        .map(|(n, risk)| ToolSpec {
            name: n.into(),
            description: "{}".into(),
            risk,
        })
        .collect()
    }
    fn after_success(&self, tool: &str) -> Option<String> {
        (tool == "search_text" && self.hook.load(Ordering::SeqCst)).then(|| "validate".into())
    }
    async fn prepare(&self, call: &ToolCall) -> Result<Prepared> {
        Ok(Prepared {
            call: call.clone(),
            preview: "a -> b".into(),
            state: json!("never-persist"),
        })
    }
    async fn execute(&self, p: Prepared, _: CancellationToken) -> Result<ToolResult> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if p.call.name == "apply_patch" && self.write_timeout.load(Ordering::SeqCst) {
            return Err(std::io::Error::from(std::io::ErrorKind::TimedOut).into());
        }
        if p.call.name == "search_text" && self.fail_search.swap(false, Ordering::SeqCst) {
            let location = match p.call.args["query"].as_str() {
                Some("parse_config") => "parser.rs:213",
                Some("load_table") => "table.rs:127",
                _ => anyhow::bail!("unexpected query"),
            };
            anyhow::bail!("index build failed at {location}")
        }
        if p.call.name == "desktop_element" {
            return Ok(ToolResult::ok("private-selection-8927"));
        }
        Ok(ToolResult::ok("src/config.rs:17 fn parse_config() {}"))
    }
}
fn setup() -> Result<(tempfile::TempDir, Agent, Arc<Fake>)> {
    let dir = tempfile::tempdir()?;
    let fake = Arc::new(Fake::default());
    let agent = Agent {
        model: fake.clone(),
        tools: fake.clone(),
        workspace: dir.path().into(),
        instructions: String::new(),
        store: Arc::new(Store::open(dir.path())?),
        limits: Limits {
            timeout: Duration::from_secs(30),
            ..Default::default()
        },
    };
    Ok((dir, agent, fake))
}
async fn collect(mut handle: AgentHandle) -> Vec<Event> {
    tokio::time::timeout(Duration::from_secs(40), async {
        let mut events = Vec::new();
        while let Some(event) = handle.events.recv().await {
            events.push(event)
        }
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e.data, EventData::TurnEnded { .. }))
                .count(),
            1
        );
        events
    })
    .await
    .unwrap()
}
fn status(events: &[Event]) -> Status {
    if let EventData::TurnEnded { status, .. } = events.last().unwrap().data {
        status
    } else {
        panic!()
    }
}
const SEARCH: &str = r#"{"kind":"tool","name":"search_text","args":{"query":"parse_config"}}"#;

#[tokio::test]
async fn a_zero_time_budget_never_starts_inference_or_tools() -> Result<()> {
    let (_dir, mut a, f) = setup()?;
    a.limits.timeout = Duration::ZERO;
    let events = collect(a.start(None, "시간 제한".into(), Mode::Edit)?).await;
    assert_eq!(status(&events), Status::Limit);
    assert_eq!(f.calls.load(Ordering::SeqCst), 0);
    assert!(f.requests.lock().unwrap().is_empty());
    Ok(())
}
const WRITE: &str =
    r#"{"kind":"tool","name":"apply_patch","args":{"path":"tmp","old":"a","new":"b"}}"#;
const FINAL: &str = r#"{"kind":"final","text":"src/config.rs:17"}"#;

#[tokio::test]
async fn false_test_claim_never_converts_to_success() -> Result<()> {
    let (_d, a, f) = setup()?;
    for _ in 0..2 {
        f.push(r#"{"kind":"final","text":"테스트 통과"}"#, "stop");
    }
    let events = collect(a.start(None, "작업 결과 보고".into(), Mode::Edit)?).await;
    assert_eq!(status(&events), Status::Failed);
    assert!(
        !events
            .iter()
            .any(|e| matches!(&e.data,EventData::AnswerReady{text,..} if text=="테스트 통과"))
    );
    Ok(())
}
#[tokio::test]
async fn legacy_json_events_and_new_fields_are_compatible() -> Result<()> {
    for data in [
        json!({"type":"turn_started","mode":"chat","prompt":"hello"}),
        json!({"type":"turn_ended","status":"success","message":"done"}),
        json!({"type":"model_finished","finish_reason":"stop","elapsed_ms":1,"completion_tokens":2,"prompt_tokens":3}),
    ] {
        let parsed: EventData = serde_json::from_value(data.clone())?;
        let v = serde_json::to_value(parsed)?;
        for (k, value) in data.as_object().unwrap() {
            assert_eq!(&v[k], value);
        }
    }
    Ok(())
}

#[tokio::test]
async fn unsupported_final_gets_one_replan_then_fails() -> Result<()> {
    let (_dir, a, f) = setup()?;
    f.push(FINAL, "stop");
    f.push(FINAL, "stop");
    let events =
        collect(a.start(None, "설정 문제를 고쳐. 테스트까지 확인".into(), Mode::Edit)?).await;
    assert_eq!(status(&events), Status::Failed);
    assert_eq!(f.requests.lock().unwrap().len(), 2);
    assert!(events.iter().any(|e|matches!(&e.data,EventData::TurnEnded{outcome:Some(o),..} if o.state=="unmet" && o.outstanding.len()>=3)));
    assert!(!events.iter().any(
        |e| matches!(&e.data,EventData::AnswerReady{text,..} if text.contains("config.rs:17"))
    ));
    Ok(())
}

#[tokio::test]
async fn steering_invalidates_approval_and_forbids_process() -> Result<()> {
    let (_dir, a, f) = setup()?;
    f.push(WRITE, "stop");
    f.push(
        r#"{"kind":"tool","name":"run_hook","args":{"name":"validate"}}"#,
        "stop",
    );
    let mut h = a.start(None, "고쳐 줘".into(), Mode::Edit)?;
    while let Some(event) = h.events.recv().await {
        if let EventData::ApprovalRequested { approval_id, .. } = event.data {
            h.control.steer("실행하지 마".into());
            h.control.approve(approval_id, true);
            break;
        }
    }
    let events = collect(h).await;
    assert_eq!(status(&events), Status::Denied);
    assert_eq!(f.calls.load(Ordering::SeqCst), 0);
    assert!(events.iter().any(|e|matches!(&e.data,EventData::UserInput{contract:Some(c),..} if c.version==2 && c.no_process)));
    Ok(())
}

#[tokio::test]
async fn literal_chat_keeps_original_prompt_and_real_model_answer() -> Result<()> {
    let (_dir, agent, model) = setup()?;
    let prompt = "산들바람이라고만 답하세요.";
    model.push("다른 답", "stop");
    let events = collect(agent.start(None, prompt.into(), Mode::Chat)?).await;
    assert_eq!(status(&events), Status::Success);
    assert!(matches!(&events[0].data,EventData::TurnStarted{prompt:p,..} if p == prompt));
    let requests = model.requests.lock().unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].user, "산들바람");
    assert!(
        events
            .iter()
            .any(|e| matches!(&e.data,EventData::AnswerReady{text,..} if text == "다른 답"))
    );
    Ok(())
}

#[tokio::test]
async fn reopened_chat_distinguishes_user_facts_from_model_guesses() -> Result<()> {
    let (dir, mut a, f) = setup()?;
    let fact = "이벤트 이름은 SpringFest이고, 시작 시각은 19시입니다.";
    let correction = "시작 시각을 20시로 정정합니다.";
    let question = "이름과 정정한 시작 시각을 알려 주세요.";
    let mut session = None;
    for (prompt, reply) in [(fact, "WinterFest 15시"), (correction, "잘 모르겠습니다.")] {
        f.push(reply, "stop");
        let handle = a.start(session, prompt.into(), Mode::Chat)?;
        session = Some(handle.session_id.clone());
        assert_eq!(status(&collect(handle).await), Status::Success);
    }
    a.store = Arc::new(Store::open(dir.path())?);
    f.overflow.store(true, Ordering::SeqCst);
    f.push("응답", "stop");
    assert_eq!(
        status(&collect(a.start(session, question.into(), Mode::Chat)?).await),
        Status::Success
    );
    let requests = f.requests.lock().unwrap();
    assert_eq!(requests.len(), 4);
    assert_eq!(requests[0].user, fact);
    let full = &requests[2].user;
    let compact = &requests[3].user;
    assert!(full.contains("이전 모델 답변(미검증) \"WinterFest 15시\""));
    assert!(!compact.contains("WinterFest"));
    for input in [full, compact] {
        let first = input.find(fact).unwrap();
        let next = input.find(correction).unwrap();
        assert!(first < next && input.ends_with(question));
        assert_eq!(input.matches("이전 사용자 발언").count(), 2);
    }
    Ok(())
}

#[tokio::test]
async fn hundred_turns_keep_test_policy_and_reject_cross_session_leaks() -> Result<()> {
    let (dir, mut a, f) = setup()?;
    let smaller = Arc::new(Fake {
        small_context: true,
        ..Default::default()
    });
    let mut session = None;
    for n in 0..100 {
        if n == 50 {
            a.store = Arc::new(Store::open(dir.path())?);
            a.model = smaller.clone();
        }
        let model = if n >= 50 { &smaller } else { &f };
        let failed_read = matches!(n, 48 | 97);
        let retry = matches!(n, 50 | 99);
        if failed_read {
            f.fail_search.store(true, Ordering::SeqCst);
        } else {
            model.push("네", "stop");
        }
        if retry {
            model.overflow.store(true, Ordering::SeqCst);
        }
        // Distinct markers prevent stale evidence from satisfying both retries.
        let (goal, failure) = if n < 97 {
            (
                "현재 목표는 parseConfig 오류 분석",
                "index build failed at parser.rs:213",
            )
        } else {
            (
                "현재 목표는 loadTable 오류 분석",
                "index build failed at table.rs:127",
            )
        };
        let task = match n {
            0 => "테스트 파일은 변경하지 마".into(),
            48 => r#"/tool search_text {"query":"parse_config"}"#.into(),
            97 => r#"/tool search_text {"query":"load_table"}"#.into(),
            49 | 98 => format!("{} {goal}", "한글コード fn a() {} ".repeat(80)),
            50 | 99 => "지금 목표와 아직 해결하지 못한 실패를 알려줘".into(),
            _ => format!("{n} 코드와 한국어 {}", "fn f() {} ".repeat(80)),
        };
        let mode = if failed_read {
            Mode::ReadOnly
        } else {
            Mode::Chat
        };
        let h = a.start(session, task.clone(), mode)?;
        session = Some(h.session_id.clone());
        let events = collect(h).await;
        if failed_read {
            assert_eq!(status(&events), Status::Failed);
            continue;
        }
        assert_eq!(status(&events), Status::Success, "turn {n}");
        if retry {
            assert_eq!(
                events
                    .iter()
                    .filter(
                        |e| matches!(&e.data, EventData::ModelStarted { model } if model == "small")
                    )
                    .count(),
                2
            );
            let requests = model.requests.lock().unwrap();
            let pair = &requests[requests.len() - 2..];
            assert!(pair[1].user.len() < pair[0].user.len());
            for request in pair {
                assert!(request.system.contains("테스트 파일 변경 금지"));
                assert!(request.user.contains(goal));
                assert!(request.user.contains(failure));
                assert!(request.user.ends_with(&task));
                assert_eq!(request.session_id, session);
            }
        }
    }
    smaller.push("ok", "stop");
    collect(a.start(None, "다른 대화".into(), Mode::Chat)?).await;
    let requests = smaller.requests.lock().unwrap();
    let fresh = requests.last().unwrap();
    assert_ne!(fresh.session_id, session);
    assert!(!fresh.system.contains("테스트 파일 변경 금지"));
    assert_eq!(fresh.user, "다른 대화");
    Ok(())
}

#[tokio::test]
async fn rejection_and_repeated_bad_output_cannot_execute() -> Result<()> {
    for case in ["truncated", "multiple", "unknown", "read-only", "chat"] {
        let (_dir, a, f) = setup()?;
        let (reply, reason, mode, expected) = match case {
            "truncated" => (WRITE, "length", Mode::Edit, Status::Failed),
            "multiple" => ("{} {}", "stop", Mode::Edit, Status::Failed),
            "unknown" => (
                r#"{"kind":"final","text":"ok","tool":"bad"}"#,
                "stop",
                Mode::Edit,
                Status::Failed,
            ),
            "read-only" => (WRITE, "stop", Mode::ReadOnly, Status::Denied),
            _ => (WRITE, "stop", Mode::Chat, Status::Success),
        };
        for _ in 0..2 {
            f.push(reply, reason)
        }
        let events = collect(a.start(None, "이 요청은 조회만".into(), mode)?).await;
        assert_eq!(status(&events), expected, "{case}");
        assert_eq!(f.calls.load(Ordering::SeqCst), 0);
        assert!(
            !events
                .iter()
                .any(|e| matches!(e.data, EventData::ToolStarted { .. }))
        );
    }
    Ok(())
}

#[tokio::test]
async fn direct_approval_bound_to_exact_request() -> Result<()> {
    for allow in [true, false] {
        let (_dir, a, f) = setup()?;
        let mut h = a.start(
            None,
            r#"/tool apply_patch {"path":"tmp","old":"a","new":"b"}"#.into(),
            Mode::Edit,
        )?;
        let key = h.session_id.clone();
        while let Some(e) = h.events.recv().await {
            if let EventData::ApprovalRequested { approval_id, .. } = e.data {
                h.control.approve("stale".into(), true);
                h.control.approve(approval_id, allow);
                break;
            }
        }
        let rest = collect(h).await;
        assert_eq!(
            status(&rest),
            if allow {
                Status::Success
            } else {
                Status::Denied
            }
        );
        assert_eq!(f.calls.load(Ordering::SeqCst), usize::from(allow));
        let log = a.store.history(&key, 0)?;
        assert!(!serde_json::to_string(&log)?.contains("never-persist"));
        assert!(
            log.iter()
                .enumerate()
                .all(|(idx, e)| e.seq == idx as u64 + 1)
        );
        assert!(f.requests.lock().unwrap().is_empty());
    }
    Ok(())
}

#[tokio::test]
async fn live_review_and_history_have_separate_privacy_boundaries() -> Result<()> {
    let (_dir, a, _) = setup()?;
    let h = a.start(
        None,
        r#"/tool apply_patch {"path":"config.rs","old":"a","new":"password=secret_value"}"#.into(),
        Mode::Edit,
    )?;
    let session = h.session_id.clone();
    let mut h = h;
    let mut seen = false;
    while let Some(event) = h.events.recv().await {
        if let EventData::ApprovalRequested {
            approval_id, call, ..
        } = event.data
        {
            seen = call.args["new"] == "password=secret_value";
            h.control.approve(approval_id, false);
        }
    }
    assert!(seen);
    assert!(!serde_json::to_string(&a.store.history(&session, 0)?)?.contains("secret_value"));
    Ok(())
}

#[tokio::test]
async fn private_approved_result_is_local_and_never_reenters_the_model() -> Result<()> {
    let (_dir, a, f) = setup()?;
    f.push(r#"{"kind":"tool","name":"desktop_element","args":{"window":111,"element":"private-label-447","action":"observe"}}"#,"stop");
    f.push(r#"{"kind":"final","text":"확인했습니다."}"#, "stop");
    let mut handle = a.start(None, "선택 상태를 확인해 줘".into(), Mode::Edit)?;
    let mut live = false;
    while let Some(e) = handle.events.recv().await {
        match e.data {
            EventData::ApprovalRequested { approval_id, .. } => {
                handle.control.approve(approval_id, true);
            }
            EventData::ToolFinished { result, .. } => {
                live = result.output == "private-selection-8927"
            }
            _ => {}
        }
    }
    assert!(live);
    let history = serde_json::to_string(&a.store.history(&handle.session_id, 0)?)?;
    let requests = f.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    for marker in [
        "private-selection-8927",
        "private-label-447",
        "never-persist",
    ] {
        assert!(!history.contains(marker));
        assert!(!requests[1].user.contains(marker) && !requests[1].system.contains(marker));
    }
    Ok(())
}

#[tokio::test]
async fn sensitive_task_does_not_reach_the_model() -> Result<()> {
    let (_dir, a, f) = setup()?;
    let events = collect(a.start(
        None,
        "Authorization: Bearer sample-private-99".into(),
        Mode::Chat,
    )?)
    .await;
    assert!(f.requests.lock().unwrap().is_empty());
    assert!(!serde_json::to_string(&events)?.contains("sample-private-99"));
    Ok(())
}

#[tokio::test]
async fn cancellation_interrupts_model_and_approval() -> Result<()> {
    for during_approval in [true, false] {
        let (_dir, a, f) = setup()?;
        if during_approval {
            f.push(WRITE, "stop")
        }
        let mut h = a.start(None, "change it".into(), Mode::Edit)?;
        while let Some(e) = h.events.recv().await {
            match e.data {
                EventData::ModelStarted { .. } if !during_approval => {
                    h.control.cancel();
                    break;
                }
                EventData::ApprovalRequested { approval_id, .. } => {
                    h.control.cancel();
                    h.control.approve(approval_id, true);
                    break;
                }
                _ => {}
            }
        }
        assert_eq!(status(&collect(h).await), Status::Cancelled);
        assert_eq!(f.calls.load(Ordering::SeqCst), 0);
    }
    Ok(())
}

#[tokio::test]
async fn deduplication_and_reopened_history() -> Result<()> {
    let (dir, mut a, f) = setup()?;
    for text in [SEARCH, SEARCH, FINAL, "다음 대화"] {
        f.push(text, "stop")
    }
    let h = a.start(
        None,
        "프로젝트에서 파서를 찾아 호출도 분석해 줘".into(),
        Mode::ReadOnly,
    )?;
    let session = h.session_id.clone();
    let events = collect(h).await;
    assert_eq!(status(&events), Status::Success);
    assert_eq!(f.calls.load(Ordering::SeqCst), 1);
    a.store = Arc::new(Store::open(dir.path())?);
    let next = collect(a.start(Some(session), "위 파일 이름".into(), Mode::Chat)?).await;
    assert_eq!(status(&next), Status::Success);
    assert_eq!(next[0].seq, events.last().unwrap().seq + 1);
    let reqs = f.requests.lock().unwrap();
    let payload: Value = serde_json::from_str(&reqs[1].user)?;
    assert_eq!(payload["completed"][0]["args"]["query"], "parse_config");
    assert!(reqs.last().unwrap().user.contains("src/config.rs:17"));
    Ok(())
}

#[tokio::test]
async fn post_tool_hooks_need_separate_approval_and_are_never_queued_in_read_mode() -> Result<()> {
    for mode in [Mode::Edit, Mode::ReadOnly] {
        let (_dir, agent, model) = setup()?;
        model.hook.store(true, Ordering::SeqCst);
        model.push(SEARCH, "stop");
        model.push(FINAL, "stop");
        let mut handle = agent.start(None, "규칙을 확인해 줘".into(), mode)?;
        let mut approvals = 0;
        while let Some(event) = handle.events.recv().await {
            if let EventData::ApprovalRequested {
                approval_id,
                call,
                risk,
                ..
            } = event.data
            {
                approvals += 1;
                assert_eq!(call.name, "run_hook");
                assert_eq!(call.args["name"], "validate");
                assert_eq!(risk, Risk::Process);
                handle.control.approve(approval_id, false);
            }
        }
        assert_eq!(approvals, usize::from(mode == Mode::Edit));
        assert_eq!(model.calls.load(Ordering::SeqCst), 1);
    }
    Ok(())
}

#[tokio::test]
async fn agent_loop_limits_new_decisions_and_honors_smaller_tool_limit() -> Result<()> {
    for (limit, executed) in [(2, 2), (12, 10)] {
        let (_dir, mut a, f) = setup()?;
        a.limits.max_tools = limit;
        for i in 0..12 {
            f.push(
                &json!({"kind":"tool","name":"search_text","args":{"query":format!("term{i}")}})
                    .to_string(),
                "stop",
            );
        }
        let events =
            collect(a.start_with_loop(None, "관련 항목 알려줘".into(), Mode::ReadOnly, true)?)
                .await;
        assert_eq!(status(&events), Status::Limit);
        assert_eq!(f.calls.load(Ordering::SeqCst), executed);
    }
    Ok(())
}

#[tokio::test]
async fn agent_loop_keeps_code_contract_and_cancellation_guards() -> Result<()> {
    let (_dir, a, f) = setup()?;
    let done = r#"{"kind":"final","text":"테스트 통과"}"#;
    f.push(done, "stop");
    f.push(done, "stop");
    let events = collect(a.start_with_loop(
        None,
        "설정 문제를 고쳐. 테스트까지 확인".into(),
        Mode::Edit,
        true,
    )?)
    .await;
    assert_eq!(status(&events), Status::Failed);
    assert!(events.iter().any(
        |e| matches!(&e.data,EventData::TurnEnded{outcome:Some(o),..} if !o.outstanding.is_empty())
    ));
    f.push(WRITE, "stop");
    let mut h = a.start_with_loop(None, "change it".into(), Mode::Edit, true)?;
    while let Some(e) = h.events.recv().await {
        if let EventData::ApprovalRequested { approval_id, .. } = e.data {
            h.control.cancel();
            h.control.approve(approval_id, true);
            break;
        }
    }
    assert_eq!(status(&collect(h).await), Status::Cancelled);
    assert_eq!(f.calls.load(Ordering::SeqCst), 0);
    Ok(())
}

#[tokio::test]
async fn agent_loop_never_replays_an_uncertain_write() -> Result<()> {
    let (_dir, a, f) = setup()?;
    f.write_timeout.store(true, Ordering::SeqCst);
    f.push(WRITE, "stop");
    f.push(WRITE, "stop");
    let mut h = a.start_with_loop(None, "change it".into(), Mode::Edit, true)?;
    let mut end = None;
    while let Some(e) = h.events.recv().await {
        match e.data {
            EventData::ApprovalRequested { approval_id, .. } => {
                h.control.approve(approval_id, true)
            }
            EventData::TurnEnded {
                status, outcome, ..
            } => end = Some((status, outcome.unwrap().state)),
            _ => {}
        }
    }
    assert_eq!(end, Some((Status::Failed, "unknown".into())));
    assert_eq!(f.calls.load(Ordering::SeqCst), 1);
    assert_eq!(f.requests.lock().unwrap().len(), 1);
    Ok(())
}
