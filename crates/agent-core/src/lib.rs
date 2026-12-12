//! Shared execution contract. Neither the UI nor a model can authorize a tool.
mod engine;
mod prompt;
mod source;
mod verification;
use anyhow::Result;
use async_trait::async_trait;
pub use engine::{Agent, Limits};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    pub context: usize,
    pub media: bool,
    pub backend: String,
}

#[derive(Debug, Clone, Default)]
pub struct ModelRequest {
    pub system: String,
    pub user: String,
    pub json: bool,
    pub max_tokens: usize,
}

#[derive(Debug, Clone, Default)]
pub struct ModelReply {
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Chat,
    #[default]
    ReadOnly,
    Edit,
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
pub enum EventData {
    TurnStarted {
        prompt: String,
        mode: Mode,
    },
    ModelStarted {
        model: String,
    },
    ModelFinished {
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
    },
    Note {
        text: String,
    },
    TurnEnded {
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
    pub session_id: String,
    pub turn_id: String,
    pub events: mpsc::Receiver<Event>,
    pub control: Control,
}

pub fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}
