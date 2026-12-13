//! Rebuild a projection from the durable log, never cache authority or model prose.
use crate::Runtime;
use agent_core::{Event, EventData, Status, TaskOutcome, ToolExecutor};
use anyhow::Result;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

// Compare each file only once in this request. Each policy-checked read is
// already limited to 1 MiB by LocalTools. Never open a stored path directly.
#[derive(Default)]
struct Comparisons(BTreeMap<String, Option<String>>);

impl Comparisons {
    fn files(&mut self, rt: &Runtime, outcome: &TaskOutcome, seq: u64) -> Vec<Value> {
        outcome
            .changed
            .iter()
            .map(|path| {
                let recorded = outcome.changed_sha256.get(path);
                let comparison = match recorded {
                    None => "unrecorded",
                    Some(_) if self.0.len() >= 64 && !self.0.contains_key(path) => "not_checked",
                    Some(expected) => {
                        let now = self
                            .0
                            .entry(path.clone())
                            .or_insert_with(|| rt.local.file_digest(path));
                        match now {
                            Some(hash) if hash == expected => "matches",
                            Some(_) => "different",
                            None => "unavailable",
                        }
                    }
                };
                json!({"seq":seq,"path":path,"recorded_sha256":recorded,"comparison":comparison})
            })
            .collect()
    }
}

#[derive(Default)]
struct Turn {
    first: u64,
    goal: String,
    decisions: Vec<Value>,
    reviews: BTreeMap<String, usize>,
    steps: Vec<Value>,
    pending: BTreeMap<String, (u64, String, Value)>,
    failures: Vec<u64>,
}

impl Turn {
    // Do not copy tool arguments, previews, answers or a remembered fact into a
    // second index. The sequence numbers point to their redacted source events.
    fn observe(&mut self, seq: u64, at_ms: i64, data: EventData) {
        match data {
            EventData::ApprovalRequested {
                approval_id,
                call_id,
                call,
                risk,
                ..
            } => {
                self.reviews.insert(approval_id, self.decisions.len());
                self.decisions.push(json!({"kind":"approval","requested_seq":seq,
                    "call_id":call_id,"tool":call.name,"risk":risk,"resolved_seq":null,"allowed":null}));
            }
            EventData::ApprovalResolved {
                approval_id, allow, ..
            } => {
                if let Some(index) = self.reviews.remove(&approval_id) {
                    self.decisions[index]["resolved_seq"] = seq.into();
                    self.decisions[index]["allowed"] = allow.into();
                } else {
                    self.decisions
                        .push(json!({"kind":"approval","requested_seq":null,
                        "resolved_seq":seq,"allowed":allow}));
                }
            }
            EventData::UserInput { contract, .. } => {
                self.decisions.push(json!({"kind":"user_input","seq":seq,
                    "version":contract.as_ref().map(|c| c.version),
                    "forbidden":contract.as_ref().map(|c| &c.forbidden),
                    "only_path":contract.as_ref().and_then(|c| c.only_path.as_deref())}));
            }
            EventData::ToolStarted { call_id, call } => {
                self.pending
                    .insert(call_id, (seq, call.name, call.args["path"].clone()));
            }
            EventData::ToolFinished {
                call_id,
                name,
                result,
            } => {
                let (from, _, location) =
                    self.pending
                        .remove(&call_id)
                        .unwrap_or((seq, name.clone(), Value::Null));
                if !result.success {
                    self.failures.push(seq);
                }
                let evidence = if result.success && result.output != "[비공개]" {
                    json!({"seq":seq,"at_ms":at_ms,
                        "sha256":format!("{:x}",Sha256::digest(result.output.as_bytes())),
                        "truncated":result.truncated})
                } else {
                    Value::Null
                };
                self.steps
                    .push(json!({"call_id":call_id,"tool":name,"path":location,
                    "from":from,"through":seq,"ok":result.success,
                    "exit_code":result.exit_code,"evidence":evidence}));
            }
            EventData::Note { text } if text.starts_with("[missing]") => {
                self.steps.push(json!({"seq":seq,"missing":true}));
            }
            _ => {}
        }
    }

    fn finish(mut self, event: Event, rt: &Runtime, comparisons: &mut Comparisons) -> Value {
        let EventData::TurnEnded {
            status,
            outcome,
            message,
        } = event.data
        else {
            unreachable!("only complete turns enter the summary");
        };
        for (call_id, (from, name, path)) in self.pending {
            self.steps
                .push(json!({"call_id":call_id,"tool":name,"path":path,
                "from":from,"unknown":true}));
        }
        if status != Status::Success {
            self.failures.push(event.seq);
        }
        let changes = outcome
            .as_ref()
            .map(|o| comparisons.files(rt, o, event.seq))
            .unwrap_or_default();
        let next = outcome
            .as_ref()
            .map(|o| o.outstanding.as_slice())
            .unwrap_or_default();
        json!({
            "source":[event.session_id,self.first,event.seq],"turn_id":event.turn_id,
            "goal":self.goal,"decisions":self.decisions,"changes":changes,
            "failure_seqs":self.failures,"next":next,"status":status,"message":message,
            "outcome":outcome,"steps":self.steps,"historical":true
        })
    }
}

impl Runtime {
    pub fn summarize(&self, session: &str, through: Option<u64>) -> Result<Vec<Value>> {
        let mut result = Vec::new();
        let mut cursor = 0;
        let mut current = None;
        let mut comparisons = Comparisons::default();
        loop {
            let limit = through.map_or(64, |end| end.saturating_sub(cursor).min(64) as usize);
            let events = self
                .store
                .summary_page(session, &self.config.workspace, cursor, limit)?;
            if events.is_empty() {
                break;
            }
            for event in events {
                if through.is_some_and(|end| event.seq > end) {
                    return Ok(result);
                }
                cursor = event.seq;
                match event.data {
                    EventData::TurnStarted { prompt, .. } => {
                        current = Some(Turn {
                            first: cursor,
                            goal: prompt.chars().take(200).collect(),
                            ..Turn::default()
                        });
                    }
                    EventData::TurnEnded { .. } => {
                        if let Some(turn) = current.take() {
                            result.push(turn.finish(event, self, &mut comparisons));
                        }
                    }
                    data => {
                        if let Some(turn) = &mut current {
                            turn.observe(cursor, event.timestamp_ms, data);
                        }
                    }
                }
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_core::{Mode, Risk, SessionStore, TaskContract, ToolCall, ToolResult};

    #[test]
    fn decisions_span_pages_without_reintroducing_private_memory() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let workspace = tmp.path().join("project");
        std::fs::create_dir(&workspace)?;
        let rt = Runtime::open(crate::Config {
            workspace,
            data_dir: tmp.path().join("data"),
            ..Default::default()
        })?;
        let session = agent_core::id();
        let _lease = rt.store.acquire(&session, &rt.config.workspace)?;
        let append = |data| rt.store.append(&session, "turn", data);
        append(EventData::TurnStarted {
            prompt: "프로젝트 기억 검토".into(),
            mode: Mode::Edit,
            contract: None,
        })?;
        append(EventData::UserInput {
            text: "private-marker".into(),
            contract: Some(TaskContract {
                version: 2,
                forbidden: vec!["테스트 변경 금지".into()],
                ..Default::default()
            }),
        })?;
        let review = |id: &str| EventData::ApprovalRequested {
            approval_id: id.into(),
            call_id: format!("save-{id}"),
            change_id: None,
            call: ToolCall {
                name: "remember".into(),
                args: json!({"text":"private-marker"}),
            },
            preview: "private-marker".into(),
            risk: Risk::Write,
        };
        let decision = |id: &str, allow| EventData::ApprovalResolved {
            approval_id: id.into(),
            allow,
            waited_ms: 0,
        };
        for _ in 0..61 {
            append(EventData::Note {
                text: "note".into(),
            })?;
        }
        append(review("1"))?;
        append(decision("1", true))?;
        append(review("2"))?;
        append(decision("2", false))?;
        append(review("3"))?;
        append(EventData::TurnEnded {
            status: Status::Cancelled,
            message: "중단".into(),
            outcome: None,
        })?;
        assert!(rt.summarize(&session, Some(68))?.is_empty());
        let rows = rt.summarize(&session, Some(69))?;
        assert_eq!(rows[0]["source"], json!([session, 1, 69]));
        assert_eq!(rows[0]["turn_id"], "turn");
        let decisions = &rows[0]["decisions"];
        assert_eq!(decisions[0]["forbidden"][0], "테스트 변경 금지");
        assert_eq!(decisions[1]["requested_seq"], 64);
        assert_eq!(decisions[1]["resolved_seq"], 65);
        assert_eq!(decisions[1]["allowed"], true);
        assert_eq!(decisions[2]["allowed"], false);
        assert!(decisions[3]["allowed"].is_null());
        assert!(!rows[0].to_string().contains("private-marker"));
        Ok(())
    }

    #[test]
    fn refresh_compares_workspace_hashes_without_rewriting_the_recorded_outcome() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let workspace = tmp.path().join("project");
        std::fs::create_dir(&workspace)?;
        let file = workspace.join("code.rs");
        std::fs::write(&file, "initial")?;
        let rt = Runtime::open(crate::Config {
            workspace,
            data_dir: tmp.path().join("data"),
            ..Default::default()
        })?;
        let hash = rt.local.file_digest("code.rs").unwrap();
        let session = agent_core::id();
        let _lease = rt.store.acquire(&session, &rt.config.workspace)?;
        let append = |data| rt.store.append(&session, "turn", data);
        append(EventData::TurnStarted {
            prompt: "코드 수정 및 검사".into(),
            mode: Mode::Edit,
            contract: None,
        })?;
        append(EventData::ToolStarted {
            call_id: "check".into(),
            call: ToolCall {
                name: "run_process".into(),
                args: json!({}),
            },
        })?;
        append(EventData::ToolFinished {
            call_id: "check".into(),
            name: "run_process".into(),
            result: ToolResult {
                success: false,
                exit_code: Some(1),
                ..Default::default()
            },
        })?;
        append(EventData::TurnEnded {
            status: Status::Failed,
            message: "실패".into(),
            outcome: Some(TaskOutcome {
                changed: vec!["code.rs".into(), "legacy.rs".into()],
                changed_sha256: BTreeMap::from([("code.rs".into(), hash.clone())]),
                outstanding: vec!["재검사 필요".into()],
                ..Default::default()
            }),
        })?;
        let before = rt.summarize(&session, None)?;
        assert_eq!(before[0]["changes"][0]["comparison"], "matches");
        assert_eq!(before[0]["changes"][1]["comparison"], "unrecorded");
        assert_eq!(before[0]["changes"][0]["recorded_sha256"], hash);
        assert_eq!(before[0]["next"][0], "재검사 필요");
        assert_eq!(before[0]["failure_seqs"], json!([3, 4]));
        std::fs::write(&file, "modified")?;
        let after = rt.summarize(&session, None)?;
        assert_eq!(after[0]["changes"][0]["comparison"], "different");
        assert_eq!(before[0]["outcome"], after[0]["outcome"]);
        std::fs::remove_file(&file)?;
        assert_eq!(
            rt.summarize(&session, None)?[0]["changes"][0]["comparison"],
            "unavailable"
        );
        Ok(())
    }
}
