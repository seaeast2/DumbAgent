//! Negotiated chat-completion SSE. One HTTP response owns all assembly state.
//! Never publish deltas, tool arguments or an action until the full reply is
//! validated, including the terminal usage, [DONE] event and clean EOF.
use super::{BODY_LIMIT, FRAME_LIMIT, Function, NativeCall, checked_action, valid_id};
use crate::protocol::{MemoryLimit, Usage, response, stats};
use agent_core::{ModelInfo, ModelReply, ModelRequest};
use anyhow::{Context, Result, bail, ensure};
use reqwest::{Response, StatusCode};
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Chunk {
    id: String,
    model: String,
    object: Option<String>,
    choices: Vec<Choice>,
    usage: Option<Usage>,
    #[serde(default)]
    dr_metrics: Value,
    #[serde(rename = "created")]
    _created: Option<u64>,
    #[serde(rename = "system_fingerprint")]
    _fingerprint: Option<String>,
    #[serde(rename = "service_tier")]
    _tier: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    index: u32,
    delta: Delta,
    finish_reason: Option<String>,
    #[serde(default)]
    logprobs: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Delta {
    role: Option<String>,
    content: Option<String>,
    tool_calls: Option<[Fragment; 1]>,
    #[serde(default)]
    refusal: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fragment {
    index: u32,
    id: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    function: Part,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Part {
    name: Option<String>,
    arguments: Option<String>,
}

#[derive(Default)]
struct Assembly {
    request_id: Option<String>,
    call: Option<NativeCall>,
    content: String,
    chunks: usize,
    finished: bool,
    done: bool,
    usage: Option<Usage>,
    metrics: Option<Value>,
}

impl Assembly {
    fn append(&mut self, part: Fragment) -> Result<()> {
        ensure!(part.index == 0 && self.content.is_empty(), "혼합된 호출");
        let name = part.function.name.unwrap_or_default();
        let args = part.function.arguments.unwrap_or_default();
        if let Some(call) = &self.call {
            // Later chunks often carry only the index. It was bound to a
            // single call ID in the first fragment and can never be rebound.
            ensure!(
                part.id.as_ref().is_none_or(|id| id == &call.id)
                    && part.kind.as_deref().is_none_or(|s| s == "function")
                    && (!name.is_empty() || !args.is_empty()),
                "호출 식별자 변경 또는 빈 조각"
            );
        } else {
            let id = part.id.filter(|s| valid_id(s)).context("호출 ID 누락")?;
            ensure!(part.kind.as_deref() == Some("function"), "호출 유형 오류");
            self.call = Some(NativeCall {
                id,
                kind: "function".into(),
                function: Function {
                    name: String::new(),
                    arguments: String::new(),
                },
            });
        }
        let f = &mut self.call.as_mut().context("호출 없음")?.function;
        ensure!(
            (name.is_empty() || f.arguments.is_empty())
                && f.name.len() + name.len() <= 256
                && f.arguments.len() + args.len() <= FRAME_LIMIT,
            "함수 이름 또는 인자 조각 오류"
        );
        f.name.push_str(&name);
        ensure!(args.is_empty() || !f.name.is_empty(), "이름 없는 호출");
        f.arguments.push_str(&args);
        Ok(())
    }

    fn event(&mut self, data: &[u8], model: &str) -> Result<()> {
        ensure!(!self.done, "종료 후 이벤트");
        if data == b"[DONE]" {
            ensure!(self.finished && self.usage.is_some(), "조기 종료");
            self.done = true;
            return Ok(());
        }
        let chunk: Chunk = match serde_json::from_slice(data) {
            Ok(chunk) => chunk,
            Err(_) => {
                if serde_json::from_slice::<Value>(data)
                    .is_ok_and(|v| v["error"]["code"] == "out_of_memory")
                {
                    return Err(MemoryLimit.into());
                }
                bail!("이벤트 형식 오류");
            }
        };
        ensure!(
            chunk.model == model
                && valid_id(&chunk.id)
                && self.request_id.get_or_insert_with(|| chunk.id.clone()) == &chunk.id
                && chunk
                    .object
                    .as_deref()
                    .is_none_or(|s| s == "chat.completion.chunk")
                && self.chunks < 32768
                && self.usage.is_none(),
            "요청 ID, 모델 또는 순서 오류"
        );
        self.chunks += 1;
        if self.finished {
            ensure!(
                chunk.choices.is_empty() && chunk.usage.is_some(),
                "종료 후 추가 응답"
            );
        } else {
            let [choice]: [Choice; 1] = chunk
                .choices
                .try_into()
                .map_err(|_| anyhow::anyhow!("선택지 개수 오류"))?;
            let d = choice.delta;
            ensure!(
                choice.index == 0
                    && choice.logprobs.is_null()
                    && d.refusal.is_null()
                    && d.role
                        .as_deref()
                        .is_none_or(|r| self.chunks == 1 && r == "assistant"),
                "선택지 또는 역할 오류"
            );
            let text = d.content.unwrap_or_default();
            if !text.is_empty() {
                ensure!(
                    self.call.is_none() && self.content.len() + text.len() <= FRAME_LIMIT,
                    "응답과 호출 혼합 또는 응답 길이 초과"
                );
                self.content.push_str(&text);
            }
            if let Some([part]) = d.tool_calls {
                self.append(part)?;
            }
            if let Some(reason) = choice.finish_reason {
                ensure!(
                    matches!(
                        (reason.as_str(), self.call.is_some()),
                        ("tool_calls", true) | ("stop", false)
                    ),
                    "종료 사유 오류"
                );
                self.finished = true;
            }
        }
        ensure!(
            self.finished || (chunk.usage.is_none() && chunk.dr_metrics.is_null()),
            "너무 이른 사용량"
        );
        self.usage = chunk.usage;
        self.metrics = stats(&chunk.dr_metrics).or_else(|| self.metrics.take());
        Ok(())
    }

    fn complete(self, model: &ModelInfo, request: &ModelRequest) -> Result<ModelReply> {
        ensure!(self.done, "종료 누락");
        let usage = self.usage.context("사용량 누락")?;
        ensure!(
            (1..=request.max_tokens).contains(&usage.completion_tokens)
                && usage.prompt_tokens <= model.context.saturating_sub(usage.completion_tokens),
            "사용량 한도 초과"
        );
        let text = if let Some(call) = self.call {
            checked_action(call, &request.tools)?
        } else {
            super::native_message(&self.content)?;
            self.content
        };
        Ok(ModelReply {
            text,
            finish_reason: "stop".into(),
            prompt_tokens: usage.prompt_tokens,
            completion_tokens: usage.completion_tokens,
            queue_ms: 0,
            stats: self.metrics,
        })
    }
}

async fn decode(
    mut http: Response,
    model: &ModelInfo,
    request: &ModelRequest,
) -> Result<ModelReply> {
    if http.status() != StatusCode::OK {
        response(http).await?;
        bail!("도구 스트림 HTTP 오류");
    }
    ensure!(
        http.headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(';').next())
            .is_some_and(|t| t.trim().eq_ignore_ascii_case("text/event-stream")),
        "SSE 응답 필요"
    );
    let mut state = Assembly::default();
    let mut size = 0;
    let mut line = Vec::new();
    let mut event = Vec::new();
    while let Some(chunk) = http.chunk().await? {
        size += chunk.len();
        ensure!(size <= BODY_LIMIT, "스트림 길이 초과");
        for piece in chunk.split_inclusive(|b| *b == b'\n') {
            ensure!(line.len() + piece.len() <= FRAME_LIMIT, "행 길이 초과");
            line.extend_from_slice(piece);
            if line.last() != Some(&b'\n') {
                continue;
            }
            line.pop();
            let raw = line.strip_suffix(b"\r").unwrap_or(&line);
            ensure!(
                !raw.contains(&b'\r') && std::str::from_utf8(raw).is_ok(),
                "행 인코딩 오류"
            );
            if raw.is_empty() {
                if !event.is_empty() {
                    event.pop(); // SSE joins consecutive data lines with a newline.
                    state.event(&event, &model.id)?;
                    event.clear();
                }
            } else if !raw.starts_with(b":") {
                let data = raw
                    .strip_prefix(b"data:")
                    .context("지원하지 않는 SSE 필드")?;
                let data = data.strip_prefix(b" ").unwrap_or(data);
                ensure!(event.len() + data.len() < FRAME_LIMIT, "이벤트 길이 초과");
                event.extend_from_slice(data);
                event.push(b'\n');
            }
            line.clear();
        }
    }
    ensure!(line.is_empty() && event.is_empty(), "스트림 중단");
    state.complete(model, request)
}

pub(crate) async fn receive(
    http: Response,
    model: &ModelInfo,
    request: &ModelRequest,
) -> Result<ModelReply> {
    // The core retries two specific error strings. Never forward a server's
    // free-form message or a malformed argument that could trigger a replay.
    match decode(http, model, request).await {
        Err(err) if err.downcast_ref::<MemoryLimit>().is_some() => Err(MemoryLimit.into()),
        Err(_) => {
            bail!("DumbRunner 도구 스트림 검증 실패 또는 연결 중단. 호출을 실행하지 않았습니다")
        }
        ok => ok,
    }
}
