use std::time::Duration;

use agent_core::{ModelInfo, ModelReply, ToolSpec};
use anyhow::{Context, Result, bail, ensure};
use reqwest::{Client, Response, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::protocol::{MemoryLimit, response, stats};
pub(crate) mod native_sse;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Features {
    pub stream_text: bool,
    pub structured_output: bool,
    pub native_tools: bool,
    pub prefix_cache: bool,
}

impl Features {
    pub(crate) async fn negotiate(
        &self,
        client: &Client,
        endpoint: &str,
        info: &ModelInfo,
    ) -> Result<(Self, bool)> {
        if *self == Self::default() {
            return Ok((Self::default(), false));
        }
        let reply = client
            .get(format!("{endpoint}/dr/v1/capabilities"))
            .timeout(Duration::from_secs(5))
            .send()
            .await?;
        if matches!(
            reply.status(),
            StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED | StatusCode::NOT_IMPLEMENTED
        ) {
            return Ok((Self::default(), false));
        }
        let caps = response(reply).await?;
        let enabled = self.select(&caps, info);
        // agent_tool_v1 alone promises a complete message only. Old servers
        // must never receive a streaming request based on plain-text support.
        let sse = enabled.native_tools
            && caps["models"].as_array().is_some_and(|models| {
                models
                    .iter()
                    .any(|m| m["id"] == info.id && m["tool_stream_format"] == "openai_sse_v1")
            });
        Ok((enabled, sse))
    }

    pub(crate) fn select(&self, caps: &Value, info: &ModelInfo) -> Self {
        if caps["version"] != 1 {
            return Self::default();
        }
        let mut models = caps["models"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|m| m["id"] == info.id);
        let Some(m) = models.next() else {
            return Self::default();
        };
        if models.next().is_some() || m["max_context"].as_u64() != Some(info.context as u64) {
            return Self::default();
        }
        // Native requests also send an agent_action_v1 response format. The
        // server must support it even when the standalone option is disabled.
        let action_format = m["structured_output"] == "agent_action_v1";
        Self {
            stream_text: self.stream_text
                && m["stream_text"] == true
                && m["stream_format"] == "dr_ndjson_v1",
            structured_output: self.structured_output && action_format,
            native_tools: self.native_tools
                && action_format
                && m["native_tools"] == true
                && m["multi_message"] == true
                && m["tool_format"] == "agent_tool_v1",
            prefix_cache: self.prefix_cache
                && m["prefix_cache"] == true
                && m["cache_scope"] == "session_v1",
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NativeCall {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    function: Function,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Function {
    name: String,
    arguments: String,
}

pub(crate) fn native_action(calls: Value, tools: &[ToolSpec]) -> Result<String> {
    let [call]: [NativeCall; 1] = serde_json::from_value(calls)
        .context("invalid_json_output 완성된 호출 한 개가 필요합니다")?;
    checked_action(call, tools)
}

// Both native transports reserve assistant content for non-tool actions.
// Discard parser details so untrusted keys cannot trigger a core retry.
pub(crate) fn native_message(content: &str) -> Result<()> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Message {
        kind: String,
        text: String,
    }
    ensure!(
        serde_json::from_str::<Message>(content).is_ok_and(|msg| {
            matches!(msg.kind.as_str(), "ask" | "final" | "unmet") && !msg.text.trim().is_empty()
        }),
        "DumbRunner 네이티브 응답 본문에는 완전한 질문 또는 최종 답변만 허용됩니다"
    );
    Ok(())
}

fn valid_id(id: &str) -> bool {
    (1..=128).contains(&id.len()) && !id.chars().any(|c| c.is_control() || c.is_whitespace())
}

fn checked_action(call: NativeCall, tools: &[ToolSpec]) -> Result<String> {
    ensure!(
        call.kind == "function"
            && valid_id(&call.id)
            && (1..=256).contains(&call.function.name.len())
            && tools
                .iter()
                .filter(|t| t.name == call.function.name)
                .count()
                == 1
            && call.function.arguments.len() <= 65536,
        "invalid_json_output 도구 호출 ID, 이름 또는 길이 오류"
    );
    let args: Value = serde_json::from_str(&call.function.arguments)
        .context("invalid_json_output 도구 인자 JSON 오류")?;
    ensure!(args.is_object(), "invalid_json_output 도구 인자 형식 오류");
    tools
        .iter()
        .find(|t| t.name == call.function.name)
        .context("invalid_json_output 미등록 도구")?
        .validate_args(&args)
        .context("invalid_json_output 도구 인자 규격 오류")?;
    // Discard the server ID. The core mints its own call and approval IDs.
    Ok(json!({"kind":"tool","name":call.function.name,"args":args}).to_string())
}

const FRAME_LIMIT: usize = 65536;
const BODY_LIMIT: usize = 8 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame {
    id: String,
    seq: u64,
    model: String,
    #[serde(default)]
    delta: Option<String>,
    #[serde(default)]
    finish_reason: Option<String>,
    #[serde(default)]
    usage: Option<crate::protocol::Usage>,
    #[serde(default)]
    dr_metrics: Value,
    #[serde(default)]
    error: Value,
}

// JSON lines delimit whole UTF-8 strings. Never turn partial text into JSON or
// retry an interrupted stream as a second request.
pub(crate) async fn stream(
    mut http: Response,
    model: &str,
    tx: &mpsc::Sender<String>,
) -> Result<ModelReply> {
    if !http.status().is_success() {
        response(http).await?;
        bail!("스트림 HTTP 오류");
    }
    ensure!(
        http.headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|s| s.split(';').next() == Some("application/x-ndjson")),
        "스트림 응답 형식 오류"
    );
    let mut id = None;
    let mut seq = 0;
    let mut size = 0;
    let mut line = Vec::new();
    let mut reply = ModelReply::default();
    while let Some(chunk) = http.chunk().await.context("스트림 연결 중단")? {
        size += chunk.len();
        ensure!(size <= BODY_LIMIT, "스트림 전체 길이 초과");
        for piece in chunk.split_inclusive(|b| *b == b'\n') {
            ensure!(
                reply.finish_reason.is_empty() && line.len() + piece.len() <= FRAME_LIMIT,
                "스트림 조각 길이 또는 종료 오류"
            );
            line.extend_from_slice(piece);
            if line.last() != Some(&b'\n') {
                continue;
            }
            let frame: Frame = serde_json::from_slice(&line).context("스트림 조각 JSON 오류")?;
            line.clear();
            ensure!(
                frame.model == model
                    && frame.seq == seq
                    && (1..=128).contains(&frame.id.len())
                    && seq <= 32768
                    && id.get_or_insert_with(|| frame.id.clone()) == &frame.id,
                "스트림 요청 ID 또는 순번 오류"
            );
            seq += 1;
            if !frame.error.is_null() {
                if frame.error["code"] == "out_of_memory" {
                    return Err(MemoryLimit.into());
                }
                if !reply.text.is_empty() {
                    // Do not let an error code in a late frame trigger the
                    // core's context reduction or JSON correction retry.
                    bail!("텍스트 수신 중 연결이 중단되었습니다");
                }
                bail!(
                    "스트림 중단 ({})",
                    frame.error["code"].as_str().unwrap_or("unknown")
                );
            }
            match (frame.delta, frame.finish_reason, frame.usage) {
                (Some(delta), None, None) if !delta.is_empty() && frame.dr_metrics.is_null() => {
                    reply.text.push_str(&delta);
                    tx.send(delta).await.context("스트림 수신 중단")?;
                }
                (None, Some(reason), Some(usage))
                    if matches!(reason.as_str(), "stop" | "length") =>
                {
                    reply.finish_reason = reason;
                    reply.prompt_tokens = usage.prompt_tokens;
                    reply.completion_tokens = usage.completion_tokens;
                    reply.stats = stats(&frame.dr_metrics);
                }
                _ => bail!("스트림 조각 또는 종료 형식 오류"),
            }
        }
    }
    ensure!(
        line.is_empty() && !reply.finish_reason.is_empty(),
        "스트림 중단 (종료 누락)"
    );
    Ok(reply)
}
