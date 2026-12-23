//! User-approved search and retrieval. No browser state, cookies, proxy or implicit redirects.
use crate::Config;
use anyhow::{Context, Result, ensure};
use reqwest::{Client, Url};
use scraper::{ElementRef, Html, Selector};
use serde_json::{Value, json};
pub(crate) mod gallery;
#[cfg(feature = "pdf-text")]
mod pdf;
#[cfg(all(test, feature = "pdf-text"))]
mod pdf_cases;
mod preview;
use std::{
    collections::HashSet,
    net::{IpAddr, SocketAddr},
    time::Duration,
};
#[cfg(target_os = "linux")]
use std::{path::PathBuf, sync::OnceLock};

const MAX_BODY: usize = 2 * 1024 * 1024;
const MAX_CHARS: usize = 12_000;

fn public(addr: IpAddr) -> bool {
    match addr {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !ip.is_private()
                && !ip.is_loopback()
                && !ip.is_link_local()
                && !ip.is_multicast()
                && !ip.is_documentation()
                && a > 0
                && a < 224
                && !(a == 100 && (64..128).contains(&b))
                && !(a == 192 && b == 0 && c == 0)
                && !(a == 192 && b == 88 && c == 99)
                && !(a == 198 && (18..=19).contains(&b))
        }
        IpAddr::V6(ip) => {
            let s = ip.segments();
            (0x2000..0x4000).contains(&s[0])
                && s[0] != 0x2002
                && !(s[0] == 0x3fff && s[1] < 0x1000)
                && !(s[0] == 0x2001 && (s[1] < 0x200 || s[1] == 0xdb8))
        }
    }
}

// Inspect the original string before URL parsing can remove dot segments.
// Decode only for inspection. Never rewrite a user's approved query or path.
fn sensitive(text: &str) -> bool {
    let mut value = text.replace('+', " ");
    for round in 0..=3 {
        let bytes = value.as_bytes();
        let mut decoded = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%'
                && i + 2 < bytes.len()
                && let (Some(a), Some(b)) = (
                    (bytes[i + 1] as char).to_digit(16),
                    (bytes[i + 2] as char).to_digit(16),
                )
            {
                decoded.push((16 * a + b) as u8);
                i += 3;
            } else {
                decoded.push(bytes[i]);
                i += 1;
            }
        }
        if decoded.len() == bytes.len() {
            break;
        }
        if round == 3 {
            return true;
        }
        let Ok(next) = String::from_utf8(decoded) else {
            return true;
        };
        value = next;
    }
    let lower = value.to_ascii_lowercase();
    if lower.chars().any(char::is_control)
        || [
            "\\",
            "../",
            "/home/",
            "/users/",
            "/root/",
            "/etc/",
            "/tmp/",
            "/.ssh/",
            "/.aws/",
            "file:",
            "api_key",
            "api-key",
            "password",
            "authorization",
            "bearer ",
            "-----begin",
            "private_key",
            "ghp_",
            "github_pat_",
            "glpat-",
        ]
        .iter()
        .any(|s| lower.contains(s))
    {
        return true;
    }
    let bytes = lower.as_bytes();
    if bytes.windows(3).enumerate().any(|(i, w)| {
        (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
            && (w == b"sk-" || (w[0].is_ascii_alphabetic() && &w[1..] == b":/"))
    }) {
        return true;
    }
    if lower.split_whitespace().any(|word| {
        word.split_once("://")
            .and_then(|(_, rest)| rest.split(['/', '?', '#']).next())
            .is_some_and(|authority| authority.contains('@'))
    }) {
        return true;
    }
    lower.match_indices('=').any(|(idx, _)| {
        let key = lower[..idx]
            .trim_end()
            .rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
            .next()
            .unwrap_or_default()
            .replace(['-', '_'], "");
        matches!(
            key.as_str(),
            "key"
                | "apikey"
                | "auth"
                | "pwd"
                | "passwd"
                | "jwt"
                | "credential"
                | "credentials"
                | "session"
                | "sessionid"
                | "cookie"
                | "sig"
        ) || key.ends_with("token")
            || key.ends_with("secret")
            || key.ends_with("signature")
    })
}

fn host(url: &Url) -> Result<&str> {
    let name = url.host_str().context("호스트가 없습니다")?;
    Ok(name
        .strip_prefix('[')
        .and_then(|v| v.strip_suffix(']'))
        .unwrap_or(name))
}

fn validate(url: &Url) -> Result<()> {
    ensure!(
        url.scheme() == "https"
            && url.port_or_known_default() == Some(443)
            && url.username().is_empty()
            && url.password().is_none()
            && url.fragment().is_none()
            && !sensitive(url.as_str()),
        "자격 증명 없는 HTTPS 주소만 지원합니다"
    );
    let host = host(url)?;
    if let Ok(ip) = host.parse::<IpAddr>() {
        ensure!(public(ip), "비공개 주소는 조회하지 않습니다")
    } else {
        ensure!(
            host.contains('.')
                && !host.split('.').any(str::is_empty)
                && ![
                    ".local",
                    ".internal",
                    ".localhost",
                    ".localdomain",
                    ".lan",
                    ".home.arpa",
                    ".onion"
                ]
                .iter()
                .any(|suffix| host.ends_with(suffix)),
            "로컬 주소는 조회하지 않습니다"
        );
    }
    Ok(())
}

pub(crate) fn page_url(raw: &str) -> Result<Url> {
    ensure!(
        raw.len() <= 2048 && !sensitive(raw),
        "긴 주소 또는 민감한 값이 포함된 요청"
    );
    let url = Url::parse(raw)?;
    validate(&url)?;
    Ok(url)
}

pub const LOCAL_SEARXNG_ENDPOINT: &str = "http://127.0.0.1:18080/search";

pub(crate) fn destination(cfg: &Config, search: bool, text: &str) -> Result<Url> {
    ensure!(cfg.web, "웹 사용이 꺼져 있습니다");
    if !search {
        return page_url(text);
    }
    let project = cfg
        .workspace
        .file_name()
        .and_then(|v| v.to_str())
        .unwrap_or("")
        .to_lowercase();
    let query = text.to_lowercase();
    ensure!(
        (project.len() < 4 || !query.contains(&project))
            && !query.contains(['@', '\0'])
            && !query.contains("%40")
            && !query
                .split_whitespace()
                .any(|word| word.starts_with('/') || word.starts_with("~/"))
            && ![
                "traceback (most recent",
                "error[e",
                "stack trace",
                "exception at ",
                "panic at ",
                "user@",
                "/users/",
                "/home/",
                "@gmail.",
                "@outlook."
            ]
            .iter()
            .any(|part| query.contains(part)),
        "프로젝트명·오류 로그·계정 정보가 포함된 검색어입니다"
    );
    ensure!(
        !text.trim().is_empty()
            && text.len() <= 512
            && !sensitive(text)
            && !text.contains(['{', '}', ';', '<', '>', '\n', '\r'])
            && !text.contains("```"),
        "개인 경로·코드·인증 정보가 없는 짧은 검색어가 필요합니다"
    );
    let endpoint = cfg
        .search_endpoint
        .as_deref()
        .context("설정에 SearXNG 검색 주소를 지정하세요")?;
    let local = endpoint == LOCAL_SEARXNG_ENDPOINT;
    let mut url = if local {
        Url::parse(LOCAL_SEARXNG_ENDPOINT)?
    } else {
        page_url(endpoint)?
    };
    ensure!(url.query().is_none(), "검색 주소에 쿼리를 넣지 마세요");
    url.query_pairs_mut()
        .append_pair("q", text)
        .append_pair("format", "json");
    if local && text.chars().any(|c| ('가'..='힣').contains(&c)) {
        url.query_pairs_mut()
            .append_pair("language", "ko-KR")
            .append_pair("engines", "naver,google,duckduckgo,bing");
    }
    if !local {
        validate(&url)?;
    }
    Ok(url)
}

/// The URL alone normalizes some spellings. Bind both the exact user input
/// and the canonical outbound target to a single project and retention policy.
pub(crate) fn reviewed_destination(cfg: &Config, search: bool, text: &str) -> Result<(Url, Value)> {
    let url = destination(cfg, search, text)?;
    let proof = json!({"search":search,"input":text,"destination":url.as_str(),
        "workspace":cfg.workspace,"cache_days":if search{0}else{cfg.web_cache_days}});
    Ok((url, proof))
}

fn is_local_search(url: &Url) -> bool {
    url.as_str()
        .split_once('?')
        .is_some_and(|(endpoint, _)| endpoint == LOCAL_SEARXNG_ENDPOINT && url.fragment().is_none())
}

fn hidden(el: ElementRef<'_>) -> bool {
    matches!(
        el.value().name(),
        "script"
            | "style"
            | "template"
            | "noscript"
            | "iframe"
            | "nav"
            | "aside"
            | "footer"
            | "svg"
            | "form"
            | "button"
    ) || el.attr("hidden").is_some()
        || el
            .attr("aria-hidden")
            .is_some_and(|v| v.eq_ignore_ascii_case("true"))
        || el.attr("style").is_some_and(|s| {
            let css = s.to_ascii_lowercase().replace(char::is_whitespace, "");
            css.contains("display:none") || css.contains("visibility:hidden")
        })
}

fn collect_text(el: ElementRef<'_>, depth: usize, text: &mut String, flat: bool) {
    if depth > 64 || hidden(el) {
        return;
    }
    // Keep rows separate and prevent a title leaking into a later table.
    let tag = el.value().name();
    if matches!(
        tag,
        "tr" | "caption" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
    ) {
        text.push('\n');
    }
    let block = matches!(
        el.value().name(),
        "p" | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "section"
            | "article"
            | "div"
            | "br"
            | "li"
            | "pre"
            | "blockquote"
            | "td"
            | "th"
            | "tr"
    );
    if block {
        text.push(' ');
    }
    for node in el.children() {
        if let Some(word) = node.value().as_text() {
            text.extend(
                word.chars()
                    .map(|c| if matches!(c, '\n' | '\r') { ' ' } else { c }),
            );
        } else if let Some(child) = ElementRef::wrap(node) {
            collect_text(child, depth + 1, text, flat);
        }
    }
    if block {
        text.push(' ');
    }
    match tag {
        "p" | "li" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" if flat => text.push('\n'),
        "tr" | "caption" => text.push('\n'),
        "table" | "section" | "article" => text.push_str("\n\n\n"),
        _ => {}
    }
}

fn extract_mode(html: &str, flat: bool) -> String {
    let tree = Html::parse_document(html);
    for scope in ["main,[role=main]", "body"] {
        let selector = Selector::parse(scope).unwrap();
        if let Some(root) = tree
            .select(&selector)
            .find(|el| !hidden(*el) && !el.ancestors().filter_map(ElementRef::wrap).any(hidden))
        {
            let mut text = String::new();
            collect_text(root, 0, &mut text, flat);
            let result = text
                .split("\n\n\n")
                .map(|section| {
                    section
                        .lines()
                        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
                        .filter(|line| !line.is_empty())
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .filter(|section| !section.is_empty())
                .collect::<Vec<_>>()
                .join("\n\n");
            if !result.is_empty() {
                return result;
            }
        }
    }
    String::new()
}

fn summarize_mode(value: &Value, query: &str, flat: bool) -> Result<Value> {
    let hits = value["results"]
        .as_array()
        .context("SearXNG 결과 형식이 다릅니다")?;
    let mut seen = HashSet::new();
    let mut rows: Vec<Value> = hits.iter().take(100)
            .filter_map(|v| {
                let u = page_url(v["url"].as_str()?).ok()?;
                if !seen.insert(u.as_str().to_owned()) { return None; }
                let bounded = |key:&str,limit| v[key].as_str().unwrap_or_default().chars()
                    .filter(|c| !c.is_control()).take(limit).collect::<String>();
                Some(json!({"url":u.as_str(),"title":bounded("title",256),"preview":bounded("content",800)}))
            })
            .collect();
    agent_core::rank_search_hits(&mut rows, query);
    if flat {
        // Rank before truncation. A home page may still be useful if no
        // individual page is available.
        rows.sort_by_key(|hit| {
            hit["url"]
                .as_str()
                .and_then(|s| Url::parse(s).ok())
                .is_none_or(|u| u.path() == "/" && u.query().is_none())
        });
    }
    rows.truncate(5);
    Ok(Value::Array(rows))
}

fn validate_addresses(ips: &[SocketAddr]) -> Result<()> {
    ensure!(
        !ips.is_empty()
            && ips
                .iter()
                .all(|addr| addr.port() == 443 && public(addr.ip())),
        "비공개 네트워크 접근 거부"
    );
    Ok(())
}

fn document_mode(
    flat: bool,
    url: &Url,
    search: bool,
    mime: &str,
    body: &str,
    retrieved_at: chrono::DateTime<chrono::Utc>,
) -> Result<String> {
    let kind = mime
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let is_json =
        kind == "application/json" || (kind.starts_with("application/") && kind.ends_with("+json"));
    let mut unavailable = 0;
    let mut truncated = search || body.chars().count() > MAX_CHARS;
    let content = if search {
        ensure!(is_json, "SearXNG JSON 응답이 필요합니다");
        let data: Value = serde_json::from_str(body)?;
        unavailable = data["unresponsive_engines"].as_array().map_or(0, Vec::len);
        let query = url
            .query_pairs()
            .find(|(key, _)| key == "q")
            .map(|(_, value)| value)
            .unwrap_or_default();
        summarize_mode(&data, &query, flat)?
    } else if matches!(kind.as_str(), "text/html" | "application/xhtml+xml") {
        let text = extract_mode(body, flat);
        ensure!(
            !text.is_empty(),
            "정적 본문이 없습니다. 동적 페이지의 내용은 확인하지 못했습니다."
        );
        if flat {
            truncated = text.chars().count() > MAX_CHARS;
        }
        json!(text.chars().take(MAX_CHARS).collect::<String>())
    } else {
        ensure!(
            is_json
                || matches!(
                    kind.as_str(),
                    "text/plain" | "text/markdown" | "text/csv" | "text/xml"
                ),
            "문서 형식이 아닙니다"
        );
        if is_json {
            serde_json::from_str::<Value>(body).context("유효한 JSON 원문이 아닙니다")?;
        }
        json!(body.chars().take(MAX_CHARS).collect::<String>())
    };
    let mut doc = json!({"source":url.as_str(),"retrieved_at":retrieved_at.to_rfc3339(),
        "source_type":if search{"search_preview"}else{"original"},
        "truncated":truncated,
        "sha256":format!("{:x}",<sha2::Sha256 as sha2::Digest>::digest(body.as_bytes())),
        "content":content});
    if unavailable > 0 {
        doc["unresponsive_engines"] = json!(unavailable);
    }
    Ok(doc.to_string())
}

fn decode_document_mode(
    flat: bool,
    url: &Url,
    search: bool,
    mime: &str,
    buf: &[u8],
    received: chrono::DateTime<chrono::Utc>,
) -> Result<String> {
    ensure!(buf.len() <= MAX_BODY, "문서 용량 한도 초과");
    if mime
        .split(';')
        .next()
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("application/pdf"))
    {
        ensure!(!search, "검색 서버의 PDF 응답은 처리하지 않습니다");
        #[cfg(not(feature = "pdf-text"))]
        anyhow::bail!("PDF 추출 기능이 꺼져 있어 원문을 확인하지 못했습니다.");
        #[cfg(feature = "pdf-text")]
        {
            let content = pdf::extract(buf).context(
                "지원하지 않는 PDF 형식 또는 손상된 문서입니다. 원문은 미확인 상태입니다.",
            )?;
            return Ok(
                json!({"source":url.as_str(),"retrieved_at":received.to_rfc3339(),
                "source_type":"original","media_type":"application/pdf","page":1,
                "extraction":"static ASCII text operators only, visibility not verified",
                "truncated":false,
                "sha256":format!("{:x}",<sha2::Sha256 as sha2::Digest>::digest(buf)),
                "content":content})
                .to_string(),
            );
        }
    }
    document_mode(flat, url, search, mime, std::str::from_utf8(buf)?, received)
}

#[cfg(test)]
pub(crate) mod transport;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Operation {
    Images,
    Search,
    Diagnose,
    Original,
    KnowledgeSearch,
    KnowledgeOriginal,
}

pub(crate) async fn fetch(
    sources: &crate::research::Sources,
    url: Url,
    operation: Operation,
) -> Result<String> {
    fetch_with_images(sources, url, operation, false).await
}

pub(crate) async fn fetch_with_images(
    sources: &crate::research::Sources,
    url: Url,
    operation: Operation,
    images: bool,
) -> Result<String> {
    let search = !matches!(
        operation,
        Operation::Original | Operation::KnowledgeOriginal
    );
    if !search {
        validate(&url)?;
        sources.check_fetch_limit(true)?;
    }
    let client = if search && is_local_search(&url) {
        client_builder().build()?
    } else {
        public_client(&url).await?
    };
    let result = match fetch_with(client.clone(), url.clone(), operation, images).await {
        Err(error)
            if search
                && is_local_search(&url)
                && error
                    .downcast_ref::<reqwest::Error>()
                    .is_some_and(|err| err.is_connect()) =>
        {
            #[cfg(target_os = "linux")]
            {
                start_local_searxng(&client)
                    .await
                    .context("로컬 SearXNG 연결 실패 후 자동 시작")?;
                fetch_with(client, url.clone(), operation, false).await
            }
            #[cfg(not(target_os = "linux"))]
            {
                Err(error)
            }
        }
        result => result,
    };
    result
        .map(|(text, image)| {
            if let Some(image) = image
                && let Ok(mut previews) = sources.images.lock()
            {
                previews.insert(url.to_string(), image);
            }
            text
        })
        .map_err(|e| {
            if e.downcast_ref::<reqwest::Error>()
                .is_some_and(|err| err.is_timeout())
                || e.downcast_ref::<std::io::Error>()
                    .is_some_and(|err| err.kind() == std::io::ErrorKind::TimedOut)
            {
                e.context(agent_core::ToolFailure::Timeout)
            } else if e
                .downcast_ref::<reqwest::Error>()
                .is_some_and(|err| err.is_connect())
            {
                e.context(agent_core::ToolFailure::Unavailable)
            } else {
                e
            }
        })
}

#[cfg(target_os = "linux")]
static SEARXNG_START_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

#[cfg(target_os = "linux")]
async fn start_local_searxng(client: &Client) -> Result<()> {
    let lock = SEARXNG_START_LOCK.get_or_init(|| tokio::sync::Mutex::new(()));
    let _guard = lock.lock().await;
    if local_searxng_ready(client).await {
        return Ok(());
    }

    let mut candidates = Vec::new();
    if let Ok(executable) = std::env::current_exe() {
        candidates.extend(
            executable
                .ancestors()
                .map(|parent| parent.join("scripts/searxng-ubuntu.sh")),
        );
    }
    candidates
        .push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../scripts/searxng-ubuntu.sh"));
    let script = candidates
        .into_iter()
        .find(|candidate| candidate.is_file())
        .context("로컬 SearXNG 자동 시작 스크립트를 찾을 수 없습니다")?;

    let output = tokio::process::Command::new("bash")
        .arg(script)
        .arg("start")
        .output()
        .await
        .context("로컬 SearXNG 시작 명령을 실행할 수 없습니다")?;
    ensure!(
        output.status.success(),
        "로컬 SearXNG 시작 명령이 실패했습니다: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );

    for _ in 0..60 {
        if local_searxng_ready(client).await {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    anyhow::bail!("로컬 SearXNG가 15초 안에 응답하지 않습니다")
}

#[cfg(target_os = "linux")]
async fn local_searxng_ready(client: &Client) -> bool {
    client
        .get("http://127.0.0.1:18080/")
        .timeout(Duration::from_secs(1))
        .send()
        .await
        .is_ok_and(|response| response.status().is_success())
}

fn client_builder() -> reqwest::ClientBuilder {
    Client::builder()
        .no_proxy()
        .retry(reqwest::retry::never())
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(20))
        .user_agent("DumbAgent/0.1")
}

pub(crate) async fn public_client(url: &Url) -> Result<Client> {
    validate(url)?;
    let host = host(url)?.to_owned();
    #[cfg(test)]
    let ips = transport::resolve(&host)?;
    #[cfg(not(test))]
    let ips = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::net::lookup_host((host.as_str(), 443)),
    )
    .await??
    .collect::<Vec<_>>();
    validate_addresses(&ips)?;
    let client = client_builder().resolve_to_addrs(&host, &ips).build()?;
    Ok(client)
}
async fn fetch_with(
    client: Client,
    url: Url,
    operation: Operation,
    images: bool,
) -> Result<(String, Option<String>)> {
    let search = !matches!(
        operation,
        Operation::Original | Operation::KnowledgeOriginal
    );
    #[cfg(all(not(test), feature = "web-audit"))]
    {
        use std::io::Write;
        let _ = writeln!(std::io::stderr().lock(), "DUMBAGENT_WEB_GET {operation:?}");
    }
    #[cfg(test)]
    let mut response = transport::send(client.get(url.clone()).build()?)?;
    #[cfg(not(test))]
    let mut response = client
        .get(url.clone())
        .send()
        .await
        .map_err(reqwest::Error::without_url)?;
    ensure!(
        response.status().is_success(),
        "웹 조회 실패 {}. 리다이렉트는 새 승인이 필요합니다.",
        response.status()
    );
    let mime = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|s| s.to_str().ok())
        .unwrap_or("")
        .to_owned();
    ensure!(
        response
            .content_length()
            .is_none_or(|n| n <= MAX_BODY as u64),
        "문서 용량 한도 초과"
    );
    let mut buf = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(reqwest::Error::without_url)?
    {
        ensure!(buf.len() + chunk.len() <= MAX_BODY, "문서 용량 한도 초과");
        buf.extend_from_slice(&chunk);
    }
    let received = chrono::Utc::now();
    tokio::task::spawn_blocking(move || {
        if matches!(operation, Operation::Images) {
            return Ok((gallery::candidates(&mime, &buf)?, None));
        }
        let text = decode_document_mode(
            matches!(
                operation,
                Operation::KnowledgeOriginal | Operation::KnowledgeSearch
            ),
            &url,
            search,
            &mime,
            &buf,
            received,
        )?;
        let image = if images
            && !search
            && matches!(
                mime.split(';')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase()
                    .as_str(),
                "text/html" | "application/xhtml+xml"
            ) {
            preview::metadata(&url, std::str::from_utf8(&buf)?)
        } else {
            None
        };
        Ok((text, image))
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;
    fn config() -> Config {
        Config {
            web: true,
            search_endpoint: Some("https://search.example.org/search".into()),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn query_endpoint_and_cache_policy_changes_are_blocked_before_dns() -> Result<()> {
        use crate::{Runtime, extensions::Tools};
        use agent_core::{ToolCall, ToolExecutor};
        use tokio_util::sync::CancellationToken;
        transport::reset();
        let tmp = tempfile::tempdir()?;
        let workspace = tmp.path().join("private-project");
        std::fs::create_dir(&workspace)?;
        let new = |web: bool, endpoint: Option<&str>, days: u16| -> Result<Tools> {
            Ok(Tools(Runtime::open(Config {
                workspace: workspace.clone(),
                data_dir: tmp.path().join("state"),
                web,
                search_endpoint: endpoint.map(str::to_owned),
                web_cache_days: days,
                ..Default::default()
            })?))
        };
        let endpoint = Some("https://search.example.org/query");
        let online = new(true, endpoint, 2)?;
        let offline = new(false, endpoint, 2)?;
        let direct_only = new(true, None, 2)?;
        let search = ToolCall {
            name: "web_search".into(),
            args: json!({"query":"public reference"}),
        };
        let page = ToolCall {
            name: "fetch_url".into(),
            args: json!({"url":"https://example.org/docs"}),
        };
        assert!(!offline.specs().iter().any(|s| matches!(
            s.name.as_str(),
            "web_search" | "web_search_diagnose" | "fetch_url"
        )));
        assert!(direct_only.prepare(&search).await.is_err());
        assert!(direct_only.prepare(&page).await.is_ok());
        let ready = online.prepare(&search).await?;
        assert!(
            ready.preview.contains("public reference")
                && ready.preview.contains("search.example.org")
        );
        let mut changed_query = ready.clone();
        changed_query.call.args = json!({"query":"other public reference"});
        assert!(
            online
                .execute(changed_query, CancellationToken::new())
                .await
                .is_err()
        );
        assert!(
            offline
                .execute(ready.clone(), CancellationToken::new())
                .await
                .is_err()
        );
        assert!(
            new(true, Some("https://different.example.org/"), 2)?
                .execute(ready.clone(), CancellationToken::new())
                .await
                .is_err()
        );
        let fetched = online.prepare(&page).await?;
        assert!(fetched.preview.contains("2일"));
        assert!(
            new(true, endpoint, 5)?
                .execute(fetched.clone(), CancellationToken::new())
                .await
                .is_err()
        );
        let mut changed_page = fetched.clone();
        changed_page.call.args = json!({"url":"https://example.org/other"});
        assert!(
            online
                .execute(changed_page, CancellationToken::new())
                .await
                .is_err()
        );
        let stop = CancellationToken::new();
        stop.cancel();
        assert!(online.execute(fetched, stop).await.is_err());
        for private in [
            "private-project",
            "name@organization.example",
            "D:/work/code",
            "password=bad",
        ] {
            assert!(
                online
                    .prepare(&ToolCall {
                        name: "web_search".into(),
                        args: json!({"query":private})
                    })
                    .await
                    .is_err()
            );
        }
        transport::assert_counts(0, 0);
        transport::respond("application/json", r#"{"results":[]}"#);
        let allowed = online.execute(ready, CancellationToken::new()).await?;
        assert!(allowed.success);
        transport::assert_counts(1, 1);
        Ok(())
    }

    #[test]
    fn offline_and_private_targets() {
        assert!(destination(&Config::default(), false, "https://example.org").is_err());
        assert!(destination(&Config::default(), true, "검색").is_err());
        let cfg = config();
        for s in [
            "file:///x",
            "http://public.example.org",
            "https://127.0.0.1",
            "https://2130706433",
            "https://0x7f000001",
            "https://127.1:443",
            "https://169.254.169.254",
            "https://100.64.0.1",
            "https://10.0.0.1",
            "https://172.31.0.1",
            "https://192.168.0.1",
            "https://[::ffff:127.0.0.1]",
            "https://[fc00::1]",
            "https://docs.localhost/",
            "https://docs.internal./",
            "https://docs.local/",
            "https://docs.home.arpa/",
            "https://a:b@site.org",
            "https://[::1]",
            "https://docs.example.org:8443/",
        ] {
            assert!(destination(&cfg, false, s).is_err(), "{s}");
            let mut server = config();
            server.search_endpoint = Some(s.into());
            assert!(destination(&server, true, "query").is_err(), "{s}");
        }
        let public_ip: SocketAddr = "1.1.1.1:443".parse().unwrap();
        assert!(validate_addresses(&[public_ip]).is_ok());
        assert!(validate_addresses(&[]).is_err());
        for addr in [
            "127.0.0.1:443",
            "[::ffff:127.0.0.1]:443",
            "10.0.0.3:443",
            "169.254.169.254:443",
            "[2001:db8::5]:443",
            "[3fff::2]:443",
            "1.1.1.1:80",
        ] {
            assert!(
                validate_addresses(&[public_ip, addr.parse().unwrap()]).is_err(),
                "{addr}"
            );
        }
    }

    #[test]
    fn secrets_and_local_paths_are_rejected_before_lookup() {
        let cfg = config();
        for raw in [
            r"C:\personal",
            "D:/Works/agent.rs",
            "file:///tmp/data",
            "Bearer example",
            "ghp_example",
            "sk-example",
            "passWORD=demo",
            "api%5Fkey%3Ddemo",
            "client-secret=demo",
            "kim@company.example",
            "kim%40company.example",
            "path /opt/private/log",
            "https://user:demo@docs.example.org",
            "fn example() {}",
            "   ",
            "token%253Ddemo",
        ] {
            assert!(destination(&cfg, true, raw).is_err(), "{raw}");
        }
        for suffix in [
            "?token=a",
            "?apiKey=a",
            "?%61ccess_token=demo",
            "?X-Amz-Signature=demo",
            "?x=Bearer%20demo",
            "?pwd=demo",
            "?path=D%3A%2FWorks%2Fmain.rs",
            "/%2e%2e/data",
            "/%252e%252e/data",
            "/user%255Cname",
            "/%2Fhome%2Fuser",
            "/%00",
        ] {
            let url = format!("https://docs.example.org{suffix}");
            assert!(destination(&cfg, false, &url).is_err(), "{url}");
            let data = json!({"results":[{"url":url,"title":"private"}]});
            assert_eq!(summarize_mode(&data, "", false).unwrap(), json!([]));
        }
        assert!(destination(&cfg, false, "https://docs.example.org/task-guide/@team").is_ok());
    }

    #[test]
    fn search_preview_and_original_have_distinct_urls_contents_and_retrieval_times() -> Result<()> {
        let cfg = config();
        let query = "Rust C++ 검색 &format=html";
        let search = destination(&cfg, true, query)?;
        let pairs: Vec<_> = search.query_pairs().collect();
        assert_eq!(pairs.len(), 2);
        assert_eq!(pairs[0].0, "q");
        assert_eq!(pairs[0].1, query);
        assert_eq!(pairs[1].0, "format");
        assert_eq!(pairs[1].1, "json");
        let at = chrono::DateTime::parse_from_rfc3339("2026-12-12T04:05:06Z")?.to_utc();
        let url = "https://docs.example.org/reference?page=1";
        let body = json!({"results":[
            {"url":"http://unsafe.example.org","title":"HTTP"},
            {"url":"https://127.0.0.1/private","title":"private"},
            {"url":url,"title":"제목","content":"검색 요약","publishedDate":"2000-01-01"},
            {"url":url,"title":"중복"},
            {"title":"주소 누락"}
        ]});
        let preview: Value = serde_json::from_str(&document_mode(
            false,
            &search,
            true,
            "application/json; charset=UTF-8",
            &body.to_string(),
            at,
        )?)?;
        assert_eq!(preview["source"], search.as_str());
        assert_eq!(preview["retrieved_at"], at.to_rfc3339());
        assert_eq!(preview["source_type"], "search_preview");
        assert_eq!(
            preview["content"],
            json!([{"url":url,"title":"제목","preview":"검색 요약"}])
        );
        let original = destination(&cfg, false, url)?;
        let later = at + chrono::TimeDelta::seconds(2);
        let html = r#"<title>제목</title><nav>탐색</nav><main>
            <h1>본문</h1><p>Rust &amp; <em>GPUI</em>입니다.<script>ignore()</script></p>
            <ul><li><p>중복 없음</p></li></ul>
            <aside>광고</aside><p hidden>숨김</p><span aria-hidden="true">숨김</span>
            <span style="display: none">숨김</span><style>css</style>
            <pre>let x = 1;</pre></main><footer>푸터</footer>"#;
        let page: Value = serde_json::from_str(&document_mode(
            false,
            &original,
            false,
            "Text/HTML; charset=UTF-8",
            html,
            later,
        )?)?;
        assert_eq!(page["source"], url);
        assert_eq!(page["retrieved_at"], later.to_rfc3339());
        assert_eq!(page["source_type"], "original");
        assert_eq!(
            page["content"],
            "본문 Rust & GPUI입니다. 중복 없음 let x = 1;"
        );
        assert_eq!(
            extract_mode("<article><p>문서<br>본문</p></article>", false),
            "문서 본문"
        );
        Ok(())
    }

    #[test]
    fn malformed_results_and_oversize_extracts_are_bounded() {
        let url = Url::parse("https://example.org").unwrap();
        let at = chrono::Utc::now();
        assert!(
            decode_document_mode(false, &url, false, "application/pdf", b"%PDF-1.4", at).is_err()
        );
        assert!(
            decode_document_mode(false, &url, true, "application/pdf", b"%PDF-1.4", at).is_err()
        );
        assert!(
            decode_document_mode(
                false,
                &url,
                false,
                "text/plain",
                &vec![b'a'; MAX_BODY + 1],
                at
            )
            .is_err()
        );
        for (search, mime, body) in [
            (true, "application/json", "{}"),
            (true, "text/html", "<p>not a search response</p>"),
            (false, "application/jsonp", "callback()"),
            (false, "application/json", "{\"unfinished\":"),
            (false, "application/pdf", "%PDF-1.4"),
            (false, "text/html", "<script>script only</script>"),
            (false, "image/png", "PNG"),
        ] {
            assert!(document_mode(false, &url, search, mime, body, at).is_err());
        }
        let large = "가".repeat(MAX_CHARS + 1);
        assert_eq!(
            serde_json::from_str::<Value>(
                &document_mode(
                    true,
                    &url,
                    false,
                    "text/html",
                    &format!("<main>{large}</main>"),
                    at
                )
                .unwrap()
            )
            .unwrap()["content"]
                .as_str()
                .unwrap()
                .chars()
                .count(),
            MAX_CHARS
        );
        let hits: Vec<_> = (0..12)
            .map(|n| json!({"url":format!("https://example.org/{n}"),"content":large}))
            .collect();
        let result = summarize_mode(&json!({"results":hits}), "", false).unwrap();
        assert_eq!(result.as_array().unwrap().len(), 5);
        assert_eq!(result[0]["preview"].as_str().unwrap().chars().count(), 800);
    }
}

#[test]
fn knowledge_engine_flatten_and_bound() -> Result<()> {
    let src = Url::parse("https://example.org/post")?;
    let html = format!(
        "<main><nav>메뉴</nav><section><h2>시각</h2><p hidden>숨김</p><table><tr><th>열 이름</th></tr><tr><td>한글</td></tr></table></section><article><p>다음</p><p>본문</p></article><script>{}</script></main>",
        "x".repeat(MAX_CHARS)
    );
    let parse = |body: &str| -> Result<Value> {
        Ok(serde_json::from_str(&document_mode(
            true,
            &src,
            false,
            "text/html",
            body,
            chrono::Utc::now(),
        )?)?)
    };
    let doc = parse(&html)?;
    assert_eq!(doc["content"], "시각\n열 이름\n한글\n\n다음\n본문");
    assert_eq!(doc["truncated"], false);
    let long = parse(&format!("<main>{}끝</main>", "글".repeat(MAX_CHARS)))?;
    assert_eq!(long["truncated"], true);
    assert_eq!(long["content"].as_str().unwrap().chars().count(), MAX_CHARS);
    Ok(())
}
