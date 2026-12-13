//! Local drafts and the delivery journal. No production transport is registered.
use crate::Runtime;
use agent_core::{Prepared, Risk, ToolCall, ToolExecutor, ToolResult, ToolSpec};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Draft {
    Email {
        to: Vec<String>,
        #[serde(default)]
        cc: Vec<String>,
        subject: String,
        body: String,
        #[serde(default)]
        attachments: Vec<String>,
    },
    Event {
        account: String,
        attendees: Vec<String>,
        title: String,
        start: String,
        end: String,
        timezone: String,
        repeat: Option<String>,
    },
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Action {
    id: String,
    status: String,
    draft: Option<Value>,
}
pub fn specs() -> Vec<ToolSpec> {
    [
      ("save_draft",r#"로컬 초안 작성 및 전이 {"id":"회의","status":"editing|review|confirmed|discarded","draft":{"kind":"email","to":["demo@example.org"],"subject":"제목","body":"내용"}}"#,Risk::Write),
      ("list_drafts","프로젝트의 초안 검토 {}",Risk::Read),
      ("simulate_delivery",r#"모의 공급자에 확정 초안 반영 및 중복 대조. 로컬 원장만 기록하며 실제 메일·일정은 전송하지 않음 {"id":"회의"}"#,Risk::Write),
      ("export_draft",r#"확정 초안을 새 로컬 파일로 저장. 메일은 .md, 일정은 .ics {"id":"회의","path":"meeting.ics"}"#,Risk::Write),
    ].into_iter().map(|(name,description,risk)|ToolSpec{name:name.into(),description:description.into(),risk}).collect()
}

fn hash(s: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(s))
}
fn scope(rt: &Runtime) -> String {
    hash(rt.config.workspace.to_string_lossy().as_bytes())
}
fn db(rt: &Runtime) -> Result<Connection> {
    let db = Connection::open(rt.config.data_dir.join("drafts.sqlite3"))?;
    db.execute_batch("PRAGMA secure_delete=ON;
      CREATE TABLE IF NOT EXISTS drafts(project TEXT,id TEXT,body TEXT NOT NULL,identity TEXT, PRIMARY KEY(project,id), UNIQUE(project,identity));
      CREATE TABLE IF NOT EXISTS delivery(request TEXT PRIMARY KEY,state TEXT NOT NULL);
      CREATE TABLE IF NOT EXISTS mock_receipts(request TEXT PRIMARY KEY);
      CREATE TABLE IF NOT EXISTS mock_aliases(canonical TEXT NOT NULL,legacy TEXT NOT NULL,
        PRIMARY KEY(canonical,legacy));")?;
    Ok(db)
}

// The old standalone CLI sorted JSON keys while the desktop preserved
// insertion order. Keep the old CLI digest as the canonical key. Never
// change array order or the exact bytes used to check an approved revision.
fn delivery_payload(project: &str, draft: &Value) -> (Value, String) {
    let mut payload = json!({"provider":"local-mock","project":project,"status":"confirmed",
        "draft":draft["draft"],"files":draft["files"]});
    let legacy = hash(payload.to_string());
    payload.sort_all_objects();
    (payload, legacy)
}

// Preserve the original journal keys for delayed receipts. Remember their
// relation before an edit can remove the last copy of the old JSON order.
fn remember_legacy(conn: &Connection, canonical: &str, legacy: &str) -> Result<()> {
    if legacy != canonical {
        conn.execute(
            "INSERT OR IGNORE INTO mock_aliases(canonical,legacy)
             SELECT ?1,?2 WHERE EXISTS(SELECT 1 FROM delivery WHERE request=?2)
                             OR EXISTS(SELECT 1 FROM mock_receipts WHERE request=?2)",
            params![canonical, legacy],
        )?;
    }
    Ok(())
}
fn validate(rt: &Runtime, value: &Value) -> Result<(Value, Option<String>)> {
    ensure!(
        !agent_core::sensitive(&value.to_string()),
        "초안의 인증 정보를 제거하세요"
    );
    let addresses = |list: &[String]| -> Result<()> {
        let mut unique = std::collections::HashSet::new();
        for s in list {
            let (local, domain) = s.split_once('@').context("모호한 수신인")?;
            ensure!(
                !local.is_empty()
                    && domain.contains('.')
                    && !domain.contains('@')
                    && !s.contains([',', ';', '<', '>'])
                    && !s.chars().any(|c| c.is_whitespace() || c.is_control())
                    && unique.insert(s.to_lowercase()),
                "중복 또는 잘못된 수신인"
            );
        }
        Ok(())
    };
    let mut files = json!({});
    let key = match serde_json::from_value(value.clone())? {
        Draft::Email {
            mut to,
            cc,
            subject,
            body,
            attachments,
        } => {
            ensure!(
                !to.is_empty()
                    && !subject.trim().is_empty()
                    && !subject.contains(['\n', '\r'])
                    && !body.trim().is_empty()
                    && attachments.len() <= 8,
                "받는 사람·제목·본문·첨부 확인"
            );
            to.extend(cc);
            addresses(&to)?;
            for path in attachments {
                let bytes = rt.local.read_attachment(&path, 8 * 1024 * 1024)?;
                files[path] = json!(hash(bytes));
            }
            None
        }
        Draft::Event {
            account,
            attendees,
            title,
            start,
            end,
            timezone,
            repeat,
        } => {
            addresses(&attendees)?;
            let a = chrono::DateTime::parse_from_rfc3339(&start)?;
            let b = chrono::DateTime::parse_from_rfc3339(&end)?;
            ensure!(
                a < b
                    && !title.trim().is_empty()
                    && !account.trim().is_empty()
                    && !timezone.trim().is_empty()
                    && repeat
                        .as_deref()
                        .is_none_or(|s| matches!(s, "daily" | "weekly" | "monthly")),
                "일정 시간·반복·계정 확인"
            );
            Some(hash(serde_json::to_vec(&(
                account,
                title,
                a.to_utc(),
                b.to_utc(),
            ))?))
        }
    };
    Ok((files, key))
}
pub fn prepare(rt: &Runtime, call: &ToolCall) -> Result<Prepared> {
    if call.name == "simulate_delivery" {
        let id = call.args["id"].as_str().context("초안 ID")?;
        ensure!(call.args == json!({"id":id}), "초안 ID만 지정하세요");
        let project = scope(rt);
        let raw: String = db(rt)?.query_row(
            "SELECT body FROM drafts WHERE project=?1 AND id=?2",
            params![project, id],
            |r| r.get(0),
        )?;
        let mut draft: Value = serde_json::from_str(&raw)?;
        ensure!(
            draft["status"] == "confirmed" && validate(rt, &draft["draft"])?.0 == draft["files"],
            "확정된 초안과 첨부를 재확인하세요"
        );
        // Exclude the draft name and transient confirmation timestamp from
        // idempotency. Still bind the entire version to the individual approval.
        let (payload, legacy) = delivery_payload(&project, &draft);
        let key = hash(payload.to_string());
        draft.sort_all_objects();
        return Ok(Prepared {
            call: call.clone(),
            preview: format!("모의 공급자 · 외부 전송 없음\n요청 {key}\n{draft}"),
            state: json!({"digest":key,"payload":payload,"revision":hash(raw),"legacy":legacy}),
        });
    }
    if call.name == "list_drafts" {
        ensure!(call.args == json!({}), "목록 인자 확인");
        return Ok(Prepared {
            call: call.clone(),
            state: Value::Null,
            preview: String::new(),
        });
    }
    let action: Action = serde_json::from_value(call.args.clone())?;
    ensure!(
        !action.id.trim().is_empty()
            && action.id.len() <= 120
            && !action.id.chars().any(char::is_control),
        "초안 이름 확인"
    );
    let old: Option<String> = if rt.config.data_dir.join("drafts.sqlite3").try_exists()? {
        db(rt)?
            .query_row(
                "SELECT body FROM drafts WHERE project=?1 AND id=?2",
                params![scope(rt), action.id],
                |r| r.get(0),
            )
            .optional()?
    } else {
        None
    };
    let current = old
        .as_deref()
        .map(serde_json::from_str::<Value>)
        .transpose()?
        .unwrap_or(Value::Null);
    ensure!(
        matches!(
            (current["status"].as_str(), action.status.as_str()),
            (_, "editing")
                | (Some("editing"), "review")
                | (Some("review"), "confirmed")
                | (Some(_), "discarded")
        ),
        "초안 상태 전이 확인"
    );
    ensure!(
        action.draft.is_none() || action.status == "editing",
        "내용을 바꾸면 작성 중 단계부터 다시 검토하세요"
    );
    let draft = action.draft.unwrap_or_else(|| current["draft"].clone());
    let (files, identity) = if action.status == "discarded" {
        (Value::Null, None)
    } else {
        validate(rt, &draft)?
    };
    if matches!(action.status.as_str(), "review" | "confirmed") {
        ensure!(
            current["files"] == files,
            "첨부가 바뀌었습니다. 다시 작성해 주세요"
        );
    }
    let next = json!({"draft":draft,"status":action.status,"files":files,"id":action.id});
    Ok(Prepared {
        call: call.clone(),
        preview: format!("로컬 초안 · 외부 전송 없음\n이전 {current}\n검토 {next}"),
        state: json!({"old":old,"next":next,"identity":identity}),
    })
}
pub fn execute(rt: &Runtime, p: Prepared, token: CancellationToken) -> Result<ToolResult> {
    ensure!(
        prepare(rt, &p.call)?.state == p.state && !token.is_cancelled(),
        "승인 후 변경 또는 취소"
    );
    let mut conn = db(rt)?;
    let project = scope(rt);
    if p.call.name == "simulate_delivery" {
        let key = p.state["digest"].as_str().context("요청 해시")?;
        remember_legacy(
            &conn,
            key,
            p.state["legacy"].as_str().context("이전 요청 해시")?,
        )?;
        match reconcile_mock(&conn, key)? {
            Delivery::Confirmed => {
                return Ok(ToolResult::ok(format!(
                    "모의 공급자 · 기존 요청 {key} · 로컬 반영 확인 · 추가 반영 없음"
                )));
            }
            Delivery::Unknown => {
                return Ok(ToolResult {
                    output: format!(
                        "모의 공급자 · 기존 요청 {key} · 결과 불명 · 원장과 영수증을 대조할 수 없어 다시 보내지 않았습니다."
                    ),
                    success: false,
                    ..Default::default()
                });
            }
            Delivery::New => {}
        }
        dispatch_once(
            &mut conn,
            &p.state["payload"],
            key,
            |tx| {
                // The draft may have been edited by another app between
                // preparing the preview and obtaining the writer lock.
                let raw: String = tx.query_row(
                    "SELECT body FROM drafts WHERE project=?1 AND id=?2",
                    params![project, p.call.args["id"].as_str().context("초안 ID")?],
                    |row| row.get(0),
                )?;
                let payload = &p.state["payload"];
                ensure!(
                    hash(raw) == p.state["revision"]
                        && validate(rt, &payload["draft"])?.0 == payload["files"]
                        && !token.is_cancelled(),
                    "초안 또는 첨부 검토 만료"
                );
                Ok(())
            },
            |conn| {
                ensure!(!token.is_cancelled(), "취소");
                conn.execute("INSERT INTO mock_receipts(request) VALUES(?1)", [key])?;
                Ok(())
            },
        )?;
        return Ok(ToolResult::ok(format!(
            "모의 공급자 · 요청 {key} · 로컬 반영 1건 · 외부 전송 없음"
        )));
    }
    if p.call.name == "list_drafts" {
        let mut q =
            conn.prepare("SELECT body FROM drafts WHERE project=?1 ORDER BY rowid DESC LIMIT 50")?;
        let rows = q
            .query_map([project], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        return Ok(ToolResult::ok(format!("[{}]", rows.join(","))));
    }
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let next = &p.state["next"];
    let id = next["id"].as_str().context("초안 ID")?;
    let old: Option<String> = tx
        .query_row(
            "SELECT body FROM drafts WHERE project=?1 AND id=?2",
            params![project, id],
            |r| r.get(0),
        )
        .optional()?;
    ensure!(
        json!(old) == p.state["old"] && !token.is_cancelled(),
        "초안 검토 만료"
    );
    if let Some(raw) = old {
        let prior: Value = serde_json::from_str(&raw)?;
        if prior["status"] == "confirmed" {
            let (payload, legacy) = delivery_payload(&project, &prior);
            remember_legacy(&tx, &hash(payload.to_string()), &legacy)?;
        }
    }
    if next["status"] == "discarded" {
        tx.execute(
            "DELETE FROM drafts WHERE project=?1 AND id=?2",
            params![project, id],
        )?;
    } else {
        let mut next = next.clone();
        // Each save invalidates older previews, including a round trip
        // through identical content in one second. This revision is not
        // part of the provider's content-based deduplication key.
        next["revision"] = json!(uuid::Uuid::new_v4());
        if next["status"] == "confirmed" {
            next["confirmed_at"] = json!(chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string());
        }
        tx.execute("INSERT INTO drafts VALUES(?1,?2,?3,?4) ON CONFLICT(project,id) DO UPDATE SET body=excluded.body,identity=excluded.identity",
          params![project,id,next.to_string(),p.state["identity"].as_str()]).context("같은 일정이 이미 있거나 저장 실패")?;
    }
    tx.commit()?;
    Ok(ToolResult::ok(format!(
        "로컬 초안 · {id} · {} · 미전송",
        next["status"]
    )))
}

fn calendar_text(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace("\r\n", "\n")
        .replace(['\r', '\n'], "\\n")
        .replace(',', "\\,")
        .replace(';', "\\;")
}

fn fold(line: &str) -> String {
    let mut out = String::new();
    let mut n = 0;
    for ch in line.chars() {
        if n + ch.len_utf8() > 75 {
            out.push_str("\r\n ");
            n = 1;
        }
        out.push(ch);
        n += ch.len_utf8();
    }
    out.push_str("\r\n");
    out
}

fn render(path: &str, snapshot: &Value) -> Result<String> {
    match serde_json::from_value(snapshot["draft"].clone())? {
        Draft::Email {
            to,
            cc,
            subject,
            body,
            attachments,
        } => {
            ensure!(path.ends_with(".md"), "메일은 .md로 저장하세요");
            let text = format!(
                "제목  {subject}\n받는 사람  {}\n참조  {}\n첨부 경로  {}\n\n{body}",
                to.join(", "),
                cc.join(", "),
                attachments.join(", ")
            );
            // Indent the entire message. Links, embedded images and HTML are text.
            Ok(format!(
                "# 메일 초안 · 미전송\n\n{}\n",
                text.lines()
                    .map(|s| format!("    {s}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            ))
        }
        Draft::Event {
            account,
            attendees,
            title,
            start,
            end,
            timezone,
            repeat,
        } => {
            ensure!(path.ends_with(".ics"), "일정은 .ics로 저장하세요");
            let start = chrono::DateTime::parse_from_rfc3339(&start)?;
            let end = chrono::DateTime::parse_from_rfc3339(&end)?;
            let offset = match timezone.as_str() {
                "Asia/Seoul" => "+09:00",
                "UTC" => "+00:00",
                t => t,
            };
            ensure!(
                start.offset().to_string() == offset && end.offset().to_string() == offset,
                "저장은 일치하는 고정 오프셋 또는 한국 시간만 지원합니다"
            );
            let stamp = |d: chrono::DateTime<chrono::FixedOffset>| {
                d.to_utc().format("%Y%m%dT%H%M%SZ").to_string()
            };
            let mut lines = vec![
                "BEGIN:VCALENDAR".into(),
                "VERSION:2.0".into(),
                "PRODID:-//DumbAgent//Local draft//KO".into(),
                "BEGIN:VEVENT".into(),
                format!("UID:{}@dumbagent.local", hash(snapshot.to_string())),
                format!(
                    "DTSTAMP:{}",
                    snapshot["confirmed_at"]
                        .as_str()
                        .context("기존 일정은 다시 확정한 뒤 저장하세요")?
                ),
                format!("DTSTART:{}", stamp(start)),
                format!("DTEND:{}", stamp(end)),
                format!("SUMMARY:{}", calendar_text(&title)),
                format!(
                    "DESCRIPTION:{}",
                    calendar_text(&format!(
                        "계정 {account}\n참석자 {}\n기준 {timezone}",
                        attendees.join(", ")
                    ))
                ),
            ];
            if let Some(rule) = repeat {
                // A monthly rule in UTC may fall on the preceding local day.
                ensure!(
                    rule != "monthly" || start.offset().local_minus_utc() == 0,
                    "월 반복은 UTC 일정만 내보낼 수 있습니다"
                );
                lines.push(format!("RRULE:FREQ={}", rule.to_uppercase()));
            }
            lines.extend(["END:VEVENT".into(), "END:VCALENDAR".into()]);
            Ok(lines.iter().map(|line| fold(line)).collect())
        }
    }
}

async fn export(rt: &Runtime, call: &ToolCall) -> Result<(Prepared, Value)> {
    let project = scope(rt);
    let id = call.args["id"].as_str().context("초안 ID")?;
    let path = call.args["path"].as_str().context("파일 경로")?;
    let raw: String = db(rt)?.query_row(
        "SELECT body FROM drafts WHERE project=?1 AND id=?2",
        params![project, id],
        |r| r.get(0),
    )?;
    let snapshot: Value = serde_json::from_str(&raw)?;
    ensure!(
        snapshot["status"] == "confirmed"
            && validate(rt, &snapshot["draft"])?.0 == snapshot["files"],
        "확정 상태와 첨부를 다시 검토하세요"
    );
    let content = render(path, &snapshot)?;
    let file = rt
        .local
        .prepare(&ToolCall {
            name: "create_file".into(),
            args: json!({"path":path,"content":content}),
        })
        .await?;
    let state =
        json!({"project":project,"snapshot":hash(raw),"file":file.state,"content":hash(content)});
    Ok((file, state))
}

pub async fn prepare_export(rt: &Runtime, call: &ToolCall) -> Result<Prepared> {
    let (file, state) = export(rt, call).await?;
    Ok(Prepared {
        call: call.clone(),
        preview: format!("로컬 내보내기 · 미전송\n{}", file.preview),
        state,
    })
}
pub async fn execute_export(
    rt: &Runtime,
    prepared: Prepared,
    cancel: CancellationToken,
) -> Result<ToolResult> {
    let (file, state) = export(rt, &prepared.call).await?;
    ensure!(
        state == prepared.state && !cancel.is_cancelled(),
        "검토 후 내용 변경 또는 취소"
    );
    rt.local.execute(file, cancel).await
}

// The approved digest binds account, recipients, body, attachment hashes and time.
// An interrupted provider call leaves an intent. Reconciliation must never resend it.
fn dispatch_once(
    conn: &mut Connection,
    payload: &Value,
    approved: &str,
    validate_revision: impl FnOnce(&Connection) -> Result<()>,
    provider: impl FnOnce(&Connection) -> Result<()>,
) -> Result<()> {
    let key = hash(payload.to_string());
    ensure!(
        key == approved && payload["status"] == "confirmed",
        "승인 없음"
    );
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    validate_revision(&tx)?;
    ensure!(
        tx.execute(
            "INSERT OR IGNORE INTO delivery(request,state)
             SELECT ?1,'unknown' WHERE NOT EXISTS(SELECT 1 FROM mock_receipts WHERE request=?1)
                               AND NOT EXISTS(SELECT 1 FROM mock_aliases WHERE canonical=?1)",
            [&key],
        )? == 1,
        "이미 접수됐거나 실행 의도 저장 실패. 재시도 전 대조하세요"
    );
    // Never hold a write transaction across the provider call. A crash
    // or a lost response must leave a durable, non-retryable intent.
    tx.commit()?;
    provider(conn)?;
    conn.execute("UPDATE delivery SET state='sent' WHERE request=?1", [&key])?;
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum Delivery {
    New,
    Unknown,
    Confirmed,
}

fn reconcile_mock(conn: &Connection, key: &str) -> Result<Delivery> {
    let mut q = conn.prepare("SELECT legacy FROM mock_aliases WHERE canonical=?1")?;
    let aliases = q
        .query_map([key], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut state = reconcile_key(conn, key)?;
    for alias in aliases {
        // Do not combine an intent for one key with another key's receipt.
        state = match (state, reconcile_key(conn, &alias)?) {
            (Delivery::Unknown, _) | (_, Delivery::Unknown | Delivery::New) => Delivery::Unknown,
            _ => Delivery::Confirmed,
        };
    }
    Ok(state)
}

fn reconcile_key(conn: &Connection, key: &str) -> Result<Delivery> {
    let (intent, receipt): (bool, bool) = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM delivery WHERE request=?1),
                EXISTS(SELECT 1 FROM mock_receipts WHERE request=?1)",
        [key],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    // Never infer delivery from a local intent alone. Either record also
    // prevents a fresh submission when the other is absent.
    if intent && receipt {
        conn.execute(
            "UPDATE delivery SET state='sent' WHERE request=?1 AND state='unknown'",
            [key],
        )?;
        Ok(Delivery::Confirmed)
    } else if intent || receipt {
        Ok(Delivery::Unknown)
    } else {
        Ok(Delivery::New)
    }
}

#[cfg(test)]
mod delivery_tests;

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn reviewed_drafts_and_lost_response() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let cfg = crate::Config {
            workspace: dir.path().join("project"),
            data_dir: dir.path().join("home"),
            ..Default::default()
        };
        std::fs::create_dir(&cfg.workspace)?;
        let rt = Runtime::open(cfg)?;
        let draft =
            json!({"kind":"email","to":["test@example.org"],"body":"meeting","subject":"next"});
        let proposal = |args| {
            prepare(
                &rt,
                &ToolCall {
                    name: "save_draft".into(),
                    args,
                },
            )
        };
        for args in [
            json!({"id":"test","draft":draft,"status":"editing"}),
            json!({"id":"test","status":"review"}),
            json!({"id":"test","status":"confirmed"}),
        ] {
            execute(&rt, proposal(args)?, CancellationToken::new())?;
        }
        assert!(proposal(json!({"id":"test","status":"confirmed","draft":draft})).is_err());
        let call = ToolCall {
            name: "export_draft".into(),
            args: json!({"id":"test","path":"draft.md"}),
        };
        let prepared = prepare_export(&rt, &call).await?;
        execute_export(&rt, prepared, CancellationToken::new()).await?;
        assert!(
            std::fs::read_to_string(rt.config.workspace.join("draft.md"))?
                .contains("test@example.org")
        );
        assert!(prepare_export(&rt, &call).await.is_err());
        let calendar = render(
            "한글.ics",
            &json!({"draft":{"kind":"event","account":"local","attendees":[],"title":"회의\r\nMETHOD:REQUEST","timezone":"Asia/Seoul","start":"2026-12-12T12:00:00+09:00","end":"2026-12-12T13:00:00+09:00"},"confirmed_at":"20261212T000000Z"}),
        )?;
        assert!(
            calendar.contains("DTSTART:20261212T030000Z\r\n") && !calendar.contains("\nMETHOD:")
        );
        assert!(calendar.lines().all(|s| s.len() <= 75));
        let payload = json!({"status":"confirmed","draft":draft});
        let key = hash(payload.to_string());
        let mut sent = 0;
        for token in ["wrong", &key, &key] {
            assert!(
                dispatch_once(
                    &mut db(&rt)?,
                    &payload,
                    token,
                    |_| Ok(()),
                    |_| {
                        sent += 1;
                        anyhow::bail!("response lost")
                    }
                )
                .is_err()
            );
        }
        assert_eq!(sent, 1);
        assert_eq!(reconcile_mock(&db(&rt)?, &key)?, Delivery::Unknown);
        let call = ToolCall {
            name: "simulate_delivery".into(),
            args: json!({"id":"test"}),
        };
        let approved = prepare(&rt, &call)?;
        let key = approved.state["digest"].as_str().unwrap();
        let mut conn = db(&rt)?;
        assert!(
            dispatch_once(
                &mut conn,
                &approved.state["payload"],
                key,
                |_| Ok(()),
                |conn| {
                    conn.execute("INSERT INTO mock_receipts VALUES(?1)", [key])?;
                    anyhow::bail!("lost response after provider committed")
                }
            )
            .is_err()
        );
        drop(conn);
        for _ in 0..2 {
            let output = execute(&rt, approved.clone(), CancellationToken::new())?;
            assert!(output.output.contains("추가 반영 없음"));
        }
        let count: u32 =
            db(&rt)?.query_row("SELECT COUNT(*) FROM mock_receipts", [], |row| row.get(0))?;
        assert_eq!(count, 1);
        execute(
            &rt,
            proposal(json!({"id":"test","status":"editing"}))?,
            CancellationToken::new(),
        )?;
        assert!(execute(&rt, approved, CancellationToken::new()).is_err());
        Ok(())
    }
}
