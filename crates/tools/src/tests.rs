use super::*;
use std::time::Duration;
use tempfile::{TempDir, tempdir};

fn fixture() -> (TempDir, LocalTools) {
    let dir = tempdir().unwrap();
    let root = dir.path().join("한글 프로젝트");
    fs::create_dir(&root).unwrap();
    let tools = LocalTools::with_checkpoints(root, dir.path().join("db")).unwrap();
    (dir, tools)
}

fn call(name: &str, args: Value) -> ToolCall {
    ToolCall {
        name: name.into(),
        args,
    }
}

async fn invoke(tools: &LocalTools, name: &str, args: Value) -> Result<ToolResult> {
    let proposal = tools.prepare(&call(name, args)).await?;
    tools.execute(proposal, CancellationToken::new()).await
}

#[tokio::test]
async fn finds_real_source_and_reads_inclusive_lines() -> Result<()> {
    let (_tmp, tools) = fixture();
    fs::create_dir(tools.root.join("src"))?;
    let path = "src/설정.rs";
    fs::write(
        tools.root.join(path),
        "// file\nfn parse_config() {}\n// end",
    )?;
    let result = invoke(&tools, "search_text", json!({"query":"parse_config"})).await?;
    assert_eq!(result.output, "src/설정.rs:2: fn parse_config() {}\n");
    let lines = invoke(&tools, "read_file", json!({"path":path,"start":2,"end":2})).await?;
    assert_eq!(lines.output, result.output);
    for args in [
        json!({"path":path,"start":0}),
        json!({"path":path,"start":3,"end":1}),
        json!({"path":path,"extra":true}),
        json!({"path":9}),
    ] {
        assert!(tools.prepare(&call("read_file", args)).await.is_err());
    }
    assert!(
        tools
            .prepare(&call("list_files", json!({"path":".."})))
            .await
            .is_err()
    );
    assert!(
        tools
            .prepare(&call("git_log", json!({"args":["--help"]})))
            .await
            .is_err()
    );
    assert!(tools.prepare(&call("unknown", json!({}))).await.is_err());
    Ok(())
}

#[tokio::test]
async fn paths_private_data_ignores_and_links_are_excluded() -> Result<()> {
    let (tmp, tools) = fixture();
    for path in [
        "../outside",
        "..\\outside",
        "/outside",
        "D:/path",
        "\\\\server\\share",
        "\\\\?\\C:\\Windows",
        "file:stream",
        "COM1.md",
        "LPT¹",
        "nul.",
        "folder./name",
        "dir//file",
        "dir\\..\\escape",
        ".GIT/config",
        ".env.local",
        "credentials.json",
        ".ssh/id_rsa",
        "access.key",
        "AUX.txt",
    ] {
        assert!(workspace::relative(path).is_err(), "{path}");
    }
    fs::write(tools.root.join(".gitignore"), "*.tmp\n")?;
    fs::create_dir(tools.root.join("src"))?;
    for path in [".env", "src/hidden.tmp", "src/key.pem"] {
        fs::write(tools.root.join(path), "private")?;
        assert!(tools.read_attachment(path, 256).is_err());
    }
    let outside = tmp.path().join("other");
    fs::write(&outside, "private")?;
    fs::hard_link(&outside, tools.root.join("alias"))?;
    assert!(tools.read_attachment("alias", 256).is_err());
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, tools.root.join("link"))?;
    #[cfg(windows)]
    let _ = std::os::windows::fs::symlink_file(&outside, tools.root.join("link"));
    assert!(tools.read_attachment("link", 256).is_err());
    let result = invoke(&tools, "search_text", json!({"query":"private"})).await?;
    assert!(!result.output.contains("private"));
    assert!(
        invoke(&tools, "read_file", json!({"path":"src/hidden.tmp"}))
            .await
            .is_err()
    );
    Ok(())
}

#[tokio::test]
async fn binary_attachment_and_utf8_output_limits() -> Result<()> {
    let (_dir, tools) = fixture();
    fs::write(tools.root.join("asset.bin"), [0, 255, 1])?;
    assert!(tools.read_attachment("asset.bin", 2).is_err());
    assert_eq!(tools.read_attachment("asset.bin", 3)?, [0, 255, 1]);
    assert!(
        invoke(&tools, "read_file", json!({"path":"asset.bin"}))
            .await
            .is_err()
    );
    fs::write(tools.root.join("long.md"), "한".repeat(MAX_OUTPUT))?;
    let result = invoke(&tools, "read_file", json!({"path":"long.md"})).await?;
    assert!(result.truncated && result.output.len() <= MAX_OUTPUT && result.output.contains('한'));
    Ok(())
}

#[tokio::test]
async fn patch_review_checks_races_utf8_bom_newlines_and_recovery() -> Result<()> {
    let (dir, tools) = fixture();
    let path = tools.root.join("source.rs");
    let original = "\u{feff}// 한글\r\nfn old() {\r\n}\r\n";
    fs::write(&path, original)?;
    let request = call(
        "apply_patch",
        json!({"path":"source.rs","old":"fn old() {\n}","new":"fn new() {\n    build();\n}"}),
    );
    let prepared = tools.prepare(&request).await?;
    assert!(prepared.preview.contains("-fn old()") && prepared.preview.contains("+fn new()"));
    assert_eq!(fs::read_to_string(&path)?, original);
    fs::write(&path, format!("{original}// user edits"))?;
    assert!(
        tools
            .execute(prepared.clone(), CancellationToken::new())
            .await
            .is_err()
    );
    assert!(fs::read_to_string(&path)?.ends_with("// user edits"));
    fs::write(&path, original)?;
    let stop = CancellationToken::new();
    stop.cancel();
    assert!(tools.execute(prepared.clone(), stop).await.is_err());
    assert_eq!(fs::read_to_string(&path)?, original);
    let checkpoint = tools
        .execute(prepared.clone(), CancellationToken::new())
        .await?
        .checkpoint
        .unwrap();
    assert!(
        tools
            .execute(prepared, CancellationToken::new())
            .await
            .is_err()
    );
    let changed = "\u{feff}// 한글\r\nfn new() {\r\n    build();\r\n}\r\n";
    assert_eq!(fs::read_to_string(&path)?, changed);
    let reopened = LocalTools::with_checkpoints(tools.root, dir.path().join("db"))?;
    fs::write(&path, "user")?;
    assert!(reopened.restore(&checkpoint).is_err());
    assert_eq!(fs::read_to_string(&path)?, "user");
    fs::write(&path, changed)?;
    reopened.restore(&checkpoint)?;
    assert_eq!(fs::read_to_string(&path)?, original);
    assert!(reopened.restore("../other").is_err());
    Ok(())
}

#[tokio::test]
async fn create_never_overwrites_and_restore_only_removes_unchanged_file() -> Result<()> {
    let (_dir, tools) = fixture();
    let path = tools.root.join("new.txt");
    let request = call("create_file", json!({"path":"new.txt","content":"aaaa"}));
    let prepared = tools.prepare(&request).await?;
    fs::write(&path, "user")?;
    assert!(
        tools
            .execute(prepared.clone(), CancellationToken::new())
            .await
            .is_err()
    );
    assert_eq!(fs::read_to_string(&path)?, "user");
    fs::remove_file(&path)?;
    let checkpoint = tools
        .execute(prepared, CancellationToken::new())
        .await?
        .checkpoint
        .unwrap();
    for old in ["", "aaa", "missing"] {
        let ambiguous = call(
            "apply_patch",
            json!({"path":"new.txt","old":old,"new":"test"}),
        );
        assert!(tools.prepare(&ambiguous).await.is_err());
    }
    tools.restore(&checkpoint)?;
    assert!(!path.exists());
    Ok(())
}

// A real command to run inside the temporary project without depending on an
// installed test framework or invoking a shell. Normal cargo tests do no I/O.
#[test]
fn project_test_command() {
    if !std::env::args().any(|arg| arg == "--exact")
        || !std::path::Path::new("fixture.flag").exists()
    {
        return;
    }
    let config = fs::read_to_string("fixture.flag").unwrap();
    match config.as_str() {
        "wait" => std::thread::sleep(Duration::from_secs(10)),
        "large" => println!("{}", "x".repeat(MAX_OUTPUT * 3)),
        _ => assert_eq!(config, "valid"),
    }
}

fn command_args() -> Value {
    json!({"program":std::env::current_exe().unwrap(),"args":["--exact","tests::project_test_command","--nocapture"]})
}

#[tokio::test]
async fn git_tools_query_only_the_approved_test_repository() -> Result<()> {
    let (_dir, tools) = fixture();
    assert!(tools.prepare(&call("git_status", json!({}))).await.is_err());
    // This temporary repository is disposable and has neither remotes nor hooks.
    for args in [
        vec!["init", "-q", "--template="],
        vec!["add", "--", "sample.txt", ".env"],
        vec![
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgSign=false",
            "commit",
            "-q",
            "-m",
            "fixture commit",
        ],
    ] {
        if args[0] == "add" {
            fs::write(tools.root.join("sample.txt"), "original\n")?;
            fs::write(tools.root.join(".env"), "private\n")?;
        }
        let result = invoke(&tools, "run_process", json!({"program":"git","args":args})).await?;
        assert!(result.success, "{}", result.output);
    }
    fs::write(tools.root.join("sample.txt"), "modified\n")?;
    fs::write(tools.root.join(".env"), "sensitive\n")?;
    for (name, text) in [
        ("git_status", "sample.txt"),
        ("git_diff", "+modified"),
        ("git_log", "fixture commit"),
    ] {
        let result = invoke(&tools, name, json!({})).await?;
        assert!(
            result.success && result.output.contains(text),
            "{}",
            result.output
        );
        assert!(!result.output.contains("sensitive") && !result.output.contains(".env"));
    }
    Ok(())
}

#[tokio::test]
async fn real_process_fails_then_passes_only_after_a_patch() -> Result<()> {
    let (_tmp, tools) = fixture();
    fs::write(tools.root.join("fixture.flag"), "invalid")?;
    let failed = invoke(&tools, "run_process", command_args()).await?;
    assert!(!failed.success && failed.exit_code != Some(0));
    invoke(
        &tools,
        "apply_patch",
        json!({"path":"fixture.flag","old":"invalid","new":"valid"}),
    )
    .await?;
    let passed = invoke(&tools, "run_process", command_args()).await?;
    assert_eq!(passed.exit_code, Some(0), "{}", passed.output);
    assert!(passed.output.contains("1 passed"));
    Ok(())
}

#[tokio::test]
async fn child_output_is_drained_and_cancellation_is_prompt() -> Result<()> {
    let (_tmp, tools) = fixture();
    fs::write(tools.root.join("fixture.flag"), "large")?;
    let out = invoke(&tools, "run_process", command_args()).await?;
    assert!(out.truncated && out.output.len() <= MAX_OUTPUT);
    fs::write(tools.root.join("fixture.flag"), "wait")?;
    let prepared = tools.prepare(&call("run_process", command_args())).await?;
    let cancel = CancellationToken::new();
    let trigger = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        trigger.cancel()
    });
    let result =
        tokio::time::timeout(Duration::from_secs(4), tools.execute(prepared, cancel)).await?;
    assert!(result.unwrap_err().to_string().contains("cancelled"));
    Ok(())
}
