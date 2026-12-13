//! A project-scoped, opt-in archive of already extracted originals. No URL
//! stored here is ever followed. Fresh retrieval always requires web approval.
use crate::{Runtime, web};
use agent_core::{Prepared, Risk, ToolCall, ToolResult, ToolSpec};
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{path::PathBuf, time::Duration};
use tokio_util::sync::CancellationToken;

const MAX_PAGES: i64 = 128;
const MAX_BYTES: i64 = 16 * 1024 * 1024;
const MAX_PAGE: usize = 160 * 1024;
const DAY_MS: i64 = 86_400_000;

pub(crate) fn specs() -> Vec<ToolSpec> {
    [
        ("web_cache_read",r#"저장 당시 원문 조회, 현재 상태는 미확인 {"url":"https://example.org/"}"#,Risk::Read),
        ("web_cache_delete",r#"해당 프로젝트의 원문 저장본 삭제 {"url":"https://example.org/"}"#,Risk::Write),
        ("web_search_diagnose",r#"등록한 SearXNG 서버에 공개 검색어를 전송해 응답 형식 확인 {"query":"public documentation"}"#,Risk::Network),
    ].into_iter().map(|(name,description,risk)|ToolSpec{name:name.into(),description:description.into(),risk}).collect()
}

#[derive(Deserialize)]
#[serde(
    tag = "name",
    content = "args",
    rename_all = "snake_case",
    deny_unknown_fields
)]
enum Request {
    #[serde(rename = "web_cache_read")]
    Read { url: String },
    #[serde(rename = "web_cache_delete")]
    Delete { url: String },
    #[serde(rename = "web_search_diagnose")]
    Diagnose {
        #[serde(default = "public_query")]
        query: String,
    },
}

fn public_query() -> String {
    "public documentation".into()
}

fn hash(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

fn database_path(rt: &Runtime) -> Result<PathBuf> {
    let data = rt.config.data_dir.canonicalize()?;
    let scope = hash(rt.config.workspace.as_os_str().as_encoded_bytes());
    let path = data.join(format!("web-{scope}.sqlite3"));
    if let Ok(meta) = path.symlink_metadata() {
        ensure!(
            meta.is_file() && path.canonicalize()? == path,
            "웹 캐시 경로 변경"
        );
    }
    Ok(path)
}

enum Access {
    Read,
    Delete,
    Save,
}
fn database(rt: &Runtime, access: Access) -> Result<Connection> {
    let path = database_path(rt)?;
    let flags = match access {
        Access::Read => OpenFlags::SQLITE_OPEN_READ_ONLY,
        Access::Delete => OpenFlags::SQLITE_OPEN_READ_WRITE,
        Access::Save => OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
    };
    if !matches!(access, Access::Save) {
        ensure!(path.try_exists()?, "이 프로젝트에 저장한 원문이 없습니다");
    }
    let db = Connection::open_with_flags(path, flags | OpenFlags::SQLITE_OPEN_NOFOLLOW)?;
    db.busy_timeout(Duration::from_secs(2))?;
    db.pragma_update(None, "trusted_schema", false)?;
    if !matches!(access, Access::Read) {
        db.pragma_update(None, "secure_delete", true)?;
    }
    if matches!(access, Access::Save) {
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS pages (
            source TEXT PRIMARY KEY NOT NULL,
            retrieved_ms INTEGER NOT NULL,
            expires_ms INTEGER NOT NULL,
            checksum TEXT NOT NULL,
            body TEXT NOT NULL
        )",
        )?;
    }
    Ok(db)
}

fn valid_hash(v: &str) -> bool {
    v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit())
}

fn validate_document(body: &str) -> Result<(Value, String, i64)> {
    ensure!(body.len() <= MAX_PAGE, "저장할 원문이 너무 큽니다");
    let doc: Value = serde_json::from_str(body)?;
    ensure!(
        doc["source_type"] == "original"
            && doc["content"].is_string()
            && doc["sha256"].as_str().is_some_and(valid_hash),
        "저장할 공개 원문이 아닙니다"
    );
    let source = web::page_url(doc["source"].as_str().context("출처 URL 누락")?)?.to_string();
    let retrieved =
        DateTime::parse_from_rfc3339(doc["retrieved_at"].as_str().context("조회 시각 누락")?)?
            .timestamp_millis();
    Ok((doc, source, retrieved))
}

pub(crate) fn save(rt: &Runtime, output: &str) -> Result<()> {
    if !rt.config.web || rt.config.web_cache_days == 0 {
        return Ok(());
    }
    let doc: Value = serde_json::from_str(output)?;
    // Search URLs embed queries. Do not retain them in a page cache.
    if doc["source_type"] != "original"
        || doc["content"].as_str().is_some_and(agent_core::sensitive)
    {
        return Ok(());
    }
    let (_, url, at) = validate_document(output)?;
    let expires = at + i64::from(rt.config.web_cache_days) * DAY_MS;
    let now = Utc::now().timestamp_millis();
    ensure!(at <= now && now < expires, "잘못된 캐시 조회 시각");
    let mut db = database(rt, Access::Save)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute(
        "DELETE FROM pages WHERE expires_ms<=?1 OR retrieved_ms<=?2",
        params![now, now - i64::from(rt.config.web_cache_days) * DAY_MS],
    )?;
    let (pages, bytes): (i64, i64) = tx.query_row(
        "SELECT COUNT(*),COALESCE(SUM(length(CAST(body AS BLOB))),0) FROM pages WHERE source<>?1",
        [&url],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    ensure!(
        pages < MAX_PAGES && bytes + output.len() as i64 <= MAX_BYTES,
        "웹 캐시 한도 초과. 불필요한 저장본을 삭제하세요."
    );
    tx.execute("INSERT INTO pages (source,retrieved_ms,expires_ms,checksum,body)
        VALUES (?1,?2,?3,?4,?5) ON CONFLICT(source) DO UPDATE SET
        retrieved_ms=excluded.retrieved_ms,expires_ms=excluded.expires_ms,
        checksum=excluded.checksum,body=excluded.body WHERE excluded.retrieved_ms>=pages.retrieved_ms",
        params![url,at,expires,hash(output.as_bytes()),output])?;
    tx.commit()?;
    Ok(())
}

struct Page {
    url: String,
    retrieved: i64,
    expires: i64,
    checksum: String,
    body: String,
}

fn lookup(db: &Connection, raw: &str) -> Result<Page> {
    let url = web::page_url(raw)?.to_string();
    db.query_row(
        "SELECT source,retrieved_ms,expires_ms,checksum,body FROM pages
        WHERE source=?1 AND length(CAST(body AS BLOB))<=?2",
        params![url, MAX_PAGE],
        |r| {
            Ok(Page {
                url: r.get(0)?,
                retrieved: r.get(1)?,
                expires: r.get(2)?,
                checksum: r.get(3)?,
                body: r.get(4)?,
            })
        },
    )
    .optional()?
    .context("저장한 원문이 없습니다")
}

impl Page {
    fn proof(&self) -> Value {
        json!({"url":self.url,"retrieved_ms":self.retrieved,"expires_ms":self.expires,
            "checksum":self.checksum,"observed":hash(self.body.as_bytes())})
    }
    fn snapshot(&self, rt: &Runtime, now: i64) -> Result<ToolResult> {
        ensure!(
            hash(self.body.as_bytes()) == self.checksum,
            "캐시 본문 손상"
        );
        let (mut doc, source, at) = validate_document(&self.body)?;
        ensure!(
            source == self.url && at == self.retrieved && at <= now,
            "캐시 출처 불일치"
        );
        let expires = match rt.config.web_cache_days {
            0 => self.expires,
            days => self.expires.min(at + i64::from(days) * DAY_MS),
        };
        ensure!(
            expires > now,
            "캐시 보존 기한이 지났습니다. 원문을 새로 검토하세요."
        );
        doc["cached"] = json!(true);
        doc["expires_at"] = json!(
            DateTime::<Utc>::from_timestamp_millis(expires)
                .context("캐시 기한 오류")?
                .to_rfc3339()
        );
        doc["freshness"] = json!("저장 당시 자료입니다. 현재 상태는 확인하지 않았습니다.");
        Ok(ToolResult {
            truncated: doc["truncated"].as_bool().unwrap_or(true),
            ..ToolResult::ok(doc.to_string())
        })
    }
}

fn parse(call: &ToolCall) -> Result<Request> {
    ensure!(call.args.is_object(), "도구 인자는 객체여야 합니다");
    Ok(serde_json::from_value(serde_json::to_value(call)?)?)
}

pub(crate) fn prepare(rt: &Runtime, call: &ToolCall) -> Result<Prepared> {
    let (preview, state) = match parse(call)? {
        Request::Diagnose { query } => {
            let (url, proof) = web::reviewed_destination(&rt.config, true, &query)?;
            (
                format!(
                    "등록한 검색 서버 진단\n목적지 {url}\n검색어 {query}\n검색 서버가 이 질의를 외부 검색 엔진에 전달할 수 있습니다. 응답 형식과 유효 결과 수만 확인하며 원문을 열지 않습니다."
                ),
                proof,
            )
        }
        Request::Read { url } | Request::Delete { url } => {
            let page = lookup(&database(rt, Access::Read)?, &url)?;
            let action = if call.name == "web_cache_read" {
                "저장본 조회"
            } else {
                "저장본 영구 삭제"
            };
            (
                format!(
                    "{action} · 외부 전송 없음\n{}\n저장 시각 {} · SHA-256 {}",
                    page.url,
                    DateTime::<Utc>::from_timestamp_millis(page.retrieved)
                        .context("잘못된 시각")?,
                    page.checksum
                ),
                page.proof(),
            )
        }
    };
    Ok(Prepared {
        call: call.clone(),
        preview,
        state: json!({"action":call.name,"scope":hash(rt.config.workspace.as_os_str().as_encoded_bytes()),"proof":state}),
    })
}

pub(crate) async fn execute(
    rt: &Runtime,
    p: Prepared,
    cancel: CancellationToken,
) -> Result<ToolResult> {
    ensure!(!cancel.is_cancelled(), "취소됨");
    ensure!(
        prepare(rt, &p.call)?.state == p.state,
        "승인 후 대상 변경. 다시 검토하세요."
    );
    match parse(&p.call)? {
        Request::Diagnose { query } => {
            let url = web::destination(&rt.config, true, &query)?;
            let raw = tokio::select! {
                biased;
                _=cancel.cancelled()=>anyhow::bail!("취소됨"),
                result=web::fetch(&rt.sources, url, web::Operation::Diagnose)=>result?,
            };
            let doc: Value = serde_json::from_str(&raw)?;
            let count = doc["content"]
                .as_array()
                .context("검색 응답 형식 확인 실패")?
                .len();
            Ok(ToolResult::ok(
                json!({"status":"valid_search_response","usable_previews":count,
                "checked_at":doc["retrieved_at"],"originals_fetched":0})
                .to_string(),
            ))
        }
        Request::Read { url } => {
            let page = lookup(&database(rt, Access::Read)?, &url)?;
            ensure!(page.proof() == p.state["proof"], "캐시 변경");
            page.snapshot(rt, Utc::now().timestamp_millis())
        }
        Request::Delete { url } => {
            let mut db = database(rt, Access::Delete)?;
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let page = lookup(&tx, &url)?;
            ensure!(
                page.proof() == p.state["proof"] && !cancel.is_cancelled(),
                "캐시 변경 또는 취소"
            );
            ensure!(
                tx.execute("DELETE FROM pages WHERE source=?1", [&page.url])? == 1,
                "저장본 삭제 실패"
            );
            tx.commit()?;
            Ok(ToolResult::ok(
                "웹 캐시의 원문 저장본을 삭제했습니다. 기존 세션의 이벤트는 유지됩니다.",
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;
    use std::fs;
    const URL: &str = "https://docs.example.org/spec";
    fn open(temp: &tempfile::TempDir, project: &str, web: bool, days: u16) -> Result<Runtime> {
        let workspace = temp.path().join(project);
        fs::create_dir_all(&workspace)?;
        Runtime::open(Config {
            workspace,
            data_dir: temp.path().join("db"),
            web,
            web_cache_days: days,
            search_endpoint: Some("https://search.example.org/search".into()),
            ..Default::default()
        })
    }
    fn call(name: &str, args: Value) -> ToolCall {
        ToolCall {
            name: name.into(),
            args,
        }
    }
    fn page(body: &str, time: DateTime<Utc>) -> String {
        json!({"source":URL,"retrieved_at":time.to_rfc3339(),"source_type":"original","truncated":false,
            "sha256":hash(body.as_bytes()),"content":body}).to_string()
    }

    #[tokio::test]
    async fn cached_snapshots_are_opt_in_scope_bound_expiring_and_deletable_offline() -> Result<()>
    {
        let temp = tempfile::tempdir()?;
        let online = open(&temp, "one", true, 2)?;
        let offline = open(&temp, "one", false, 0)?;
        let other = open(&temp, "two", true, 2)?;
        let now = Utc::now() - chrono::TimeDelta::hours(1);
        let original = page("original", now);
        let read = call("web_cache_read", json!({"url":URL}));
        let delete = call("web_cache_delete", json!({"url":URL}));
        save(&open(&temp, "one", true, 0)?, &original)?;
        save(&offline, &original)?;
        save(&online, &page("Authorization: Bearer example", now))?;
        save(
            &online,
            &json!({"source_type":"search_preview","content":[]}).to_string(),
        )?;
        assert!(!database_path(&online)?.exists());
        save(&online, &original)?;
        assert!(prepare(&other, &read).is_err());
        let item = lookup(&database(&offline, Access::Read)?, URL)?;
        assert!(
            item.snapshot(&offline, now.timestamp_millis() + 2 * DAY_MS)
                .is_err()
        );
        let output = execute(
            &offline,
            prepare(&offline, &read)?,
            CancellationToken::new(),
        )
        .await?;
        let doc: Value = serde_json::from_str(&output.output)?;
        assert_eq!(doc["cached"], true);
        assert_eq!(doc["retrieved_at"], now.to_rfc3339());
        assert_eq!(doc["content"], "original");
        let old = prepare(&offline, &delete)?;
        save(&online, &page("new", now + chrono::TimeDelta::minutes(5)))?;
        assert!(
            execute(&offline, old, CancellationToken::new())
                .await
                .is_err()
        );
        let stop = CancellationToken::new();
        stop.cancel();
        assert!(
            execute(&offline, prepare(&offline, &delete)?, stop)
                .await
                .is_err()
        );
        database(&offline, Access::Delete)?.execute("UPDATE pages SET body='tampered'", [])?;
        assert!(
            execute(
                &offline,
                prepare(&offline, &read)?,
                CancellationToken::new()
            )
            .await
            .is_err()
        );
        execute(
            &offline,
            prepare(&offline, &delete)?,
            CancellationToken::new(),
        )
        .await?;
        assert!(prepare(&offline, &read).is_err());
        Ok(())
    }

    #[tokio::test]
    async fn registered_endpoint_diagnostics_stop_before_dns_on_denial_or_change() -> Result<()> {
        web::transport::reset();
        let temp = tempfile::tempdir()?;
        let online = open(&temp, "probe", true, 0)?;
        let offline = open(&temp, "probe", false, 0)?;
        let diagnostic = call("web_search_diagnose", json!({}));
        assert!(prepare(&offline, &diagnostic).is_err());
        for args in [
            json!({"query":"api_key=bad"}),
            json!({"query":"probe logs"}),
            json!({"url":"https://other.example.org"}),
        ] {
            assert!(prepare(&online, &call("web_search_diagnose", args)).is_err());
        }
        let proposal = prepare(&online, &diagnostic)?;
        assert!(
            proposal.preview.contains("search.example.org")
                && proposal.preview.contains("public documentation")
        );
        let stop = CancellationToken::new();
        stop.cancel();
        assert!(execute(&online, proposal.clone(), stop).await.is_err());
        let mut other = online.clone();
        other.config.search_endpoint = Some("https://other.example.org/search".into());
        assert!(
            execute(&other, proposal.clone(), CancellationToken::new())
                .await
                .is_err()
        );
        let mut changed = proposal;
        changed.call.args = json!({"query":"other product"});
        assert!(
            execute(&online, changed, CancellationToken::new())
                .await
                .is_err()
        );
        web::transport::assert_counts(0, 0);
        Ok(())
    }
}
