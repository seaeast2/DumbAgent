//! Opt-in, anonymous, stateless JSON over HTTPS. Reuse the exact stdio
//! negotiation, schema pinning, pagination, input and output validation.
use super::{CURRENT, MAX_LINE, Rpc};
use anyhow::{Context, Result, ensure};
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoteServer {
    pub endpoint: String,
    pub tools: Vec<String>,
}
impl RemoteServer {
    pub(crate) fn validate(&self, call: Option<(&str, &Value)>, pin: Option<&str>) -> Result<Url> {
        let url = crate::web::page_url(&self.endpoint)?;
        ensure!(
            url.query().is_none()
                && self.tools.len() <= 64
                && !self.tools.is_empty()
                && self.tools.iter().all(|s| !s.is_empty()
                    && s.len() <= 128
                    && s.bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c))),
            "쿼리 없는 공개 HTTPS 주소와 도구 허용 목록이 필요합니다"
        );
        if let Some((name, args)) = call {
            ensure!(
                self.tools.iter().any(|t| t == name),
                "허용 목록에 없는 원격 도구"
            );
            ensure!(
                pin.is_some(),
                "먼저 mcp_list로 등록된 원격 서버 명세를 확인하세요"
            );
            ensure!(
                args.is_object() && !agent_core::sensitive(&args.to_string()),
                "민감한 원격 인자는 사용할 수 없습니다"
            );
        }
        Ok(url)
    }
}
pub(super) struct Http {
    client: Client,
    endpoint: Url,
}
impl Http {
    pub(super) async fn exchange(&self, request: &Value, remaining: &mut usize) -> Result<Value> {
        let body = serde_json::to_vec(request)?;
        ensure!(body.len() < MAX_LINE, "원격 요청 한도 초과");
        let mut response = self
            .client
            .post(self.endpoint.clone())
            .header("MCP-Protocol-Version", CURRENT)
            .header("Accept", "application/json, text/event-stream")
            .header("Content-Type", "application/json")
            .body(body)
            .send()
            .await
            .map_err(|_| anyhow::anyhow!("원격 응답 수신 실패. 실행 여부를 확인하세요"))?;
        ensure!(
            response.status() == reqwest::StatusCode::OK
                && response
                    .headers()
                    .get("content-type")
                    .and_then(|v| v.to_str().ok())
                    .is_some_and(|s| s
                        .split(';')
                        .next()
                        .unwrap_or("")
                        .trim()
                        .eq_ignore_ascii_case("application/json"))
                && !response.headers().contains_key("mcp-session-id"),
            "원격 MCP는 상태를 보관하지 않는 JSON 응답만 지원합니다"
        );
        let mut buf = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| anyhow::anyhow!("원격 응답 중단"))?
        {
            ensure!(
                chunk.len() <= *remaining && chunk.len() <= MAX_LINE - buf.len(),
                "원격 응답 한도 초과"
            );
            *remaining -= chunk.len();
            buf.extend_from_slice(&chunk);
        }
        let value: Value = serde_json::from_slice(&buf)?;
        ensure!(
            value["jsonrpc"] == "2.0"
                && value["id"] == request["id"]
                && value.get("method").is_none()
                && value.get("result").is_some()
                && value.get("error").is_none(),
            "원격 RPC 응답을 확인할 수 없습니다"
        );
        Ok(value)
    }
}
pub(crate) async fn invoke(
    server: &RemoteServer,
    tool: Option<(&str, &Value)>,
    cancel: CancellationToken,
    expected: Option<&str>,
) -> Result<String> {
    let endpoint = server.validate(tool, expected)?;
    let run = async {
        let client = crate::web::public_client(&endpoint).await?;
        let mut rpc = Rpc::new(tokio::io::empty(), tokio::io::sink());
        rpc.remote = Some(Http { client, endpoint });
        rpc.execute_pinned(tool, expected).await
    };
    tokio::select! {
        biased;
        _=cancel.cancelled()=>anyhow::bail!("원격 요청 중단. 실행 여부는 서버에서 확인하세요"),
        r=tokio::time::timeout(Duration::from_secs(60),run)=>r.context("원격 요청 시간 초과. 자동으로 다시 보내지 않습니다")?,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[tokio::test]
    async fn anonymous_scope_and_cancel_before_dns() {
        let mut server = RemoteServer {
            endpoint: "https://example.org/mcp".into(),
            tools: vec!["count".into()],
        };
        assert!(server.validate(Some(("count", &json!({}))), None).is_err());
        assert!(
            server
                .validate(Some(("other", &json!({}))), Some("pin"))
                .is_err()
        );
        assert!(
            server
                .validate(Some(("count", &json!({"password":"no"}))), Some("pin"))
                .is_err()
        );
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert!(
            invoke(&server, None, cancel, None)
                .await
                .unwrap_err()
                .to_string()
                .contains("중단")
        );
        for url in [
            "http://example.org",
            "https://127.0.0.1/mcp",
            "https://user@example.org",
            "https://example.org/mcp?k=v",
        ] {
            server.endpoint = url.into();
            assert!(server.validate(None, None).is_err());
        }
    }
    #[tokio::test]
    async fn request_identity_failure_is_terminal() -> Result<()> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let endpoint = Url::parse(&format!("http://{}/", listener.local_addr()?))?;
        let fixture = tokio::spawn(async move {
            for id in [1, 99] {
                let (mut io, _) = listener.accept().await.unwrap();
                let mut buf = [0; 4096];
                let len = io.read(&mut buf).await.unwrap();
                assert!(
                    !String::from_utf8_lossy(&buf[..len])
                        .to_lowercase()
                        .contains("authorization:")
                );
                let reply = json!({"id":id,"jsonrpc":"2.0","result":{"tools":[]}}).to_string();
                io.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{reply}",reply.len()).as_bytes()).await.unwrap();
            }
        });
        let http = Http {
            client: Client::builder().no_proxy().build()?,
            endpoint,
        };
        let mut remaining = MAX_LINE;
        assert!(
            http.exchange(&json!({"id":1}), &mut remaining)
                .await
                .is_ok()
        );
        assert!(
            http.exchange(&json!({"id":2}), &mut remaining)
                .await
                .is_err()
        );
        fixture.await?;
        Ok(())
    }
}
