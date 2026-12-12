//! Bounded subagents share a single inference worker but never share conversation
//! history or authority. The parent already owns the exclusive workspace lease.
use crate::Runtime;
use agent_core::{
    Agent, Event, EventData, Limits, Mode, ModelProvider, SessionLease, SessionStore, Status, id,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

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
    review_with_model(runtime, tasks, cancel, model).await
}

async fn review_with_model(
    runtime: &Runtime,
    tasks: &[String],
    cancel: CancellationToken,
    model: Arc<dyn ModelProvider>,
) -> Result<String> {
    let mut jobs = JoinSet::new();
    for (n, task) in tasks.iter().enumerate() {
        let agent = Agent {
            model: model.clone(),
            tools: Arc::new(runtime.local.clone()),
            store: Arc::new(ReviewLog::default()),
            workspace: runtime.config.workspace.clone(),
            instructions: "읽기 전용 조사입니다. 확인한 경로와 줄 번호를 근거로 짧게 답하세요."
                .into(),
            limits: Limits {
                max_tools: 4,
                max_tokens: runtime.config.max_tokens.min(12288),
                timeout: Duration::from_secs(300),
            },
        };
        let child = cancel.child_token();
        let task = task.clone();
        jobs.spawn(async move {
            ensure!(!child.is_cancelled(), "검토 취소");
            let mut h = agent.start(Some(id()), task.clone(), Mode::ReadOnly)?;
            let mut answer = String::new();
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
                    EventData::QuestionAsked { .. } | EventData::ApprovalRequested { .. } => {
                        h.control.cancel()
                    }
                    EventData::AnswerReady { text } => answer = text,
                    EventData::ToolFinished { result, .. } if result.success => {
                        evidence.push(result.output.chars().take(400).collect::<String>())
                    }
                    EventData::TurnEnded { status, message } => {
                        return Ok::<_, anyhow::Error>((
                            n,
                            json!({
                                "session":h.session_id,"task":task,"ok":status == Status::Success,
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
        let (n, report) = result??;
        reports[n] = report;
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
        let (result, active) = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::join!(
                review_with_model(&rt, &tasks, parent.clone(), model),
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
            review(&rt, &tasks, parent)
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
