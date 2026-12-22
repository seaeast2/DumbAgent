use std::{path::Path, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use reqwest::{Client, multipart};
use tokio::{fs::File, io::AsyncReadExt, time::sleep};
use tokio_util::sync::CancellationToken;

use super::{Runner, protocol::response};

const MAX_FILE: usize = 100 * 1024 * 1024;

impl Runner {
    /// The caller must authorize the file before invoking this adapter.
    /// Use media_bytes when the tool has already verified a snapshot.
    pub async fn media(
        &self,
        tool: &str,
        file: &Path,
        prompt: &str,
        cancel: CancellationToken,
    ) -> Result<String> {
        self.run(cancel, async {
            let handle = File::open(file).await.context("미디어 파일 열기 실패")?;
            let metadata = handle.metadata().await?;
            ensure!(
                metadata.is_file() && metadata.len() <= MAX_FILE as u64,
                "100 MiB 이하의 일반 파일이 필요합니다"
            );
            let mut bytes = Vec::with_capacity(metadata.len() as usize);
            handle
                .take(MAX_FILE as u64 + 1)
                .read_to_end(&mut bytes)
                .await?;
            self.upload(tool, bytes, prompt).await
        })
        .await
    }

    pub async fn media_bytes(
        &self,
        tool: &str,
        bytes: Vec<u8>,
        prompt: &str,
        cancel: CancellationToken,
    ) -> Result<String> {
        self.run(cancel, self.upload(tool, bytes, prompt)).await
    }

    async fn upload(&self, tool: &str, bytes: Vec<u8>, prompt: &str) -> Result<String> {
        ensure!(
            self.info.media,
            "Ubuntu --media 또는 Windows -Multimodal 빌드와 미디어 모델 설정이 필요합니다"
        );
        ensure!(
            (1..=MAX_FILE).contains(&bytes.len()),
            "미디어 파일은 1바이트 이상 100 MiB 이하여야 합니다"
        );
        ensure!(prompt.len() <= 16384, "미디어 질문은 16 KiB까지 허용합니다");
        // A sized part gives the server its required Content-Length. The
        // server sniffs the bytes, so we do not disclose the local filename.
        let part = multipart::Part::bytes(bytes).file_name("input.bin");
        let mut form = multipart::Form::new().part("file", part);
        let route = match tool {
            "transcribe" => {
                let model = self
                    .models
                    .iter()
                    .find(|m| m.role == "speech" && m.ready)
                    .context("음성 전사 모델이 준비되지 않았습니다")?;
                form = form
                    .text("model", model.id.clone())
                    .text("language", "ko")
                    .text("response_format", "verbose_json");
                "/v1/audio/transcriptions"
            }
            "analyze" => {
                if !prompt.is_empty() {
                    form = form.text("prompt", prompt.to_owned());
                }
                "/dr/v1/analyses"
            }
            _ => bail!("지원하지 않는 미디어 도구입니다"),
        };
        let url = format!("{}{route}", self.endpoint);
        let body = response(self.client.post(&url).multipart(form).send().await?).await?;
        if tool == "transcribe" {
            ensure!(body["text"].is_string(), "DumbRunner 전사 응답 오류");
            return Ok(body.to_string());
        }
        let id = body["id"]
            .as_str()
            .context("DumbRunner 분석 작업 ID 누락")?;
        ensure!(
            id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit()),
            "DumbRunner 분석 작업 ID 오류"
        );
        let job = Analysis {
            client: self.client.clone(),
            url: format!("{url}/{id}"),
        };
        job.poll().await
    }
}

struct Analysis {
    client: Client,
    url: String,
}

impl Analysis {
    async fn poll(&self) -> Result<String> {
        loop {
            let body = response(self.client.get(&self.url).send().await?).await?;
            match body["status"].as_str() {
                Some("queued" | "running") => sleep(Duration::from_millis(350)).await,
                Some("succeeded") if body["result"].is_object() => {
                    return Ok(body["result"].to_string());
                }
                Some("failed") => {
                    let err = &body["error"];
                    bail!(
                        "DumbRunner 분석 실패 ({}). {} {}",
                        err["status"],
                        err["code"].as_str().unwrap_or("unknown"),
                        err["message"].as_str().unwrap_or_default()
                    );
                }
                Some("cancelled") => bail!("DumbRunner 분석 취소"),
                _ => bail!("DumbRunner 분석 상태 오류"),
            }
        }
    }
}

impl Drop for Analysis {
    fn drop(&mut self) {
        // DELETE cancels unfinished work and releases completed results. Also
        // run on timeout or when an outer select drops the whole tool future.
        let request = self
            .client
            .delete(&self.url)
            .timeout(Duration::from_secs(3));
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                let _ = request.send().await;
            });
        }
    }
}
