//! Composition root shared by the terminal and desktop applications.
mod desktop_actions;
mod extensions;
mod guidance;
mod worktree;
pub use desktop_actions::ActionPolicy;
mod mcp;
mod review;
pub mod schedule;
mod web;
pub use agent_core::SessionSummary;
use agent_core::{
    Agent, AgentHandle, Event, Limits, Mode, ModelInfo, ModelProvider, ModelReply, ModelRequest,
    SessionStore, ToolExecutor, ToolSpec,
};
use anyhow::{Context, Result, ensure};
use async_trait::async_trait;
use dumbagent_runner::Runner;
pub use dumbagent_runner::RunnerConfig;
use dumbagent_store::Store;
use dumbagent_tools::LocalTools;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, env, fs, io::Write, path::PathBuf, sync::Arc};
use tokio::sync::OnceCell;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Program {
    pub executable: PathBuf,
    #[serde(default)]
    pub args: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub runner: RunnerConfig,
    pub workspace: PathBuf,
    pub data_dir: PathBuf,
    pub web: bool,
    pub search_endpoint: Option<String>,
    pub claude_md: bool,
    pub trusted_git: Vec<PathBuf>,
    pub desktop_actions: ActionPolicy,
    pub mcp: BTreeMap<String, Program>,
    pub hooks: BTreeMap<String, Program>,
    pub after_tools: BTreeMap<String, String>,
    pub skills: BTreeMap<String, PathBuf>,
    pub max_tools: usize,
    pub max_tokens: usize,
    pub timeout_secs: u64,
}

fn home() -> PathBuf {
    if let Some(path) = env::var_os("DUMBAGENT_HOME") {
        return path.into();
    }
    env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|s| PathBuf::from(s).join(".local/share")))
        .unwrap_or_else(env::temp_dir)
        .join("DumbAgent")
}
impl Default for Config {
    fn default() -> Self {
        Self {
            runner: RunnerConfig::default(),
            workspace: env::current_dir().unwrap_or_default(),
            data_dir: home(),
            web: false,
            search_endpoint: None,
            claude_md: false,
            trusted_git: vec![],
            desktop_actions: ActionPolicy::default(),
            mcp: BTreeMap::new(),
            hooks: BTreeMap::new(),
            after_tools: BTreeMap::new(),
            skills: BTreeMap::new(),
            max_tools: 12,
            max_tokens: 65_536,
            timeout_secs: 1800,
        }
    }
}
impl Config {
    pub fn path() -> PathBuf {
        home().join("config.toml")
    }
    pub fn load() -> Result<Self> {
        let path = Self::path();
        ensure!(path.is_absolute(), "DUMBAGENT_HOME은 절대 경로여야 합니다");
        match fs::read_to_string(&path) {
            Ok(text) => {
                toml::from_str(&text).with_context(|| format!("설정 파일 확인: {}", path.display()))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }
    pub fn save(&self) -> Result<()> {
        let path = Self::path();
        ensure!(path.is_absolute(), "설정 경로는 절대 경로여야 합니다");
        fs::create_dir_all(home())?;
        let mut temp = tempfile::NamedTempFile::new_in(home())?;
        temp.write_all(toml::to_string_pretty(self)?.as_bytes())?;
        temp.as_file().sync_all()?;
        temp.persist(path)?;
        Ok(())
    }
}

#[derive(Clone)]
pub struct Runtime {
    pub config: Config,
    store: Arc<Store>,
    local: LocalTools,
    runner: Arc<OnceCell<Arc<Runner>>>,
}
impl Runtime {
    pub fn open(mut config: Config) -> Result<Self> {
        ensure!(
            config.workspace.is_dir(),
            "작업 폴더가 없습니다: {}",
            config.workspace.display()
        );
        ensure!(
            config.data_dir.is_absolute(),
            "앱 데이터 경로는 절대 경로여야 합니다"
        );
        ensure!(
            (1..=128).contains(&config.max_tools)
                && (1..=86400).contains(&config.timeout_secs)
                && config.max_tokens > 0,
            "실행 한도를 확인하세요"
        );
        for (tool, hook) in &config.after_tools {
            ensure!(
                !tool.is_empty() && tool != "run_hook" && config.hooks.contains_key(hook),
                "등록된 도구 후크를 확인하세요. {tool} → {hook}"
            );
        }
        config.workspace = config.workspace.canonicalize()?;
        let store = Arc::new(Store::open(&config.data_dir)?);
        ensure!(
            !config
                .data_dir
                .canonicalize()?
                .starts_with(&config.workspace),
            "DumbAgent 개인 정보 저장 위치를 작업 폴더 밖으로 옮겨 주세요"
        );
        let local = LocalTools::with_checkpoints(
            config.workspace.clone(),
            config.data_dir.join("checkpoints"),
        )?;
        Ok(Self {
            config,
            store,
            local,
            runner: Arc::new(OnceCell::new()),
        })
    }
    pub fn sessions(&self) -> Result<Vec<SessionSummary>> {
        self.store.sessions()
    }
    pub fn history(&self, session: &str) -> Result<Vec<Event>> {
        self.store.history(session, 0)
    }
    pub fn history_after(&self, session: &str, seq: u64) -> Result<Vec<Event>> {
        self.store.history(session, seq)
    }
    pub fn restore(&self, id: &str) -> Result<String> {
        let _lock = self.store.workspace_lock(&self.config.workspace)?;
        self.local.restore(id)
    }
    pub fn fork(&self, session: &str, through_seq: Option<u64>) -> Result<String> {
        self.store.fork(session, through_seq)
    }
    pub fn export(&self, session: &str) -> Result<String> {
        Ok(serde_json::to_string_pretty(&self.history(session)?)?)
    }
    pub fn delete(&self, session: &str) -> Result<()> {
        self.store.delete(session)
    }
    pub fn specs(&self) -> Vec<ToolSpec> {
        extensions::Tools(self.clone()).specs()
    }
    async fn connect(&self) -> Result<Arc<Runner>> {
        self.runner
            .get_or_try_init(|| async {
                Runner::connect(self.config.runner.clone())
                    .await
                    .map(Arc::new)
            })
            .await
            .cloned()
    }
    pub async fn diagnose(&self) -> Result<String> {
        let runner = self.connect().await?;
        let report = runner.diagnose().await?;
        Ok(format!(
            "{report}\n작업 폴더 {}\n세션 DB {}\n웹 {} · 셸 OS 격리 미적용 · 외부 프로세스는 건별 승인 필요",
            self.config.workspace.display(),
            self.config.data_dir.display(),
            if self.config.web {
                "승인 필요"
            } else {
                "꺼짐"
            }
        ))
    }
    pub async fn shutdown(&self) {
        if let Some(runner) = self.runner.get() {
            runner.shutdown().await;
        }
    }
    pub async fn start(
        &self,
        session: Option<String>,
        prompt: String,
        mode: Mode,
    ) -> Result<AgentHandle> {
        if let Some(key) = session.as_ref() {
            let found = self
                .sessions()?
                .into_iter()
                .find(|s| s.id == *key)
                .context("세션을 찾을 수 없습니다")?;
            ensure!(
                found.workspace == self.config.workspace,
                "다른 프로젝트의 세션입니다"
            );
        }
        let model: Arc<dyn ModelProvider> = if prompt.starts_with("/tool ")
            && !matches!(
                prompt.split_whitespace().nth(1),
                Some("transcribe" | "analyze" | "delegate")
            ) {
            Arc::new(Direct)
        } else {
            self.connect().await?
        };
        let instructions = self.guidance("");
        let agent = Agent {
            model,
            tools: Arc::new(extensions::Tools(self.clone())),
            store: self.store.clone(),
            workspace: self.config.workspace.clone(),
            instructions,
            limits: Limits {
                max_tools: self.config.max_tools,
                max_tokens: self.config.max_tokens,
                timeout: std::time::Duration::from_secs(self.config.timeout_secs),
            },
        };
        agent.start(session, prompt, mode)
    }
}

struct Direct;
#[async_trait]
impl ModelProvider for Direct {
    fn info(&self) -> ModelInfo {
        ModelInfo::default()
    }
    async fn generate(&self, _: ModelRequest, _: CancellationToken) -> Result<ModelReply> {
        anyhow::bail!("직접 도구 요청은 추론을 사용하지 않습니다")
    }
}
