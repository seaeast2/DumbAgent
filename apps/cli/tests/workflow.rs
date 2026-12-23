//! Exercise the distributed command, including pipes and exit status. No model required.
use serde_json::{Value, json};
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
struct Project {
    _dir: tempfile::TempDir,
    root: PathBuf,
    home: PathBuf,
}
impl Project {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("한글 프로젝트");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(
            root.join("config.rs"),
            "// 입력\r\nfn parse_config() { }\r\n",
        )
        .unwrap();
        Self {
            root,
            home: dir.path().join("app"),
            _dir: dir,
        }
    }
    fn cli(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_dumbagent"));
        cmd.current_dir(&self.root)
            .env("DUMBAGENT_HOME", &self.home)
            .stdin(Stdio::null());
        cmd
    }
    fn lines(&self, args: &[&str], code: i32) -> Vec<Value> {
        let result = self.cli().args(args).output().unwrap();
        assert_eq!(
            result.status.code(),
            Some(code),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        String::from_utf8(result.stdout)
            .unwrap()
            .lines()
            .map(|s| serde_json::from_str(s).unwrap())
            .collect()
    }
    fn chat(&self, lines: &str) -> Vec<Value> {
        let mut cmd = self
            .cli()
            .args(["chat", "--edit", "--json"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        cmd.stdin
            .take()
            .unwrap()
            .write_all(lines.as_bytes())
            .unwrap();
        let result = cmd.wait_with_output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        String::from_utf8(result.stdout)
            .unwrap()
            .lines()
            .map(|s| serde_json::from_str(s).unwrap())
            .collect()
    }
}
fn content(path: &Path) -> String {
    std::fs::read_to_string(path.join("config.rs")).unwrap()
}

#[test]
fn missing_runner_explains_both_connection_options() {
    let p = Project::new();
    let out = p
        .cli()
        .args(["doctor", "--fast", "--runner"])
        .arg(p.root.join("없는 러너.exe"))
        .output()
        .unwrap();
    assert!(!out.status.success());
    let message = String::from_utf8_lossy(&out.stderr);
    assert!(
        message.contains("DumbRunner")
            && message.contains("--runner-config")
            && message.contains("--endpoint")
    );
}

#[test]
fn profile_switch_cancels_pending_approval_and_keeps_session() {
    let p = Project::new();
    let original = content(&p.root);
    let events = p.chat("/tool apply_patch {\"path\":\"config.rs\",\"old\":\"parse_config\",\"new\":\"mutate\"}\n/profile default\ny\n/tool search_text {\"query\":\"parse_config\"}\n/exit\n");
    assert_eq!(content(&p.root), original);
    assert_eq!(
        events.iter().filter(|e| e["type"] == "turn_ended").count(),
        2
    );
    assert!(
        events
            .iter()
            .all(|e| e["session_id"] == events[0]["session_id"])
    );
    assert!(
        events
            .iter()
            .any(|e| e["type"] == "turn_ended" && e["status"] == "cancelled")
    );
    assert!(
        !events
            .iter()
            .any(|e| e["type"] == "tool_started" && e["call"]["name"] == "apply_patch")
    );
    assert!(
        events
            .iter()
            .any(|e| e["type"] == "tool_finished" && e["result"]["success"] == true)
    );
}
#[test]
fn direct_local_session_and_cli_output() {
    let p = Project::new();
    let prompt = r#"/tool search_text {"query":"parse_config"}"#;
    let events = p.lines(&["exec", "--json", "--read-only", prompt], 0);
    assert_eq!(events[0]["type"], "turn_started");
    assert_eq!(events.last().unwrap()["status"], "success");
    assert!(events.iter().any(|e| {
        e["type"] == "tool_finished"
            && e["result"]["output"]
                .as_str()
                .unwrap()
                .contains("config.rs:2")
    }));
    let id = events[0]["session_id"].as_str().unwrap();
    assert_eq!(p.lines(&["history", id], 0), events);
    let resp = p
        .cli()
        .args(["exec", "--session", id, "/tool list_files {}"])
        .output()
        .unwrap();
    assert!(resp.status.success());
    assert!(
        String::from_utf8(resp.stdout)
            .unwrap()
            .contains("config.rs")
    );
    let sessions = p.lines(&["sessions", "--json"], 0);
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0]["id"], id);
    let next = p.lines(&["history", id, "--after", &events.len().to_string()], 0);
    assert_eq!(next[0]["seq"], events.len() + 1);
}

#[test]
fn no_unattended_writes_and_restore_preserves_newer_work() {
    let p = Project::new();
    let patch = r#"/tool apply_patch {"path":"config.rs","old":"parse_config","new":"parse_file"}"#;
    for mode in ["--read-only", "--edit"] {
        let denied = p.lines(&["exec", "--json", mode, patch], 3);
        assert_eq!(denied.last().unwrap()["status"], "denied");
        assert!(content(&p.root).contains("parse_config"));
    }
    let events = p.chat(&format!("{patch}\ny\n/exit\n"));
    assert!(events.iter().any(|e| e["type"] == "approval_requested"));
    let id = events
        .iter()
        .find_map(|e| e["result"]["checkpoint"].as_str())
        .unwrap();
    assert_eq!(content(&p.root), "// 입력\r\nfn parse_file() { }\r\n");
    std::fs::write(p.root.join("config.rs"), "user edit").unwrap();
    let restore = p.cli().args(["restore", id, "--confirm"]).output().unwrap();
    assert!(!restore.status.success());
    assert_eq!(content(&p.root), "user edit");
    // The failed restore marked a conflict. Preserve the recovery payload.
    let conflict = p
        .cli()
        .args(["forget-checkpoint", id, "--confirm"])
        .output()
        .unwrap();
    assert!(!conflict.status.success());
    assert!(String::from_utf8_lossy(&conflict.stderr).contains("충돌"));
    assert_eq!(content(&p.root), "user edit");
}

#[test]
fn retiring_a_committed_checkpoint_never_changes_the_workspace() {
    let p = Project::new();
    let events = p.chat("/tool apply_patch {\"path\":\"config.rs\",\"old\":\"parse_config\",\"new\":\"parse_file\"}\ny\n/exit\n");
    let id = events
        .iter()
        .find_map(|e| e["result"]["checkpoint"].as_str())
        .unwrap();
    let preview = p.cli().args(["forget-checkpoint", id]).output().unwrap();
    assert!(preview.status.success());
    assert!(String::from_utf8_lossy(&preview.stdout).contains("--confirm"));
    let retired = p
        .cli()
        .args(["forget-checkpoint", id, "--confirm"])
        .output()
        .unwrap();
    assert!(retired.status.success());
    let replay = p
        .cli()
        .args(["forget-checkpoint", id, "--confirm"])
        .output()
        .unwrap();
    assert!(!replay.status.success());
    assert_eq!(content(&p.root), "// 입력\r\nfn parse_file() { }\r\n");
}

#[test]
fn private_draft_is_reviewable_live_but_absent_from_reopened_history() {
    let p = Project::new();
    let marker = "private-draft-2891";
    let action = json!({
        "id":"회의", "status":"editing",
        "draft":{"kind":"email","to":["team@example.org"],"subject":"회의","body":marker}
    });
    let events = p.chat(&format!(
        "/tool save_draft {action}\ny\n/tool list_drafts {{}}\n/exit\n"
    ));
    assert!(events.iter().any(|e| e["type"] == "approval_requested"
        && e["preview"].as_str().is_some_and(|s| s.contains(marker))));
    assert!(
        events.iter().any(|e| e["type"] == "answer_ready"
            && e["text"].as_str().is_some_and(|s| s.contains(marker)))
    );
    let id = events[0]["session_id"].as_str().unwrap();
    let persisted = p.lines(&["history", id], 0);
    assert_eq!(
        persisted
            .iter()
            .filter(|e| e["type"] == "turn_ended")
            .count(),
        2
    );
    let history = serde_json::to_string(&persisted).unwrap();
    assert!(!history.contains(marker));
    assert!(!history.contains("team@example.org"));
}

#[test]
fn drafts_and_memory_are_local() {
    let p = Project::new();
    let note = json!({"title":"일정","text":"2027년"});
    let events = p.chat(&format!("/tool save_note {note}\ny\n/exit\n"));
    assert!(
        events
            .iter()
            .any(|e| e["type"] == "tool_finished" && e["result"]["success"] == true)
    );
    let read = p.lines(
        &["exec", "--json", r#"/tool read_note {"title":"일정"}"#],
        0,
    );
    assert!(
        read.iter()
            .any(|e| e["text"].as_str().is_some_and(|s| s.contains("2027년")))
    );
    let mail=p.lines(&["exec","--json",r#"/tool draft_email {"recipient":"test@example.org","subject":"회의","body":"안녕하세요"}"#],0);
    assert!(
        mail.iter()
            .any(|e| e["text"].as_str().is_some_and(|s| s.contains("미발송")))
    );
    assert!(!p.root.join("notes").exists());
}

#[test]
fn invalid_paths_and_disabled_web_do_not_start_tools() {
    let p = Project::new();
    for prompt in [
        r#"/tool read_file {"path":"../app/config.toml"}"#,
        r#"/tool web_search {"query":"no-network"}"#,
    ] {
        let events = p.lines(&["exec", "--edit", "--json", prompt], 1);
        assert!(!events.iter().any(|e| e["type"] == "tool_started"));
    }
}

#[test]
fn scoped_change_requires_the_same_project_request_and_snapshot() {
    let p = Project::new();
    let other = Project::new();
    let patch = r#"/tool apply_patch {"path":"config.rs","old":"parse_config","new":"parse_file"}"#;
    let events = p.lines(&["exec", "--json", "--edit", patch], 3);
    let change = events
        .iter()
        .find(|e| e["type"] == "approval_requested")
        .unwrap()["change_id"]
        .as_str()
        .unwrap();
    let run = |project: &Project, request: &str, code| {
        project.lines(
            &[
                "exec",
                "--json",
                "--edit",
                "--allow-change",
                change,
                request,
            ],
            code,
        )
    };
    run(&other, patch, 3);
    run(&p, &patch.replace("parse_file", "parse_data"), 3);
    let original = content(&p.root);
    std::fs::write(p.root.join("config.rs"), format!("// changed\n{original}")).unwrap();
    run(&p, patch, 3);
    std::fs::write(p.root.join("config.rs"), &original).unwrap();
    let success = run(&p, patch, 0);
    assert!(
        success
            .iter()
            .any(|e| e["type"] == "approval_resolved" && e["allow"] == true)
    );
    assert_eq!(
        content(&p.root),
        original.replace("parse_config", "parse_file")
    );
    assert_eq!(content(&other.root), original);
}

#[test]
fn llama_selection_preserves_the_native_catalog_and_uses_explicit_paths() {
    let p = Project::new();
    let initial = &p.lines(&["config", "--json"], 0)[0]["runner"];
    assert_eq!(initial["llama_cpp"], false);
    for file in ["llama-server", "모델.gguf"] {
        std::fs::write(p.root.join(file), "").unwrap();
    }
    let cfg = &p.lines(
        &[
            "--llama-cpp",
            "--runner",
            "llama-server",
            "--runner-config",
            "모델.gguf",
            "config",
            "--save",
            "--json",
        ],
        0,
    )[0]["runner"];
    assert_eq!(cfg["llama_cpp"], true);
    assert_eq!(cfg["exe"], initial["exe"]);
    assert_eq!(cfg["config"], initial["config"]);
    assert_eq!(
        cfg["llama_server"],
        json!(p.root.join("llama-server").canonicalize().unwrap())
    );
    assert_eq!(
        cfg["llama_gguf"],
        json!(p.root.join("모델.gguf").canonicalize().unwrap())
    );
    assert_eq!(p.lines(&["config", "--json"], 0)[0]["runner"], *cfg);
    let native = &p.lines(&["--runner", "config.rs", "config", "--json"], 0)[0]["runner"];
    assert_eq!(native["llama_cpp"], false);
    assert_eq!(native["llama_gguf"], cfg["llama_gguf"]);
}
