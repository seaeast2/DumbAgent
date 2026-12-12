use agent_core::*;
use anyhow::Result;
use async_trait::async_trait;
use dumbagent_store::Store;
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio_util::sync::CancellationToken;

#[derive(Default)]
struct Fake {
    replies: Mutex<VecDeque<ModelReply>>,
    requests: Mutex<Vec<ModelRequest>>,
    calls: AtomicUsize,
    hook: std::sync::atomic::AtomicBool,
}
impl Fake {
    fn push(&self, text: &str, reason: &str) {
        self.replies.lock().unwrap().push_back(ModelReply {
            text: text.into(),
            finish_reason: reason.into(),
            prompt_tokens: 51,
            completion_tokens: 17,
            queue_ms: 0,
        })
    }
}
#[async_trait]
impl ModelProvider for Fake {
    fn info(&self) -> ModelInfo {
        ModelInfo {
            id: "test".into(),
            context: 8192,
            ..Default::default()
        }
    }
    async fn generate(&self, req: ModelRequest, cancel: CancellationToken) -> Result<ModelReply> {
        self.requests.lock().unwrap().push(req);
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
    fn specs(&self) -> Vec<ToolSpec> {
        [
            ("search_text", Risk::Read),
            ("apply_patch", Risk::Write),
            ("run_hook", Risk::Process),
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
    async fn execute(&self, _: Prepared, _: CancellationToken) -> Result<ToolResult> {
        self.calls.fetch_add(1, Ordering::SeqCst);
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
            timeout: Duration::from_secs(2),
            ..Default::default()
        },
    };
    Ok((dir, agent, fake))
}
async fn collect(mut handle: AgentHandle) -> Vec<Event> {
    tokio::time::timeout(Duration::from_secs(5), async {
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
const WRITE: &str = r#"{"kind":"tool","name":"apply_patch","args":{"path":"tmp"}}"#;
const FINAL: &str = r#"{"kind":"final","text":"src/config.rs:17"}"#;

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
        let mut h = a.start(None, "/tool apply_patch {}".into(), Mode::Edit)?;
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
