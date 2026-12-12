//! Derive execution evidence from tools. Free-form model text never marks a check as passed.
use crate::{ToolCall, ToolResult};
use std::collections::BTreeMap;

fn is_test(call: &ToolCall) -> bool {
    if call.name != "run_process" {
        return false;
    }
    let Some(program) = call.args["program"].as_str() else {
        return false;
    };
    let Some(args) = call.args["args"].as_array() else {
        return false;
    };
    let command = program
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let command = command.strip_suffix(".exe").unwrap_or(&command);
    let first = args.first().and_then(|v| v.as_str()).unwrap_or("");
    if args.iter().any(|a| {
        matches!(
            a.as_str(),
            Some(
                "--help"
                    | "-h"
                    | "--version"
                    | "--no-run"
                    | "--list"
                    | "--collect-only"
                    | "--dry-run"
                    | "--list-tests"
                    | "--test-list-tests"
            )
        )
    }) {
        return false;
    }
    match command {
        "cargo" | "npm" | "pnpm" | "yarn" | "go" | "dotnet" | "bun" | "deno" => first == "test",
        "node" => first == "--test",
        "pytest" | "ctest" => true,
        "python" | "python3" | "py" => {
            first == "-m"
                && matches!(
                    args.get(1).and_then(|s| s.as_str()),
                    Some("pytest" | "unittest")
                )
        }
        _ => false,
    }
}

#[derive(Default)]
pub(crate) struct Evidence {
    changed: Vec<String>,
    sources: Vec<String>,
    files: Vec<String>,
    // Keep failures until that *same* check has been run again.
    checks: BTreeMap<String, Option<i32>>,
    failures: BTreeMap<String, String>,
}

impl Evidence {
    pub fn observe(&mut self, call: &ToolCall, result: &ToolResult) {
        if result.success {
            match call.name.as_str() {
                "web_search" | "fetch_url" => {
                    if let Ok(meta) = serde_json::from_str::<serde_json::Value>(&result.output)
                        && let (Some(source), Some(at)) =
                            (meta["source"].as_str(), meta["retrieved_at"].as_str())
                    {
                        let label = if call.name == "web_search" {
                            "검색 요약"
                        } else {
                            "열어 본 원문"
                        };
                        self.sources.push(format!("{label} · {source} · {at}"));
                    }
                }
                "read_file" | "transcribe" | "analyze" => {
                    if let Some(path) = call.args["path"].as_str()
                        && !self.files.iter().any(|p| p == path)
                    {
                        self.files.push(path.into());
                    }
                }
                _ => {}
            }
        }
        let check = is_test(call);
        let key = if check {
            format!(
                "{} {}",
                call.args["program"].as_str().unwrap_or(""),
                call.args["args"]
            )
        } else {
            call.name.clone()
        };
        if result.success && (!check || result.exit_code == Some(0)) {
            self.failures.remove(&key);
        } else {
            self.failures.insert(key.clone(), call.name.clone());
        }
        if result.success
            && matches!(
                call.name.as_str(),
                "apply_patch" | "create_file" | "worktree_apply"
            )
        {
            let path = call.args["path"].as_str().unwrap_or_default().to_owned();
            if !self.changed.contains(&path) {
                self.changed.push(path);
            }
            self.checks.clear();
        }
        if check {
            self.checks.insert(key, result.exit_code);
        }
    }
    pub fn failed(&self) -> bool {
        !self.failures.is_empty()
    }
    pub fn report(&self, text: &mut String) {
        if !self.changed.is_empty() {
            text.push_str(&format!("\n\n적용한 파일  {}", self.changed.join(", ")));
            if self.checks.is_empty() {
                text.push_str("\n변경 후 테스트 통과를 확인하지 못했습니다.");
            }
        }
        for (cmd, code) in &self.checks {
            let code = code.map_or_else(|| "미확인".into(), |v| v.to_string());
            text.push_str(&format!("\n테스트 명령  {cmd} · 종료 코드 {code}"));
        }
        if !self.sources.is_empty() {
            text.push_str("\n\n웹 요청 기록\n");
            text.push_str(&self.sources.join("\n"));
            if !self.files.is_empty() {
                text.push_str(&format!("\n로컬 자료 · {}", self.files.join(", ")));
            }
        }
        if self.failed() {
            text.push_str("\n\n해결되지 않은 도구 오류가 있습니다. 작업 기록을 확인하세요.");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn command(program: &str, args: &[&str]) -> ToolCall {
        ToolCall {
            name: "run_process".into(),
            args: json!({"program":program,"args":args}),
        }
    }
    #[test]
    fn source_list_distinguishes_actual_requests_from_search_hits() {
        let mut evidence = Evidence::default();
        for (name, url) in [
            ("web_search", "https://search.example/q?a=123"),
            ("fetch_url", "https://example.org/read"),
        ] {
            evidence.observe(&ToolCall{name:name.into(),args:json!({})},
                &ToolResult::ok(json!({"source":url,"retrieved_at":"12:00Z","content":[{"url":"https://unopened.example"}]}).to_string()));
        }
        evidence.observe(
            &ToolCall {
                name: "read_file".into(),
                args: json!({"path":"notes.md"}),
            },
            &ToolResult::ok("ok"),
        );
        let mut text = String::new();
        evidence.report(&mut text);
        assert!(text.contains("검색 요약 · https://search.example/q?a=123"));
        assert!(text.contains("열어 본 원문 · https://example.org/read"));
        assert!(text.contains("로컬 자료 · notes.md"));
        assert!(!text.contains("unopened"));
    }

    #[test]
    fn only_a_real_test_invocation_counts() {
        assert!(!is_test(&command("echo", &["test"])));
        assert!(!is_test(&command("cargo", &["test", "--no-run"])));
        assert!(!is_test(&command("cargo", &["test", "--", "--list"])));
        assert!(is_test(&command("node", &["--test", "unit.js"])));
        assert!(is_test(&command(
            r"C:\bin\cargo.EXE",
            &["test", "--offline"]
        )));
    }
    #[test]
    fn patch_invalidates_pass_and_unrelated_success_cannot_hide_failure() {
        let mut evidence = Evidence::default();
        let a = command("cargo", &["test"]);
        let b = command("cargo", &["test", "other"]);
        let pass = ToolResult {
            success: true,
            exit_code: Some(0),
            ..Default::default()
        };
        let fail = ToolResult {
            exit_code: Some(1),
            ..Default::default()
        };
        evidence.observe(&a, &fail);
        evidence.observe(&b, &pass);
        assert!(evidence.failed());
        evidence.observe(&a, &pass);
        assert!(!evidence.failed());
        evidence.observe(
            &ToolCall {
                name: "apply_patch".into(),
                args: json!({"path":"a.rs"}),
            },
            &ToolResult::ok("ok"),
        );
        let mut text = String::new();
        evidence.report(&mut text);
        assert!(text.contains("확인하지 못했습니다"));
        assert!(!text.contains("종료 코드 0"));
    }
}
