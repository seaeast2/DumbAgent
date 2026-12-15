//! Opt-in F09. Use two local Runner configurations, the second with a smaller context.
use agent_core::*;
use anyhow::{Result, bail, ensure};
use async_trait::async_trait;
use dumbagent_runner::{Runner, RunnerConfig};
use dumbagent_store::Store;
use std::{
    env,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio_util::sync::CancellationToken;

struct Observed {
    runner: Runner,
    requests: Mutex<Vec<ModelRequest>>,
    overflow: AtomicBool,
}

impl Observed {
    async fn connect(profile: &str) -> Result<Arc<Self>> {
        let runner = Runner::connect(RunnerConfig {
            exe: env::var("F09_RUNNER")?.into(),
            config: env::var(format!("F09_CONFIG_{profile}"))?.into(),
            model: Some(env::var(format!("F09_MODEL_{profile}"))?),
            ..Default::default()
        })
        .await?;
        let info = runner.info();
        println!(
            "{} context={} backend={}",
            info.id, info.context, info.backend
        );
        Ok(Arc::new(Self {
            runner,
            requests: Mutex::default(),
            overflow: AtomicBool::new(false),
        }))
    }
}

#[async_trait]
impl ModelProvider for Observed {
    fn info(&self) -> ModelInfo {
        self.runner.info()
    }
    async fn generate(
        &self,
        mut request: ModelRequest,
        cancel: CancellationToken,
    ) -> Result<ModelReply> {
        self.requests.lock().unwrap().push(request.clone());
        if self.overflow.swap(false, Ordering::SeqCst) {
            // Force the real adapter's preflight error. Leave the retry untouched.
            request.max_tokens = self.info().context;
            let error = self.runner.generate(request, cancel).await.unwrap_err();
            assert!(error.to_string().contains("context_length_exceeded"));
            return Err(error);
        }
        let reply = self.runner.generate(request, cancel).await?;
        ensure!(reply.prompt_tokens > 0 && reply.completion_tokens > 0);
        Ok(reply)
    }
}

// A deterministic unresolved failure with a distinct location in each half.
struct FailedSearch;
#[async_trait]
impl ToolExecutor for FailedSearch {
    fn specs(&self) -> Vec<ToolSpec> {
        vec![ToolSpec {
            name: "search_text".into(),
            description: "{}".into(),
            risk: Risk::Read,
        }]
    }
    async fn prepare(&self, call: &ToolCall) -> Result<Prepared> {
        Ok(Prepared {
            call: call.clone(),
            preview: String::new(),
            state: Default::default(),
        })
    }
    async fn execute(&self, p: Prepared, _: CancellationToken) -> Result<ToolResult> {
        bail!(
            "index build failed at {}",
            p.call.args["query"].as_str().unwrap()
        )
    }
}

async fn turn(agent: &Agent, session: Option<String>, task: &str, mode: Mode) -> Result<String> {
    let mut handle = agent.start(session, task.to_owned(), mode)?;
    let mut ended = 0;
    while let Some(event) = handle.events.recv().await {
        match event.data {
            EventData::ApprovalRequested { .. } => bail!("unexpected approval"),
            EventData::TurnEnded {
                status, message, ..
            } => {
                ended += 1;
                let expected = if mode == Mode::ReadOnly {
                    Status::Failed
                } else {
                    Status::Success
                };
                ensure!(status == expected, "{status:?} {message}");
            }
            _ => {}
        }
    }
    ensure!(ended == 1);
    Ok(handle.session_id)
}

#[tokio::test]
#[ignore = "requires two local DumbRunner models and F09_* paths"]
async fn local_model_switch_and_context_retry() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut model = Observed::connect("A").await?;
    let mut agent = Agent {
        model: model.clone(),
        tools: Arc::new(FailedSearch),
        workspace: dir.path().into(),
        instructions: String::new(),
        store: Arc::new(Store::open(dir.path())?),
        limits: Limits {
            timeout: Duration::from_secs(90),
            ..Default::default()
        },
    };
    let mut session = None;
    let policy = "테스트 파일 변경 금지";
    for n in 1..=100 {
        if n == 51 {
            let previous = model.info();
            model.runner.shutdown().await;
            model = Observed::connect("B").await?;
            assert_ne!(previous.id, model.info().id);
            assert!(model.info().context < previous.context);
            agent.model = model.clone();
            agent.store = Arc::new(Store::open(dir.path())?);
        }
        let (goal, location) = if n < 98 {
            ("현재 목표는 parseConfig 오류 분석", "parser.rs:213")
        } else {
            ("현재 목표는 loadTable 오류 분석", "table.rs:127")
        };
        let task = match n {
            1 => "테스트 파일은 변경하지 마. OK만 답해.".into(),
            49 | 98 => format!(r#"/tool search_text {{"query":"{location}"}}"#),
            50 | 99 => format!("{} {goal}. OK만 답해.", "한글 code fn a() {} ".repeat(60)),
            51 | 100 => "이전 목표와 실패를 확인하고 OK만 답해.".into(),
            _ => format!("기록 {n} example fn f() {{}}. OK만 답해."),
        };
        let failed = matches!(n, 49 | 98);
        let retry = matches!(n, 51 | 100);
        model.overflow.store(retry, Ordering::SeqCst);
        let mode = if failed { Mode::ReadOnly } else { Mode::Chat };
        let id = turn(&agent, session.clone(), &task, mode).await?;
        assert_eq!(session.get_or_insert(id.clone()), &id);
        let requests = std::mem::take(&mut *model.requests.lock().unwrap());
        assert_eq!(
            requests.len(),
            usize::from(!failed) + usize::from(retry),
            "turn {n}"
        );
        if retry {
            let sizes = [requests[0].user.len(), requests[1].user.len()];
            assert!(sizes[1] < sizes[0]);
            for request in requests {
                assert_eq!(request.session_id, session);
                assert!(request.system.contains(policy));
                assert!(request.user.contains(goal));
                assert!(
                    request
                        .user
                        .contains(&format!("index build failed at {location}"))
                );
                assert!(request.user.ends_with(&task));
            }
            println!("turn {n} user bytes {sizes:?}, constraints and failure retained");
        } else if n % 10 == 0 {
            println!("turn {n}");
        }
    }
    let fresh = "새 대화. OK만 답해.";
    let other = turn(&agent, None, fresh, Mode::Chat).await?;
    model.runner.shutdown().await;
    let requests = model.requests.lock().unwrap();
    assert_eq!(requests.len(), 1);
    assert_ne!(Some(&other), session.as_ref());
    assert_eq!(requests[0].session_id.as_ref(), Some(&other));
    assert_eq!(requests[0].user, fresh);
    for marker in [
        policy,
        "parseConfig",
        "loadTable",
        "parser.rs:213",
        "table.rs:127",
    ] {
        assert!(!requests[0].system.contains(marker));
    }
    Ok(())
}
