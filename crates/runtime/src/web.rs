//! User-approved search and retrieval. No browser state, cookies, proxy or implicit redirects.
use crate::Config;
use anyhow::{Context, Result, ensure};
use reqwest::{Client, Url};
use scraper::{ElementRef, Html, Selector};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    net::{IpAddr, SocketAddr},
    time::Duration,
};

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

fn page_url(raw: &str) -> Result<Url> {
    ensure!(
        raw.len() <= 2048 && !sensitive(raw),
        "긴 주소 또는 민감한 값이 포함된 요청"
    );
    let url = Url::parse(raw)?;
    validate(&url)?;
    Ok(url)
}

pub(crate) fn destination(cfg: &Config, search: bool, text: &str) -> Result<Url> {
    ensure!(cfg.web, "웹 사용이 꺼져 있습니다");
    if !search {
        return page_url(text);
    }
    ensure!(
        !text.trim().is_empty()
            && text.len() <= 512
            && !sensitive(text)
            && !text.contains(['{', '}', ';', '<', '>', '\n', '\r'])
            && !text.contains("```"),
        "개인 경로·코드·인증 정보가 없는 짧은 검색어가 필요합니다"
    );
    let mut url = page_url(
        cfg.search_endpoint
            .as_deref()
            .context("설정에 SearXNG 검색 주소를 지정하세요")?,
    )?;
    ensure!(url.query().is_none(), "검색 주소에 쿼리를 넣지 마세요");
    url.query_pairs_mut()
        .append_pair("q", text)
        .append_pair("format", "json");
    validate(&url)?;
    Ok(url)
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

fn collect_text(el: ElementRef<'_>, depth: usize, text: &mut String) {
    if depth > 64 || hidden(el) {
        return;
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
            text.push_str(word);
        } else if let Some(child) = ElementRef::wrap(node) {
            collect_text(child, depth + 1, text);
        }
    }
    if block {
        text.push(' ');
    }
}

fn extract(html: &str) -> String {
    let tree = Html::parse_document(html);
    for scope in ["main,[role=main]", "body"] {
        let selector = Selector::parse(scope).unwrap();
        if let Some(root) = tree
            .select(&selector)
            .find(|el| !hidden(*el) && !el.ancestors().filter_map(ElementRef::wrap).any(hidden))
        {
            let mut text = String::new();
            collect_text(root, 0, &mut text);
            let result = text
                .split_whitespace()
                .take(MAX_CHARS)
                .collect::<Vec<_>>()
                .join(" ");
            if !result.is_empty() {
                return result.chars().take(MAX_CHARS).collect();
            }
        }
    }
    String::new()
}

fn summarize(body: &str) -> Result<Value> {
    let value: Value = serde_json::from_str(body)?;
    let hits = value["results"]
        .as_array()
        .context("SearXNG 결과 형식이 다릅니다")?;
    let mut seen = HashSet::new();
    Ok(Value::Array(
        hits.iter()
            .filter_map(|v| {
                let u = page_url(v["url"].as_str()?).ok()?;
                if !seen.insert(u.as_str().to_owned()) { return None; }
                let bounded = |key:&str,limit| v[key].as_str().unwrap_or_default().chars()
                    .filter(|c| !c.is_control()).take(limit).collect::<String>();
                Some(json!({"url":u.as_str(),"title":bounded("title",256),"preview":bounded("content",800)}))
            })
            .take(8)
            .collect(),
    ))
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

fn document(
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
    let content = if search {
        ensure!(is_json, "SearXNG JSON 응답이 필요합니다");
        summarize(body)?
    } else if matches!(kind.as_str(), "text/html" | "application/xhtml+xml") {
        let text = extract(body);
        ensure!(!text.is_empty(), "읽을 수 있는 본문이 없습니다");
        json!(text)
    } else {
        ensure!(
            is_json
                || matches!(
                    kind.as_str(),
                    "text/plain" | "text/markdown" | "text/csv" | "text/xml"
                ),
            "문서 형식이 아닙니다"
        );
        json!(body.chars().take(MAX_CHARS).collect::<String>())
    };
    Ok(
        json!({"source":url.as_str(),"retrieved_at":retrieved_at.to_rfc3339(),
        "source_type":if search{"search_preview"}else{"original"},"content":content})
        .to_string(),
    )
}

pub(crate) async fn fetch(url: Url, search: bool) -> Result<String> {
    validate(&url)?;
    let host = host(&url)?.to_owned();
    let ips = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::net::lookup_host((host.as_str(), 443)),
    )
    .await??
    .collect::<Vec<_>>();
    validate_addresses(&ips)?;
    let client = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(20))
        .resolve_to_addrs(&host, &ips)
        .user_agent("DumbAgent/0.1")
        .build()?;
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
        document(&url, search, &mime, std::str::from_utf8(&buf)?, received)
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
            assert_eq!(summarize(&data.to_string()).unwrap(), json!([]));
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
        let preview: Value = serde_json::from_str(&document(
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
        let page: Value = serde_json::from_str(&document(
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
            extract("<article><p>문서<br>본문</p></article>"),
            "문서 본문"
        );
        Ok(())
    }

    #[test]
    fn malformed_results_and_oversize_extracts_are_bounded() {
        let url = Url::parse("https://example.org").unwrap();
        let at = chrono::Utc::now();
        for (search, mime, body) in [
            (true, "application/json", "{}"),
            (true, "text/html", "<p>not a search response</p>"),
            (false, "application/jsonp", "callback()"),
            (false, "text/html", "<script>script only</script>"),
            (false, "image/png", "PNG"),
        ] {
            assert!(document(&url, search, mime, body, at).is_err());
        }
        let large = "가".repeat(MAX_CHARS + 1);
        assert_eq!(
            extract(&format!("<main>{large}</main>")).chars().count(),
            MAX_CHARS
        );
        let hits: Vec<_> = (0..12)
            .map(|n| json!({"url":format!("https://example.org/{n}"),"content":large}))
            .collect();
        let result = summarize(&json!({"results":hits}).to_string()).unwrap();
        assert_eq!(result.as_array().unwrap().len(), 8);
        assert_eq!(result[0]["preview"].as_str().unwrap().chars().count(), 800);
    }
}
