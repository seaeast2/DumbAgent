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
async fn batch_dependency_repair_needs_fresh_review_and_hashed_external_check() -> Result<()> {
    let (_dir, tools) = fixture();
    fs::write(tools.root.join("entry.cjs"), "module.exports = 0;")?;
    fs::write(
        tools.root.join("unchanged.test.cjs"),
        "require('node:test')('price',()=>require('node:assert/strict').equal(require('./entry.cjs'),9));",
    )?;
    let edit = json!({"path":"entry.cjs","edits":[{"old":"0","new":"require('./price.cjs')"}]});
    let omitted = json!({"path":"price.cjs","content":"module.exports = 9;"});
    let first = tools
        .prepare(&call(
            "apply_changes",
            json!({"files":[edit,omitted],"selected":["entry.cjs"]}),
        ))
        .await?;
    let old_state = first.state.clone();
    tools.execute(first, CancellationToken::new()).await?;
    assert!(!tools.root.join("price.cjs").exists());
    let check = call(
        "run_process",
        json!({"program":"node","args":["--test","--test-reporter=tap","unchanged.test.cjs"]}),
    );
    let prepared = tools.prepare(&check).await?;
    assert_eq!(
        prepared.state["test_inputs"]["unchanged.test.cjs"],
        json!(tools.file_digest("unchanged.test.cjs"))
    );
    assert!(prepared.preview.contains("검사 파일 SHA-256"));
    let failure = tools.execute(prepared, CancellationToken::new()).await?;
    assert!(
        !failure.success && failure.output.contains("price.cjs"),
        "{}",
        failure.output
    );
    let repair = call("apply_changes", json!({"files":[omitted]}));
    let mut stale = tools.prepare(&repair).await?;
    assert_ne!(old_state, stale.state);
    stale.state = old_state;
    assert!(
        tools
            .execute(stale, CancellationToken::new())
            .await
            .is_err()
    );
    assert!(!tools.root.join("price.cjs").exists());
    let fresh = tools.prepare(&repair).await?;
    assert!(fresh.preview.contains("price.cjs"));
    tools.execute(fresh, CancellationToken::new()).await?;
    let success = tools
        .execute(tools.prepare(&check).await?, CancellationToken::new())
        .await?;
    assert!(
        success.success && success.output.contains("# pass 1"),
        "{}",
        success.output
    );
    let stale = tools.prepare(&check).await?;
    fs::write(
        tools.root.join("unchanged.test.cjs"),
        "throw new Error('changed');",
    )?;
    assert!(
        tools
            .execute(stale, CancellationToken::new())
            .await
            .is_err()
    );
    Ok(())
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
async fn read_files_preserves_numbered_rows_and_explicit_order() -> Result<()> {
    let (_temp, tools) = fixture();
    fs::create_dir(tools.root.join("tests"))?;
    for (file, contents) in [
        ("tests/첫.js", "\u{feff}first\r\n\r\n끝\r\n"),
        ("b.js", "second\nlast"),
        ("third.js", "third"),
        ("d.js", "🙂"),
        ("extra.js", "never requested"),
    ] {
        fs::write(tools.root.join(file), contents)?;
    }
    let spec = tools
        .specs()
        .into_iter()
        .find(|s| s.name == "read_files")
        .unwrap();
    assert_eq!(spec.risk, Risk::Read);
    let files = ["b.js", "tests/첫.js", "d.js", "third.js"];
    let mut expected = String::new();
    for (index, file) in files.iter().enumerate() {
        expected.push_str(
            &invoke(&tools, "read_file", json!({"path":file}))
                .await?
                .output,
        );
        if index > 0 {
            let args = json!({"paths":&files[..=index]});
            spec.validate_args(&args)?;
            let result = invoke(&tools, "read_files", args).await?;
            assert!(result.success && !result.truncated);
            assert_eq!(result.output, expected);
            assert!(!result.output.contains("never requested"));
        }
    }
    Ok(())
}

#[tokio::test]
async fn read_files_rejects_ambiguous_partial_and_sensitive_inputs() -> Result<()> {
    let (temp, tools) = fixture();
    for args in [
        json!({"paths":[]}),
        json!({"paths":["a"]}),
        json!({"paths":["a","b","c","d","e"]}),
        json!({"paths":["a","a"]}),
        json!({"paths":["test/a.js","TEST\\A.js"]}),
        json!({"paths":["a",null]}),
        json!({"paths":["a","*.js"]}),
        json!({"paths":["a","../outside"]}),
        json!({"paths":["a","/outside"]}),
        json!({"paths":["a",".ENV"]}),
        json!({"paths":["a","b"],"start":1}),
    ] {
        assert!(
            tools
                .prepare(&call("read_files", args.clone()))
                .await
                .is_err(),
            "{args}"
        );
    }
    fs::write(tools.root.join("ok.js"), "prefix_only")?;
    fs::write(tools.root.join("blocked.js"), "ignored")?;
    fs::write(
        tools.root.join("settings.js"),
        "ACCESS_TOKEN=synthetic_only",
    )?;
    fs::write(tools.root.join("empty.js"), "\u{feff}")?;
    fs::write(tools.root.join("binary.js"), [0, 5])?;
    fs::write(tools.root.join("invalid.js"), [255])?;
    fs::create_dir(tools.root.join("folder"))?;
    fs::write(temp.path().join("outside"), "outside")?;
    fs::hard_link(temp.path().join("outside"), tools.root.join("alias.js"))?;
    let request = |file: &str| call("read_files", json!({"paths":["ok.js",file]}));
    let pending = tools.prepare(&request("blocked.js")).await?;
    fs::write(tools.root.join(".ignore"), "blocked.js\n")?;
    assert!(
        tools
            .execute(pending, CancellationToken::new())
            .await
            .is_err()
    );
    for file in [
        "settings.js",
        "blocked.js",
        "missing.js",
        "folder",
        "alias.js",
        "empty.js",
        "binary.js",
        "invalid.js",
    ] {
        let pending = tools.prepare(&request(file)).await?;
        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        let error = tools
            .execute_stream(pending, CancellationToken::new(), tx)
            .await
            .unwrap_err();
        let message = format!("{error:#}");
        assert!(!message.contains("prefix_only") && !message.contains("synthetic_only"));
        assert!(rx.try_recv().is_err());
    }
    let pending = tools.prepare(&request("blocked.js")).await?;
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert!(
        tools
            .execute(pending, cancel)
            .await
            .unwrap_err()
            .to_string()
            .contains("cancelled")
    );
    Ok(())
}

#[tokio::test]
async fn read_files_refuses_to_truncate_any_member_or_the_combined_result() -> Result<()> {
    let (_temp, tools) = fixture();
    let input = json!({"paths":["a","b"]});
    let width = MAX_OUTPUT / 2 - "a:1: \n".len();
    fs::write(tools.root.join("a"), "A".repeat(width))?;
    fs::write(tools.root.join("b"), "B".repeat(width))?;
    let exact = invoke(&tools, "read_files", input.clone()).await?;
    assert_eq!(exact.output.len(), MAX_OUTPUT);
    fs::write(tools.root.join("b"), "B".repeat(width + 1))?;
    assert!(invoke(&tools, "read_files", input.clone()).await.is_err());
    fs::write(tools.root.join("a"), "small")?;
    for data in [
        "x\n".repeat(201),
        "x".repeat(MAX_OUTPUT - 128),
        "한".repeat(MAX_OUTPUT / 3 + 1),
    ] {
        fs::write(tools.root.join("b"), data)?;
        assert!(invoke(&tools, "read_files", input.clone()).await.is_err());
    }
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
        #[cfg(windows)]
        "tree" => {
            use std::os::windows::{fs::OpenOptionsExt, process::CommandExt};
            let leaf = std::env::var_os("DUMBAGENT_TEST_LEAF").is_some();
            let _lock = fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .share_mode(0)
                .open(if leaf { "leaf.lock" } else { "parent.lock" })
                .unwrap();
            if leaf {
                std::thread::sleep(Duration::from_secs(30));
            } else {
                let status = std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", "tests::project_test_command"])
                    .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
                    .env("DUMBAGENT_TEST_LEAF", "1")
                    .status()
                    .unwrap();
                assert!(status.success());
            }
        }
        #[cfg(windows)]
        "limits" => {
            use windows_sys::Win32::System::JobObjects::{
                JOB_OBJECT_LIMIT_JOB_MEMORY, JOB_OBJECT_LIMIT_JOB_TIME,
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
                JobObjectExtendedLimitInformation, QueryInformationJobObject,
            };
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            // SAFETY: NULL selects this child process' own job. info is a
            // writable buffer of exactly the declared structure size.
            let ok = unsafe {
                QueryInformationJobObject(
                    std::ptr::null_mut(),
                    JobObjectExtendedLimitInformation,
                    std::ptr::from_mut(&mut info).cast(),
                    size_of_val(&info) as u32,
                    std::ptr::null_mut(),
                )
            };
            assert_ne!(ok, 0);
            let expected = JOB_OBJECT_LIMIT_JOB_MEMORY
                | JOB_OBJECT_LIMIT_JOB_TIME
                | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            assert_eq!(info.BasicLimitInformation.LimitFlags & expected, expected);
            assert_eq!(info.BasicLimitInformation.PerJobUserTimeLimit, 50_000_000);
            assert_eq!(info.JobMemoryLimit, 512 * 1024 * 1024);
        }
        _ => assert_eq!(config, "valid"),
    }
}

fn command_args() -> Value {
    json!({"program":std::env::current_exe().unwrap(),"args":["--exact","tests::project_test_command","--nocapture"]})
}

// Fixed public fixtures only. These programs never run model-produced source.
#[tokio::test]
async fn five_cross_module_batches_pass_minimal_and_independent_regressions() -> Result<()> {
    let cases = [
        (
            "exports.get = p => p",
            "get",
            "lookup",
            "f(1)===1",
            "f('ok')==='ok'",
        ),
        (
            "exports.acceptPort = p => p > 0 && p < 65536",
            "acceptPort",
            "validPort",
            "f(65535)",
            "!f(65536) && !f(0)",
        ),
        (
            "exports.line = s => s.trimStart().startsWith('#')",
            "line",
            "comment",
            "f(' #')",
            "!f('abc#') && f('\\t#')",
        ),
        (
            "exports.split = s => s.slice(s.indexOf('=')+1)",
            "split",
            "value",
            "f('a=b=c')==='b=c'",
            "f('a=')==='' && f('a===')==='=='",
        ),
        (
            "exports.strip = s => s.replace(/^\\uFEFF/,'')",
            "strip",
            "bom",
            "f('\\uFEFF한')==='한'",
            "f('한\\r\\n')==='한\\r\\n'",
        ),
    ];
    for ((code, old, new, quick, full), count) in cases.into_iter().zip([2, 3, 4, 5, 5]) {
        let (_dir, tools) = fixture();
        let mut original = vec![("lib.cjs".to_owned(), code.to_owned())];
        let mut regression = String::new();
        for n in 1..count {
            let path = format!("consumer{n}.cjs");
            original.push((
                path.clone(),
                format!("module.exports = require('./lib.cjs').{old}"),
            ));
            regression.push_str(&format!(
                "{{const f=require('./{path}');require('node:assert/strict').ok({full})}}\n"
            ));
        }
        for (path, contents) in &original {
            fs::write(tools.root.join(path), contents)?;
        }
        let focused =
            format!("const f=require('./lib.cjs').{new};require('node:assert/strict').ok({quick})");
        fs::write(tools.root.join("focused.cjs"), &focused)?;
        fs::write(tools.root.join("regression.cjs"), &regression)?;
        let files: Vec<_> = original
            .iter()
            .map(|(path, _)| json!({"path":path,"edits":[{"old":old,"new":new}]}))
            .collect();
        let selected: Vec<_> = original[..count - 1].iter().map(|(p, _)| p).collect();
        let omitted = &original[count - 1].0;
        let partial = invoke(
            &tools,
            "apply_changes",
            json!({"files":files,"selected":selected}),
        )
        .await?;
        assert!(partial.success && partial.output.contains(omitted));
        let run = |name: &str| {
            invoke(
                &tools,
                "run_process",
                json!({"program":"node","args":[name]}),
            )
        };
        assert!(run("focused.cjs").await?.success, "{old}: minimal");
        let failed = run("regression.cjs").await?;
        assert!(
            !failed.success && failed.output.contains("f is not a function"),
            "{old}: missing {omitted}: {}",
            failed.output
        );
        // Restore the rejected selection. Review and apply the full batch afresh.
        tools.restore(&partial.checkpoint.unwrap())?;
        for (path, contents) in &original {
            assert_eq!(&fs::read_to_string(tools.root.join(path))?, contents);
        }
        let result = invoke(&tools, "apply_changes", json!({"files":files})).await?;
        assert!(result.success && result.output.contains("Checks not run"));
        for name in ["focused.cjs", "regression.cjs"] {
            let check = run(name).await?;
            assert!(check.success, "{old}: {name}: {}", check.output);
        }
        tools.restore(&result.checkpoint.unwrap())?;
        for (path, contents) in &original {
            assert_eq!(&fs::read_to_string(tools.root.join(path))?, contents);
        }
        assert_eq!(fs::read_to_string(tools.root.join("focused.cjs"))?, focused);
        assert_eq!(
            fs::read_to_string(tools.root.join("regression.cjs"))?,
            regression
        );
    }
    Ok(())
}

#[tokio::test]
async fn language_server_requires_workspace_registration_and_rejects_external_locations()
-> Result<()> {
    let (temp, local) = fixture();
    let body = "/*한😀*/ fn target() {}\r\n";
    fs::write(local.root.join("lib.rs"), body)?;
    fs::write(temp.path().join("outside.rs"), body)?;
    let column = "/*한😀*/ fn ".encode_utf16().count() + 1;
    let request = call(
        "lsp_symbol",
        json!({"kind":"definition","path":"lib.rs","line":1,"column":column,"sha256":digest(body.as_bytes())}),
    );
    assert!(local.prepare(&request).await.is_err());
    let mut split = request.clone();
    split.args["column"] = json!(5);
    let node = local
        .prepare(&call(
            "run_process",
            json!({"program":"node","args":["--version"]}),
        ))
        .await?;
    let server = LanguageServer {
        workspace: local.root.clone(),
        executable: PathBuf::from(node.state["program"].as_str().unwrap()),
        language: "rust".into(),
        args: vec![
            "-e".into(),
            include_str!("../tests/fixtures/lsp.cjs").into(),
        ],
    };
    let tools = local.with_language_servers(vec![server]);
    assert!(tools.prepare(&split).await.is_err());
    let prepared = tools.prepare(&request).await?;
    assert!(prepared.preview.contains("SHA-256"));
    let output = tools
        .execute(prepared.clone(), CancellationToken::new())
        .await?;
    let value: Value = serde_json::from_str(&output.output)?;
    assert_eq!(value["ignored"], 2, "{value}");
    assert_eq!(value["hits"][0]["excerpt"], "target");
    fs::write(tools.root.join("lib.rs"), "fn changed(){}")?;
    assert!(
        tools
            .execute(prepared, CancellationToken::new())
            .await
            .is_err()
    );
    Ok(())
}

#[tokio::test]
async fn isolation_is_explicit_and_unavailable_requirements_block_launch() -> Result<()> {
    let (_dir, tools) = fixture();
    let request = call("run_process", command_args());
    let original = tools.prepare(&request).await?;
    assert!(
        original.preview.contains("네트워크 격리 없음") && original.preview.contains("SHA-256")
    );
    let restricted = tools
        .clone()
        .with_process_requirements(ProcessRequirements {
            offline: true,
            ..Default::default()
        });
    assert!(restricted.prepare(&request).await.is_err());
    assert!(
        restricted
            .execute(original, CancellationToken::new())
            .await
            .is_err()
    );
    for limits in [
        json!({"workspace_only":true}),
        json!({"offline":true}),
        json!({"cpu_seconds":0}),
        json!({"memory_mib":0}),
        json!({"mystery":true}),
    ] {
        let mut req = request.clone();
        req.args["requirements"] = limits;
        assert!(tools.prepare(&req).await.is_err());
    }
    fs::write(
        tools.root.join("fixture.flag"),
        if cfg!(windows) { "limits" } else { "valid" },
    )?;
    #[cfg(windows)]
    let tools = tools.with_process_requirements(ProcessRequirements {
        memory_mib: Some(512),
        cpu_seconds: Some(8),
        ..Default::default()
    });
    let mut request = request;
    #[cfg(windows)]
    {
        request.args["requirements"] = json!({"memory_mib":1024,"cpu_seconds":5});
    }
    #[cfg(unix)]
    {
        request.args["requirements"] = json!({});
    }
    let checked = tools.prepare(&request).await?;
    #[cfg(windows)]
    {
        assert_eq!(checked.state["requirements"]["memory_mib"], 512);
        assert_eq!(checked.state["requirements"]["cpu_seconds"], 5);
    }
    let (tx, mut rx) = tokio::sync::mpsc::channel(8);
    let result = tools
        .execute_stream(checked, CancellationToken::new(), tx)
        .await?;
    assert!(result.success);
    let mut streamed = String::new();
    while let Some(line) = rx.recv().await {
        streamed.push_str(&line);
    }
    assert!(streamed.contains("stdout") && streamed.contains("passed"));
    Ok(())
}

#[tokio::test]
async fn path_projection_rechecks_private_and_ignored_parents() -> Result<()> {
    let (_dir, tools) = fixture();
    fs::create_dir(tools.root.join("src"))?;
    fs::write(tools.root.join(".ignore"), "hidden\n")?;
    fs::write(tools.root.join("src/hidden"), "skipped")?;
    fs::write(tools.root.join("src/.ENV.local"), "excluded")?;
    fs::write(tools.root.join("src/read.rs"), "read")?;
    assert_eq!(tools.list_directory("")?, vec!["src/", ".ignore"]);
    assert_eq!(tools.list_directory("src/")?, vec!["src/read.rs"]);
    assert!(tools.list_directory("../").is_err());
    fs::write(tools.root.join(".ignore"), "src/\n")?;
    assert!(tools.list_directory("src").is_err());
    Ok(())
}

#[tokio::test]
async fn replacing_program_after_approval_denies_execution() -> Result<()> {
    let (temp, tools) = fixture();
    let exe = temp.path().join("program.exe");
    fs::copy(std::env::current_exe()?, &exe)?;
    let proposal = tools
        .prepare(&call("run_process", json!({"program":exe,"args":[]})))
        .await?;
    fs::write(exe, "invalid replacement")?;
    let err = tools
        .execute(proposal, CancellationToken::new())
        .await
        .unwrap_err();
    assert!(err.to_string().contains("command changed"));
    Ok(())
}

#[cfg(windows)]
#[tokio::test]
async fn a_junction_cannot_redirect_an_approved_edit() -> Result<()> {
    let (temp, tools) = fixture();
    let folder = tools.root.join("src");
    let outside = temp.path().join("outside");
    fs::create_dir(&folder)?;
    fs::create_dir(&outside)?;
    for path in [&folder, &outside] {
        fs::write(path.join("main.rs"), "same")?;
    }
    let proposal = tools
        .prepare(&call(
            "apply_patch",
            json!({"path":"src/main.rs","old":"same","new":"changed"}),
        ))
        .await?;
    fs::rename(&folder, tools.root.join("old"))?;
    let link = temp.path().join("한글 프로젝트/src");
    let result = std::process::Command::new("cmd.exe")
        .args(["/d", "/c", "mklink", "/J"])
        .arg(&link)
        .arg(&outside)
        .output()?;
    assert!(
        result.status.success(),
        "cannot create test junction: {result:?}"
    );
    assert!(tools.read_attachment("src/main.rs", 128).is_err());
    assert!(
        tools
            .execute(proposal, CancellationToken::new())
            .await
            .is_err()
    );
    assert_eq!(fs::read_to_string(outside.join("main.rs"))?, "same");
    fs::remove_dir(link)?;
    Ok(())
}

#[tokio::test]
async fn batch_rejects_duplicates_overlap_binary_aliases_and_replacement() -> Result<()> {
    let (_dir, tools) = fixture();
    fs::write(tools.root.join("one.rs"), "body aba")?;
    fs::write(tools.root.join("two.rs"), [0, 1, 0])?;
    for files in [
        json!([{"path":"one.rs","edits":[{"old":"a","new":"b"}]}]),
        json!([{"path":"one.rs","edits":[{"old":"body","new":"f"},{"old":"ody","new":"g"}]}]),
        json!([{"path":"one.rs","edits":[{"old":"body","new":"f"}]},{"path":"ONE.rs","content":"shadow"}]),
        json!([{"path":"one.rs","edits":[],"content":""}]),
        json!([{"path":"../outside","content":"write"}]),
        json!([{"path":"two.rs","edits":[{"old":"x","new":""}]}]),
        json!([{"path":"test.md","content":"x".repeat(70*1024)}]),
    ] {
        let request = call("apply_changes", json!({"files":files}));
        assert!(tools.prepare(&request).await.is_err());
    }
    let ready = tools
        .prepare(&call(
            "apply_patch",
            json!({"path":"one.rs","old":"body","new":"f"}),
        ))
        .await?;
    fs::rename(tools.root.join("one.rs"), tools.root.join("old.rs"))?;
    fs::write(tools.root.join("one.rs"), "body aba")?;
    assert!(
        tools
            .execute(ready, CancellationToken::new())
            .await
            .is_err()
    );
    assert_eq!(fs::read_to_string(tools.root.join("one.rs"))?, "body aba");
    Ok(())
}

#[tokio::test]
async fn selections_bind_approval_and_preserve_mixed_newlines() -> Result<()> {
    let (_dir, tools) = fixture();
    let file = tools.root.join("one.rs");
    let original = "\u{feff}// 예제\r\nfn old() { tail(); }\n";
    fs::write(&file, original)?;
    let mut request = call(
        "apply_changes",
        json!({"files":[
        {"path":"two.rs","content":"created"},
        {"path":"one.rs","edits":[{"old":"old","new":"long_name"},{"old":"tail","new":"short"}]},
        {"path":"spec.rs","content":"omitted"}
    ],"checks":["cargo test"]}),
    );
    let all = tools.prepare(&request).await?;
    request.args["selected"] = json!(["one.rs", "two.rs"]);
    let selected = tools.prepare(&request).await?;
    assert_ne!(all.state, selected.state);
    assert!(selected.preview.contains("mixed") && selected.preview.contains("UTF-8 BOM"));
    let mut forged = all;
    forged.call = request;
    assert!(
        tools
            .execute(forged, CancellationToken::new())
            .await
            .is_err()
    );
    let applied = tools.execute(selected, CancellationToken::new()).await?;
    assert!(applied.output.contains("spec.rs") && !tools.root.join("spec.rs").exists());
    assert_eq!(
        fs::read_to_string(&file)?,
        "\u{feff}// 예제\r\nfn long_name() { short(); }\n"
    );
    let id = applied.checkpoint.unwrap();
    assert!(tools.preview_restore(&id)?.contains("-fn long_name"));
    fs::rename(
        tools.root.join("two.rs"),
        tools.root.join("original_two.rs"),
    )?;
    fs::write(tools.root.join("two.rs"), "created")?;
    assert!(tools.restore(&id).is_err());
    assert_eq!(fs::read_to_string(&file)?, original);
    assert_eq!(fs::read_to_string(tools.root.join("two.rs"))?, "created");
    assert!(tools.recovery_status()?.contains("two.rs: conflict"));
    Ok(())
}

#[tokio::test]
async fn syntax_navigation_filters_strings_comments_ignored_and_generated_code() -> Result<()> {
    let (_dir, tools) = fixture();
    for (rel, source) in [
        (
            "settings.rs",
            include_str!("../tests/fixtures/navigation/settings.rs"),
        ),
        (
            "example.rs",
            include_str!("../tests/fixtures/navigation/example.rs"),
        ),
        (
            "app.rs",
            include_str!("../tests/fixtures/navigation/app.rs"),
        ),
        ("ignored.rs", "fn read() {}"),
        ("a.generated.rs", "fn read() {}"),
        (".ignore", "ignored.rs\n"),
    ] {
        fs::write(tools.root.join(rel), source)?;
    }
    let gold: Value =
        serde_json::from_str(include_str!("../tests/fixtures/navigation/expected.json"))?;
    for expected in gold["definitions"].as_array().unwrap() {
        let result = invoke(&tools, "find_symbol", json!({"name":expected[0]})).await?;
        let received: Value = serde_json::from_str(&result.output)?;
        let hits = received["hits"].as_array().unwrap();
        assert!(
            hits.iter().any(|hit| hit["kind"] == "definition"
                && hit["path"] == expected[1]
                && hit["start"]["line"] == expected[2]),
            "expected {expected} in {received}"
        );
    }
    let result = invoke(&tools, "find_symbol", json!({"name":"read"})).await?;
    let parsed: Value = serde_json::from_str(&result.output)?;
    let hits = parsed["hits"].as_array().unwrap();
    assert_eq!(parsed["ambiguous"], true);
    assert_eq!(hits.iter().filter(|h| h["kind"] == "definition").count(), 2);
    assert!(
        hits.iter()
            .any(|h| h["kind"] == "call" && h["path"] == "app.rs" && h["start"]["line"] == 5)
    );
    assert!(!hits.iter().any(|h| h["path"] == "ignored.rs"
        || h["path"] == "a.generated.rs"
        || (h["path"] == "app.rs" && matches!(h["start"]["line"].as_u64(), Some(3 | 4)))));
    Ok(())
}

#[tokio::test]
async fn navigation_updates_on_edit_move_ignore_and_delete() -> Result<()> {
    let (_dir, tools) = fixture();
    fs::write(tools.root.join("file.rs"), "fn ping() {}")?;
    let find = || invoke(&tools, "find_symbol", json!({"name":"ping"}));
    let before = find().await?.output;
    assert!(before.contains("file.rs"));
    fs::write(tools.root.join("file.rs"), "fn other() { ping(); }")?;
    let changed = find().await?.output;
    assert!(changed.contains("\"call\"") && !changed.contains("\"definition\""));
    fs::rename(tools.root.join("file.rs"), tools.root.join("renamed.rs"))?;
    assert!(find().await?.output.contains("renamed.rs"));
    fs::write(tools.root.join(".gitignore"), "renamed.rs")?;
    assert!(!find().await?.output.contains("renamed.rs"));
    fs::write(tools.root.join(".gitignore"), "")?;
    fs::remove_file(tools.root.join("renamed.rs"))?;
    assert!(!find().await?.output.contains("renamed.rs"));
    Ok(())
}

#[tokio::test]
async fn utf16_positions_and_multi_language_diagnostics() -> Result<()> {
    let (_dir, tools) = fixture();
    let source = "// 제목\r\n/* 한글😀 */ fn load() {}\r\n";
    for (path, body) in [
        ("lib.rs", source),
        ("example.cs", "class Config { public void load() {} }"),
        ("example.cpp", "void load() {}"),
    ] {
        fs::write(tools.root.join(path), body)?;
        let result = invoke(&tools, "find_symbol", json!({"name":"load","path":path})).await?;
        let parsed: Value = serde_json::from_str(&result.output)?;
        let hit: SymbolHit = serde_json::from_value(parsed["hits"][0].clone())?;
        assert_eq!(hit.kind, SymbolKind::Definition, "{parsed}");
        assert_eq!(&body[hit.start.byte..hit.end.byte], "load");
        if path == "lib.rs" {
            assert_eq!(hit.start.line, 2);
            assert_eq!(
                hit.start.column,
                "/* 한글😀 */ fn ".encode_utf16().count() + 1
            );
        }
    }
    fs::write(tools.root.join("lib.rs"), "fn load( {")?;
    let result = invoke(
        &tools,
        "find_symbol",
        json!({"name":"load","path":"lib.rs"}),
    )
    .await?;
    let parsed: Value = serde_json::from_str(&result.output)?;
    assert!(!parsed["diagnostics"].as_array().unwrap().is_empty());
    Ok(())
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

#[cfg(windows)]
#[tokio::test]
async fn cancellation_releases_parent_and_descendant_locks_before_returning() -> Result<()> {
    let (_tmp, tools) = fixture();
    fs::write(tools.root.join("fixture.flag"), "tree")?;
    let prepared = tools.prepare(&call("run_process", command_args())).await?;
    let cancel = CancellationToken::new();
    let run = tools.execute(prepared, cancel.clone());
    tokio::pin!(run);
    let paths = [tools.root.join("parent.lock"), tools.root.join("leaf.lock")];
    let ready = async {
        while !paths.iter().all(|path| path.exists()) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::select! {
        result = &mut run => panic!("test tree ended prematurely: {result:?}"),
        ready = tokio::time::timeout(Duration::from_secs(15), ready) => ready?,
    }
    for path in &paths {
        assert_eq!(
            fs::File::open(path).unwrap_err().raw_os_error(),
            Some(windows_sys::Win32::Foundation::ERROR_SHARING_VIOLATION as i32)
        );
    }
    cancel.cancel();
    let result = tokio::time::timeout(Duration::from_secs(5), run).await?;
    assert_eq!(result.unwrap_err().to_string(), "cancelled");
    // Do not retry, poll or sleep here. Returning from cancellation is the
    // boundary at which the next check can reopen these exact files.
    for path in paths {
        fs::File::open(&path).with_context(|| format!("still locked: {}", path.display()))?;
    }
    Ok(())
}

#[tokio::test]
async fn calculator_is_read_only_and_keeps_decimal_precision() -> Result<()> {
    let (_dir, tools) = fixture();
    let spec = tools
        .specs()
        .into_iter()
        .find(|s| s.name == "calculator")
        .unwrap();
    assert_eq!(spec.risk, Risk::Read);
    for (expr, expected) in [
        ("80000 * (1 - 15%) * 1.10 / 4", "18700"),
        ("3×1200+2×2300", "8200"),
        ("0.1 + 0.2", "0.3"),
        ("-1 ÷ (2 * 100)", "-0.005"),
        ("(1 / 3) * 3", "1"),
        ("2 / 6", "1/3"),
        ("9007199254740992 + 1", "9007199254740993"),
        ("1 - -2 * .5", "2"),
    ] {
        let args = json!({"expression":expr});
        spec.validate_args(&args)?;
        assert_eq!(invoke(&tools, "calculator", args).await?.output, expected);
    }
    for args in [
        json!({}),
        json!({"expression":0}),
        json!({"expression":"1","x":1}),
        json!({"expression":"1".repeat(257)}),
    ] {
        assert!(spec.validate_args(&args).is_err());
    }
    for expr in [
        "",
        "1/(2-2)",
        "1; exit",
        "NaN",
        "(1",
        "2 3",
        "0.1.2",
        ".",
        "1 +",
        "1%%",
        &"(".repeat(32),
        &"1".repeat(257),
    ] {
        assert!(
            invoke(&tools, "calculator", json!({"expression":expr}))
                .await
                .is_err(),
            "{expr}"
        );
    }
    Ok(())
}
