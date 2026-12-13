//! User-approved facts are isolated by canonical project and never grant permissions.
//! Summaries are derived on demand, so a fork or deletion needs no second index.
use crate::Runtime;
use agent_core::{Prepared, Risk, ToolCall, ToolResult, ToolSpec};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

#[cfg(test)]
mod ranking;
mod summary;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Fact {
    key: String,
    text: String,
    source: String,
    #[serde(default)]
    path: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Key {
    key: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Query {
    query: String,
}
pub fn specs() -> Vec<ToolSpec> {
    [
        ("remember",r#"프로젝트 결정 저장·정정 {"key":"결정 이름","text":"결정","source":"근거","path":"선택적 상대 경로"}"#,Risk::Write),
        ("forget",r#"결정 철회 {"key":"결정 이름"}"#,Risk::Write),
        ("recall",r#"프로젝트 기억 검색 {"query":"키워드"}"#,Risk::Read),
    ].into_iter().map(|(name,description,risk)|ToolSpec{name:name.into(),description:description.into(),risk}).collect()
}

fn db(rt: &Runtime) -> Result<Connection> {
    let conn = Connection::open(rt.config.data_dir.join("memory.sqlite3"))?;
    conn.execute_batch("PRAGMA secure_delete=ON; CREATE TABLE IF NOT EXISTS facts(project TEXT NOT NULL,key TEXT NOT NULL,body TEXT NOT NULL,updated INTEGER NOT NULL, PRIMARY KEY(project,key));")?;
    Ok(conn)
}
fn scope(rt: &Runtime) -> String {
    format!(
        "{:x}",
        Sha256::digest(rt.config.workspace.to_string_lossy().as_bytes())
    )
}
fn source_hash(rt: &Runtime, path: Option<&str>) -> Result<Option<String>> {
    path.map(|p| {
        Ok(format!(
            "{:x}",
            Sha256::digest(rt.local.read_attachment(p, 1024 * 1024)?)
        ))
    })
    .transpose()
}
fn snapshot(rt: &Runtime, call: &ToolCall) -> Result<Value> {
    // The same key (or empty slot) can exist in multiple workspaces. Bind
    // approval to the exact operation, project and data home, including reads.
    let binding = format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&(
            &rt.config.workspace,
            rt.config.data_dir.canonicalize()?,
            call,
        ))?)
    );
    let (key, hash) = match call.name.as_str() {
        "remember" => {
            let fact: Fact = serde_json::from_value(call.args.clone())?;
            ensure!(
                !fact.text.trim().is_empty()
                    && !fact.source.trim().is_empty()
                    && fact.text.len() <= 4096
                    && fact.source.len() <= 512
                    && !agent_core::sensitive(&call.args.to_string()),
                "기억에 인증값을 넣지 말고 근거와 내용을 확인하세요"
            );
            (fact.key, source_hash(rt, fact.path.as_deref())?)
        }
        "forget" => (serde_json::from_value::<Key>(call.args.clone())?.key, None),
        "recall" => {
            let query: Query = serde_json::from_value(call.args.clone())?;
            ensure!(
                !query.query.trim().is_empty() && query.query.len() <= 256,
                "검색어 확인"
            );
            return Ok(json!({"binding":binding}));
        }
        _ => anyhow::bail!("알 수 없는 기억 작업"),
    };
    ensure!(!key.trim().is_empty() && key.len() <= 160, "결정 이름 확인");
    let path = rt.config.data_dir.join("memory.sqlite3");
    let old: Option<String> = if path.try_exists()? {
        db(rt)?
            .query_row(
                "SELECT body FROM facts WHERE project=?1 AND key=?2",
                params![scope(rt), key],
                |r| r.get(0),
            )
            .optional()?
    } else {
        None
    };
    if call.name == "forget" {
        ensure!(old.is_some(), "기억 없음");
    }
    Ok(json!({"key":key,"old":old,"hash":hash,"binding":binding}))
}
pub fn prepare(rt: &Runtime, call: &ToolCall) -> Result<Prepared> {
    let state = snapshot(rt, call)?;
    let preview = format!(
        "프로젝트 결정 · {} · {}\n기존 {}\n요청 {}\n개인 메모와 체크포인트는 유지됩니다.",
        rt.config.workspace.display(),
        call.name,
        state["old"],
        call.args
    );
    Ok(Prepared {
        call: call.clone(),
        state,
        preview,
    })
}
// Strip only unambiguous editor decorations. Neither the raw term nor its
// normalized form is ever used to open a file.
fn search_term(raw: &str) -> &str {
    let term = raw
        .strip_prefix('`')
        .and_then(|s| s.strip_suffix('`'))
        .filter(|s| !s.is_empty())
        .unwrap_or(raw);
    if let Some(symbol) = term.strip_suffix("()")
        && !symbol.is_empty()
        && symbol.chars().all(|c| c.is_alphanumeric() || c == '_')
    {
        return symbol;
    }
    let position =
        |n: &str| n.bytes().all(|b| b.is_ascii_digit()) && n.parse::<u32>().is_ok_and(|v| v > 0);
    let source = |s: &str| {
        s.rsplit('/').next().is_some_and(|name| {
            !name.contains(':')
                && name.rsplit_once('.').is_some_and(|(stem, ext)| {
                    !stem.is_empty() && !ext.is_empty() && ext.chars().all(char::is_alphanumeric)
                })
        })
    };
    if let Some((path, line)) = term.rsplit_once("#l")
        && source(path)
        && position(line)
    {
        return path;
    }
    if let Some((base, n)) = term.rsplit_once(':')
        && position(n)
    {
        if source(base) {
            return base;
        }
        if let Some((path, line)) = base.rsplit_once(':')
            && source(path)
            && position(line)
        {
            return path;
        }
    }
    term
}

struct Search<'a> {
    raw: &'a str,
    terms: std::collections::BTreeSet<&'a str>,
}
impl<'a> Search<'a> {
    fn new(raw: &'a str) -> Self {
        Self {
            raw,
            terms: raw.split_whitespace().map(search_term).collect(),
        }
    }
}

// Rank only user-provided text. The JSON keys, content digest and database
// metadata aren't search terms. The SQL order resolves ties by recency.
fn relevance(item: &Value, query: &Search<'_>) -> Option<(usize, String)> {
    let field = |name: &str| {
        item[name]
            .as_str()
            .unwrap_or("")
            .to_lowercase()
            .replace('\\', "/")
    };
    let (key, path, source, text) = (field("key"), field("path"), field("source"), field("text"));
    let file = path.rsplit('/').next().unwrap_or("");
    let mut score = 0;
    let mut matches = 0;
    let mut labels = std::collections::BTreeSet::new();
    for &word in &query.terms {
        let (points, label) = if word == path
            || word == file
            || (!path.is_empty() && word.strip_suffix(&path).is_some_and(|s| s.ends_with('/')))
        {
            (12, "경로")
        } else if word == key {
            (10, "이름")
        } else if [key.as_str(), text.as_str(), source.as_str()]
            .iter()
            .any(|s| {
                s.split(|c: char| !(c.is_alphanumeric() || c == '_'))
                    .any(|t| t == word)
            })
        {
            (7, "심볼·단어")
        } else if path.contains(word) {
            (5, "부분 경로")
        } else if [key.as_str(), text.as_str(), source.as_str()]
            .iter()
            .any(|s| s.contains(word))
        {
            (2, "본문")
        } else {
            continue;
        };
        matches += 1;
        labels.insert(label);
        score += points;
    }
    if matches == 0 {
        return None;
    }
    let reason = labels.into_iter().collect::<Vec<_>>().join(", ");
    Some((
        matches * 100 + score + usize::from(key == query.raw) * 10,
        format!("프로젝트 일치 · {reason} {matches}개 일치 · 동점은 최신순"),
    ))
}

pub fn execute(rt: &Runtime, p: Prepared, cancel: CancellationToken) -> Result<ToolResult> {
    ensure!(!cancel.is_cancelled(), "취소됨");
    let call = p.call;
    ensure!(
        p.state == snapshot(rt, &call)?,
        "검토 후 프로젝트, 요청, 기억 또는 원본이 바뀌었습니다"
    );
    let project = scope(rt);
    let mut conn = db(rt)?;
    if call.name == "recall" {
        let query = call.args["query"]
            .as_str()
            .context("검색어 누락")?
            .trim()
            .to_lowercase()
            .replace('\\', "/");
        let query = Search::new(&query);
        let mut q = conn
            .prepare("SELECT body,updated FROM facts WHERE project=?1 ORDER BY updated DESC,key")?;
        let mut hits = Vec::new();
        for row in q.query_map([&project], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })? {
            let (body, updated) = row?;
            let mut item: Value = serde_json::from_str(&body)?;
            ensure!(!cancel.is_cancelled(), "검색 중단");
            let Some((score, reason)) = relevance(&item, &query) else {
                continue;
            };
            item["updated_ms"] = updated.into();
            item["reason"] = json!(reason);
            item["project"] = json!(project);
            let at = hits.partition_point(|(old, _)| *old >= score);
            if at < 8 {
                hits.insert(at, (score, item));
                hits.truncate(8);
            }
        }
        for (_, item) in &mut hits {
            ensure!(!cancel.is_cancelled(), "검색 중단");
            if let Some(path) = item["path"].as_str() {
                item["historical"] = json!(
                    source_hash(rt, Some(path)).ok().flatten().as_deref()
                        != item["sha256"].as_str()
                );
            }
        }
        return Ok(ToolResult::ok(serde_json::to_string(
            &hits.into_iter().take(8).map(|(_, v)| v).collect::<Vec<_>>(),
        )?));
    }
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let key = p.state["key"].as_str().context("기억 이름 누락")?;
    let old: Option<String> = tx
        .query_row(
            "SELECT body FROM facts WHERE project=?1 AND key=?2",
            params![project, key],
            |r| r.get(0),
        )
        .optional()?;
    ensure!(
        json!(old) == p.state["old"] && !cancel.is_cancelled(),
        "기억이 변경되었거나 중단되었습니다"
    );
    if call.name == "forget" {
        tx.execute(
            "DELETE FROM facts WHERE project=?1 AND key=?2",
            params![project, key],
        )?;
    } else {
        let mut item = call.args;
        item["sha256"] = p.state["hash"].clone();
        tx.execute(
            "INSERT OR REPLACE INTO facts VALUES(?1,?2,?3,?4)",
            params![
                project,
                key,
                item.to_string(),
                chrono::Utc::now().timestamp_millis()
            ],
        )?;
    }
    tx.commit()?;
    Ok(ToolResult::ok(if call.name == "forget" {
        "기억 철회됨"
    } else {
        "프로젝트 결정 저장됨"
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_core::EventData;
    #[test]
    fn rank_paths_and_whole_symbols_without_metadata() {
        let relevance = |item, term| super::relevance(item, &Search::new(term));
        let module = json!({"key":"범위","path":"src/code.rs","text":"crate::parse_value()","sha256":"secret_digest"});
        let other = json!({"key":"이전","text":"code.rs parse_value_more"});
        for term in ["code.rs", "parse_value"] {
            assert!(relevance(&module, term).unwrap().0 > relevance(&other, term).unwrap().0);
        }
        assert!(relevance(&module, "secret_digest sha256 key text").is_none());
        assert!(relevance(&module, "src/code.rs parse_value").unwrap().0 > 200);
    }
    #[test]
    fn editor_locations_and_calls_are_canonical_but_other_keys_are_literal() {
        let item = json!({"key":"작업:17","path":"src/code.rs","text":"parse_value"});
        let rank = |term| relevance(&item, &Search::new(term));
        let simple = rank("src/code.rs parse_value").unwrap();
        for query in [
            "`src/code.rs:4:10` `parse_value()`",
            "d:/example/src/code.rs:10 parse_value()",
            "src/code.rs#l14 parse_value() parse_value",
        ] {
            assert_eq!(rank(query).unwrap(), simple);
        }
        for literal in [
            "작업:17",
            "schema:1",
            "x.rs:0",
            "a.rs:2:3:4",
            "x.rs:2:x",
            "()",
            "``",
            "name(2)",
        ] {
            assert_eq!(search_term(literal), literal);
        }
        assert!(rank("작업:17").unwrap().1.contains("이름"));
        assert!(rank("othersrc/code.rs:1").is_none());
    }
    #[test]
    fn fork_summaries_stop_at_the_last_complete_turn_and_vanish_on_delete() -> Result<()> {
        use agent_core::{Mode, SessionStore, Status};
        let tmp = tempfile::tempdir()?;
        std::fs::create_dir(tmp.path().join("project"))?;
        let rt = Runtime::open(crate::Config {
            workspace: tmp.path().join("project"),
            data_dir: tmp.path().join("data"),
            ..Default::default()
        })?;
        let session = agent_core::id();
        {
            let _lease = rt.store.acquire(&session, &rt.config.workspace)?;
            for prompt in ["first", "later"] {
                rt.store.append(
                    &session,
                    prompt,
                    EventData::TurnStarted {
                        contract: None,
                        prompt: prompt.into(),
                        mode: Mode::Chat,
                    },
                )?;
                rt.store.append(
                    &session,
                    prompt,
                    EventData::TurnEnded {
                        outcome: None,
                        status: Status::Success,
                        message: "ok".into(),
                    },
                )?;
            }
        }
        let fork = rt.fork(&session, Some(3))?;
        assert_eq!(rt.summarize(&session, None)?.len(), 2);
        rt.delete(&session)?;
        assert!(rt.summarize(&session, None).is_err());
        let remaining = rt.summarize(&fork, None)?;
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0]["goal"], "first");
        assert_eq!(remaining[0]["source"][0], fork);
        rt.delete(&fork)?;
        assert!(rt.summarize(&fork, None).is_err());
        assert!(rt.sessions()?.is_empty());
        Ok(())
    }
    #[test]
    fn approval_is_bound_to_the_reviewed_project_home_and_operation() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let open = |project: &str, home: &str| -> Result<Runtime> {
            let workspace = temp.path().join(project);
            std::fs::create_dir_all(&workspace)?;
            Runtime::open(crate::Config {
                workspace,
                data_dir: temp.path().join(home),
                ..Default::default()
            })
        };
        let a = open("one", "data")?;
        let b = open("two", "data")?;
        let other_home = open("one", "other")?;
        let save = ToolCall {
            name: "remember".into(),
            args: json!({"key":"layout","text":"grid","source":"decision"}),
        };
        let lookup = ToolCall {
            name: "recall".into(),
            args: json!({"query":"layout"}),
        };
        let run = |rt: &Runtime, p| execute(rt, p, CancellationToken::new());
        for call in [&save, &lookup] {
            let reviewed = prepare(&a, call)?;
            assert!(run(&b, reviewed.clone()).is_err());
            assert!(run(&other_home, reviewed).is_err());
        }
        let mut changed = prepare(&a, &save)?;
        changed.call.args["text"] = json!("table");
        assert!(run(&a, changed).is_err());
        let mut changed_query = prepare(&a, &lookup)?;
        changed_query.call.args["query"] = json!("other");
        assert!(run(&a, changed_query).is_err());
        for rt in [&a, &b] {
            assert_eq!(run(rt, prepare(rt, &lookup)?)?.output, "[]");
            run(rt, prepare(rt, &save)?)?;
        }
        // Both projects now have an identical old value. A different project
        // must not consume a delete reviewed in the first project.
        let forget = ToolCall {
            name: "forget".into(),
            args: json!({"key":"layout"}),
        };
        let removal = prepare(&a, &forget)?;
        assert!(run(&b, removal.clone()).is_err());
        let mut substituted = prepare(&a, &save)?;
        substituted.call = forget;
        assert!(run(&a, substituted).is_err());
        run(&a, removal)?;
        assert_eq!(run(&a, prepare(&a, &lookup)?)?.output, "[]");
        assert!(run(&b, prepare(&b, &lookup)?)?.output.contains("grid"));
        Ok(())
    }

    #[test]
    fn project_correction_and_removal() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let open = |name: &str| -> Result<Runtime> {
            let workspace = temp.path().join(name);
            std::fs::create_dir_all(&workspace)?;
            Runtime::open(crate::Config {
                workspace,
                data_dir: temp.path().join("data"),
                ..Default::default()
            })
        };
        let a = open("a")?;
        let b = open("b")?;
        let run = |rt: &Runtime, name: &str, args: Value| -> Result<String> {
            let call = ToolCall {
                name: name.into(),
                args,
            };
            Ok(execute(rt, prepare(rt, &call)?, CancellationToken::new())?.output)
        };
        for (rt, text) in [(&a, "first"), (&b, "separate"), (&a, "latest")] {
            run(
                rt,
                "remember",
                json!({"key":"key","source":"사용자 결정","text":text}),
            )?;
        }
        let q = json!({"query":"key"});
        let hit = run(&a, "recall", q.clone())?;
        assert!(hit.contains("latest") && !hit.contains("first") && !hit.contains("separate"));
        run(&a, "forget", json!({"key":"key"}))?;
        assert_eq!(run(&a, "recall", q.clone())?, "[]");
        assert!(run(&b, "recall", q)?.contains("separate"));
        Ok(())
    }
}
