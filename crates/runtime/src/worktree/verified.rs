//! Opt-in transfer of exactly the reviewed and checked text tree. Keep the
//! existing manual file picker independent from this stricter contract.
use super::*;

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct Snapshot {
    tree: String,
    base_sha256: String,
    main_head: String,
    fork_head: String,
    main_fingerprint: String,
    fingerprint: String,
}

#[derive(Serialize, Deserialize)]
struct Check {
    check_id: String,
    snapshot: Snapshot,
    fingerprint: String,
    command_sha256: String,
    output_sha256: String,
    success: bool,
    exit_code: Option<i32>,
    truncated: bool,
    // Missing on legacy checks. Their command status is still displayable,
    // but they cannot certify a transfer without fresh test evidence.
    passed: Option<usize>,
    // An empty set means discovery. None means incomplete or legacy inputs.
    test_inputs: Option<Files>,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct Binding {
    pub review_id: String,
    pub command_sha256: String,
    #[serde(default)]
    pub passed: usize,
    check_sha256: String,
}

fn hash(value: &impl Serialize) -> Result<String> {
    Ok(digest(&serde_json::to_vec(value)?))
}

async fn capture(
    rt: &Runtime,
    dir: &Path,
    changes: &Files,
    cancel: CancellationToken,
) -> Result<(Snapshot, Files)> {
    let main = scan_files(
        rt.local.clone(),
        rt.config.workspace.clone(),
        cancel.clone(),
    )
    .await?;
    ensure!(!cancel.is_cancelled(), "작업 트리 확인 취소");
    let id = dir
        .file_name()
        .and_then(|s| s.to_str())
        .context("작업 트리 ID 누락")?;
    let gitdir = check_owner(rt, dir, id)?;
    let snapshot = Snapshot {
        tree: id.to_owned(),
        base_sha256: hash(&base_for(rt, dir)?)?,
        main_head: selection::verified_head(&rt.config.workspace.join(".git"))?,
        fork_head: selection::verified_head(&gitdir)?,
        main_fingerprint: hash(&main)?,
        fingerprint: hash(changes)?,
    };
    Ok((snapshot, main))
}

pub(super) async fn snapshot(
    rt: &Runtime,
    dir: &Path,
    cancel: CancellationToken,
) -> Result<Snapshot> {
    let changes = inventory(rt, dir, cancel.clone()).await?;
    Ok(capture(rt, dir, &changes, cancel).await?.0)
}

fn test_inputs(call: &ToolCall, command: &Value) -> Option<Files> {
    let program = call.args["program"].as_str()?;
    let args: Vec<String> = serde_json::from_value(call.args["args"].clone()).ok()?;
    agent_core::CheckRun::explicit_test_files(program, &args)
        .into_iter()
        .map(|path| {
            let sha = command["test_inputs"][&path].as_str()?;
            Some((path, sha.to_owned()))
        })
        .collect()
}

pub(super) fn record(
    dir: &Path,
    snapshot: Snapshot,
    check_id: String,
    command: &Value,
    call: &ToolCall,
    result: &ToolResult,
) -> Result<()> {
    save(
        &dir.join("check.json"),
        &Check {
            check_id,
            fingerprint: snapshot.fingerprint.clone(),
            snapshot,
            command_sha256: hash(command)?,
            output_sha256: digest(result.output.as_bytes()),
            success: result.success,
            exit_code: result.exit_code,
            truncated: result.truncated,
            passed: agent_core::verified_test_count(call, result),
            test_inputs: test_inputs(call, command),
        },
    )
}

// A passing command does not certify a subset of the changes, or a target
// with local dependencies that were absent from the tested checkout.
fn assess_snapshot(
    review: &Review,
    check: &Check,
    observed: &Snapshot,
    mut main: Files,
    changes: &Files,
) -> (bool, bool) {
    let current = check.snapshot == *observed
        && check.fingerprint == observed.fingerprint
        && review.main_head == observed.main_head
        && review.fork_head == observed.fork_head;
    // A modified test cannot certify its own change. When the patch contains
    // tests, require an explicit separate suite unchanged in both checkouts.
    let evidence = check.test_inputs.as_ref().is_some_and(|tests| {
        let changed_test = review
            .eligible
            .keys()
            .any(|path| agent_core::CheckRun::test_path(path));
        (!changed_test || !tests.is_empty())
            && tests.iter().all(|(path, hash)| {
                !review.eligible.contains_key(path)
                    && main.get(path) == Some(hash)
                    && changes.get(path) == Some(hash)
            })
    });
    main.extend(review.eligible.clone());
    let verified = current
        && check.success
        && check.exit_code == Some(0)
        && !check.truncated
        && check.passed.is_some_and(|n| n > 0)
        && evidence
        && (1..=32).contains(&review.eligible.len())
        && main == *changes;
    (current, verified)
}

pub(super) async fn assess(
    rt: &Runtime,
    dir: &Path,
    review: &Review,
    raw: &Value,
    changes: &Files,
    cancel: CancellationToken,
) -> Result<(bool, Option<Binding>)> {
    // A legacy or interrupted check can still be displayed. It never
    // supplies evidence of a verified transfer.
    let Ok(check) = serde_json::from_value::<Check>(raw.clone()) else {
        return Ok((false, None));
    };
    let (snapshot, main) = capture(rt, dir, changes, cancel).await?;
    let (current, verified) = assess_snapshot(review, &check, &snapshot, main, changes);
    if !verified {
        return Ok((current, None));
    }
    Ok((
        true,
        Some(Binding {
            review_id: review
                .verification
                .as_ref()
                .map(|v| v.review_id.clone())
                .unwrap_or_else(|| Uuid::new_v4().to_string()),
            command_sha256: check.command_sha256,
            passed: check.passed.context("실행한 시험 통과 건수 누락")?,
            check_sha256: hash(raw)?,
        }),
    ))
}

/// Called for preview and again under the checkout lease before the write.
pub(super) async fn authorize(
    rt: &Runtime,
    dir: &Path,
    selected: &Files,
    cancel: CancellationToken,
) -> Result<Binding> {
    let review: Review = load(&dir.join("review.json"))?;
    let previous = review.verification.as_ref().context(
        "검증된 대안이 없습니다. 원본 상태와 변경 범위를 확인하고 검사 통과 후 다시 검토하세요",
    )?;
    ensure!(
        *selected == review.eligible,
        "검사한 변경 전체를 선택하세요. 일부 파일만 반영할 수 없습니다"
    );
    let raw: Value = load(&dir.join("check.json"))?;
    let changes = inventory(rt, dir, cancel.clone()).await?;
    let (_, current) = assess(rt, dir, &review, &raw, &changes, cancel).await?;
    ensure!(
        current.as_ref() == Some(previous),
        "검사나 원본·작업 트리가 변경되었습니다. 현재 상태를 검사하고 다시 검토하세요"
    );
    current.context("현재 검사 상태를 확인할 수 없습니다")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_tests_requires_a_distinct_explicit_suite_with_matching_hashes() -> Result<()> {
        let suite = "other.test.cjs";
        let modified = "modified.test.cjs";
        let main = Files::from([
            (modified.into(), digest(b"before")),
            (suite.into(), digest(b"independent")),
        ]);
        let mut changes = main.clone();
        changes.insert(modified.into(), digest(b"after"));
        let review = Review {
            base: "a".repeat(40),
            main_head: "b".repeat(40),
            fork_head: "c".repeat(40),
            eligible: Files::from([(modified.into(), changes[modified].clone())]),
            verification: None,
        };
        let snapshot = Snapshot {
            tree: Uuid::new_v4().to_string(),
            base_sha256: digest(b"base"),
            main_head: review.main_head.clone(),
            fork_head: review.fork_head.clone(),
            main_fingerprint: hash(&main)?,
            fingerprint: hash(&changes)?,
        };
        let call = |args: &[&str]| ToolCall {
            name: "run_process".into(),
            args: json!({"program":"node","args":args}),
        };
        let temp = tempfile::tempdir()?;
        let dir = temp.path().canonicalize()?;
        let result = ToolResult {
            exit_code: Some(0),
            ..ToolResult::ok("# pass 1\n# fail 0")
        };
        for (argv, inputs, valid) in [
            (vec!["--test"], Files::new(), false),
            (vec!["--test", modified], review.eligible.clone(), false),
            (vec!["--test", suite], Files::new(), false),
            (
                vec!["--test", suite],
                Files::from([(suite.into(), digest(b"stale"))]),
                false,
            ),
            (vec!["--test", suite, modified], changes.clone(), false),
            (vec!["--test", suite], main.clone(), true),
        ] {
            record(
                &dir,
                snapshot.clone(),
                Uuid::new_v4().to_string(),
                &json!({"test_inputs":inputs}),
                &call(&argv),
                &result,
            )?;
            let check = load(&dir.join("check.json"))?;
            assert_eq!(
                assess_snapshot(&review, &check, &snapshot, main.clone(), &changes),
                (true, valid),
                "{argv:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn check_covers_both_heads_every_dependency_and_a_complete_result() -> Result<()> {
        let main = Files::from([
            ("api.rs".into(), digest(b"old")),
            ("config.rs".into(), digest(b"config")),
        ]);
        let proposed = Files::from([("api.rs".into(), digest(b"new"))]);
        let mut changes = main.clone();
        changes.extend(proposed.clone());
        let review = Review {
            base: "a".repeat(40),
            main_head: "b".repeat(40),
            fork_head: "c".repeat(40),
            eligible: proposed,
            verification: None,
        };
        let snapshot = Snapshot {
            tree: Uuid::new_v4().to_string(),
            base_sha256: digest(b"base"),
            main_head: review.main_head.clone(),
            fork_head: review.fork_head.clone(),
            main_fingerprint: hash(&main)?,
            fingerprint: hash(&changes)?,
        };
        let mut check = Check {
            check_id: Uuid::new_v4().to_string(),
            fingerprint: snapshot.fingerprint.clone(),
            snapshot: snapshot.clone(),
            command_sha256: digest(b"command"),
            output_sha256: digest(b"result"),
            success: true,
            exit_code: Some(0),
            truncated: false,
            passed: Some(2),
            test_inputs: Some(Files::new()),
        };
        let assess = |check: &Check, observed: &Snapshot| {
            assess_snapshot(&review, check, observed, main.clone(), &changes)
        };
        assert_eq!(assess(&check, &snapshot), (true, true));
        check.test_inputs = None;
        assert_eq!(assess(&check, &snapshot), (true, false));
        check.test_inputs = Some(review.eligible.clone());
        assert_eq!(assess(&check, &snapshot), (true, false));
        check.test_inputs = Some(Files::new());
        for field in [
            "tree",
            "base_sha256",
            "main_head",
            "fork_head",
            "main_fingerprint",
            "fingerprint",
        ] {
            let mut changed = json!(snapshot);
            changed[field] = json!("different");
            assert_eq!(
                assess(&check, &serde_json::from_value(changed)?),
                (false, false),
                "{field}"
            );
        }
        check.truncated = true;
        assert_eq!(assess(&check, &snapshot), (true, false));
        check.truncated = false;
        check.exit_code = None;
        assert_eq!(assess(&check, &snapshot), (true, false));
        check.exit_code = Some(0);
        check.passed = Some(0);
        assert_eq!(assess(&check, &snapshot), (true, false));
        let mut legacy = json!(check);
        legacy.as_object_mut().unwrap().remove("passed");
        let legacy: Check = serde_json::from_value(legacy)?;
        assert_eq!(assess(&legacy, &snapshot), (true, false));
        check.passed = Some(2);
        check.success = false;
        assert_eq!(assess(&check, &snapshot), (true, false));
        // An unimported local edit predates the check and is stable, but the
        // tested checkout cannot stand in for the eventual parent contents.
        check.success = true;
        let mut extra = main.clone();
        extra.insert("local.rs".into(), digest(b"local only"));
        check.snapshot.main_fingerprint = hash(&extra)?;
        assert_eq!(
            assess_snapshot(&review, &check, &check.snapshot, extra, &changes),
            (true, false)
        );
        Ok(())
    }
}
