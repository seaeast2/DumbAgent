//! Composition root shared by the terminal and desktop applications.
mod audio;
pub mod backup;
#[cfg(windows)]
mod credentials;
mod desktop_actions;
pub mod diagnostics;
mod extensions;
mod guidance;
mod import;
pub mod photos;
pub use import::AttachmentReview;
mod worktree;
pub use desktop_actions::ActionPolicy;
mod drafts;
mod mcp;
pub use mcp::RemoteServer;
mod memory;
mod research;
mod review;
pub mod schedule;
mod web;
mod web_cache;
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
pub use web::LOCAL_SEARXNG_ENDPOINT;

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
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub account_credentials: Vec<diagnostics::CredentialRef>,
    pub language_servers: Vec<dumbagent_tools::LanguageServer>,
    pub process_requirements: dumbagent_tools::ProcessRequirements,
    pub runner: RunnerConfig,
    pub workspace: PathBuf,
    pub data_dir: PathBuf,
    pub web: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub desktop_auto_web: bool,
    pub agent_loop: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub knowledge_engine: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub rich_content: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub web_images: bool,
    pub web_cache_days: u16,
    pub search_endpoint: Option<String>,
    pub claude_md: bool,
    pub trusted_git: Vec<PathBuf>,
    pub desktop_actions: ActionPolicy,
    pub mcp: BTreeMap<String, Program>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub remote_mcp: BTreeMap<String, RemoteServer>,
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
            account_credentials: Vec::new(),
            runner: RunnerConfig::default(),
            process_requirements: Default::default(),
            language_servers: vec![],
            workspace: env::current_dir().unwrap_or_default(),
            data_dir: home(),
            web: false,
            desktop_auto_web: false,
            agent_loop: false,
            knowledge_engine: false,
            rich_content: false,
            web_images: false,
            web_cache_days: 0,
            search_endpoint: None,
            claude_md: false,
            trusted_git: vec![],
            desktop_actions: ActionPolicy::default(),
            mcp: BTreeMap::new(),
            remote_mcp: BTreeMap::new(),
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
        let _usage = dumbagent_store::data_lease(&home(), false)?;
        let mut temp = tempfile::NamedTempFile::new_in(home())?;
        temp.write_all(toml::to_string_pretty(self)?.as_bytes())?;
        temp.as_file().sync_all()?;
        temp.persist(path)?;
        Ok(())
    }
}

#[derive(Clone)]
pub struct Runtime {
    sources: Arc<research::Sources>,
    desktop: Option<Arc<desktop_actions::StopGuard>>,
    pub config: Config,
    store: Arc<Store>,
    local: LocalTools,
    runner: Arc<OnceCell<Arc<Runner>>>,
    profiles: Arc<BTreeMap<String, Arc<OnceCell<Arc<Runner>>>>>,
    active: Arc<std::sync::RwLock<Option<ModelInfo>>>,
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
        )?
        .with_process_requirements(config.process_requirements)
        .with_language_servers(config.language_servers.clone());
        Ok(Self {
            sources: Default::default(),
            desktop: None,
            profiles: Arc::new(
                config
                    .runner
                    .profiles
                    .keys()
                    .map(|key| (key.clone(), Arc::new(OnceCell::new())))
                    .collect(),
            ),
            active: Default::default(),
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
    pub fn local(&self) -> &LocalTools {
        &self.local
    }
    pub fn history_page(&self, id: &str, after: u64, limit: usize) -> Result<Vec<Event>> {
        self.store.history_page(id, after, limit)
    }
    pub fn history_heads(&self, id: &str, before: Option<u64>, limit: usize) -> Result<Vec<Event>> {
        self.store.history_heads(id, before, limit)
    }
    pub fn history_event(&self, id: &str, seq: u64) -> Result<Event> {
        self.store.history_event(id, seq)
    }
    pub fn history_tail(&self, id: &str, limit: usize) -> Result<Vec<Event>> {
        self.store.history_tail(id, limit)
    }
    pub fn history_after(&self, session: &str, seq: u64) -> Result<Vec<Event>> {
        self.store.history(session, seq)
    }
    pub fn restore(&self, id: &str) -> Result<String> {
        let _lock = self.store.workspace_lock(&self.config.workspace)?;
        self.local.restore(id)
    }
    pub fn retire_checkpoint(&self, id: &str, confirm: bool) -> Result<String> {
        let _lock = self.store.workspace_lock(&self.config.workspace)?;
        self.local.retire_checkpoint(id, confirm)
    }
    pub fn fork(&self, session: &str, through_seq: Option<u64>) -> Result<String> {
        self.store.fork(session, through_seq)
    }
    pub fn export(&self, session: &str) -> Result<String> {
        Ok(serde_json::to_string_pretty(&self.history(session)?)?)
    }
    pub fn delete(&self, session: &str) -> Result<()> {
        self.store.delete(session)?;
        if let Some(runner) = self.runner.get() {
            runner.invalidate_prefix();
        }
        for profile in self.profiles.values() {
            if let Some(runner) = profile.get() {
                runner.invalidate_prefix();
            }
        }
        Ok(())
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
    pub fn model_info(&self) -> Option<ModelInfo> {
        self.active
            .read()
            .ok()?
            .clone()
            .or_else(|| self.runner.get().map(|r| r.info()))
    }
    pub async fn diagnose(&self) -> Result<String> {
        self.diagnose_with(Some(180), CancellationToken::new())
            .await
    }
    pub async fn diagnose_with(
        &self,
        probe: Option<u64>,
        cancel: CancellationToken,
    ) -> Result<String> {
        let runner = self.connect().await?;
        let report = runner.diagnose_with(probe, cancel).await?;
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
        self.close_browser().await;
        self.stop_runners().await;
    }

    /// Called by the idle desktop worker before testing a new local model.
    /// If the probe fails, reconnect the previous configuration on demand.
    pub async fn release_models(&mut self) {
        self.stop_runners().await;
        self.runner = Default::default();
        self.profiles = Arc::new(
            self.profiles
                .keys()
                .map(|key| (key.clone(), Arc::new(OnceCell::new())))
                .collect(),
        );
        self.active = Default::default();
    }

    async fn stop_runners(&self) {
        for cell in self.profiles.values() {
            if let Some(r) = cell.get() {
                r.shutdown().await;
            }
        }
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
        self.start_with_photos(session, prompt, mode, Vec::new(), false)
            .await
    }
    pub async fn start_with_photos(
        &self,
        session: Option<String>,
        prompt: String,
        mode: Mode,
        photos: Vec<agent_core::Photo>,
        gallery_only: bool,
    ) -> Result<AgentHandle> {
        ensure!(
            self.config.rich_content || (photos.is_empty() && !gallery_only),
            "사진 표시가 꺼져 있습니다."
        );
        ensure!(
            photos.len() <= 8 && (!gallery_only || !photos.is_empty()),
            "사진은 한 번에 1~8장까지 선택하세요."
        );
        ensure!(
            photos
                .iter()
                .filter_map(|p| p.bytes.as_ref())
                .map(|b| b.len())
                .sum::<usize>()
                <= 32 * 1024 * 1024,
            "한 번에 32 MiB까지 선택하세요."
        );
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
        let agent = if gallery_only {
            Agent {
                model: Arc::new(Direct),
                tools: Arc::new(extensions::Tools(self.clone())),
                store: self.store.clone(),
                workspace: self.config.workspace.clone(),
                instructions: String::new(),
                limits: Limits::default(),
            }
        } else {
            self.prepare_agent(&prompt, mode).await?
        };
        agent.start_with_knowledge(
            session,
            prompt,
            mode,
            self.config.agent_loop,
            self.config.knowledge_engine,
            agent_core::DisplayOptions {
                enabled: self.config.rich_content,
                photos,
                gallery_only,
            },
        )
    }

    // A worker can wait for model startup without holding the schedule
    // state lock, then recheck the occurrence immediately before dispatch.
    async fn prepare_agent(&self, prompt: &str, mode: Mode) -> Result<Agent> {
        let mut turn_runtime = self.clone();
        turn_runtime.sources = Default::default();
        let purpose =
            if prompt.starts_with("/tool transcribe ") || prompt.starts_with("/tool analyze ") {
                "media"
            } else {
                match mode {
                    Mode::Chat => "chat",
                    Mode::ReadOnly => "search",
                    Mode::Edit => "edit",
                }
            };
        if !self.config.runner.llama_cpp
            && self.config.runner.model.is_none()
            && self.config.runner.endpoint.is_none()
            && let Some(cell) = self.profiles.get(purpose)
        {
            turn_runtime.runner = cell.clone();
            turn_runtime.config.runner = self.config.runner.for_task(purpose);
        }
        let model: Arc<dyn ModelProvider> = if prompt.starts_with("/tool ")
            && !matches!(
                prompt.split_whitespace().nth(1),
                Some("transcribe" | "analyze" | "delegate")
            ) {
            Arc::new(Direct)
        } else {
            let runner = turn_runtime.connect().await?;
            if let Ok(mut current) = self.active.write() {
                *current = Some(runner.info());
            }
            runner
        };
        let instructions = self.guidance("");
        Ok(Agent {
            model,
            tools: Arc::new(extensions::Tools(turn_runtime)),
            store: self.store.clone(),
            workspace: self.config.workspace.clone(),
            instructions,
            limits: Limits {
                max_tools: self.config.max_tools,
                max_tokens: self.config.max_tokens,
                timeout: std::time::Duration::from_secs(self.config.timeout_secs),
            },
        })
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
