//! A detached checkout for independent work. A review never merges Git
//! history. Child writes, integration checks and a final change set are three
//! separate approvals. User changes are never silently copied into a fork.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use agent_core::{Prepared, Risk, ToolCall, ToolExecutor, ToolResult, ToolSpec};
use anyhow::{Context, Result, ensure};
use dumbagent_tools::LocalTools;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::Runtime;
mod selection;
mod verified;
use selection::{check_owner, status, transfer};

const MAX_TEXT: usize = 1024 * 1024;
type Files = BTreeMap<String, String>;

pub(crate) fn specs() -> Vec<ToolSpec> {
    [
        (
            "worktree_create",
            "현재 HEAD에서 독립 작업 트리 생성 {}",
            Risk::Process,
        ),
        (
            "worktree_review",
            r#"공통 HEAD·원본 해시·충돌·diff 확인 {"id":"UUID"}"#,
            Risk::Process,
        ),
        (
            "worktree_apply",
            r#"검토 후 반영 {"id":"UUID","paths":["src/lib.rs"],"verified":true} 또는 path 한 개. true는 검사 통과 후 검토한 변경 전체만, 생략 시 수동 선택"#,
            Risk::Write,
        ),
        ("worktree_status", "남은 작업 트리와 복구 상태 확인 {}",Risk::Read),
        ("worktree_edit",r#"독립 작업 트리만 수정 {"id":"UUID","files":[{"path":"src/lib.rs","edits":[{"old":"a()","new":"b()"}]}]}"#,Risk::Write),
        ("worktree_import",r#"선택한 원본 변경만 작업 트리로 복사 {"id":"UUID","paths":["src/lib.rs"]}"#,Risk::Write),
        ("worktree_stage",r#"독립 통합 트리에 선택한 변경 복사 {"id":"UUID","sources":[{"id":"UUID","paths":["src/lib.rs"]}]}"#,Risk::Write),
        ("worktree_check",r#"독립 작업 트리 검사 {"id":"UUID","program":"cargo","args":["test"]}. 검증된 반영은 시험 1건 이상 통과 필요"#,Risk::Process),
    ]
    .into_iter()
    .map(|(name, description, risk)| ToolSpec {
        name: name.into(),
        description: description.into(),
        risk,
    })
    .collect()
}

#[derive(Deserialize)]
#[serde(
    tag = "name",
    content = "args",
    rename_all = "snake_case",
    deny_unknown_fields
)]
enum Request {
    #[serde(rename = "worktree_create")]
    Create {},
    #[serde(rename = "worktree_review")]
    Review { id: String },
    #[serde(rename = "worktree_apply")]
    Apply {
        id: String,
        path: Option<String>,
        paths: Option<Vec<String>>,
        #[serde(default)]
        verified: bool,
    },
    #[serde(rename = "worktree_status")]
    Status {},
    #[serde(rename = "worktree_edit")]
    Edit {
        id: String,
        files: Vec<Value>,
        selected: Option<Vec<String>>,
        #[serde(default)]
        checks: Vec<String>,
    },
    #[serde(rename = "worktree_import")]
    Import { id: String, paths: Vec<String> },
    #[serde(rename = "worktree_stage")]
    Stage { id: String, sources: Vec<Selection> },
    #[serde(rename = "worktree_check")]
    Check {
        id: String,
        program: String,
        args: Vec<String>,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    id: String,
    paths: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct Owner {
    workspace: PathBuf,
    id: String,
    head: String,
}

#[derive(Serialize, Deserialize)]
struct Base {
    workspace: PathBuf,
    head: String,
    files: Files,
    #[serde(default)]
    uncommitted: Vec<String>,
    #[serde(default)]
    imported: Files,
}

#[derive(Serialize, Deserialize)]
struct Review {
    base: String,
    main_head: String,
    fork_head: String,
    /// Only paths for which review found an applicable, conflict-free change.
    eligible: Files,
    #[serde(default)]
    verification: Option<verified::Binding>,
}

fn folder(rt: &Runtime, id: &str) -> Result<PathBuf> {
    ensure!(
        Uuid::parse_str(id)?.to_string() == id,
        "작업 트리 ID 형식 오류"
    );
    let root = rt.config.data_dir.canonicalize()?.join("worktrees");
    let dir = root.join(id);
    let repo = dir.join("repo");
    for path in [&root, &dir, &repo] {
        if path.try_exists()? {
            ensure!(
                path.is_dir() && path.canonicalize()? == *path,
                "작업 트리 경로 변경 또는 링크"
            );
        }
    }
    ensure!(
        !rt.config.workspace.starts_with(&dir),
        "원본과 독립 작업 트리가 겹칩니다"
    );
    Ok(dir)
}

fn save(path: &Path, value: &impl Serialize) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().context("저장 위치 누락")?)?;
    serde_json::to_writer(&mut file, value)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

fn load<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    ensure!(
        path.is_file()
            && path.canonicalize()? == path
            && path.metadata()?.len() <= 16 * 1024 * 1024,
        "작업 트리 기록을 찾을 수 없습니다. 경로와 검토 여부를 확인하세요"
    );
    Ok(serde_json::from_reader(std::io::BufReader::new(
        fs::File::open(path)?,
    ))?)
}

fn base_for(rt: &Runtime, dir: &Path) -> Result<Base> {
    let base: Base = load(&dir.join("base.json"))?;
    ensure!(
        base.workspace == rt.config.workspace && is_head(&base.head),
        "원본 작업 폴더 또는 기준 커밋 불일치"
    );
    Ok(base)
}

fn is_head(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|c| c.is_ascii_hexdigit())
}

fn fork_tools(rt: &Runtime, dir: &Path) -> Result<LocalTools> {
    Ok(
        LocalTools::with_checkpoints(dir.join("repo"), rt.config.data_dir.join("checkpoints"))?
            .with_process_requirements(rt.config.process_requirements),
    )
}

pub(crate) fn child_tools(rt: &Runtime, id: &str) -> Result<LocalTools> {
    let dir = folder(rt, id)?;
    let _ = base_for(rt, &dir)?;
    check_owner(rt, &dir, id)?;
    fork_tools(rt, &dir)
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn read_text(tools: &LocalTools, name: &str) -> Result<String> {
    let bytes = tools.read_attachment(name, MAX_TEXT)?;
    ensure!(!bytes.contains(&0), "바이너리 파일은 지원하지 않습니다");
    Ok(String::from_utf8(bytes)?)
}

// The clean checkout supplies exact on-disk hashes, including BOM and checkout
// line endings. Never read a source file via a raw user-supplied path.
async fn inventory(rt: &Runtime, dir: &Path, cancel: CancellationToken) -> Result<Files> {
    scan_files(fork_tools(rt, dir)?, dir.join("repo"), cancel).await
}

async fn scan_files(tools: LocalTools, root: PathBuf, cancel: CancellationToken) -> Result<Files> {
    tokio::task::spawn_blocking(move || {
        let mut files = BTreeMap::new();
        let mut pending = vec![root.clone()];
        let mut visited = 0usize;
        let mut total = 0usize;
        while let Some(folder) = pending.pop() {
            ensure!(folder.canonicalize()? == folder, "작업 트리 폴더 변경");
            for item in fs::read_dir(&folder)? {
                ensure!(!cancel.is_cancelled(), "작업 트리 검토 취소");
                visited += 1;
                ensure!(visited <= 20000, "작업 트리 파일 개수 제한 초과");
                let item = item?;
                let path = item.path();
                let name = item.file_name().to_string_lossy().to_ascii_lowercase();
                if matches!(
                    name.as_str(),
                    ".git" | ".ssh" | ".aws" | ".codex" | "target" | "node_modules"
                ) || name.starts_with(".env")
                    || item.file_type()?.is_symlink()
                {
                    continue;
                }
                if item.file_type()?.is_dir() {
                    if path.canonicalize()? == path {
                        pending.push(path);
                    }
                    continue;
                }
                let rel = path
                    .strip_prefix(&root)?
                    .to_str()
                    .context("UTF-8 경로가 아닙니다")?
                    .replace('\\', "/");
                if let Ok(text) = read_text(&tools, &rel) {
                    total += text.len();
                    ensure!(total <= 128 * MAX_TEXT, "텍스트 검토 한도 128 MiB 초과");
                    files.insert(rel, digest(text.as_bytes()));
                }
            }
        }
        Ok(files)
    })
    .await?
}

fn git_path(path: &Path) -> Result<&str> {
    let raw = path.to_str().context("Git 경로 인코딩 오류")?;
    Ok(raw.strip_prefix(r"\\?\").unwrap_or(raw))
}

fn command(args: &[&str]) -> ToolCall {
    let mut fixed = vec![
        "--no-pager",
        "--no-optional-locks",
        "--no-replace-objects",
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "core.fsmonitor=false",
        "-c",
        "protocol.allow=never",
        "-c",
        "submodule.recurse=false",
        "-c",
        "advice.detachedHead=false",
    ];
    fixed.extend_from_slice(args);
    ToolCall {
        name: "run_process".into(),
        args: json!({"program":"git","args":fixed}),
    }
}

// LocalTools owns executable resolution, executable hashing, environment
// filtering, output limits, timeouts, and process-tree cancellation.
async fn git(
    rt: &Runtime,
    proof: &Value,
    args: &[&str],
    cancel: &CancellationToken,
) -> Result<String> {
    let cmd = rt.local.prepare(&command(args)).await?;
    ensure!(
        cmd.state["sha256"] == proof["sha256"] && cmd.state["program"] == proof["program"],
        "승인 후 Git 실행 파일 변경"
    );
    let result = rt.local.execute(cmd, cancel.clone()).await?;
    ensure!(
        result.success && !result.truncated,
        "Git 작업 실패. {}",
        result.output
    );
    let (_, output) = result
        .output
        .split_once("\nstdout\n")
        .context("Git 출력 누락")?;
    Ok(output
        .split_once("\nstderr\n")
        .context("Git 출력 형식 오류")?
        .0
        .trim_end()
        .to_owned())
}

async fn head(
    rt: &Runtime,
    proof: &Value,
    root: &Path,
    cancel: &CancellationToken,
) -> Result<String> {
    let path = git_path(root)?;
    let result = git(
        rt,
        proof,
        &["-C", path, "rev-parse", "--show-toplevel", "HEAD"],
        cancel,
    )
    .await?;
    let (top, hash) = result
        .split_once('\n')
        .context("현재 Git HEAD를 읽을 수 없습니다")?;
    ensure!(
        Path::new(top.trim_end_matches('\r')).canonicalize()? == root && is_head(hash),
        "Git 저장소 루트와 HEAD를 확인하세요"
    );
    Ok(hash.into())
}

fn proposal(path: &str, original: Option<&str>, new: &str) -> ToolCall {
    match original {
        Some(text) => ToolCall {
            name: "apply_patch".into(),
            args: json!({"path":path,"old":text.strip_prefix('\u{feff}').unwrap_or(text),
                "new":new.strip_prefix('\u{feff}').unwrap_or(new)}),
        },
        None => ToolCall {
            name: "create_file".into(),
            args: json!({"path":path,"content":new}),
        },
    }
}

struct Comparison {
    original: Option<String>,
    current: Option<String>,
    fork: String,
    update: Prepared,
    exact_bytes: bool,
}

impl Comparison {
    fn conflict(&self) -> bool {
        self.original != self.current
    }
}

async fn compare(rt: &Runtime, tools: &LocalTools, base: &Base, path: &str) -> Result<Comparison> {
    let before = match read_text(&rt.local, path) {
        Ok(text) => Some(text),
        Err(e)
            if e.downcast_ref::<std::io::Error>()
                .is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound) =>
        {
            None
        }
        Err(e) => return Err(e),
    };
    let incoming = read_text(tools, path)?;
    // M10 replacements retain an existing BOM and normalize to the original
    // CRLF convention. A verified transfer must reproduce the tested bytes.
    let exact_bytes = before.as_ref().is_none_or(|text| {
        let crlf = text.contains("\r\n") && !text.replace("\r\n", "").contains('\n');
        text.starts_with('\u{feff}') == incoming.starts_with('\u{feff}')
            && (!crlf || !incoming.replace("\r\n", "").contains('\n'))
    });
    let update = rt
        .local
        .prepare(&proposal(path, before.as_deref(), &incoming))
        .await?;
    Ok(Comparison {
        original: base
            .imported
            .get(path)
            .or_else(|| base.files.get(path))
            .cloned(),
        current: before.as_deref().map(|text| digest(text.as_bytes())),
        fork: digest(incoming.as_bytes()),
        update,
        exact_bytes,
    })
}

async fn selected(rt: &Runtime, dir: &Path, path: &str) -> Result<(Review, Comparison)> {
    let base = base_for(rt, dir)?;
    let review: Review = load(&dir.join("review.json"))?;
    ensure!(
        review.base == base.head && review.eligible.contains_key(path),
        "검토하지 않았거나 충돌이 있는 파일입니다"
    );
    let comparison = compare(rt, &fork_tools(rt, dir)?, &base, path).await?;
    ensure!(
        !comparison.conflict() && review.eligible[path] == comparison.fork,
        "검토 후 파일이 변경되었습니다. 다시 검토하세요"
    );
    Ok((review, comparison))
}

pub(crate) async fn prepare(rt: &Runtime, call: &ToolCall) -> Result<Prepared> {
    let request: Request = serde_json::from_value(serde_json::to_value(call)?)?;
    let id = match &request {
        Request::Create {} => Uuid::new_v4().to_string(),
        Request::Status {} => {
            return Ok(Prepared {
                call: call.clone(),
                state: json!({"call":call}),
                preview: "작업 트리 목록".into(),
            });
        }
        Request::Review { id }
        | Request::Apply { id, .. }
        | Request::Import { id, .. }
        | Request::Edit { id, .. }
        | Request::Stage { id, .. }
        | Request::Check { id, .. } => id.clone(),
    };
    let dir = folder(rt, &id)?;
    let mut state = json!({"id":id,"call":call});
    let mut preview = match &request {
        Request::Create {} => {
            ensure!(!dir.try_exists()?, "작업 트리 ID 충돌");
            format!(
                "git worktree add --detach {} HEAD\n미커밋 변경은 복사하지 않습니다. 공유 Git 메타데이터와 별도 체크아웃을 만듭니다. Git 필터가 실행될 수 있습니다.",
                git_path(&dir.join("repo"))?
            )
        }
        Request::Review { .. } => {
            let base = base_for(rt, &dir)?;
            check_owner(rt, &dir, &id)?;
            format!(
                "두 작업 트리의 HEAD 및 공통 조상 확인 후 UTF-8 변경 검토\n기준 {} · {}",
                base.head,
                dir.display()
            )
        }
        Request::Apply { .. }
        | Request::Stage { .. }
        | Request::Import { .. }
        | Request::Edit { .. } => {
            let item = transfer(rt, &id, &request, CancellationToken::new()).await?;
            state["edit"] = item.update.state;
            state["sources"] = json!(item.source_hashes);
            state["verification"] = json!(item.verification);
            let label = match item.verification {
                Some(binding) => format!(
                    "검사한 변경 전체 반영 · {id} · 독립 트리 시험 {}건 통과\n검사 명령 SHA-256 {}\n검토 {}",
                    binding.passed, binding.command_sha256, binding.review_id
                ),
                None if matches!(request, Request::Apply { .. }) => {
                    format!("수동 선택 반영 · {id} · 검사 통과 여부를 확인하지 않습니다")
                }
                None => format!("선택한 파일만 반영 · {}", call.name),
            };
            format!("{label}\n{}", item.update.preview)
        }
        Request::Check { program, args, .. } => {
            let fork = child_tools(rt, &id)?;
            let cmd = fork
                .prepare(&ToolCall {
                    name: "run_process".into(),
                    args: json!({"program":program,"args":args}),
                })
                .await?;
            state["command"] = cmd.state;
            state["snapshot"] =
                json!(verified::snapshot(rt, &dir, CancellationToken::new()).await?);
            format!("독립 작업 트리 {id} 검사\n{}", cmd.preview)
        }
        Request::Status {} => unreachable!(),
    };
    if matches!(request, Request::Create {} | Request::Review { .. }) {
        let git = rt.local.prepare(&command(&["rev-parse", "HEAD"])).await?;
        state["git"] = git.state;
        preview.push_str(&format!(
            "\nGit 실행 환경과 HEAD 검사 예시\n{}",
            git.preview
        ));
    }
    Ok(Prepared {
        call: call.clone(),
        preview,
        state,
    })
}

async fn review(
    rt: &Runtime,
    dir: &Path,
    proof: &Value,
    cancel: CancellationToken,
) -> Result<ToolResult> {
    let base = base_for(rt, dir)?;
    let fork = dir.join("repo");
    let mut review = Review {
        base: base.head.clone(),
        main_head: head(rt, proof, &rt.config.workspace, &cancel).await?,
        fork_head: head(rt, proof, &fork, &cancel).await?,
        eligible: Files::new(),
        verification: None,
    };
    for root in [&rt.config.workspace, &fork] {
        git(
            rt,
            proof,
            &[
                "-C",
                git_path(root)?,
                "merge-base",
                "--is-ancestor",
                &base.head,
                "HEAD",
            ],
            &cancel,
        )
        .await?;
    }
    let changes = inventory(rt, dir, cancel.clone()).await?;
    let mut effective = base.files.clone();
    effective.extend(base.imported.clone());
    let moved: BTreeSet<_> = effective
        .keys()
        .chain(changes.keys())
        .filter(|path| effective.get(*path) != changes.get(*path))
        .collect();
    let tools = fork_tools(rt, dir)?;
    let mut details = Vec::new();
    let mut bytes = 0;
    let mut exact_bytes = true;
    for path in moved {
        ensure!(!cancel.is_cancelled(), "작업 트리 검토 취소");
        let detail = match compare(rt, &tools, &base, path).await {
            Ok(item) => {
                ensure!(
                    changes.get(path) == Some(&item.fork),
                    "검토 도중 독립 파일 변경"
                );
                if !item.conflict() {
                    exact_bytes &= item.exact_bytes;
                    review.eligible.insert(path.clone(), item.fork.clone());
                }
                json!({"path":path,"conflict":item.conflict(), "base":item.original,
                    "current":item.current,"fork":item.fork,"diff":item.update.preview})
            }
            Err(e) => json!({"path":path,"blocked":true,"reason":e.to_string()}),
        };
        bytes += detail.to_string().len();
        ensure!(
            bytes <= 256 * 1024,
            "검토 자료가 256 KiB를 초과합니다. 변경 범위를 줄이세요"
        );
        details.push(detail);
    }
    let mut check = load::<Value>(&dir.join("check.json"))
        .ok()
        .unwrap_or_default();
    if check.is_object() {
        let (current, binding) =
            verified::assess(rt, dir, &review, &check, &changes, cancel.clone()).await?;
        check["current"] = json!(current);
        if exact_bytes && details.len() == review.eligible.len() {
            review.verification = binding;
        }
    }
    ensure!(!cancel.is_cancelled(), "작업 트리 검토 취소");
    save(&dir.join("review.json"), &review)?;
    let verified = review.verification.is_some();
    let verified_paths: Vec<_> = review.eligible.keys().filter(|_| verified).collect();
    let changed_tests: Vec<_> = review
        .eligible
        .keys()
        .filter(|path| {
            agent_core::CheckRun::test_path(path)
                || check["test_inputs"].get(path.as_str()).is_some()
        })
        .collect();
    if check.is_object() {
        check["independent"] = json!(
            verified
                && check["test_inputs"]
                    .as_object()
                    .is_some_and(|tests| !tests.is_empty())
        );
    }
    Ok(ToolResult::ok(json!({"base":review.base,"main_head":review.main_head,"fork_head":review.fork_head,
        "verified":verified,"verified_paths":verified_paths,"changed_tests":changed_tests,
        "uncommitted_at_start":base.uncommitted,"imported":base.imported.keys().collect::<Vec<_>>(),"check":check,
        "scope":"UTF-8 text up to 1 MiB per file, no automatic deletions or renames","changes":details}).to_string()))
}

pub(crate) async fn execute(
    rt: &Runtime,
    prepared: Prepared,
    cancel: CancellationToken,
) -> Result<ToolResult> {
    ensure!(
        !cancel.is_cancelled() && prepared.state["call"] == json!(prepared.call),
        "승인한 호출과 다르거나 취소되었습니다"
    );
    if prepared.call.name == "worktree_status" {
        return status(rt);
    }
    let id = prepared.state["id"].as_str().context("작업 트리 ID 누락")?;
    let dir = folder(rt, id)?;
    let fork = dir.join("repo");
    let proof = &prepared.state["git"];
    let request: Request = serde_json::from_value(serde_json::to_value(&prepared.call)?)?;
    match request {
        Request::Create {} => {
            let head = head(rt, proof, &rt.config.workspace, &cancel).await?;
            fs::create_dir_all(dir.parent().context("앱 데이터 경로 누락")?)?;
            fs::create_dir(&dir)?;
            folder(rt, id)?;
            save(
                &dir.join("owner.json"),
                &Owner {
                    workspace: rt.config.workspace.clone(),
                    id: id.into(),
                    head: head.clone(),
                },
            )?;
            git(
                rt,
                proof,
                &["worktree", "add", "--detach", git_path(&fork)?, &head],
                &cancel,
            )
            .await?;
            folder(rt, id)?;
            let files = inventory(rt, &dir, cancel.clone()).await.with_context(|| {
                format!(
                    "독립 작업 트리가 {}에 생성되었으나 기준 기록 실패",
                    fork.display()
                )
            })?;
            let original = scan_files(
                rt.local.clone(),
                rt.config.workspace.clone(),
                cancel.clone(),
            )
            .await?;
            let uncommitted = files
                .keys()
                .chain(original.keys())
                .filter(|p| files.get(*p) != original.get(*p))
                .cloned()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect::<Vec<_>>();
            let base = Base {
                workspace: rt.config.workspace.clone(),
                head,
                files,
                uncommitted,
                imported: Files::new(),
            };
            save(&dir.join("base.json"), &base)?;
            check_owner(rt, &dir, id)?;
            Ok(ToolResult::ok(
                json!({"id":id,"workspace":git_path(&fork)?,"base":base.head,
                "uncommitted_at_start":base.uncommitted,"imported":[],"scope":"visible UTF-8 text files",
                "text_files":base.files.len()})
                .to_string(),
            ))
        }
        Request::Review { .. } => {
            check_owner(rt, &dir, id)?;
            let _lease = rt.store.workspace_lock(&fork)?;
            review(rt, &dir, proof, cancel).await
        }
        Request::Apply { .. }
        | Request::Import { .. }
        | Request::Stage { .. }
        | Request::Edit { .. } => {
            let _lease = rt.store.workspace_lock(&fork)?;
            let item = transfer(rt, id, &request, cancel.clone()).await?;
            ensure!(
                json!(item.source_hashes) == prepared.state["sources"]
                    && json!(item.verification) == prepared.state["verification"]
                    && item.update.state == prepared.state["edit"],
                "승인 후 검사·검토·HEAD 또는 변경 내용이 바뀌었습니다. 다시 검토하세요"
            );
            let mut result = item.target.execute(item.update, cancel).await?;
            if matches!(request, Request::Apply { .. }) && result.success {
                match item.verification {
                    Some(binding) => result.output.push_str(&format!(
                        "\n검사한 변경 전체 반영 · 독립 트리 시험 {}건 통과. 원본에서 다시 검사하세요.",
                        binding.passed
                    )),
                    None => result.output.push_str(
                        "\n수동 선택 반영 · 검사 통과 미확인. 원본에서 다시 검사하세요."
                    ),
                }
            }
            if !item.imported.is_empty() {
                let mut base = base_for(rt, &dir)?;
                base.imported.extend(item.imported);
                save(&dir.join("base.json"), &base)?;
            }
            Ok(result)
        }
        Request::Check { program, args, .. } => {
            let _lease = rt.store.workspace_lock(&fork)?;
            let child = child_tools(rt, id)?;
            let cmd = child
                .prepare(&ToolCall {
                    name: "run_process".into(),
                    args: json!({"program":program,"args":args}),
                })
                .await?;
            let before = verified::snapshot(rt, &dir, cancel.clone()).await?;
            ensure!(
                cmd.state == prepared.state["command"]
                    && json!(before) == prepared.state["snapshot"],
                "승인 이후 검사 대상 변경"
            );
            // A cancelled or interrupted repeat cannot reuse an earlier pass.
            let check_id = Uuid::new_v4().to_string();
            save(
                &dir.join("check.json"),
                &json!({"check_id":check_id,"success":false,"incomplete":true}),
            )?;
            let call = cmd.call.clone();
            let mut result = child.execute(cmd, cancel.clone()).await?;
            let after = verified::snapshot(rt, &dir, cancel.clone()).await?;
            if before != after {
                result.success = false;
                result
                    .output
                    .push_str("\n검사 도중 파일 변경. 현재 상태로 다시 검사하세요.");
            }
            ensure!(!cancel.is_cancelled(), "작업 트리 검사 취소");
            verified::record(
                &dir,
                before,
                check_id,
                &prepared.state["command"],
                &call,
                &result,
            )?;
            Ok(result)
        }
        Request::Status {} => unreachable!(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;

    #[tokio::test]
    async fn detached_git_checkout_reviews_conflicts_and_applies_only_approved_file() -> Result<()>
    {
        // Both checkouts and all Git metadata live under this temporary root.
        // The normal LocalTools process wrapper clears inherited GIT_DIR etc.
        let temp = tempfile::tempdir()?;
        let project = temp.path().join("source project");
        fs::create_dir(&project)?;
        let rt = Runtime::open(Config {
            workspace: project.clone(),
            data_dir: temp.path().join("test data"),
            ..Default::default()
        })?;
        let token = CancellationToken::new();
        let proof = rt
            .local
            .prepare(&command(&["rev-parse", "HEAD"]))
            .await?
            .state;
        git(
            &rt,
            &proof,
            &["init", "--quiet", "--template=", "-b", "main"],
            &token,
        )
        .await?;
        ensure!(
            project.join(".git").is_dir(),
            "test repository was not initialized"
        );
        git(
            &rt,
            &proof,
            &["config", "--local", "core.autocrlf", "false"],
            &token,
        )
        .await?;
        for name in ["changed.txt", "conflict.txt", "stale.txt"] {
            fs::write(project.join(name), "original\n")?;
        }
        fs::write(
            project.join("agreement.test.cjs"),
            r#"const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
test('the two files agree', () => {
  assert.equal(fs.readFileSync('changed.txt', 'utf8'), fs.readFileSync('stale.txt', 'utf8'));
});"#,
        )?;
        git(
            &rt,
            &proof,
            &[
                "add",
                "--",
                "changed.txt",
                "conflict.txt",
                "stale.txt",
                "agreement.test.cjs",
            ],
            &token,
        )
        .await?;
        git(
            &rt,
            &proof,
            &[
                "-c",
                "user.name=DumbAgent Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--quiet",
                "-m",
                "Fixture base",
            ],
            &token,
        )
        .await?;
        fs::write(project.join("conflict.txt"), "uncommitted user edit\n")?;
        let call = |name: &str, args: Value| ToolCall {
            name: name.into(),
            args,
        };
        let create = prepare(&rt, &call("worktree_create", json!({}))).await?;
        let created = execute(&rt, create, token.clone()).await?;
        let info: Value = serde_json::from_str(&created.output)?;
        let id = info["id"].as_str().unwrap();
        let fork = PathBuf::from(info["workspace"].as_str().unwrap()).canonicalize()?;
        assert_eq!(fork, folder(&rt, id)?.join("repo"));
        assert!(fork.starts_with(temp.path().canonicalize()?));
        assert_eq!(
            git(
                &rt,
                &proof,
                &["-C", git_path(&fork)?, "rev-parse", "--abbrev-ref", "HEAD"],
                &token
            )
            .await?,
            "HEAD"
        );
        assert_eq!(fs::read_to_string(fork.join("conflict.txt"))?, "original\n");
        let independent = fork_tools(&rt, &folder(&rt, id)?)?;
        for name in ["changed.txt", "conflict.txt", "stale.txt"] {
            let edit = independent
                .prepare(&proposal(name, Some("original\n"), "independent\n"))
                .await?;
            independent.execute(edit, token.clone()).await?;
        }
        let scoped=prepare(&rt,&call("worktree_edit",json!({"id":id,"files":[{"path":"fresh.txt","content":"new text\n"},{"path":"ignored.txt","content":"excluded"}],"selected":["fresh.txt"]}))).await?;
        execute(&rt, scoped, token.clone()).await?;
        assert_eq!(fs::read_to_string(fork.join("fresh.txt"))?, "new text\n");
        assert!(!fork.join("ignored.txt").exists());
        assert!(!project.join("fresh.txt").exists());
        assert_eq!(
            fs::read_to_string(project.join("changed.txt"))?,
            "original\n"
        );
        let apply = |path: &str| call("worktree_apply", json!({"id":id,"path":path}));
        assert!(prepare(&rt, &apply("changed.txt")).await.is_err());
        let request = prepare(&rt, &call("worktree_review", json!({"id":id}))).await?;
        let output = execute(&rt, request, token.clone()).await?;
        let review: Value = serde_json::from_str(&output.output)?;
        assert_eq!(review["main_head"], info["base"]);
        assert_eq!(review["fork_head"], info["base"]);
        let changes = review["changes"].as_array().unwrap();
        let change = |name: &str| changes.iter().find(|item| item["path"] == name).unwrap();
        assert_eq!(change("conflict.txt")["conflict"], true);
        assert_eq!(change("changed.txt")["conflict"], false);
        assert_eq!(change("changed.txt")["base"], digest(b"original\n"));
        assert!(
            change("changed.txt")["diff"]
                .as_str()
                .unwrap()
                .contains("+independent")
        );
        assert!(prepare(&rt, &apply("conflict.txt")).await.is_err());
        assert_eq!(info["uncommitted_at_start"], json!(["conflict.txt"]));
        // A second detached checkout acts as a temporary integration target.
        // The two selected files must agree before the parent is updated.
        let integration = prepare(&rt, &call("worktree_create", json!({}))).await?;
        let target: Value =
            serde_json::from_str(&execute(&rt, integration, token.clone()).await?.output)?;
        let target_id = target["id"].as_str().unwrap();
        let target_tools = child_tools(&rt, target_id)?;
        let import = prepare(
            &rt,
            &call(
                "worktree_import",
                json!({"id":target_id,"paths":["conflict.txt"]}),
            ),
        )
        .await?;
        execute(&rt, import, token.clone()).await?;
        assert_eq!(
            read_text(&target_tools, "conflict.txt")?,
            "uncommitted user edit\n"
        );
        let stage = |path: &str| {
            call(
                "worktree_stage",
                json!({"id":target_id,"sources":[{"id":id,"paths":[path]}]}),
            )
        };
        let check = call(
            "worktree_check",
            json!({"id":target_id,"program":"node","args":["--test", "--test-reporter=tap", "agreement.test.cjs"]}),
        );
        let inspect = call("worktree_review", json!({"id":target_id}));
        let both = call(
            "worktree_apply",
            json!({"id":target_id,"verified":true,"paths":["changed.txt","stale.txt"]}),
        );
        let one = call(
            "worktree_apply",
            json!({"id":target_id,"verified":true,"path":"changed.txt"}),
        );
        let manual = call(
            "worktree_apply",
            json!({"id":target_id,"path":"changed.txt"}),
        );
        rt.specs()
            .iter()
            .find(|tool| tool.name == both.name)
            .unwrap()
            .validate_args(&both.args)?;
        for (path, should_pass) in [("changed.txt", false), ("stale.txt", true)] {
            let proposal = prepare(&rt, &stage(path)).await?;
            let stop = CancellationToken::new();
            stop.cancel();
            assert!(execute(&rt, proposal.clone(), stop).await.is_err());
            assert_eq!(read_text(&target_tools, path)?, "original\n");
            execute(&rt, proposal, token.clone()).await?;
            let verify = prepare(&rt, &check).await?;
            let result = execute(&rt, verify, token.clone()).await?;
            assert_eq!(result.success, should_pass, "{}", result.output);
            assert_eq!(read_text(&rt.local, path)?, "original\n");
            if !should_pass {
                let failed = execute(&rt, prepare(&rt, &inspect).await?, token.clone()).await?;
                let failed: Value = serde_json::from_str(&failed.output)?;
                assert_eq!(failed["check"]["current"], true);
                assert_eq!(failed["verified"], false);
                assert!(prepare(&rt, &one).await.is_err());
                assert!(prepare(&rt, &manual).await?.preview.contains("수동 선택"));
            }
        }
        assert!(
            prepare(&rt, &both).await.is_err(),
            "a pass still needs a new review"
        );
        let review = prepare(&rt, &inspect).await?;
        let reviewed: Value =
            serde_json::from_str(&execute(&rt, review, token.clone()).await?.output)?;
        assert_eq!(reviewed["check"]["success"], true);
        assert_eq!(reviewed["check"]["current"], true);
        assert_eq!(reviewed["check"]["passed"], 1);
        assert_eq!(reviewed["check"]["independent"], true);
        assert_eq!(reviewed["changed_tests"], json!([]));
        assert_eq!(reviewed["verified"], true);
        assert_eq!(
            reviewed["verified_paths"],
            json!(["changed.txt", "stale.txt"])
        );
        assert_eq!(reviewed["changes"].as_array().unwrap().len(), 2);
        assert!(
            prepare(&rt, &one).await.is_err(),
            "reject a subset of the tested change"
        );
        let selected = prepare(&rt, &both).await?;
        assert!(selected.preview.contains("검사한 변경 전체"));
        assert!(selected.preview.contains("시험 1건 통과"));
        assert!(prepare(&rt, &manual).await?.state["verification"].is_null());
        let stop = CancellationToken::new();
        stop.cancel();
        assert!(execute(&rt, selected.clone(), stop).await.is_err());
        // A non-selected dependency invalidates approval in either checkout.
        for root in [&rt.config.workspace, &folder(&rt, target_id)?.join("repo")] {
            let dep = root.join("conflict.txt");
            fs::write(&dep, "after approval\n")?;
            assert!(execute(&rt, selected.clone(), token.clone()).await.is_err());
            assert!(prepare(&rt, &both).await.is_err());
            assert_eq!(read_text(&rt.local, "changed.txt")?, "original\n");
            assert_eq!(read_text(&rt.local, "stale.txt")?, "original\n");
            fs::write(&dep, "uncommitted user edit\n")?;
        }
        // A successful command with no tests retires the previous pass.
        let version = call(
            "worktree_check",
            json!({"id":target_id,"program":"node","args":["--version"]}),
        );
        let version_result = execute(&rt, prepare(&rt, &version).await?, token.clone()).await?;
        assert!(version_result.success);
        let version_review = execute(&rt, prepare(&rt, &inspect).await?, token.clone()).await?;
        let version_review: Value = serde_json::from_str(&version_review.output)?;
        assert_eq!(version_review["check"]["current"], true);
        assert_eq!(version_review["check"]["success"], true);
        assert!(version_review["check"]["passed"].is_null());
        assert_eq!(version_review["verified"], false);
        assert_eq!(version_review["verified_paths"], json!([]));
        assert!(prepare(&rt, &both).await.is_err());
        assert!(execute(&rt, selected.clone(), token.clone()).await.is_err());
        assert_eq!(read_text(&rt.local, "changed.txt")?, "original\n");
        assert!(prepare(&rt, &manual).await?.preview.contains("수동 선택"));
        // Even a successful repeat has a new identity, and re-reviewing
        // identical files must not consume an earlier write approval.
        execute(&rt, prepare(&rt, &check).await?, token.clone()).await?;
        assert!(execute(&rt, selected.clone(), token.clone()).await.is_err());
        assert!(prepare(&rt, &both).await.is_err());
        execute(&rt, prepare(&rt, &inspect).await?, token.clone()).await?;
        let reviewed_again = prepare(&rt, &both).await?;
        execute(&rt, prepare(&rt, &inspect).await?, token.clone()).await?;
        assert!(execute(&rt, reviewed_again, token.clone()).await.is_err());
        let selected = prepare(&rt, &both).await?;
        let applied = execute(&rt, selected, token.clone()).await?;
        assert!(applied.output.contains("독립 트리 시험 1건 통과"));
        assert_eq!(read_text(&rt.local, "changed.txt")?, "independent\n");
        assert_eq!(read_text(&rt.local, "stale.txt")?, "independent\n");
        rt.restore(applied.checkpoint.as_deref().unwrap())?;
        assert_eq!(read_text(&rt.local, "changed.txt")?, "original\n");
        assert_eq!(read_text(&rt.local, "stale.txt")?, "original\n");
        let inventory = status(&rt)?;
        assert!(inventory.output.contains(target_id));
        let stale = prepare(&rt, &apply("stale.txt")).await?;
        fs::write(project.join("stale.txt"), "late user edit\n")?;
        assert!(execute(&rt, stale, token.clone()).await.is_err());
        let approved = prepare(&rt, &apply("changed.txt")).await?;
        assert!(approved.preview.contains("+independent"));
        let result = execute(&rt, approved, token).await?;
        assert!(result.output.contains("수동 선택 반영 · 검사 통과 미확인"));
        assert!(!result.output.contains("검사한 변경 전체"));
        assert_eq!(
            fs::read_to_string(project.join("changed.txt"))?,
            "independent\n"
        );
        assert_eq!(
            fs::read_to_string(project.join("conflict.txt"))?,
            "uncommitted user edit\n"
        );
        assert_eq!(
            fs::read_to_string(project.join("stale.txt"))?,
            "late user edit\n"
        );
        assert!(!project.join("fresh.txt").exists());
        rt.restore(result.checkpoint.as_deref().unwrap())?;
        assert_eq!(
            fs::read_to_string(project.join("changed.txt"))?,
            "original\n"
        );
        Ok(())
    }

    // Fixture only. No actual Git checkout, Git configuration or user files.
    async fn fixture() -> (tempfile::TempDir, Runtime, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let config = Config {
            workspace: temp.path().join("origin"),
            data_dir: temp.path().join("application"),
            ..Default::default()
        };
        fs::create_dir(&config.workspace).unwrap();
        let rt = Runtime::open(config).unwrap();
        let dir = folder(&rt, &Uuid::new_v4().to_string()).unwrap();
        let fork = dir.join("repo");
        fs::create_dir_all(&fork).unwrap();
        for root in [&rt.config.workspace, &fork] {
            fs::write(root.join("example.txt"), "\u{feff}원본\r\n").unwrap();
        }
        let head = "a".repeat(40);
        let base = Base {
            workspace: rt.config.workspace.clone(),
            head: head.clone(),
            uncommitted: Vec::new(),
            imported: Files::new(),
            files: inventory(&rt, &dir, CancellationToken::new())
                .await
                .unwrap(),
        };
        save(&dir.join("base.json"), &base).unwrap();
        fs::write(fork.join("example.txt"), "\u{feff}수정\r\n").unwrap();
        fs::write(fork.join("new.txt"), "새 파일").unwrap();
        let review = Review {
            base: head.clone(),
            main_head: head.clone(),
            fork_head: head,
            eligible: inventory(&rt, &dir, CancellationToken::new())
                .await
                .unwrap(),
            verification: None,
        };
        save(&dir.join("review.json"), &review).unwrap();
        (temp, rt, dir)
    }

    #[tokio::test]
    async fn interrupted_checkout_keeps_user_content_and_excludes_other_owners() -> Result<()> {
        let (_temp, rt, _) = fixture().await;
        let id = Uuid::new_v4().to_string();
        let dir = folder(&rt, &id)?;
        fs::create_dir_all(dir.join("repo"))?;
        fs::write(dir.join("repo/user.txt"), "manual changes")?;
        let mut owner = Owner {
            workspace: rt.config.workspace.clone(),
            id: id.clone(),
            head: "a".repeat(40),
        };
        save(&dir.join("owner.json"), &owner)?;
        assert!(status(&rt)?.output.contains(&id));
        assert!(child_tools(&rt, &id).is_err());
        owner.workspace.push("different");
        save(&dir.join("owner.json"), &owner)?;
        assert!(!status(&rt)?.output.contains(&id));
        assert_eq!(
            fs::read_to_string(dir.join("repo/user.txt"))?,
            "manual changes"
        );
        Ok(())
    }

    #[tokio::test]
    async fn applies_selected_text_with_checkpoint_only() {
        let (_temp, rt, dir) = fixture().await;
        let (_, item) = selected(&rt, &dir, "example.txt").await.unwrap();
        let result = rt
            .local
            .execute(item.update, CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(
            read_text(&rt.local, "example.txt").unwrap(),
            "\u{feff}수정\r\n"
        );
        assert!(!rt.config.workspace.join("new.txt").exists());
        rt.local.restore(&result.checkpoint.unwrap()).unwrap();
        assert_eq!(
            read_text(&rt.local, "example.txt").unwrap(),
            "\u{feff}원본\r\n"
        );
        let (_, item) = selected(&rt, &dir, "new.txt").await.unwrap();
        assert_eq!(item.update.call.name, "create_file");
        rt.local
            .execute(item.update, CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(read_text(&rt.local, "new.txt").unwrap(), "새 파일");
    }

    #[tokio::test]
    async fn rejects_unreviewed_paths_conflicts_and_stale_files() {
        let (_temp, rt, dir) = fixture().await;
        assert!(folder(&rt, "../escape").is_err());
        assert!(selected(&rt, &dir, "../example.txt").await.is_err());
        let (_, item) = selected(&rt, &dir, "example.txt").await.unwrap();
        fs::write(rt.config.workspace.join("example.txt"), "사용자 변경").unwrap();
        assert!(selected(&rt, &dir, "example.txt").await.is_err());
        assert!(
            rt.local
                .execute(item.update, CancellationToken::new())
                .await
                .is_err()
        );
        fs::write(dir.join("repo").join("new.txt"), "검토 후 변경").unwrap();
        assert!(selected(&rt, &dir, "new.txt").await.is_err());
        assert_eq!(read_text(&rt.local, "example.txt").unwrap(), "사용자 변경");
    }
}
