//! Local-only adapter for DumbRunner's single-turn HTTP protocol.
mod media;
mod process;
mod protocol;
#[cfg(test)]
mod tests;

use std::{path::PathBuf, time::Duration};

use agent_core::{ModelInfo, ModelProvider, ModelReply, ModelRequest};
use anyhow::{Context, Result, bail, ensure};
use async_trait::async_trait;
use process::Server;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use tokio::{sync::Mutex, time::timeout};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct RunnerConfig {
    pub exe: PathBuf,
    pub config: PathBuf,
    /// Some means attach only. Never launch or stop a user-managed server.
    pub endpoint: Option<String>,
    pub model: Option<String>,
}

impl Default for RunnerConfig {
    fn default() -> Self {
        let root = PathBuf::from(r"D:\Works\Cpp\DumbRunner");
        Self {
            exe: root.join("build/media-cpu/DumbRunner.exe"),
            config: root.join("configs/multimodal.json"),
            endpoint: None,
            model: None,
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
}

pub struct Runner {
    client: Client,
    endpoint: String,
    models: Vec<RunnerModel>,
    info: ModelInfo,
    server: Mutex<Option<Server>>,
    queue: Mutex<()>,
    stopped: CancellationToken,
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
        let (server, endpoint) = match config.endpoint {
            Some(addr) => (None, protocol::loopback(&addr)?),
            None => {
                let (child, endpoint) = Server::start(&config.exe, &config.config).await?;
                (Some(child), endpoint)
            }
        };
        let models = timeout(
            Duration::from_secs(10),
            protocol::discover(&client, &endpoint),
        )
        .await
        .context("DumbRunner 상태 확인 시간 초과")??;
        let info = protocol::choose(&models, config.model.as_deref())?;
        Ok(Self {
            client,
            endpoint,
            models,
            info,
            server: Mutex::new(server),
            queue: Mutex::new(()),
            stopped: CancellationToken::new(),
        })
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// Snapshot of the registry at connection time. A resident model can
    /// change when the same runner is used for media or by other applications.
    pub fn models(&self) -> &[RunnerModel] {
        &self.models
    }

    pub async fn shutdown(&self) {
        self.stopped.cancel();
        if let Some(server) = self.server.lock().await.take() {
            server.stop().await;
        }
    }

    pub async fn diagnose(&self) -> Result<String> {
        let request = ModelRequest {
            system: "Reply briefly in a single JSON object.".into(),
            user: r#"Reply with {"ok":true}"#.into(),
            max_tokens: 64,
            json: true,
        };
        let reply = timeout(
            Duration::from_secs(180),
            self.generate(request, CancellationToken::new()),
        )
        .await
        .context("DumbRunner 모델 로드·추론 시간 초과")??;
        ensure!(
            reply.finish_reason == "stop",
            "DumbRunner 시험 추론 응답이 잘렸습니다"
        );
        let mode = if self.server.lock().await.is_some() {
            "직접 실행"
        } else {
            "기존 서버"
        };
        Ok(format!(
            "DumbRunner {mode} {} · 모델 {} · backend={} · context={} · media={} · JSON 추론 성공 (입력 {} / 출력 {} 토큰) · 스트리밍 및 네이티브 도구 호출 미지원",
            self.endpoint,
            self.info.id,
            self.info.backend,
            self.info.context,
            self.info.media,
            reply.prompt_tokens,
            reply.completion_tokens
        ))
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
            _ = self.stopped.cancelled() => bail!("DumbRunner 연결이 닫혔습니다"),
            _ = cancel.cancelled() => bail!("DumbRunner 요청 취소"),
            result = async {
                let _slot = self.queue.lock().await;
                if let Some(server) = self.server.lock().await.as_mut() {
                    server.check_alive()?;
                }
                timeout(Duration::from_secs(1810), operation).await.context("DumbRunner 추론 시간 초과")?
            } => result,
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
        self.run(cancel, async move {
            let queue_ms = queued.elapsed().as_millis() as u64;
            let mut reply = self.chat(request).await?;
            reply.queue_ms = queue_ms;
            Ok(reply)
        })
        .await
    }
}
