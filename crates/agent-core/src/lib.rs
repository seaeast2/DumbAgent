//! Shared execution contract. Neither the UI nor a model can authorize a tool.
mod agent_loop;
pub use agent_loop::ToolFailure;
mod engine;
mod presentation;
mod privacy;
pub use presentation::{DisplayOptions, Photo, Presentation, SourceCard};
mod prompt;
pub use prompt::rank_search_hits;
mod repair;
mod schema;
pub use privacy::{durable, redact, sensitive};
mod source;
mod task;
pub use task::{CheckRun, TaskContract, TaskOutcome};
mod verification;
use anyhow::Result;
use async_trait::async_trait;
pub use engine::{Agent, Limits};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
pub use verification::verified_test_count;

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    pub context: usize,
    pub media: bool,
    pub backend: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecisionFormat {
    Knowledge,
    Replan,
}

#[derive(Debug, Clone, Default)]
pub struct ModelRequest {
    pub decision: Option<DecisionFormat>,
    pub session_id: Option<String>,
    pub delta: Option<mpsc::Sender<String>>,
    pub tools: Vec<ToolSpec>,
    pub system: String,
    pub user: String,
    pub json: bool,
    pub max_tokens: usize,
    /// Additional generation budget after reserving the visible response.
    pub thinking_limit: Option<usize>,
}

#[derive(Debug, Clone, Default)]
pub struct ModelReply {
    pub stats: Option<Value>,
    pub text: String,
    pub finish_reason: String,
    pub prompt_tokens: usize,
    pub completion_tokens: usize,
    pub queue_ms: u64,
}

#[async_trait]
pub trait ModelProvider: Send + Sync {
    fn info(&self) -> ModelInfo;
    async fn generate(
        &self,
        request: ModelRequest,
        cancel: CancellationToken,
    ) -> Result<ModelReply>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    Read,
    Write,
    Process,
    Network,
    External,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub risk: Risk,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolCall {
    pub name: String,
    pub args: Value,
}

#[derive(Debug, Clone)]
pub struct Prepared {
    pub call: ToolCall,
    pub preview: String,
    /// Executor-private snapshot. Never serialize it into the transcript.
    pub state: Value,
}

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolResult {
    pub output: String,
    pub success: bool,
    pub exit_code: Option<i32>,
    pub checkpoint: Option<String>,
    pub truncated: bool,
}

impl ToolResult {
    pub fn ok(text: impl Into<String>) -> Self {
        Self {
            output: text.into(),
            success: true,
            ..Self::default()
        }
    }
}

#[async_trait]
pub trait ToolExecutor: Send + Sync {
    fn take_gallery(&self) -> Option<Presentation> {
        None
    }
    /// Metadata from the original HTML in this turn only. Never use model URLs.
    fn source_image(&self, _page: &str) -> Option<String> {
        None
    }
    /// Hash a bounded, policy-readable project file. Never fall back to opening
    /// an arbitrary path provided by an old event in the core.
    fn file_digest(&self, _path: &str) -> Option<String> {
        None
    }
    fn specs(&self) -> Vec<ToolSpec>;
    /// Resolve path-specific instructions as untrusted context only.
    async fn guidance_for(&self, _file: &str) -> Option<String> {
        None
    }
    /// User-configured hooks are only proposals. Each uses the normal approval path.
    fn after_success(&self, _tool: &str) -> Option<String> {
        None
    }
    /// A fingerprint for a reviewed local text change. Never used for commands or external tools.
    fn change_id(&self, _prepared: &Prepared) -> Option<String> {
        None
    }
    /// Validation and preview only. Must not have observable side effects.
    async fn prepare(&self, call: &ToolCall) -> Result<Prepared>;
    async fn execute(&self, action: Prepared, cancel: CancellationToken) -> Result<ToolResult>;
    /// The same authorized calls, with section-preserving extraction for research.
    async fn execute_knowledge(
        &self,
        action: Prepared,
        cancel: CancellationToken,
        output: mpsc::Sender<String>,
    ) -> Result<ToolResult> {
        self.execute_stream(action, cancel, output).await
    }
    async fn execute_stream(
        &self,
        action: Prepared,
        cancel: CancellationToken,
        _output: mpsc::Sender<String>,
    ) -> Result<ToolResult> {
        self.execute(action, cancel).await
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Chat,
    #[default]
    ReadOnly,
    Edit,
}

impl Mode {
    /// Availability only. Network calls still require a fresh approval per request.
    pub fn allows_tool(self, spec: &ToolSpec) -> bool {
        match self {
            Self::Chat => false,
            Self::ReadOnly => {
                spec.risk == Risk::Read
                    || (spec.risk == Risk::Network
                        && matches!(
                            spec.name.as_str(),
                            "web_search" | "fetch_url" | "image_search"
                        ))
            }
            Self::Edit => true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Success,
    Failed,
    Cancelled,
    Denied,
    Limit,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Event {
    pub schema_version: u32,
    pub session_id: String,
    pub turn_id: String,
    pub seq: u64,
    pub timestamp_ms: i64,
    #[serde(flatten)]
    pub data: EventData,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
// Inline the optional outcome to keep the public event API compatible for
// both clients, including builds with a smaller serde_json::Value layout.
#[allow(clippy::large_enum_variant)]
pub enum EventData {
    TurnStarted {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        contract: Option<TaskContract>,
        prompt: String,
        mode: Mode,
    },
    ModelStarted {
        model: String,
    },
    ModelFinished {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stats: Option<Value>,
        prompt_tokens: usize,
        completion_tokens: usize,
        elapsed_ms: u64,
        #[serde(default)]
        queue_ms: u64,
        finish_reason: String,
    },
    ApprovalRequested {
        approval_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        change_id: Option<String>,
        call_id: String,
        call: ToolCall,
        preview: String,
        risk: Risk,
    },
    ApprovalResolved {
        approval_id: String,
        allow: bool,
        #[serde(default)]
        waited_ms: u64,
    },
    QuestionAsked {
        question_id: String,
        text: String,
    },
    UserInput {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        contract: Option<TaskContract>,
        text: String,
    },
    ToolStarted {
        call_id: String,
        call: ToolCall,
    },
    ToolFinished {
        call_id: String,
        name: String,
        result: ToolResult,
    },
    AnswerReady {
        text: String,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "presentation::decode"
        )]
        presentation: Option<Presentation>,
    },
    Note {
        text: String,
    },
    TurnEnded {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        outcome: Option<TaskOutcome>,
        status: Status,
        message: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionSummary {
    pub id: String,
    pub title: String,
    pub workspace: PathBuf,
    pub updated_ms: i64,
}

/// Retained until the turn ends, including during approval waits.
pub trait SessionLease: Send + Sync {}

pub trait SessionStore: Send + Sync {
    fn acquire(&self, session: &str, workspace: &std::path::Path) -> Result<Box<dyn SessionLease>>;
    fn history(&self, session: &str, after: u64) -> Result<Vec<Event>>;
    fn recent(&self, session: &str, limit: usize) -> Result<Vec<Event>> {
        let mut events = self.history(session, 0)?;
        events.drain(..events.len().saturating_sub(limit));
        Ok(events)
    }
    /// Atomically assign a sequence, durably commit, then return the exact event.
    fn append(&self, session: &str, turn: &str, data: EventData) -> Result<Event>;
}

#[derive(Debug)]
enum Input {
    Approval(String, bool),
    Answer(String, String),
    Steer(String),
}

#[derive(Clone, Debug)]
pub struct Control {
    cancel: CancellationToken,
    tx: mpsc::Sender<Input>,
}
impl Control {
    pub fn cancel(&self) {
        self.cancel.cancel();
    }
    pub fn approve(&self, id: String, allow: bool) {
        self.send(Input::Approval(id, allow))
    }
    pub fn answer(&self, id: String, text: String) {
        self.send(Input::Answer(id, text))
    }
    pub fn steer(&self, text: String) {
        self.send(Input::Steer(text))
    }
    fn send(&self, input: Input) {
        if self.tx.try_send(input).is_err() {
            self.cancel()
        }
    }
}

pub struct AgentHandle {
    pub deltas: mpsc::Receiver<String>,
    pub terminal: mpsc::Receiver<String>,
    pub session_id: String,
    pub turn_id: String,
    pub events: mpsc::Receiver<Event>,
    pub control: Control,
}

pub fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}
