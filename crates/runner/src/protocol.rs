use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use agent_core::{ModelInfo, ModelReply, ModelRequest};
use anyhow::{Context, Result, bail, ensure};
use reqwest::{Client, Response, StatusCode, Url};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Runner, RunnerModel};

#[derive(Debug)]
pub(crate) struct MemoryLimit;

impl std::fmt::Display for MemoryLimit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("로컬 러너 HTTP 503 out_of_memory. 메모리 부족으로 큐 중지. 문맥 축소 또는 CPU 프로필 변경 후 다시 연결하세요")
    }
}
impl std::error::Error for MemoryLimit {}

pub(crate) fn loopback(input: &str) -> Result<String> {
    let url = Url::parse(input).context("로컬 러너 주소에 http://와 포트를 지정하세요")?;
    ensure!(
        url.scheme() == "http"
            && url.username().is_empty()
            && url.password().is_none()
            && url.path() == "/"
            && url.query().is_none()
            && url.fragment().is_none()
            && url.port() != Some(0),
        "로컬 러너는 경로·인증 정보가 없는 로컬 HTTP 주소만 허용합니다"
    );
    // Pin localhost to a literal, regardless of DNS and the hosts file.
    let host = match url.host_str() {
        Some("127.0.0.1" | "localhost") => "127.0.0.1",
        Some("[::1]") => "[::1]",
        _ => bail!("로컬 러너는 127.0.0.1 또는 [::1]에서만 연결할 수 있습니다"),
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
            "로컬 러너 응답이 너무 큽니다"
        );
        body.extend_from_slice(&chunk);
    }
    let parsed = serde_json::from_slice::<Value>(&body);
    if !status.is_success() {
        let error = parsed.unwrap_or_default();
        let code = error["error"]["code"].as_str().unwrap_or("http_error");
        if status == StatusCode::SERVICE_UNAVAILABLE && code == "out_of_memory" {
            return Err(MemoryLimit.into());
        }
        let message = error["error"]["message"].as_str().unwrap_or_default();
        bail!("로컬 러너 HTTP {status} {code} {message}");
    }
    parsed.context("로컬 러너 JSON 응답이 올바르지 않습니다")
}

pub(crate) async fn discover(
    client: &Client,
    endpoint: &str,
    llama_cpp: bool,
) -> Result<(Vec<RunnerModel>, u64, u64)> {
    let start = Instant::now();
    let health = response(
        client
            .get(format!("{endpoint}/health"))
            .send()
            .await
            .context("로컬 러너 연결 실패")?,
    )
    .await?;
    ensure!(
        health["status"] == "ok" && (llama_cpp || health["ready"] == true),
        "로컬 러너 서버가 준비되지 않았습니다"
    );
    let connected = start.elapsed().as_millis() as u64;
    let start = Instant::now();
    let registry = response(
        client
            .get(format!("{endpoint}/v1/models"))
            .send()
            .await
            .context("로컬 러너 모델 발견 실패")?,
    )
    .await?;
    let models = if llama_cpp {
        let data = registry["data"]
            .as_array()
            .context("llama.cpp 모델 목록 누락")?;
        let [entry] = data.as_slice() else {
            bail!("단일 GGUF를 로드한 llama-server가 필요합니다");
        };
        ensure!(
            entry["owned_by"] == "llamacpp",
            "llama.cpp 서버를 확인하세요"
        );
        // Use the running slot size, never the model's training context.
        let context = match entry["meta"]["n_ctx"].as_u64() {
            Some(size) => size,
            None => {
                let props = response(client.get(format!("{endpoint}/props")).send().await?).await?;
                props["default_generation_settings"]["n_ctx"]
                    .as_u64()
                    .context("llama.cpp 문맥 크기 누락")?
            }
        };
        parse_registry(&json!([{"id":entry["id"], "role":"text","context":context,
            "ready":true,"resident":true,"backend":"llama.cpp"}]))?
    } else {
        parse_registry(&registry["data"])?
    };
    Ok((models, connected, start.elapsed().as_millis() as u64))
}

pub(crate) fn parse_registry(data: &Value) -> Result<Vec<RunnerModel>> {
    let entries = data
        .as_array()
        .context("DumbRunner 모델 목록 data가 배열이 아닙니다")?;
    let mut seen = HashSet::new();
    let mut models = Vec::new();
    for entry in entries {
        let role = entry["role"]
            .as_str()
            .context("DumbRunner 모델 role 누락")?;
        let id = entry["id"]
            .as_str()
            .filter(|s| !s.trim().is_empty() && s.len() <= 256 && !s.chars().any(char::is_control))
            .with_context(|| format!("DumbRunner {role} 모델 ID 오류"))?;
        ensure!(seen.insert(id), "DumbRunner 중복 모델 ID {id}");
        // Generator::describe and future roles have no chat context/residency.
        if !matches!(role, "text" | "radio" | "speech" | "vision") {
            continue;
        }
        let model: RunnerModel = serde_json::from_value(entry.clone())
            .with_context(|| format!("DumbRunner {role} 모델 {id} 등록 정보 오류"))?;
        ensure!(
            !model.backend.trim().is_empty()
                && (!matches!(role, "text" | "radio") || (128..=262144).contains(&model.context)),
            "DumbRunner {role} 모델 {id} backend 또는 context 오류"
        );
        models.push(model);
    }
    Ok(models)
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
    #[serde(default)]
    dr_metrics: Value,
    #[serde(default)]
    timings: Value,
}

// Server metrics are optional and untrusted. Never preserve arbitrary fields,
// prompt text or a negative/incorrectly typed measurement.
pub(crate) fn stats(raw: &Value) -> Option<Value> {
    let mut result = serde_json::Map::new();
    for key in [
        "queue_ms",
        "text_load_ms",
        "ttft_ms",
        "decode_ms",
        "decode_tps",
        "total_ms",
    ] {
        if raw[key]
            .as_f64()
            .is_some_and(|n| n.is_finite() && (0.0..=1e12).contains(&n))
        {
            result.insert(key.into(), raw[key].clone());
        }
    }
    for key in [
        "thinking_tokens",
        "cpu_layers",
        "gpu_layers",
        "gpu_pool",
        "h2d_bytes",
        "d2h_bytes",
        "working_set_bytes",
        "process_peak_ram_bytes",
        "peak_gpu_allocated_bytes",
        "gpu_used_at_model_load_bytes",
        "gpu_available_at_model_load_bytes",
        "reused_tokens",
        "prefix_bytes",
    ] {
        if raw[key].as_u64().is_some_and(|n| n <= (1_u64 << 53)) {
            result.insert(key.into(), raw[key].clone());
        }
    }
    (!result.is_empty()).then_some(Value::Object(result))
}

#[derive(Deserialize)]
struct Choice {
    message: Message,
    finish_reason: String,
}

#[derive(Deserialize)]
struct Message {
    role: String,
    content: Option<String>,
    reasoning_content: Option<String>,
    #[serde(default)]
    tool_calls: Value,
}

#[derive(Deserialize)]
pub(crate) struct Usage {
    pub(crate) prompt_tokens: usize,
    pub(crate) completion_tokens: usize,
}

// llama.cpp turns these alternatives into a decoding grammar. Keep knowledge
// first in both branches so the model decides before it drafts an answer.
fn llama_decision(kind: agent_core::DecisionFormat) -> Value {
    let (name, choices) = match kind {
        agent_core::DecisionFormat::Knowledge => (
            "knowledge_v1",
            json!([
                {"type":"object","properties":{"knowledge":{"const":false}},
                 "required":["knowledge"],"additionalProperties":false},
                {"type":"object","properties":{
                    "knowledge":{"const":true},"answer":{"type":"string","minLength":1},
                    "query":{"type":"string","minLength":1},"stable":{"type":"boolean"},
                    "proposal":{"type":"boolean"}},
                 "required":["knowledge","answer","query","stable","proposal"],"additionalProperties":false}
            ]),
        ),
        agent_core::DecisionFormat::Replan => (
            "replan_v1",
            json!([
                {"type":"object","properties":{"query":{"type":"string","minLength":1}},
                 "required":["query"],"additionalProperties":false},
                {"type":"object","properties":{"stop":{"const":true}},
                 "required":["stop"],"additionalProperties":false}
            ]),
        ),
    };
    json!({"type":"json_schema","json_schema":{"name":name,"strict":true,"schema":{"anyOf":choices}}})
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
        if self.llama_cpp {
            // llama.cpp counts reasoning and visible output in one completion.
            let thinking = request
                .thinking_limit
                .unwrap_or(0)
                .min(1024)
                .min(self.info.context.saturating_sub(request.max_tokens + 1));
            body["chat_template_kwargs"] = json!({"enable_thinking":thinking>0});
            if thinking > 0 {
                body["reasoning_format"] = json!("deepseek");
                body["reasoning_budget_tokens"] = json!(thinking);
                body["max_tokens"] = json!(request.max_tokens + thinking);
            }
            body["cache_prompt"] = json!(false);
        }
        // Older servers do not advertise this extension and reject unknown keys.
        if let Some(model) = self.models.iter().find(|m| m.id == self.info.id)
            && model.role == "text"
            && model.thinking_tokens > 0
        {
            body["dr_thinking_tokens"] = json!(
                model
                    .thinking_tokens
                    .min(4096)
                    .min(request.thinking_limit.unwrap_or(4096))
            );
        }
        let stream = request
            .delta
            .as_ref()
            .filter(|_| self.features.stream_text && !request.json);
        let action = request.json && !request.tools.is_empty();
        let native = action && self.features.native_tools;
        let native_sse = native && self.native_sse;
        if native_sse {
            body["stream"] = json!(true);
            body["stream_options"] = json!({"include_usage":true});
            body["parallel_tool_calls"] = json!(false);
        }
        let decision_format = request.decision.map(|kind| {
            if self.llama_cpp {
                return "json_schema";
            }
            if !self
                .models
                .iter()
                .any(|m| m.id == self.info.id && m.role == "text" && m.decision_v1)
            {
                return "json_object";
            }
            match kind {
                agent_core::DecisionFormat::Knowledge => "knowledge_v1",
                agent_core::DecisionFormat::Replan => "replan_v1",
            }
        });
        ensure!(
            decision_format.is_none() || (request.json && request.tools.is_empty()),
            "invalid decision request"
        );
        if native || (action && self.features.structured_output) {
            body["response_format"] = json!({"type":"agent_action_v1","names":request.tools.iter().map(|t|&t.name).collect::<Vec<_>>()});
            if native {
                body["tools"] =
                    json!(request.tools.iter().map(|t|json!({"type":"function","function":{
                    "name":t.name,"description":t.description,"parameters":t.argument_schema()
                }})).collect::<Vec<_>>());
            }
        } else if self.llama_cpp
            && let Some(kind) = request.decision
        {
            body["response_format"] = llama_decision(kind);
        } else if request.json {
            body["response_format"] = json!({"type":decision_format.unwrap_or("json_object")});
        }
        if self.features.prefix_cache
            && let Some(session) = request.session_id.as_deref().filter(|s| {
                (1..=128).contains(&s.len())
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            })
        {
            let generation = self
                .cache_generation
                .load(std::sync::atomic::Ordering::Relaxed);
            body["dr_session"] = json!(format!("{}-{generation}-{session}", self.cache_id));
        }
        let bytes = serde_json::to_vec(&body)?;
        ensure!(
            bytes.len() <= 4 * 1024 * 1024,
            "context_length_exceeded JSON 본문이 4 MiB를 초과합니다"
        );
        let route = if stream.is_some() {
            "/dr/v1/chat/stream"
        } else {
            "/v1/chat/completions"
        };
        let url = format!("{}{route}", self.endpoint);
        let mut retries = 0;
        let reply = loop {
            let response = self
                .client
                .post(&url)
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(bytes.clone())
                .send()
                .await?;
            if native_sse || response.status() != StatusCode::TOO_MANY_REQUESTS || retries == 2 {
                break response;
            }
            retries += 1;
            tokio::time::sleep(Duration::from_millis(250 * retries)).await;
        };
        if let Some(tx) = stream {
            return crate::extensions::stream(reply, &self.info.id, tx).await;
        }
        if native_sse {
            return crate::extensions::native_sse::receive(reply, &self.info, &request).await;
        }
        let completion: Completion = serde_json::from_value(response(reply).await?)
            .context("로컬 러너 채팅 응답 형식 오류")?;
        let [choice] = completion.choices;
        ensure!(
            completion.model == self.info.id && choice.message.role == "assistant",
            "로컬 러너 채팅 응답 모델 또는 역할 불일치"
        );
        let (text, finish_reason) = if choice.finish_reason == "tool_calls" {
            ensure!(
                native && choice.message.content.as_deref().is_none_or(str::is_empty),
                "invalid_json_output 허용되지 않은 도구 호출"
            );
            (
                crate::extensions::native_action(choice.message.tool_calls, &request.tools)?,
                "stop".to_owned(),
            )
        } else {
            ensure!(
                choice.message.tool_calls.is_null()
                    && matches!(choice.finish_reason.as_str(), "stop" | "length"),
                "invalid_json_output 알 수 없는 종료 사유 또는 불완전한 호출"
            );
            let text = choice.message.content.context("로컬 러너 응답 본문 누락")?;
            if native {
                ensure!(
                    choice.finish_reason == "stop",
                    "DumbRunner 네이티브 응답이 잘렸습니다"
                );
                crate::extensions::native_message(&text)?;
            }
            (text, choice.finish_reason)
        };
        if request.json && !native && finish_reason == "stop" {
            ensure!(
                serde_json::from_str::<Value>(&text).is_ok_and(|v| v.is_object()),
                "invalid_json_output 완전한 JSON 객체가 필요합니다"
            );
        }
        let mut measurements = if self.llama_cpp {
            stats(&json!({"decode_ms":completion.timings["predicted_ms"],
                "decode_tps":completion.timings["predicted_per_second"]}))
        } else {
            stats(&completion.dr_metrics)
        };
        if self.llama_cpp && body["chat_template_kwargs"]["enable_thinking"] == true {
            // Do not persist reasoning or double count it in completion_tokens.
            measurements.get_or_insert_with(|| json!({}))["thinking_used"] = json!(
                choice
                    .message
                    .reasoning_content
                    .is_some_and(|s| !s.trim().is_empty())
            );
        }
        if let Some(format) = decision_format {
            measurements.get_or_insert_with(|| json!({}))["decision_format"] = json!(format);
        }
        Ok(ModelReply {
            text,
            finish_reason,
            prompt_tokens: completion.usage.prompt_tokens,
            completion_tokens: completion.usage.completion_tokens,
            queue_ms: 0,
            stats: measurements,
        })
    }
}
