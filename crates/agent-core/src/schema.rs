//! Built-in argument contracts. Use the same restricted JSON Schema both for
//! provider descriptions and for checking calls before executor preparation.
//! Path, snapshot, policy and command validation remain with the executors.
use crate::ToolSpec;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

fn object(required: &[&str], properties: Value) -> Value {
    json!({"type":"object","required":required,"properties":properties,"additionalProperties":false})
}
fn text(min: usize, max: usize) -> Value {
    json!({"type":"string","minLength":min,"maxLength":max})
}
fn list(min: usize, max: usize, items: Value) -> Value {
    json!({"type":"array","minItems":min,"maxItems":max,"items":items})
}
fn integer(min: u64, max: u64) -> Value {
    json!({"type":"integer","minimum":min,"maximum":max})
}

impl ToolSpec {
    pub fn argument_schema(&self) -> Value {
        let file = || text(1, 4096);
        let contents = || text(0, 1024 * 1024);
        let title = || text(1, 160);
        let positive = || integer(1, u32::MAX.into());
        match self.name.as_str() {
            "verify_sources" => object(&[], json!({})),
            "research" => object(&["query"], json!({"query":text(1,192)})),
            "list_files" | "git_diff" | "git_status" | "git_log" | "list_notes"
            | "worktree_create" | "worktree_status" | "recovery_status" => object(&[], json!({})),
            "calculator" => object(&["expression"], json!({"expression":text(1,256)})),
            "search_text" => object(&["query"], json!({"query":text(1,512)})),
            "find_symbol" => object(&["name"], json!({"name":text(1,512),"path":file()})),
            "read_file" => object(
                &["path"],
                json!({"path":file(),"start":positive(),"end":positive()}),
            ),
            "read_files" => object(&["paths"], json!({"paths":list(2,4,file())})),
            "lsp_symbol" => object(
                &["path", "sha256", "line", "column", "kind"],
                json!({
                "path":file(),"sha256":text(64,64),"line":positive(),"column":positive(),
                "kind":{"type":"string","enum":["definition","references"]}}),
            ),
            "create_file" => object(
                &["path", "content"],
                json!({"path":file(),"content":contents()}),
            ),
            "apply_patch" => object(
                &["path", "old", "new"],
                json!({"path":file(),"old":contents(),"new":contents()}),
            ),
            "apply_changes" => {
                let edit = object(&["old", "new"], json!({"old":contents(),"new":contents()}));
                let change = object(
                    &["path"],
                    json!({"path":file(),"content":contents(),"edits":list(1,1024,edit)}),
                );
                object(
                    &["files"],
                    json!({"files":list(1,32,change),"checks":list(0,16,text(1,512)),"selected":list(1,32,file())}),
                )
            }
            "run_process" => {
                let isolation = object(
                    &[],
                    json!({"workspace_only":{"type":"boolean"},"offline":{"type":"boolean"},
                    "memory_mib":positive(),"cpu_seconds":positive()}),
                );
                object(
                    &["program", "args"],
                    json!({"program":file(),"args":list(0,128,text(0,24576)),"requirements":isolation}),
                )
            }
            "load_skill" | "run_hook" => object(&["name"], json!({"name":text(1,4096)})),
            "mcp_list" => object(&["server"], json!({"server":text(1,4096)})),
            "mcp_call" => object(
                &["server", "tool", "arguments"],
                json!({"server":text(1,4096),"tool":text(1,4096),"arguments":{"type":"object"}}),
            ),
            "transcribe" => object(&["path"], json!({"path":file()})),
            "analyze" => object(&["path"], json!({"path":file(),"prompt":text(0,16384)})),
            "image_search" => object(
                &["query"],
                json!({"query":text(1,512),"remaining_task":text(1,256)}),
            ),
            "web_search" => object(&["query"], json!({"query":text(1,512)})),
            "web_cache_read" | "web_cache_delete" => object(&["url"], json!({"url":text(1,2048)})),
            "web_search_diagnose" => object(&[], json!({"query":text(1,512)})),
            "remember" => object(
                &["key", "text", "source"],
                json!({"key":title(),"text":text(1,4096),"source":text(1,512),"path":file()}),
            ),
            "forget" => object(&["key"], json!({"key":title()})),
            "recall" => object(&["query"], json!({"query":text(1,256)})),
            "sources" | "list_drafts" | "desktop_browser_close" => object(&[], json!({})),
            "meeting_minutes" => object(
                &[],
                json!({"path":file(),"note":text(1,160),"source":text(1,128),"expected_sha256":text(64,64),"origin":text(10,40),"timezone":text(1,48)}),
            ),
            "export_draft" => object(&["id", "path"], json!({"id":text(1,120),"path":file()})),
            "simulate_delivery" => object(&["id"], json!({"id":text(1,120)})),
            "research_report" => object(
                &["claims"],
                json!({"claims":list(1,30,object(&["source","quote"],json!({"source":text(1,64),"quote":text(1,800),"start":integer(0,2*1024*1024),"conflict":{"type":"boolean"}})))}),
            ),
            "save_draft" => object(
                &["id", "status"],
                json!({"id":text(1,120),"status":{"type":"string","enum":["editing","review","confirmed","discarded"]},"draft":{"type":"object"}}),
            ),
            "worktree_edit" => {
                let mut schema = ToolSpec {
                    name: "apply_changes".into(),
                    description: String::new(),
                    risk: self.risk,
                }
                .argument_schema();
                schema["properties"]["id"] = text(1, 128);
                schema["required"] = json!(["id", "files"]);
                schema
            }
            "desktop_open_url" | "desktop_browser_open" | "fetch_url" => {
                object(&["url"], json!({"url":text(1,16384)}))
            }
            "desktop_browser_observe" | "desktop_browser_source" => {
                object(&["element"], json!({"element":text(1,512)}))
            }
            "desktop_browser_scroll" => object(
                &["element", "direction"],
                json!({"element":text(6,64),"direction":{"type":"string","enum":["up","down"]}}),
            ),
            "desktop_element" => object(
                &["window", "element", "action"],
                json!({"window":integer(1,u64::MAX),"element":text(1,512),"action":{"type":"string","enum":["observe","focus","select"]}}),
            ),
            "desktop_focus" => object(&["window"], json!({"window":integer(1,u64::MAX)})),
            "desktop_scroll" => object(
                &["window", "direction"],
                json!({"window":integer(1,u64::MAX),"direction":{"type":"string","enum":["up","down"]}}),
            ),
            "delegate" => object(
                &["tasks"],
                json!({"tasks":list(1,3,text(1,2048)),
                "roles":list(1,3,json!({"type":"string","enum":["research","implementation","verification","review"]})),
                "trees":list(1,3,text(1,128))}),
            ),
            "save_note" => object(
                &["title", "text"],
                json!({"title":title(),"text":text(1,65536)}),
            ),
            "read_note" | "delete_note" => object(&["title"], json!({"title":title()})),
            "draft_email" => object(
                &["recipient", "subject", "body"],
                json!({"recipient":text(1,4096),"subject":text(1,4096),"body":text(0,65536)}),
            ),
            "draft_event" => object(
                &["title", "start", "end", "description"],
                json!({"title":text(1,4096),"start":text(1,128),"end":text(1,128),"description":text(0,65536)}),
            ),
            "worktree_review" => object(&["id"], json!({"id":text(1,128)})),
            "worktree_import" => object(
                &["id", "paths"],
                json!({"id":text(1,128),"paths":list(1,32,file())}),
            ),
            "worktree_check" => object(
                &["id", "program", "args"],
                json!({"id":text(1,128),"program":file(),"args":list(0,128,text(0,24576))}),
            ),
            "worktree_stage" => {
                let source = object(
                    &["id", "paths"],
                    json!({"id":text(1,128),"paths":list(1,32,file())}),
                );
                object(
                    &["id", "sources"],
                    json!({"id":text(1,128),"sources":list(1,32,source)}),
                )
            }
            "worktree_apply" => object(
                &["id"],
                json!({"id":text(1,128),"path":file(),"paths":list(1,32,file()),"verified":{"type":"boolean"}}),
            ),
            // Other ToolExecutors own their own schemas. Their calls must still be objects.
            _ => json!({"type":"object"}),
        }
    }
    pub fn validate_args(&self, args: &Value) -> Result<()> {
        validate(&self.argument_schema(), args)
            .with_context(|| format!("{} 도구 인자 오류", self.name))
    }
}

// Only traverse our local schema, never a model-supplied document or $ref.
fn validate(schema: &Value, v: &Value) -> Result<()> {
    if let Some(options) = schema["enum"].as_array() {
        ensure!(options.contains(v), "허용되지 않은 열거값");
    }
    match schema["type"].as_str() {
        Some("object") => {
            let props = v.as_object().context("객체가 필요합니다")?;
            if let Some(fields) = schema["properties"].as_object() {
                for key in schema["required"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                {
                    ensure!(props.contains_key(key), "필수 키 누락 {key}");
                }
                for (key, value) in props {
                    validate(
                        fields
                            .get(key)
                            .with_context(|| format!("알 수 없는 키 {key}"))?,
                        value,
                    )
                    .with_context(|| key.clone())?;
                }
            }
        }
        Some("boolean") => ensure!(v.is_boolean(), "불리언이 필요합니다"),
        Some("integer") => {
            let n = v.as_u64().context("부호 없는 정수가 필요합니다")?;
            ensure!(
                n >= schema["minimum"].as_u64().unwrap_or(0)
                    && n <= schema["maximum"].as_u64().unwrap_or(u64::MAX),
                "정수 범위 초과"
            );
        }
        Some("string") => {
            let n = v.as_str().context("문자열이 필요합니다")?.chars().count() as u64;
            ensure!(
                n >= schema["minLength"].as_u64().unwrap_or(0)
                    && n <= schema["maxLength"].as_u64().unwrap_or(u64::MAX),
                "문자열 길이 오류"
            );
        }
        Some("array") => {
            let values = v.as_array().context("배열이 필요합니다")?;
            let n = values.len() as u64;
            ensure!(
                n >= schema["minItems"].as_u64().unwrap_or(0)
                    && n <= schema["maxItems"].as_u64().unwrap_or(u64::MAX),
                "배열 크기 오류"
            );
            for item in values {
                validate(&schema["items"], item)?;
            }
        }
        _ => anyhow::bail!("인자 규격 오류"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tool(name: &str) -> ToolSpec {
        ToolSpec {
            name: name.to_owned(),
            description: String::new(),
            risk: crate::Risk::Read,
        }
    }
    #[test]
    fn tool_contracts_reject_unknown_missing_out_of_range_and_nested_fields() {
        for (name, args) in [
            ("read_file", json!({"start":1})),
            ("read_file", json!({"path":"x","start":0})),
            ("read_files", json!({"paths":["one"]})),
            (
                "read_files",
                json!({"paths":["one","two","three","four","five"]}),
            ),
            ("read_files", json!({"paths":["one",{"path":"two"}]})),
            ("read_files", json!({"paths":["one","two"],"end":3})),
            ("search_text", json!({"query":"a".repeat(513)})),
            ("list_files", json!({"execute":"fake"})),
            (
                "run_process",
                json!({"program":"p","args":["x"],"requirements":{"extra":false}}),
            ),
            (
                "apply_changes",
                json!({"files":[{"path":"p","edits":[{"new":"x"}]}]}),
            ),
            ("delegate", json!({"tasks":["a","b","c","d"]})),
            ("desktop_scroll", json!({"window":1,"direction":"sideways"})),
        ] {
            assert!(tool(name).validate_args(&args).is_err(), "{name}");
        }
        let patch = tool("apply_patch");
        assert_eq!(
            patch.argument_schema()["required"],
            json!(["path", "old", "new"])
        );
        patch
            .validate_args(&json!({"path":"한글","old":"안녕","new":""}))
            .unwrap();
        tool("mcp_call")
            .validate_args(&json!({"server":"x","tool":"t","arguments":{"nested":[1]}}))
            .unwrap();
        tool("read_files")
            .validate_args(&json!({"paths":["src/one.rs","tests/둘.rs"]}))
            .unwrap();
    }
}
