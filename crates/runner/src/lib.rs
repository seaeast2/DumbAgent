//! Local-only adapter. Extensions are opt-in and negotiated at connection time.
mod extensions;
mod media;
mod process;
mod protocol;
#[cfg(test)]
mod tests;

use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::{Duration, Instant},
};

use agent_core::{ModelInfo, ModelProvider, ModelReply, ModelRequest};
use anyhow::{Context, Result, bail, ensure};
use async_trait::async_trait;
use process::Server;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use tokio::{sync::Mutex, time::timeout};
use tokio_util::sync::CancellationToken;

pub use extensions::Features;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RunnerProfile {
    pub model: Option<String>,
    pub endpoint: Option<String>,
    pub exe: Option<PathBuf>,
    pub config: Option<PathBuf>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RunnerConfig {
    /// Keep the native executable and JSON catalog intact when switching engines.
    pub llama_cpp: bool,
    pub llama_server: PathBuf,
    pub llama_gguf: PathBuf,
    pub exe: PathBuf,
    pub config: PathBuf,
    /// Some means attach only. Never launch or stop a user-managed server.
    pub endpoint: Option<String>,
    pub model: Option<String>,
    pub profiles: BTreeMap<String, RunnerProfile>,
    pub features: Features,
}

impl RunnerConfig {
    /// Profiles are chosen once per task. Never run an executable from a
    /// profile when the user explicitly selected a model or attached endpoint.
    pub fn for_task(&self, task: &str) -> Self {
        let mut selected = self.clone();
        if !self.llama_cpp
            && self.model.is_none()
            && self.endpoint.is_none()
            && let Some(profile) = self.profiles.get(task)
        {
            selected.model.clone_from(&profile.model);
            selected.endpoint.clone_from(&profile.endpoint);
            if let Some(exe) = &profile.exe {
                selected.exe.clone_from(exe);
            }
            if let Some(config) = &profile.config {
                selected.config.clone_from(config);
            }
        }
        selected
    }
}

impl Default for RunnerConfig {
    fn default() -> Self {
        // Only trust the installation directory. The project may contain arbitrary executables.
        let root = std::env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(|dir| dir.join("runner")))
            .unwrap_or_default();
        let (exe, config) = if root.is_absolute() {
            (
                root.join(format!("DumbRunner{}", std::env::consts::EXE_SUFFIX)),
                root.join("configs/text.json"),
            )
        } else {
            (PathBuf::new(), PathBuf::new())
        };
        #[cfg(windows)]
        let (exe, config) = if !exe.is_file() && !config.is_file() {
            let legacy = PathBuf::from(r"D:\Works\Cpp\DumbRunner");
            (
                legacy.join("build/media-cpu/DumbRunner.exe"),
                legacy.join("configs/multimodal.json"),
            )
        } else {
            (exe, config)
        };
        Self {
            llama_cpp: false,
            llama_server: PathBuf::new(),
            llama_gguf: PathBuf::new(),
            exe,
            config,
            endpoint: None,
            model: None,
            profiles: BTreeMap::new(),
            features: Features::default(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RunnerModel {
    pub id: String,
    pub role: String,
    pub context: usize,
    pub backend: String,
    pub ready: bool,
    pub resident: bool,
    #[serde(default)]
    pub thinking_tokens: usize,
    #[serde(default)]
    pub decision_v1: bool,
}

pub struct Runner {
    llama_cpp: bool,
    client: Client,
    endpoint: String,
    models: Vec<RunnerModel>,
    info: ModelInfo,
    server: Mutex<Option<Server>>,
    queue: Mutex<()>,
    stopped: CancellationToken,
    features: Features,
    native_sse: bool,
    cache_id: String,
    cache_generation: AtomicU64,
    startup_ms: Option<u64>,
    connection_ms: u64,
    discovery_ms: u64,
    out_of_memory: AtomicBool,
}

impl Runner {
    pub async fn connect(config: RunnerConfig) -> Result<Self> {
        let client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .http1_only()
            .pool_max_idle_per_host(0)
            .connect_timeout(Duration::from_secs(3))
            .build()?;
        let start = Instant::now();
        let llama_cpp = config.llama_cpp;
        let (server, endpoint) = match config.endpoint {
            Some(addr) => (None, protocol::loopback(&addr)?),
            None if llama_cpp => {
                let (child, endpoint) =
                    Server::start(&config.llama_server, &config.llama_gguf, true)
                        .await
                        .context(
                            "llama.cpp 기동 실패. llama-server 실행 파일과 GGUF 경로를 확인하세요.",
                        )?;
                (Some(child), endpoint)
            }
            None => {
                let (child, endpoint) = Server::start(&config.exe, &config.config, false)
                    .await
                    .context("DumbRunner 기동 실패. Ubuntu에서는 런타임 라이브러리를 확인하거나 CPU 전용 패키지를 사용하세요. 설정에서 실행 파일과 모델 설정 경로를 확인하세요. CLI에서는 --runner와 --runner-config 또는 이미 실행 중인 로컬 서버의 --endpoint를 지정하세요.")?;
                (Some(child), endpoint)
            }
        };
        let startup_ms = server.as_ref().map(|_| start.elapsed().as_millis() as u64);
        let (models, connection_ms, discovery_ms) = timeout(
            Duration::from_secs(10),
            protocol::discover(&client, &endpoint, llama_cpp),
        )
        .await
        .context("로컬 서버 상태 확인 시간 초과")??;
        let info = protocol::choose(&models, config.model.as_deref())?;
        let (mut features, native_sse) = if llama_cpp {
            (Features::default(), false)
        } else {
            config.features.negotiate(&client, &endpoint, &info).await?
        };
        // External servers can outlive local data deletion.
        features.prefix_cache &= server.is_some();
        Ok(Self {
            llama_cpp,
            client,
            endpoint,
            models,
            info,
            server: Mutex::new(server),
            queue: Mutex::new(()),
            stopped: CancellationToken::new(),
            features,
            native_sse,
            cache_id: agent_core::id(),
            cache_generation: AtomicU64::new(0),
            startup_ms,
            connection_ms,
            discovery_ms,
            out_of_memory: AtomicBool::new(false),
        })
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// Retire the server-side scope on cancellation, invalid output and
    /// history deletion, even when the last network frame never reaches us.
    pub fn invalidate_prefix(&self) {
        self.cache_generation.fetch_add(1, Ordering::Relaxed);
    }

    /// Snapshot of the registry at connection time. A resident model can
    /// change when the same runner is used for media or by other applications.
    pub fn models(&self) -> &[RunnerModel] {
        &self.models
    }

    pub fn features(&self) -> &Features {
        &self.features
    }

    pub fn speech(&self) -> bool {
        self.models.iter().any(|m| m.role == "speech" && m.ready)
    }
    pub fn vision(&self) -> bool {
        self.models.iter().any(|m| m.role == "vision" && m.ready)
    }

    pub async fn shutdown(&self) {
        self.stopped.cancel();
        if let Some(server) = self.server.lock().await.take() {
            server.stop().await;
        }
    }

    pub async fn diagnose(&self) -> Result<String> {
        self.diagnose_with(Some(180), CancellationToken::new())
            .await
    }

    pub async fn diagnose_with(
        &self,
        probe_seconds: Option<u64>,
        cancel: CancellationToken,
    ) -> Result<String> {
        ensure!(
            !self.stopped.is_cancelled() && !cancel.is_cancelled(),
            "로컬 러너 진단 취소"
        );
        let launch = self.startup_ms.map_or_else(
            || "기존 서버".to_owned(),
            |t| format!("직접 실행 · 기동 {t}ms"),
        );
        let model = self
            .models
            .iter()
            .find(|m| m.id == self.info.id)
            .context("모델 발견 실패")?;
        let engine = if self.llama_cpp {
            "llama.cpp"
        } else {
            "DumbRunner"
        };
        let mut report = format!(
            "{engine} {launch} {} · 연결 {}ms · 목록 {}ms · 모델 {} · 요청 backend={} · context={} · speech={} · vision={} · 가중치 파일 있음 · {} · 기능 {} · 도구 SSE={} · 기본 시험 180초 / 일반 턴 1800초",
            self.endpoint,
            self.connection_ms,
            self.discovery_ms,
            self.info.id,
            self.info.backend,
            self.info.context,
            self.speech(),
            self.vision(),
            if model.resident {
                "연결 시 상주"
            } else {
                "로드 시 다른 상주 모델이 해제될 수 있음"
            },
            serde_json::to_string(&self.features)?,
            self.native_sse
        );
        let Some(seconds) = probe_seconds else {
            report.push_str(" · 해시 검증 및 추론 미실행");
            return Ok(report);
        };
        ensure!(
            (1..=1800).contains(&seconds),
            "시험 추론 제한은 1~1800초입니다"
        );
        let request = ModelRequest {
            system: "Reply briefly in a single JSON object.".into(),
            user: r#"Reply with {"ok":true}"#.into(),
            max_tokens: 64,
            json: true,
            ..Default::default()
        };
        for stage in ["첫 요청", "재요청"] {
            let start = Instant::now();
            let reply = timeout(
                Duration::from_secs(seconds),
                self.generate(request.clone(), cancel.clone()),
            )
            .await
            .with_context(|| {
                format!("{report} · {stage} 시간 초과 ({seconds}초), 최대 1800초까지 연장 가능")
            })?
            .map_err(|e| anyhow::anyhow!("{report} · {stage} 실패 {e:#}"))?;
            ensure!(
                reply.finish_reason == "stop",
                "{report} · {stage} 시험 추론 응답이 잘렸습니다"
            );
            if let Some(stats) = &reply.stats
                && let (Some(cpu), Some(gpu)) =
                    (stats["cpu_layers"].as_u64(), stats["gpu_layers"].as_u64())
            {
                report.push_str(&format!(
                    "\n{stage} 실제 배치 · CPU {cpu} / GPU {gpu} 레이어"
                ));
            }
            if let Some(stats) = &reply.stats
                && let (Some(tps), Some(decode_ms)) =
                    (stats["decode_tps"].as_f64(), stats["decode_ms"].as_f64())
                && tps.is_finite()
                && decode_ms.is_finite()
            {
                report.push_str(&format!(
                    "\n{stage} 생성 속도 · {tps:.1} tok/s (디코딩 {decode_ms:.1}ms)"
                ));
            }
            let metrics = reply
                .stats
                .map_or_else(|| "미측정".to_owned(), |v| v.to_string());
            report.push_str(&format!("\n{stage} JSON 추론 성공 {}ms (입력 {} / 출력 {} 토큰) · 클라이언트 대기 {}ms · 서버 {metrics}",
                start.elapsed().as_millis(),reply.prompt_tokens,reply.completion_tokens,reply.queue_ms));
        }
        Ok(report)
    }

    // DumbRunner shares one inference worker between text, speech and vision.
    // Drop an in-flight HTTP/1 request on cancellation and ignore late results.
    async fn run<T>(
        &self,
        cancel: CancellationToken,
        operation: impl Future<Output = Result<T>>,
    ) -> Result<T> {
        tokio::select! {
            biased;
            _ = self.stopped.cancelled() => bail!("로컬 러너 연결이 닫혔습니다"),
            _ = cancel.cancelled() => bail!("로컬 러너 요청 취소"),
            result = async {
                let _slot = self.queue.lock().await;
                ensure!(!self.out_of_memory.load(Ordering::Relaxed),"로컬 러너 메모리 부족으로 큐 중지. 문맥을 줄이거나 CPU 프로필을 선택하고 다시 연결하세요");
                if let Some(server) = self.server.lock().await.as_mut() {
                    server.check_alive()?;
                }
                let result=timeout(Duration::from_secs(1810), operation).await.context("로컬 러너 추론 시간 초과")?;
                if let Err(err)=&result && err.downcast_ref::<protocol::MemoryLimit>().is_some() {
                    self.out_of_memory.store(true,Ordering::Relaxed);
                }
                result
            } => result,
        }
    }
}

struct PrefixGuard<'a>(Option<&'a Runner>);

impl Drop for PrefixGuard<'_> {
    fn drop(&mut self) {
        if let Some(runner) = self.0 {
            runner.invalidate_prefix();
        }
    }
}

#[async_trait]
impl ModelProvider for Runner {
    fn info(&self) -> ModelInfo {
        self.info.clone()
    }

    async fn generate(
        &self,
        request: ModelRequest,
        cancel: CancellationToken,
    ) -> Result<ModelReply> {
        let queued = std::time::Instant::now();
        let mut guard = PrefixGuard(self.features.prefix_cache.then_some(self));
        let reply = self
            .run(cancel, async move {
                let queue_ms = queued.elapsed().as_millis() as u64;
                let mut reply = self.chat(request).await?;
                reply.queue_ms = queue_ms;
                Ok(reply)
            })
            .await?;
        if reply.finish_reason == "stop" {
            guard.0 = None;
        }
        Ok(reply)
    }
}
