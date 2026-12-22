//! Bounded subagents share a single inference worker but never share conversation
//! history or authority. The parent already owns the exclusive workspace lease.
use crate::Runtime;
use agent_core::{
    Agent, Event, EventData, Limits, Mode, ModelProvider, SessionLease, SessionStore, Status, id,
};
use agent_core::{Prepared, Risk, ToolCall, ToolExecutor, ToolResult, ToolSpec};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

struct ChildTools {
    local: dumbagent_tools::LocalTools,
    role: String,
}

#[async_trait::async_trait]
impl ToolExecutor for ChildTools {
    fn specs(&self) -> Vec<ToolSpec> {
        let mut list = self
            .local
            .specs()
            .into_iter()
            .filter(|s| {
                s.risk == Risk::Read
                    && matches!(
                        s.name.as_str(),
                        "read_file" | "list_files" | "search_text" | "find_symbol"
                    )
            })
            .collect::<Vec<_>>();
        if self.role == "implementation" {
            list.push(ToolSpec {
                name: "suggest_changes".into(),
                description: "apply_changes 형식의 변경 미리보기만 반환. 쓰기 없음.".into(),
                risk: Risk::Read,
            });
        }
        if self.role == "verification" {
            list.retain(|s| s.name != "find_symbol");
        }
        list
    }
    async fn prepare(&self, call: &ToolCall) -> Result<Prepared> {
        ensure!(
            self.specs().iter().any(|s| s.name == call.name),
            "하위 역할에서 사용할 수 없습니다"
        );
        if call.name == "suggest_changes" {
            let candidate = ToolCall {
                name: "apply_changes".into(),
                args: call.args.clone(),
            };
            let preview = self.local.prepare(&candidate).await?.preview;
            return Ok(Prepared {
                call: call.clone(),
                preview,
                state: Value::Null,
            });
        }
        self.local.prepare(call).await
    }
    async fn execute(&self, p: Prepared, cancel: CancellationToken) -> Result<ToolResult> {
        ensure!(!cancel.is_cancelled(), "조사 취소");
        if p.call.name == "suggest_changes" {
            return Ok(ToolResult::ok(p.preview));
        }
        ensure!(
            self.specs().iter().any(|s| s.name == p.call.name),
            "잘못된 하위 작업"
        );
        self.local.execute(p, cancel).await
    }
}

#[derive(Default)]
struct ReviewLog(Mutex<Vec<Event>>);
struct BorrowedLease;
impl SessionLease for BorrowedLease {}
impl SessionStore for ReviewLog {
    fn acquire(&self, _: &str, _: &Path) -> Result<Box<dyn SessionLease>> {
        Ok(Box::new(BorrowedLease))
    }
    fn history(&self, _: &str, seq: u64) -> Result<Vec<Event>> {
        Ok(self
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("검토 기록 잠금 오류"))?
            .iter()
            .filter(|e| e.seq > seq)
            .cloned()
            .collect())
    }
    fn append(&self, session: &str, turn: &str, data: EventData) -> Result<Event> {
        let mut history = self
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("검토 기록 잠금 오류"))?;
        let event = Event {
            schema_version: 1,
            session_id: session.into(),
            turn_id: turn.into(),
            seq: history.len() as u64 + 1,
            timestamp_ms: SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as i64,
            data,
        };
        history.push(event.clone());
        Ok(event)
    }
}

pub(crate) async fn review(
    runtime: &Runtime,
    tasks: &[String],
    cancel: CancellationToken,
    reservation: &Value,
) -> Result<String> {
    ensure!(
        (1..=3).contains(&tasks.len())
            && tasks
                .iter()
                .all(|s| !s.trim().is_empty() && s.len() <= 2048),
        "하위 에이전트에 작업 1~3개를 지정하세요"
    );
    let model = tokio::select! {
        biased;
        _ = cancel.cancelled() => anyhow::bail!("검토 취소"),
        model = runtime.connect() => model?,
    };
    review_with_model(runtime, tasks, cancel, model, reservation).await
}

async fn review_with_model(
    runtime: &Runtime,
    tasks: &[String],
    cancel: CancellationToken,
    model: Arc<dyn ModelProvider>,
    reservation: &Value,
) -> Result<String> {
    let parent = reservation["parent"]
        .as_str()
        .context("부모 작업 식별자 누락")?;
    let count = tasks.len();
    let options = |key: &str| -> Result<Vec<String>> {
        let values = reservation
            .get(key)
            .cloned()
            .map(serde_json::from_value::<Vec<String>>)
            .transpose()?
            .unwrap_or_default();
        ensure!(
            values.is_empty() || values.len() == count,
            "하위 작업과 역할·트리 개수가 다릅니다"
        );
        Ok(values)
    };
    let roles = options("roles")?;
    let trees = options("trees")?;
    let workers = (0..count)
        .map(|n| -> Result<_> {
            let role = roles.get(n).cloned().unwrap_or_else(|| "research".into());
            let tree = trees.get(n).cloned();
            ensure!(
                role != "implementation" || tree.is_some(),
                "구현 제안에는 개별 작업 트리를 지정하세요"
            );
            let local = match &tree {
                Some(id) => crate::worktree::child_tools(runtime, id)?,
                None => runtime.local.clone(),
            };
            Ok((role, tree, local))
        })
        .collect::<Result<Vec<_>>>()?;
    let limits = Limits {
        max_tools: (reservation["max_tools"].as_u64().unwrap_or(0) as usize).min(4),
        max_tokens: (reservation["max_tokens"].as_u64().unwrap_or(0) as usize).min(12288),
        timeout: Duration::from_secs(reservation["seconds"].as_u64().unwrap_or(0).min(300)),
    };
    ensure!(
        count > 0
            && limits.max_tools > 0
            && limits.max_tokens > 0
            && !limits.timeout.is_zero()
            && limits.max_tools * count <= runtime.config.max_tools
            && limits.max_tokens * count <= runtime.config.max_tokens,
        "부모 작업 예산 부족"
    );
    let mut jobs = JoinSet::new();
    for (n, (task, (role, tree, local))) in tasks.iter().zip(workers).enumerate() {
        if cancel.is_cancelled() {
            break;
        }
        let parent = parent.to_owned();
        let limits = limits.clone();
        let agent = Agent {
            model: model.clone(),
            tools: Arc::new(ChildTools {
                role: role.clone(),
                local,
            }),
            store: Arc::new(ReviewLog::default()),
            workspace: runtime.config.workspace.clone(),
            instructions: format!(
                "역할 {role}. 읽기 전용입니다. 확인한 경로와 줄 번호를 근거로 제안하세요."
            ),
            limits: limits.clone(),
        };
        let child = cancel.child_token();
        let task = task.clone();
        jobs.spawn(async move {
            ensure!(!child.is_cancelled(), "검토 취소");
            let mut h = match agent.start(Some(id()), task.clone(), Mode::ReadOnly){
                Ok(h)=>h,Err(e)=>return Ok((n,json!({"ok":false,"status":e.to_string(),"parent_task_id":parent,"accounted":false})))
            };
            let mut tokens=0usize;
            let mut calls=0usize;
            let mut pending=0usize;
            let mut responses=0usize;
            let mut client_queue_ms=0u64;
            let mut model_elapsed_ms=0u64;
            let mut server_queue_ms=Some(0.0);
            let mut measured=true;
            let started=chrono::Utc::now();
            let mut answer = String::new();
            let mut proposals=Vec::new();
            let mut evidence = Vec::new();
            let mut cancelled = false;
            loop {
                let event = tokio::select! {
                    biased;
                    _ = child.cancelled(), if !cancelled => {
                        cancelled = true;
                        h.control.cancel();
                        continue;
                    }
                    e = h.events.recv() => e.context("검토 에이전트 연결 종료")?,
                };
                match event.data {
                    EventData::ModelStarted{..}=>pending+=1,
                    EventData::ModelFinished{prompt_tokens,completion_tokens,queue_ms,elapsed_ms,stats,..}=>{
                        pending=pending.saturating_sub(1);
                        responses+=1;
                        client_queue_ms=client_queue_ms.saturating_add(queue_ms);
                        model_elapsed_ms=model_elapsed_ms.saturating_add(elapsed_ms);
                        server_queue_ms=server_queue_ms.and_then(|total|{
                            let next=stats.as_ref()?.get("queue_ms")?.as_f64()?;
                            (next>=0.0 && (total+next).is_finite()).then_some(total+next)
                        });
                        measured &= prompt_tokens>0 && completion_tokens>0;
                        tokens=tokens.saturating_add(prompt_tokens).saturating_add(completion_tokens);
                    }
                    EventData::ToolStarted{call,..}=>{
                        calls+=1;
                        if call.name=="suggest_changes"{proposals.push(call.args);}
                    },
                    EventData::QuestionAsked { .. } | EventData::ApprovalRequested { .. } => {
                        h.control.cancel()
                    }
                    EventData::AnswerReady { text, .. } => answer = text,
                    EventData::ToolFinished { result, .. } if result.success => {
                        evidence.push(result.output.chars().take(400).collect::<String>())
                    }
                    EventData::TurnEnded { status, message, .. } => {
                        // Never turn an interrupted or unreported request into
                        // a zero. Model wall time includes both queue waits.
                        let complete=responses>0 && pending==0 && !cancelled;
                        return Ok::<_, anyhow::Error>((
                            n,
                            json!({
                                "session":h.session_id,"task":task,"ok":status == Status::Success,
                                "parent_task_id":parent,"child_task_id":h.turn_id,"role":role,"tree":tree,"proposals":proposals,"mode":"read_only",
                                "started":started,"ended":chrono::Utc::now(),"deadline":started+limits.timeout,
                                "max_tokens":limits.max_tokens,"max_tools":limits.max_tools,
                                "model_responses":responses,
                                "client_queue_ms":complete.then_some(client_queue_ms),
                                "server_queue_ms":server_queue_ms.filter(|_|complete),
                                "model_elapsed_ms":complete.then_some(model_elapsed_ms),
                                "tokens":tokens,"calls":calls,"accounted":measured && pending==0 && !cancelled,
                                "status":message,"answer":answer,"evidence":evidence
                            }),
                        ));
                    }
                    _ => {}
                }
            }
        });
    }
    let mut reports = vec![Value::Null; tasks.len()];
    while let Some(result) = jobs.join_next().await {
        if let Ok(Ok((n, report))) = result {
            reports[n] = report;
        }
    }
    for report in reports.iter_mut().filter(|r| r.is_null()) {
        *report = json!({"ok":false,"status":"하위 작업 중단","accounted":false});
    }
    ensure!(!cancel.is_cancelled(), "검토 취소");
    Ok(Value::Array(reports).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_core::{ModelInfo, ModelReply, ModelRequest};
    use tokio::sync::mpsc;

    struct HoldingModel(mpsc::UnboundedSender<CancellationToken>);

    struct Scripted;
    #[async_trait::async_trait]
    impl ModelProvider for Scripted {
        fn info(&self) -> ModelInfo {
            ModelInfo {
                id: "test".into(),
                context: 8192,
                ..Default::default()
            }
        }
        async fn generate(&self, req: ModelRequest, _: CancellationToken) -> Result<ModelReply> {
            ensure!(!req.user.contains("injected"), "injected error");
            Ok(ModelReply {
                text: json!({"kind":"final","text":"ok"}).to_string(),
                finish_reason: "stop".into(),
                prompt_tokens: 125,
                completion_tokens: 8,
                queue_ms: 43,
                stats: Some(json!({"queue_ms":2.5})),
            })
        }
    }
    #[tokio::test]
    async fn sibling_failure_preserves_order_and_shared_budget() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let config = crate::Config {
            workspace: temp.path().join("p"),
            data_dir: temp.path().join("d"),
            ..Default::default()
        };
        std::fs::create_dir(&config.workspace)?;
        let rt = Runtime::open(config)?;
        let tasks = ["첫 결과".into(), "injected".into(), "마지막".into()];
        let mut reserved = json!({"parent":"parent","max_tokens":12288,"max_tools":4,"seconds":30});
        let text = review_with_model(
            &rt,
            &tasks,
            CancellationToken::new(),
            Arc::new(Scripted),
            &reserved,
        )
        .await?;
        let reports: Value = serde_json::from_str(&text)?;
        assert_eq!(reports[0]["task"], tasks[0]);
        assert_eq!(reports[0]["tokens"], 133);
        assert_eq!(reports[0]["client_queue_ms"], 43);
        assert_eq!(reports[0]["model_responses"], 1);
        assert_eq!(reports[0]["server_queue_ms"], 2.5);
        assert_eq!(reports[1]["ok"], false);
        assert_eq!(reports[1]["accounted"], false);
        assert!(reports[1]["client_queue_ms"].is_null());
        assert!(reports[1]["server_queue_ms"].is_null());
        assert_eq!(reports[2]["task"], tasks[2]);
        assert_eq!(reports[2]["ok"], true);
        reserved["max_tools"] = 0.into();
        assert!(
            review_with_model(
                &rt,
                &tasks,
                CancellationToken::new(),
                Arc::new(Scripted),
                &reserved
            )
            .await
            .is_err()
        );
        Ok(())
    }

    #[async_trait::async_trait]
    impl ModelProvider for HoldingModel {
        fn info(&self) -> ModelInfo {
            ModelInfo {
                id: "fixture".into(),
                context: 8192,
                ..Default::default()
            }
        }
        async fn generate(&self, _: ModelRequest, cancel: CancellationToken) -> Result<ModelReply> {
            self.0.send(cancel).unwrap();
            std::future::pending().await
        }
    }

    #[tokio::test]
    async fn parent_cancellation_reaches_every_inflight_child_before_returning() {
        let dir = tempfile::tempdir().unwrap();
        let config = crate::Config {
            workspace: dir.path().join("project"),
            data_dir: dir.path().join("data"),
            ..Default::default()
        };
        std::fs::create_dir(&config.workspace).unwrap();
        let rt = Runtime::open(config).unwrap();
        let parent = CancellationToken::new();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let tasks = ["첫 조사".into(), "둘째 조사".into(), "셋째 조사".into()];
        let model = Arc::new(HoldingModel(tx));
        let reservation = json!({"parent":"p","max_tokens":12288,"max_tools":3,"seconds":300});
        let (result, active) = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::join!(
                review_with_model(&rt, &tasks, parent.clone(), model, &reservation),
                async {
                    let mut active = Vec::new();
                    for _ in &tasks {
                        let token = rx.recv().await.unwrap();
                        assert!(!token.is_cancelled());
                        active.push(token);
                    }
                    parent.cancel();
                    active
                }
            )
        })
        .await
        .expect("all child inference futures should be cancelled promptly");
        assert!(result.unwrap_err().to_string().contains("검토 취소"));
        assert!(active.iter().all(CancellationToken::is_cancelled));
        assert!(rt.sessions().unwrap().is_empty());
        assert!(
            review(&rt, &tasks, parent, &Value::Null)
                .await
                .unwrap_err()
                .to_string()
                .contains("검토 취소")
        );
        assert!(
            rt.runner.get().is_none(),
            "a cancelled review must not start a server"
        );
    }
}
