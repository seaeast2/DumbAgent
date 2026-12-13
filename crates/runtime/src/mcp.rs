//! One approved invocation. No server-initiated elicitation, sampling, file
//! access, or shell command expansion. HTTPS has a separate opt-in policy.
#[cfg(test)]
mod host_tests;
mod remote;
pub use remote::RemoteServer;
pub(crate) use remote::invoke as invoke_remote;
use std::{collections::HashSet, process::Stdio, time::Duration};

use anyhow::{Context, Result, anyhow, bail, ensure};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    process::Command,
    time::timeout,
};
use tokio_util::sync::CancellationToken;

use crate::Program;
use dumbagent_tools::ProcessRequirements;

const CURRENT: &str = "2026-07-28";
const LEGACY: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const MAX_LINE: usize = 1 << 20;

// Stdio launches its own long-lived child. Its Windows job reaps children
// but cannot enforce the resource policy of the run_process launcher.
pub(crate) fn check_host_policy(policy: &ProcessRequirements) -> Result<()> {
    ensure!(
        !policy.workspace_only,
        "로컬 MCP는 작업 폴더 쓰기 격리를 지원하지 않아 실행하지 않습니다"
    );
    ensure!(
        !policy.offline,
        "로컬 MCP는 네트워크 격리를 지원하지 않아 실행하지 않습니다"
    );
    ensure!(
        policy.cpu_seconds.is_none() && policy.memory_mib.is_none(),
        "로컬 MCP는 CPU·메모리 제한을 지원하지 않아 실행하지 않습니다"
    );
    Ok(())
}

pub(crate) async fn invoke(
    program: &Program,
    policy: &ProcessRequirements,
    tool: Option<(&str, &Value)>,
    cancel: CancellationToken,
    expected: Option<&str>,
) -> Result<String> {
    ensure!(!cancel.is_cancelled(), "MCP 실행 취소");
    check_host_policy(policy)?;
    let path = &program.executable;
    ensure!(
        path.is_absolute() && path.is_file(),
        "MCP 서버 실행 파일의 절대 경로가 필요합니다"
    );
    #[cfg(windows)]
    ensure!(
        path.extension()
            .and_then(|v| v.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe")),
        "MCP 서버에 .exe를 지정하세요"
    );
    let mut command = Command::new(path);
    command
        .args(&program.args)
        .current_dir(path.parent().context("서버 실행 폴더 누락")?)
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    for key in [
        "PATH",
        "PATHEXT",
        "SYSTEMROOT",
        "WINDIR",
        "TEMP",
        "TMP",
        "LANG",
    ] {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }
    #[cfg(windows)]
    command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    let mut child = command.spawn().context("MCP 서버 기동 실패")?;
    #[cfg(windows)]
    let _job = own_job(&child)?;
    let mut rpc = Rpc::new(
        BufReader::new(child.stdout.take().context("MCP stdout 누락")?),
        child.stdin.take().context("MCP stdin 누락")?,
    );
    let result = tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(anyhow!("MCP 요청 취소")),
        result = timeout(Duration::from_secs(90), rpc.execute_pinned(tool,expected)) =>
            result.unwrap_or_else(|_| Err(anyhow!("MCP 응답 시간 초과"))),
    };
    if let Some(id) = rpc.pending {
        let _ = timeout(
            Duration::from_millis(150),
            rpc.send(json!({
                "jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":id}
            })),
        )
        .await;
    }
    drop(rpc); // EOF first. A busy or misbehaving server must not keep us alive.
    if !matches!(
        timeout(Duration::from_millis(600), child.wait()).await,
        Ok(Ok(_))
    ) {
        let _ = child.kill().await;
    }
    result
}

struct Rpc<R, W> {
    remote: Option<remote::Http>,
    reader: R,
    writer: W,
    modern: bool,
    next_id: u32,
    pending: Option<u32>,
    remaining: usize,
}

impl<R: AsyncBufRead + Unpin, W: AsyncWrite + Unpin> Rpc<R, W> {
    fn new(reader: R, writer: W) -> Self {
        Self {
            remote: None,
            reader,
            writer,
            modern: true,
            next_id: 1,
            pending: None,
            remaining: 4 * MAX_LINE,
        }
    }

    async fn send(&mut self, message: Value) -> Result<()> {
        let mut bytes = serde_json::to_vec(&message)?;
        ensure!(bytes.len() < MAX_LINE, "MCP 요청 크기 제한 초과");
        bytes.push(b'\n');
        self.writer.write_all(&bytes).await?;
        self.writer.flush().await?;
        Ok(())
    }

    async fn exchange(&mut self, method: &str, mut params: Value) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        if self.modern {
            params["_meta"] = json!({
                "io.modelcontextprotocol/protocolVersion": CURRENT,
                "io.modelcontextprotocol/clientInfo": client_info(),
                "io.modelcontextprotocol/clientCapabilities": {},
            });
        }
        let message = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params});
        if let Some(http) = &self.remote {
            return http.exchange(&message, &mut self.remaining).await;
        }
        self.send(message).await?;
        self.pending = Some(id);
        for _ in 0..64 {
            let mut bytes = Vec::new();
            let count = (&mut self.reader)
                .take(MAX_LINE as u64)
                .read_until(b'\n', &mut bytes)
                .await?;
            ensure!(count != 0, "MCP 서버가 응답 전에 종료되었습니다");
            ensure!(
                count <= self.remaining && bytes.ends_with(b"\n"),
                "MCP 응답 크기 또는 줄 제한 초과"
            );
            self.remaining -= count;
            let message: Value = serde_json::from_slice(&bytes).context("MCP 응답 JSON 오류")?;
            ensure!(message["jsonrpc"] == "2.0", "MCP JSON-RPC 버전 오류");
            if let Some(incoming) = message.get("method").and_then(Value::as_str) {
                if message.get("id").is_some() {
                    ensure!(!self.modern, "MCP 서버 요청은 지원하지 않습니다");
                    let mut reply = json!({"jsonrpc":"2.0","id":message["id"]});
                    if incoming == "ping" {
                        reply["result"] = json!({});
                    } else {
                        reply["error"] =
                            json!({"code":-32601,"message":"Unsupported server request"});
                    }
                    self.send(reply).await?;
                }
                continue;
            }
            // A legacy server may report the discovery error after initialize.
            if !self.modern && message["id"] == 1 {
                continue;
            }
            ensure!(message["id"] == id, "MCP 요청 ID 불일치");
            ensure!(
                message.get("result").is_some() ^ message.get("error").is_some(),
                "잘못된 MCP 응답"
            );
            self.pending = None;
            return Ok(message);
        }
        bail!("MCP 알림 개수 제한 초과")
    }

    async fn negotiate(&mut self) -> Result<()> {
        // 2026-07-28 stdio discovery precedes any legacy handshake. Only
        // discovery can fall back. Never retry an actual tool call.
        // The first exchange includes cold process startup (often longer than
        // five seconds during a Windows build). Do not misclassify that delay
        // as a legacy endpoint. The 90 s total deadline and cancellation still apply.
        let probe = timeout(
            Duration::from_secs(25),
            self.exchange("server/discover", json!({})),
        )
        .await;
        if let Ok(message) = probe {
            let message = message?;
            if message.get("result").is_some() {
                let result = completed(message)?;
                ensure!(
                    result["supportedVersions"]
                        .as_array()
                        .is_some_and(|v| v.iter().any(|s| s == CURRENT)),
                    "MCP 프로토콜 버전 불일치"
                );
                ensure!(
                    result["capabilities"]["tools"].is_object(),
                    "MCP 서버에 도구 기능이 없습니다"
                );
                return Ok(());
            }
            if matches!(message["error"]["code"].as_i64(), Some(-32022 | -32021)) {
                return Err(rpc_error(&message["error"]));
            }
        }
        ensure!(
            self.remote.is_none(),
            "원격 MCP 명세 확인 실패. 호환 요청으로 다시 전송하지 않습니다."
        );
        self.modern = false;
        let result = completed(
            self.exchange(
                "initialize",
                json!({
                    "protocolVersion": LEGACY[0], "capabilities": {}, "clientInfo": client_info()
                }),
            )
            .await?,
        )?;
        ensure!(
            result["protocolVersion"]
                .as_str()
                .is_some_and(|s| LEGACY.contains(&s)),
            "지원되지 않는 MCP 초기화 버전"
        );
        ensure!(
            result["capabilities"]["tools"].is_object(),
            "MCP 서버에 도구 기능이 없습니다"
        );
        self.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}))
            .await
    }

    async fn list(&mut self) -> Result<Vec<Value>> {
        let mut tools = Vec::new();
        let mut names = HashSet::new();
        let mut params = json!({});
        for _ in 0..32 {
            let page = completed(self.exchange("tools/list", params).await?)?;
            for tool in page["tools"].as_array().context("MCP tools 목록 누락")? {
                let name = tool["name"].as_str().context("MCP 도구 이름 누락")?;
                ensure!(
                    !name.is_empty() && names.insert(name.to_owned()),
                    "중복되거나 빈 MCP 도구 이름"
                );
                ensure!(tool["inputSchema"].is_object(), "MCP 입력 스키마 누락");
                tools.push(tool.clone());
            }
            let Some(next) = page.get("nextCursor") else {
                return Ok(tools);
            };
            params = json!({"cursor":next.as_str().context("MCP 페이지 커서 오류")?});
        }
        bail!("MCP 도구 목록 페이지 제한 초과")
    }

    #[cfg(test)]
    async fn execute(&mut self, tool: Option<(&str, &Value)>) -> Result<String> {
        self.execute_pinned(tool, None).await
    }
    async fn execute_pinned(
        &mut self,
        tool: Option<(&str, &Value)>,
        expected: Option<&str>,
    ) -> Result<String> {
        self.negotiate().await?;
        let tools = self.list().await?;
        let schema = format!(
            "{:x}",
            <sha2::Sha256 as sha2::Digest>::digest(serde_json::to_vec(&tools)?)
        );
        if let Some(expected) = expected {
            ensure!(
                expected == schema,
                "MCP 명세가 바뀌었습니다. mcp_list로 다시 검토하세요"
            );
        }
        let Some((name, args)) = tool else {
            return Ok(json!({"tools":tools,"schema_sha256":schema}).to_string());
        };
        let spec = tools
            .iter()
            .find(|t| t["name"] == name)
            .context("MCP 도구가 등록되지 않았습니다")?;
        ensure!(args.is_object(), "MCP 인자는 JSON 객체여야 합니다");
        validate(&spec["inputSchema"], args)?;
        let output = completed(
            self.exchange("tools/call", json!({"name":name,"arguments":args}))
                .await?,
        )?;
        ensure!(output["content"].is_array(), "MCP 도구 결과 누락");
        ensure!(
            output.get("isError").is_none_or(|e| e == false),
            "MCP 도구 실행 실패. {}",
            output["content"]
        );
        if let Some(schema) = spec.get("outputSchema") {
            validate(
                schema,
                output
                    .get("structuredContent")
                    .context("MCP 구조화 결과 누락")?,
            )?;
        }
        Ok(output.to_string())
    }
}

fn client_info() -> Value {
    json!({"name":"DumbAgent","version":env!("CARGO_PKG_VERSION")})
}

fn rpc_error(error: &Value) -> anyhow::Error {
    anyhow!(
        "MCP RPC 오류 {} {}",
        error["code"],
        error["message"].as_str().unwrap_or_default()
    )
}

fn completed(mut reply: Value) -> Result<Value> {
    if let Some(error) = reply.get("error") {
        return Err(rpc_error(error));
    }
    let value = reply["result"].take();
    ensure!(
        value.is_object() && value.get("resultType").is_none_or(|v| v == "complete"),
        "MCP 서버의 추가 입력 또는 비동기 응답은 지원하지 않습니다"
    );
    Ok(value)
}

fn validate(schema: &Value, value: &Value) -> Result<()> {
    // jsonschema is built without HTTP and file resolvers. Validator creation
    // and matching cannot silently fetch content referenced by the server.
    ensure!(
        schema.is_object() && schema.to_string().len() <= 128 * 1024,
        "잘못된 MCP 스키마 크기"
    );
    let validator = jsonschema::validator_for(schema)
        .map_err(|_| anyhow!("지원하지 않거나 유효하지 않은 MCP JSON Schema"))?;
    if let Err(e) = validator.validate(value) {
        bail!("MCP 스키마 불일치. 경로 {}", e.instance_path())
    }
    Ok(())
}

#[cfg(windows)]
fn own_job(child: &tokio::process::Child) -> Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };
    let process = child.raw_handle().context("MCP 프로세스 핸들 누락")?;
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: The non-null handle is transferred once to OwnedHandle. Both
    // borrowed handles and the limits buffer outlive their respective calls.
    unsafe {
        let raw = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if raw.is_null() {
            return Err(std::io::Error::last_os_error().into());
        }
        let job = OwnedHandle::from_raw_handle(raw);
        if SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&limits).cast(),
            std::mem::size_of_val(&limits) as u32,
        ) == 0
            || AssignProcessToJobObject(job.as_raw_handle(), process) == 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(job)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(id: u32, data: Value) -> Value {
        json!({"jsonrpc":"2.0","id":id,"result":data})
    }

    fn discover() -> Value {
        result(
            1,
            json!({
                "resultType":"complete","supportedVersions":[CURRENT],"capabilities":{"tools":{}}
            }),
        )
    }

    fn tool() -> Value {
        json!({"name":"count","inputSchema":{
            "type":"object","required":["n"],"additionalProperties":false,
            "properties":{"n":{"type":"integer","minimum":1}}
        }})
    }

    fn fixture(messages: Vec<Value>) -> Rpc<std::io::Cursor<Vec<u8>>, Vec<u8>> {
        let bytes: String = messages.into_iter().map(|msg| format!("{msg}\n")).collect();
        Rpc::new(std::io::Cursor::new(bytes.into_bytes()), Vec::new())
    }

    fn requests(bytes: &[u8]) -> Vec<Value> {
        serde_json::Deserializer::from_slice(bytes)
            .into_iter::<Value>()
            .map(|message| message.unwrap())
            .collect()
    }

    #[tokio::test]
    async fn schema_drift_stops_before_tools_call() {
        let mut rpc = fixture(vec![discover(), result(2, json!({"tools":[tool()]}))]);
        let err = rpc
            .execute_pinned(Some(("count", &json!({"n":1}))), Some("stale"))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("명세"));
        assert_eq!(requests(&rpc.writer).len(), 2);
    }
    #[tokio::test]
    async fn modern_discovery_pagination_and_schema_checked_call() {
        let mut rpc = fixture(vec![
            discover(),
            result(2, json!({"tools":[], "nextCursor":"two"})),
            result(3, json!({"tools":[tool()]})),
            json!({"jsonrpc":"2.0","method":"notifications/progress","params":{}}),
            result(4, json!({"content":[{"type":"text","text":"second"}]})),
        ]);
        let result = rpc.execute(Some(("count", &json!({"n":2})))).await.unwrap();
        assert!(result.contains("second"));
        let sent = requests(&rpc.writer);
        assert_eq!(sent.len(), 4);
        assert_eq!(sent[0]["method"], "server/discover");
        assert_eq!(sent[2]["params"]["cursor"], "two");
        assert_eq!(sent[3]["method"], "tools/call");
        assert_eq!(sent[3]["params"]["arguments"], json!({"n":2}));
        assert!(
            sent.iter().all(
                |m| m["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"] == CURRENT
            )
        );
    }

    #[tokio::test]
    async fn legacy_handshake_after_non_modern_discovery_error() {
        let mut rpc = fixture(vec![
            json!({"jsonrpc":"2.0","id":1,"error":{"code":-32602,"message":"not initialized"}}),
            result(
                2,
                json!({"protocolVersion":"2025-06-18","capabilities":{"tools":{}}}),
            ),
            result(3, json!({"tools":[tool()]})),
        ]);
        let list = rpc.execute(None).await.unwrap();
        assert!(list.contains("count"));
        let sent = requests(&rpc.writer);
        assert_eq!(sent[1]["method"], "initialize");
        assert_eq!(sent[2]["method"], "notifications/initialized");
        assert!(sent[2].get("id").is_none());
        assert_eq!(sent[3]["method"], "tools/list");
        assert!(sent[3]["params"].get("_meta").is_none());
    }

    #[tokio::test]
    async fn invalid_arguments_and_replies_never_call_the_tool() {
        for page in [
            result(2, json!({"tools":[tool()]})),
            result(2, json!({"tools":[tool(),tool()]})),
            result(99, json!({"tools":[tool()]})),
            result(2, json!({"tools":[]})),
        ] {
            let mut rpc = fixture(vec![discover(), page]);
            assert!(rpc.execute(Some(("count", &json!({"n":0})))).await.is_err());
            assert_eq!(requests(&rpc.writer).len(), 2);
        }
        let mut rpc = fixture(vec![
            json!({"jsonrpc":"2.0","id":1,"error":{"code":-32022}}),
        ]);
        assert!(rpc.execute(None).await.is_err());
        assert_eq!(requests(&rpc.writer).len(), 1);
    }
}
