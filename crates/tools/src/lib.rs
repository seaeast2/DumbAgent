//! Bounded workspace tools. Only the agent core decides whether to approve a proposal.
mod batch;
mod calculator;
mod edit;
mod lsp;
mod process;
mod symbols;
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
use tokio::sync::mpsc::Sender;
use tokio::task::spawn_blocking;
use tokio_util::sync::CancellationToken;

pub use lsp::LanguageServer;
pub use process::ProcessRequirements;
pub use symbols::{Position, SymbolDiagnostic, SymbolHit, SymbolKind};

const MAX_OUTPUT: usize = 16 * 1024;

fn digest(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

#[derive(Clone, Debug)]
pub struct LocalTools {
    root: PathBuf,
    checkpoints: PathBuf,
    requirements: ProcessRequirements,
    symbols: symbols::SymbolIndex,
    servers: Vec<LanguageServer>,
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
    Calculator {
        expression: String,
    },
    FindSymbol {
        name: String,
        path: Option<String>,
    },
    RecoveryStatus {},
    LspSymbol(lsp::Query),
    ApplyChanges(batch::ChangeRequest),
    SearchText {
        query: String,
    },
    ReadFile {
        path: String,
        start: Option<usize>,
        end: Option<usize>,
    },
    ReadFiles {
        paths: Vec<String>,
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
        #[serde(default)]
        requirements: ProcessRequirements,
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
                workspace::valid_read_path(path)?;
                ensure!(
                    start.unwrap_or(1) > 0 && start.unwrap_or(1) <= end.unwrap_or(usize::MAX),
                    "invalid line range"
                );
            }
            Self::ReadFiles { paths } => {
                ensure!((2..=4).contains(&paths.len()), "expected 2–4 file paths");
                let mut unique = std::collections::BTreeSet::new();
                for path in paths {
                    workspace::valid_read_path(path)?;
                    ensure!(!agent_core::sensitive(path), "sensitive path");
                    ensure!(
                        unique.insert(path.replace('\\', "/").to_lowercase()),
                        "duplicate file path"
                    );
                }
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
            Self::RunProcess { program, args, .. } => {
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
        Ok(Self {
            root,
            checkpoints,
            requirements: ProcessRequirements::default(),
            symbols: Default::default(),
            servers: Vec::new(),
        })
    }

    pub fn with_process_requirements(mut self, requirements: ProcessRequirements) -> Self {
        self.requirements = requirements;
        self
    }
    pub fn with_language_servers(mut self, servers: Vec<LanguageServer>) -> Self {
        self.servers = servers;
        self
    }

    fn proposal(&self, call: ToolCall) -> Result<Prepared> {
        let action = Action::parse(&call)?;
        let (preview, state) = match &action {
            Action::LspSymbol(query) => {
                let spec = self.language_command(query)?;
                (
                    format!(
                        "LSP {} · 열린 파일 내용과 프로젝트 경로 제공\n{}",
                        serde_json::to_string(query)?,
                        spec.preview_with_limit(lsp::TIMEOUT_SECONDS)
                    ),
                    json!((&spec, query)),
                )
            }
            Action::FindSymbol { name, path } => {
                symbols::validate_query(name, path.as_deref())?;
                (format!("{} {}", call.name, call.args), Value::Null)
            }
            Action::ApplyChanges(request) => {
                let change = self.plan_batch(request)?;
                (change.preview()?, json!(change.id()?))
            }
            Action::ApplyPatch { .. } | Action::CreateFile { .. } => {
                let change = self.change(&action)?;
                (change.preview()?, json!(change.id()?))
            }
            Action::RunProcess { .. }
            | Action::GitStatus {}
            | Action::GitDiff {}
            | Action::GitLog {} => {
                let spec = process::CommandSpec::reviewed(self, &action)?;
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
    fn file_digest(&self, path: &str) -> Option<String> {
        self.read_attachment(path, 1024 * 1024)
            .ok()
            .map(|bytes| digest(&bytes))
    }
    fn specs(&self) -> Vec<ToolSpec> {
        let mut specs:Vec<_> = [
            ("calculator", r#"정확한 사칙연산 {"expression":"(120+30)*0.9"} 숫자, 소수점, + - * / ( ) %만 허용. 15%는 0.15"#, Risk::Read),
            ("list_files", "List workspace files {}", Risk::Read),
            ("find_symbol", r#"Definitions, references and syntax errors {"name":"parse_config","path":"src/lib.rs"} (path optional)"#, Risk::Read),
            ("recovery_status", "Inspect interrupted changes {}", Risk::Read),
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
                "read_files",
                r#"Read 2–4 distinct complete UTF-8 files in order, 16 KiB total {"paths":["src/lib.rs","tests/smoke.rs"]}"#,
                Risk::Read,
            ),
            (
                "apply_changes",
                r#"Review batch {"files":[{"path":"a","edits":[{"old":"f()","new":"g()"}]},{"path":"b","content":"new file"}],"selected":["a","b"],"checks":["cargo test"]} (selection and check labels optional)"#,
                Risk::Write,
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
        .collect();
        if self.servers.iter().any(|s| {
            s.workspace.is_absolute()
                && s.workspace.canonicalize().ok().as_ref() == Some(&self.root)
        }) {
            specs.push(ToolSpec{
                name:"lsp_symbol".into(),
                description:r#"Trusted language server {"path":"src/lib.rs","sha256":"source hash","kind":"definition","line":1,"column":1} (or references)"#.into(),
                risk: Risk::Process,
            });
        }
        specs
    }

    async fn prepare(&self, call: &ToolCall) -> Result<Prepared> {
        let (tools, call) = (self.clone(), call.clone());
        spawn_blocking(move || tools.proposal(call)).await?
    }

    async fn execute(&self, prepared: Prepared, cancel: CancellationToken) -> Result<ToolResult> {
        self.dispatch(prepared, cancel, None).await
    }

    async fn execute_stream(
        &self,
        prepared: Prepared,
        cancel: CancellationToken,
        output: Sender<String>,
    ) -> Result<ToolResult> {
        self.dispatch(prepared, cancel, Some(output)).await
    }
}

impl LocalTools {
    async fn dispatch(
        &self,
        prepared: Prepared,
        cancel: CancellationToken,
        output: Option<Sender<String>>,
    ) -> Result<ToolResult> {
        ensure!(!cancel.is_cancelled(), "cancelled");
        let action = Action::parse(&prepared.call)?;
        let tools = self.clone();
        if let Action::LspSymbol(query) = action {
            return self.run_language(query, prepared.state, cancel).await;
        }
        if matches!(
            action,
            Action::RunProcess { .. }
                | Action::GitStatus {}
                | Action::GitLog {}
                | Action::GitDiff {}
        ) {
            let verification =
                spawn_blocking(move || process::CommandSpec::reviewed(&tools, &action));
            // Hashing a toolchain binary can outlast cancellation on a busy
            // machine. This worker only checks metadata and never spawns.
            let spec = tokio::select! {
                biased;
                _=cancel.cancelled()=>anyhow::bail!("cancelled"),
                result=verification=>result??,
            };
            ensure!(
                serde_json::to_value(&spec)? == prepared.state,
                "command changed after approval"
            );
            return spec.run(cancel, output).await;
        }
        spawn_blocking(move || match action {
            Action::FindSymbol { name, path } => tools.find_symbol(&name, path.as_deref(), &cancel),
            Action::RecoveryStatus {} => Ok(ToolResult::ok(tools.recovery_status()?)),
            Action::ApplyChanges(request) => tools.apply_batch(
                &request,
                prepared.state.as_str().context("missing batch preview")?,
                &cancel,
            ),
            Action::ReadFile { path, start, end } => {
                tools.read(&path, start.unwrap_or(1), end.unwrap_or(usize::MAX))
            }
            Action::ReadFiles { paths } => tools.read_files(&paths, &cancel),
            Action::SearchText { query } => tools.scan(Some(query), cancel),
            Action::Calculator { expression } => {
                Ok(ToolResult::ok(calculator::calculate(&expression)?))
            }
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
