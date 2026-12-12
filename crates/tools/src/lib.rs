//! Bounded workspace tools. Only the agent core decides whether to approve a proposal.
mod edit;
mod process;
#[cfg(test)]
mod tests;
mod workspace;

use agent_core::{Prepared, Risk, ToolCall, ToolExecutor, ToolResult, ToolSpec};
use anyhow::{Context, Result, ensure};
use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{env, fs, path::PathBuf};
use tokio::task::spawn_blocking;
use tokio_util::sync::CancellationToken;

const MAX_OUTPUT: usize = 16 * 1024;

fn digest(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

#[derive(Clone, Debug)]
pub struct LocalTools {
    root: PathBuf,
    checkpoints: PathBuf,
}

#[derive(Deserialize)]
#[serde(
    tag = "name",
    content = "args",
    rename_all = "snake_case",
    deny_unknown_fields
)]
enum Action {
    ListFiles {},
    SearchText {
        query: String,
    },
    ReadFile {
        path: String,
        start: Option<usize>,
        end: Option<usize>,
    },
    ApplyPatch {
        path: String,
        old: String,
        new: String,
    },
    CreateFile {
        path: String,
        content: String,
    },
    RunProcess {
        program: String,
        args: Vec<String>,
    },
    GitStatus {},
    GitLog {},
    GitDiff {},
}

impl Action {
    fn parse(call: &ToolCall) -> Result<Self> {
        ensure!(call.args.is_object(), "tool arguments must be an object");
        let action: Self = serde_json::from_value(serde_json::to_value(call)?)?;
        match &action {
            Self::SearchText { query } => {
                ensure!(
                    !query.trim().is_empty()
                        && query.len() <= 512
                        && !query.contains(['\r', '\n', '\0']),
                    "supply one literal search term (1–512 bytes)"
                );
            }
            Self::ReadFile { path, start, end } => {
                workspace::relative(path)?;
                ensure!(
                    start.unwrap_or(1) > 0 && start.unwrap_or(1) <= end.unwrap_or(usize::MAX),
                    "invalid line range"
                );
            }
            Self::ApplyPatch { old, new, .. } => {
                ensure!(
                    old.len() <= workspace::MAX_FILE && new.len() <= workspace::MAX_FILE,
                    "patch too large"
                );
            }
            Self::CreateFile { content, .. } => {
                ensure!(content.len() <= workspace::MAX_FILE, "file too large");
            }
            Self::RunProcess { program, args } => {
                ensure!(
                    !program.is_empty()
                        && program.len() <= 4096
                        && !program.chars().any(char::is_control),
                    "invalid executable name"
                );
                ensure!(
                    args.len() <= 128
                        && args.iter().map(String::len).sum::<usize>() <= 24 * 1024
                        && args.iter().all(|a| !a.contains('\0')),
                    "invalid or oversized argument list"
                );
            }
            _ => {}
        }
        Ok(action)
    }
}

impl LocalTools {
    pub fn new(root: PathBuf) -> Result<Self> {
        let base = env::var_os("LOCALAPPDATA")
            .or_else(|| env::var_os("XDG_DATA_HOME"))
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/share")))
            .context("use with_checkpoints to specify the app data directory")?;
        Self::with_checkpoints(root, base.join("DumbAgent").join("checkpoints"))
    }

    pub fn with_checkpoints(root: PathBuf, checkpoint_dir: PathBuf) -> Result<Self> {
        let root = root.canonicalize().context("cannot open workspace")?;
        ensure!(root.is_dir(), "workspace must be a directory");
        #[cfg(windows)]
        ensure!(
            matches!(root.components().next(), Some(std::path::Component::Prefix(v)) if matches!(v.kind(), std::path::Prefix::VerbatimDisk(_) | std::path::Prefix::Disk(_))),
            "workspace must be on a local drive"
        );
        fs::create_dir_all(&checkpoint_dir)?;
        let checkpoints = checkpoint_dir
            .canonicalize()?
            .join(digest(root.as_os_str().as_encoded_bytes()));
        ensure!(
            !root.starts_with(checkpoints.parent().unwrap()),
            "invalid checkpoint directory"
        );
        Ok(Self { root, checkpoints })
    }

    fn proposal(&self, call: ToolCall) -> Result<Prepared> {
        let action = Action::parse(&call)?;
        let (preview, state) = match &action {
            Action::ApplyPatch { .. } | Action::CreateFile { .. } => {
                let change = self.change(&action)?;
                (change.preview()?, json!(change.id()?))
            }
            Action::RunProcess { .. }
            | Action::GitStatus {}
            | Action::GitDiff {}
            | Action::GitLog {} => {
                let spec = process::CommandSpec::new(&self.root, &action)?;
                (spec.preview(), serde_json::to_value(spec)?)
            }
            _ => (format!("{} {}", call.name, call.args), Value::Null),
        };
        Ok(Prepared {
            call,
            preview,
            state,
        })
    }
}

#[async_trait]
impl ToolExecutor for LocalTools {
    fn specs(&self) -> Vec<ToolSpec> {
        [
            ("list_files", "List workspace files {}", Risk::Read),
            (
                "search_text",
                r#"Literal project search {"query":"parse_config"}"#,
                Risk::Read,
            ),
            (
                "read_file",
                r#"Read UTF-8 file {"path":"src/lib.rs","start":1,"end":80} (lines optional)"#,
                Risk::Read,
            ),
            (
                "apply_patch",
                r#"Replace unique exact text {"path":"src/lib.rs","old":"a()","new":"b()"}"#,
                Risk::Write,
            ),
            (
                "create_file",
                r#"New UTF-8 file in existing directory {"path":"notes.md","content":"text"}"#,
                Risk::Write,
            ),
            (
                "run_process",
                r#"Execute program, no shell interpolation {"program":"cargo","args":["test"]}"#,
                Risk::Process,
            ),
            ("git_status", "Git working tree status {}", Risk::Process),
            ("git_log", "Git recent commits {}", Risk::Process),
            ("git_diff", "Git unstaged diff {}", Risk::Process),
        ]
        .into_iter()
        .map(|(name, description, risk)| ToolSpec {
            name: name.into(),
            description: description.into(),
            risk,
        })
        .collect()
    }

    async fn prepare(&self, call: &ToolCall) -> Result<Prepared> {
        let (tools, call) = (self.clone(), call.clone());
        spawn_blocking(move || tools.proposal(call)).await?
    }

    async fn execute(&self, prepared: Prepared, cancel: CancellationToken) -> Result<ToolResult> {
        ensure!(!cancel.is_cancelled(), "cancelled");
        let action = Action::parse(&prepared.call)?;
        let tools = self.clone();
        if matches!(
            action,
            Action::RunProcess { .. }
                | Action::GitStatus {}
                | Action::GitLog {}
                | Action::GitDiff {}
        ) {
            let spec =
                spawn_blocking(move || process::CommandSpec::new(&tools.root, &action)).await??;
            ensure!(
                serde_json::to_value(&spec)? == prepared.state,
                "command changed after approval"
            );
            return spec.run(cancel).await;
        }
        spawn_blocking(move || match action {
            Action::ReadFile { path, start, end } => {
                tools.read(&path, start.unwrap_or(1), end.unwrap_or(usize::MAX))
            }
            Action::SearchText { query } => tools.scan(Some(query), cancel),
            Action::ListFiles {} => tools.scan(None, cancel),
            Action::ApplyPatch { .. } | Action::CreateFile { .. } => tools.apply(
                &action,
                prepared.state.as_str().context("missing edit preview")?,
                &cancel,
            ),
            _ => unreachable!(),
        })
        .await?
    }
}
