use std::time::Duration;

use agent_core::{ModelInfo, ModelReply, ModelRequest};
use anyhow::{Context, Result, bail, ensure};
use reqwest::{Client, Response, StatusCode, Url};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Runner, RunnerModel};

pub(crate) fn loopback(input: &str) -> Result<String> {
    let url = Url::parse(input).context("DumbRunner 주소에 http://와 포트를 지정하세요")?;
    ensure!(
        url.scheme() == "http"
            && url.username().is_empty()
            && url.password().is_none()
            && url.path() == "/"
            && url.query().is_none()
            && url.fragment().is_none()
            && url.port() != Some(0),
        "DumbRunner는 경로·인증 정보가 없는 로컬 HTTP 주소만 허용합니다"
    );
    // Pin localhost to a literal, regardless of DNS and the hosts file.
    let host = match url.host_str() {
        Some("127.0.0.1" | "localhost") => "127.0.0.1",
        Some("[::1]") => "[::1]",
        _ => bail!("DumbRunner는 127.0.0.1 또는 [::1]에서만 연결할 수 있습니다"),
    };
    Ok(format!("http://{host}:{}", url.port().unwrap_or(80)))
}

pub(crate) async fn response(mut reply: Response) -> Result<Value> {
    const MAX_BODY: usize = 8 * 1024 * 1024;
    let status = reply.status();
    let mut body = Vec::new();
    while let Some(chunk) = reply.chunk().await? {
        ensure!(
            body.len() + chunk.len() <= MAX_BODY,
            "DumbRunner 응답이 너무 큽니다"
        );
        body.extend_from_slice(&chunk);
    }
    let parsed = serde_json::from_slice::<Value>(&body);
    if !status.is_success() {
        let error = parsed.unwrap_or_default();
        let code = error["error"]["code"].as_str().unwrap_or("http_error");
        let message = error["error"]["message"].as_str().unwrap_or_default();
        bail!("DumbRunner HTTP {status} {code} {message}");
    }
    parsed.context("DumbRunner JSON 응답이 올바르지 않습니다")
}

pub(crate) async fn discover(client: &Client, endpoint: &str) -> Result<Vec<RunnerModel>> {
    let health = response(client.get(format!("{endpoint}/health")).send().await?).await?;
    ensure!(
        health["status"] == "ok" && health["ready"] == true,
        "DumbRunner 서버가 준비되지 않았습니다"
    );
    let registry = response(client.get(format!("{endpoint}/v1/models")).send().await?).await?;
    serde_json::from_value(registry["data"].clone())
        .context("DumbRunner 모델 목록을 읽을 수 없습니다")
}

pub(crate) fn choose(models: &[RunnerModel], id: Option<&str>) -> Result<ModelInfo> {
    let model = models
        .iter()
        .find(|m| match id {
            Some(name) => m.id == name && matches!(m.role.as_str(), "text" | "radio"),
            None => m.role == "text",
        })
        .with_context(|| format!("등록된 채팅 모델이 없습니다. {}", id.unwrap_or("role=text")))?;
    ensure!(model.ready, "DumbRunner 모델 파일이 없습니다. {}", model.id);
    ensure!(
        !model.id.is_empty() && (128..=262144).contains(&model.context),
        "DumbRunner 모델 등록 정보가 올바르지 않습니다"
    );
    Ok(ModelInfo {
        id: model.id.clone(),
        context: model.context,
        backend: model.backend.clone(),
        media: models
            .iter()
            .any(|m| m.ready && matches!(m.role.as_str(), "speech" | "vision")),
    })
}

#[derive(Deserialize)]
struct Completion {
    model: String,
    choices: [Choice; 1],
    usage: Usage,
}

#[derive(Deserialize)]
struct Choice {
    message: Message,
    finish_reason: String,
}

#[derive(Deserialize)]
struct Message {
    role: String,
    content: String,
}

#[derive(Deserialize)]
struct Usage {
    prompt_tokens: usize,
    completion_tokens: usize,
}

impl Runner {
    pub(crate) async fn chat(&self, request: ModelRequest) -> Result<ModelReply> {
        ensure!(!request.user.is_empty(), "메시지가 비어 있습니다");
        ensure!(
            request.max_tokens < self.info.context && (1..=32768).contains(&request.max_tokens),
            "context_length_exceeded 출력 토큰 예산을 줄이세요"
        );
        ensure!(
            request.user.len() + request.system.len() <= 1024 * 1024,
            "context_length_exceeded 메시지 합계가 1 MiB를 초과합니다"
        );
        let mut messages = Vec::with_capacity(2);
        if !request.system.is_empty() {
            messages.push(json!({"role":"system", "content":request.system}));
        }
        messages.push(json!({"role":"user", "content":request.user}));
        let mut body = json!({
            "model": self.info.id, "messages": messages, "temperature": 0,
            "max_tokens": request.max_tokens,
        });
        if request.json {
            body["response_format"] = json!({"type":"json_object"});
        }
        let bytes = serde_json::to_vec(&body)?;
        ensure!(
            bytes.len() <= 4 * 1024 * 1024,
            "context_length_exceeded JSON 본문이 4 MiB를 초과합니다"
        );
        let url = format!("{}/v1/chat/completions", self.endpoint);
        let mut retries = 0;
        let reply = loop {
            let response = self
                .client
                .post(&url)
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(bytes.clone())
                .send()
                .await?;
            if response.status() != StatusCode::TOO_MANY_REQUESTS || retries == 2 {
                break response;
            }
            retries += 1;
            tokio::time::sleep(Duration::from_millis(250 * retries)).await;
        };
        let completion: Completion = serde_json::from_value(response(reply).await?)
            .context("DumbRunner 채팅 응답 형식 오류")?;
        let [choice] = completion.choices;
        ensure!(
            completion.model == self.info.id && choice.message.role == "assistant",
            "DumbRunner 채팅 응답 모델 또는 역할 불일치"
        );
        ensure!(
            matches!(choice.finish_reason.as_str(), "stop" | "length"),
            "알 수 없는 종료 사유"
        );
        if request.json && choice.finish_reason == "stop" {
            ensure!(
                serde_json::from_str::<Value>(&choice.message.content).is_ok_and(|v| v.is_object()),
                "invalid_json_output 완전한 JSON 객체가 필요합니다"
            );
        }
        Ok(ModelReply {
            text: choice.message.content,
            finish_reason: choice.finish_reason,
            prompt_tokens: completion.usage.prompt_tokens,
            completion_tokens: completion.usage.completion_tokens,
            queue_ms: 0,
        })
    }
}
