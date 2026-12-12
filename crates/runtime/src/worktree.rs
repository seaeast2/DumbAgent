//! A detached checkout for independent work. A review never merges Git
//! history. Applying a single approved UTF-8 change uses LocalTools' normal
//! patch transaction, including its before-image, hash check and checkpoint.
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
            r#"검토한 파일 하나 반영 {"id":"UUID","path":"src/lib.rs"}"#,
            Risk::Write,
        ),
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
    Apply { id: String, path: String },
}

#[derive(Serialize, Deserialize)]
struct Base {
    workspace: PathBuf,
    head: String,
    files: Files,
}

#[derive(Serialize, Deserialize)]
struct Review {
    base: String,
    main_head: String,
    fork_head: String,
    /// Only paths for which review found an applicable, conflict-free change.
    eligible: Files,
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
    LocalTools::with_checkpoints(dir.join("repo"), rt.config.data_dir.join("checkpoints"))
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
    let tools = fork_tools(rt, dir)?;
    let root = dir.join("repo");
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
    let update = rt
        .local
        .prepare(&proposal(path, before.as_deref(), &incoming))
        .await?;
    Ok(Comparison {
        original: base.files.get(path).cloned(),
        current: before.as_deref().map(|text| digest(text.as_bytes())),
        fork: digest(incoming.as_bytes()),
        update,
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
        Request::Review { id } | Request::Apply { id, .. } => id.clone(),
    };
    let dir = folder(rt, &id)?;
    let git = rt.local.prepare(&command(&["rev-parse", "HEAD"])).await?;
    let mut state = json!({"id":id,"call":call,"git":git.state});
    let details = match request {
        Request::Create {} => {
            ensure!(!dir.try_exists()?, "작업 트리 ID 충돌");
            format!(
                "git worktree add --detach {} HEAD\n공유 Git 메타데이터와 별도 체크아웃을 만듭니다. Git 필터가 실행될 수 있습니다.",
                git_path(&dir.join("repo"))?
            )
        }
        Request::Review { .. } => {
            let base = base_for(rt, &dir)?;
            format!(
                "두 작업 트리의 HEAD 및 공통 조상 확인 후 UTF-8 변경 검토\n기준 {} · {}",
                base.head,
                dir.display()
            )
        }
        Request::Apply { path, .. } => {
            let (review, item) = selected(rt, &dir, &path).await?;
            state["edit"] = item.update.state;
            state["review"] = json!(review);
            format!(
                "양쪽 Git HEAD 재검사 후 파일 1개 반영\n{}",
                item.update.preview
            )
        }
    };
    let preview = format!("{details}\nGit 실행 환경과 HEAD 검사 예시\n{}", git.preview);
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
    let moved: BTreeSet<_> = base
        .files
        .keys()
        .chain(changes.keys())
        .filter(|path| base.files.get(*path) != changes.get(*path))
        .collect();
    let tools = fork_tools(rt, dir)?;
    let mut details = Vec::new();
    let mut bytes = 0;
    for path in moved {
        ensure!(!cancel.is_cancelled(), "작업 트리 검토 취소");
        let detail = match compare(rt, &tools, &base, path).await {
            Ok(item) => {
                ensure!(
                    changes.get(path) == Some(&item.fork),
                    "검토 도중 독립 파일 변경"
                );
                if !item.conflict() {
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
    save(&dir.join("review.json"), &review)?;
    Ok(ToolResult::ok(json!({"base":review.base,"main_head":review.main_head,"fork_head":review.fork_head,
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
            git(
                rt,
                proof,
                &["worktree", "add", "--detach", git_path(&fork)?, &head],
                &cancel,
            )
            .await?;
            folder(rt, id)?;
            let files = inventory(rt, &dir, cancel).await.with_context(|| {
                format!(
                    "독립 작업 트리가 {}에 생성되었으나 기준 기록 실패",
                    fork.display()
                )
            })?;
            let base = Base {
                workspace: rt.config.workspace.clone(),
                head,
                files,
            };
            save(&dir.join("base.json"), &base)?;
            Ok(ToolResult::ok(
                json!({"id":id,"workspace":git_path(&fork)?,"base":base.head,
                "text_files":base.files.len()})
                .to_string(),
            ))
        }
        Request::Review { .. } => review(rt, &dir, proof, cancel).await,
        Request::Apply { path, .. } => {
            let main_head = head(rt, proof, &rt.config.workspace, &cancel).await?;
            let fork_head = head(rt, proof, &fork, &cancel).await?;
            let (review, item) = selected(rt, &dir, &path).await?;
            ensure!(
                main_head == review.main_head
                    && fork_head == review.fork_head
                    && json!(review) == prepared.state["review"]
                    && item.update.state == prepared.state["edit"],
                "승인 후 HEAD 또는 변경 내용이 바뀌었습니다. 다시 검토하세요"
            );
            rt.local.execute(item.update, cancel).await
        }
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
        git(
            &rt,
            &proof,
            &["add", "--", "changed.txt", "conflict.txt", "stale.txt"],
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
        fs::write(fork.join("fresh.txt"), "new text\n")?;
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
        let stale = prepare(&rt, &apply("stale.txt")).await?;
        fs::write(project.join("stale.txt"), "late user edit\n")?;
        assert!(execute(&rt, stale, token.clone()).await.is_err());
        let approved = prepare(&rt, &apply("changed.txt")).await?;
        assert!(approved.preview.contains("+independent"));
        let result = execute(&rt, approved, token).await?;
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
        };
        save(&dir.join("review.json"), &review).unwrap();
        (temp, rt, dir)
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
