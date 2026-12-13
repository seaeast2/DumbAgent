use super::*;

fn metadata_text(file: &Path) -> Result<String> {
    let meta = file.symlink_metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= 4 * MAX_TEXT as u64 && file.canonicalize()? == file,
        "Git 메타데이터 변경"
    );
    Ok(fs::read_to_string(file)?.trim().to_owned())
}

/// Validate both pointers. A detached checkout copied from another project,
/// or a changed .git file, cannot serve as a child of the selected project.
pub(super) fn check_owner(rt: &Runtime, dir: &Path, id: &str) -> Result<PathBuf> {
    let owner = dir.join("owner.json");
    if owner.try_exists()? {
        let proof: Owner = load(&owner)?;
        ensure!(
            proof.id == id
                && proof.workspace == rt.config.workspace
                && proof.head == base_for(rt, dir)?.head,
            "작업 트리 소유권 불일치"
        );
    }
    let root = rt.config.workspace.join(".git").join("worktrees");
    ensure!(
        root.canonicalize()? == root,
        "독립 작업 트리 등록 경로 확인 필요"
    );
    let pointer = dir.join("repo").join(".git");
    let entry = metadata_text(&pointer)?;
    let gitdir = Path::new(
        entry
            .strip_prefix("gitdir: ")
            .context("Git 작업 트리 아님")?,
    );
    let name = gitdir.file_name().context("작업 트리 이름 누락")?;
    let expected = root.join(name);
    ensure!(
        gitdir.is_absolute()
            && gitdir.parent() == Some(Path::new(git_path(&root)?))
            && expected.canonicalize()? == expected,
        "다른 Git 작업 트리"
    );
    let backlink = metadata_text(&expected.join("gitdir"))?;
    ensure!(
        Path::new(&backlink) == Path::new(git_path(&pointer)?),
        "작업 트리 역방향 경로 불일치"
    );
    Ok(expected)
}

/// A write approval cannot silently launch Git. Validate reviewed HEAD values
/// by reading detached HEADs and local branch refs (including packed refs).
pub(super) fn verified_head(gitdir: &Path) -> Result<String> {
    ensure!(gitdir.canonicalize()? == gitdir, "Git 폴더 변경");
    let head = metadata_text(&gitdir.join("HEAD"))?;
    if is_head(&head) {
        return Ok(head);
    }
    let reference = head.strip_prefix("ref: ").context("지원하지 않는 HEAD")?;
    ensure!(
        reference.starts_with("refs/heads/")
            && !reference.contains(['\\', ':'])
            && !reference
                .split('/')
                .any(|part| matches!(part, "" | "." | "..")),
        "잘못된 Git 참조"
    );
    let file = gitdir.join(reference);
    let hash = if file.try_exists()? {
        metadata_text(&file)?
    } else {
        metadata_text(&gitdir.join("packed-refs"))?
            .lines()
            .find_map(|line| {
                let (hash, name) = line.split_once(' ')?;
                (name == reference).then(|| hash.to_owned())
            })
            .context("Git 참조 누락")?
    };
    ensure!(is_head(&hash), "잘못된 Git 커밋");
    Ok(hash)
}

fn file_arg(call: &ToolCall) -> Result<Value> {
    let a = &call.args;
    Ok(match call.name.as_str() {
        "apply_patch" => json!({"path":a["path"],"edits":[{"old":a["old"],"new":a["new"]}]}),
        "create_file" => a.clone(),
        _ => anyhow::bail!("파일 변경이 아닙니다"),
    })
}

fn path_list<'a>(path: &'a Option<String>, paths: &'a Option<Vec<String>>) -> Result<Vec<&'a str>> {
    match (path, paths) {
        (Some(path), None) => Ok(vec![path]),
        (None, Some(paths)) if (1..=32).contains(&paths.len()) => {
            Ok(paths.iter().map(String::as_str).collect())
        }
        _ => anyhow::bail!("path 또는 paths 배열을 지정하세요"),
    }
}

async fn reviewed(rt: &Runtime, id: &str, path: &str) -> Result<Comparison> {
    let dir = folder(rt, id)?;
    let gitdir = check_owner(rt, &dir, id)?;
    let (review, item) = selected(rt, &dir, path).await?;
    ensure!(
        verified_head(&rt.config.workspace.join(".git"))? == review.main_head
            && verified_head(&gitdir)? == review.fork_head,
        "검토 이후 커밋 변경"
    );
    Ok(item)
}

fn optional_file(tools: &LocalTools, path: &str) -> Result<Option<String>> {
    match read_text(tools, path) {
        Ok(value) => Ok(Some(value)),
        Err(e)
            if e.downcast_ref::<std::io::Error>()
                .is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound) =>
        {
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

pub(super) struct Transfer {
    pub target: LocalTools,
    pub update: Prepared,
    pub imported: Files,
    pub source_hashes: Files,
    pub verification: Option<verified::Binding>,
}

pub(super) async fn transfer(
    rt: &Runtime,
    id: &str,
    request: &Request,
    cancel: CancellationToken,
) -> Result<Transfer> {
    let dir = folder(rt, id)?;
    let child = child_tools(rt, id)?;
    let base = base_for(rt, &dir)?;
    let mut files = Vec::new();
    let mut imported = Files::new();
    let mut source_hashes = Files::new();
    let target = match request {
        Request::Edit {
            files,
            selected,
            checks,
            ..
        } => {
            let update = child
                .prepare(&ToolCall {
                    name: "apply_changes".into(),
                    args: json!({"files":files,"selected":selected,"checks":checks}),
                })
                .await?;
            return Ok(Transfer {
                target: child,
                update,
                imported,
                source_hashes,
                verification: None,
            });
        }
        Request::Apply {
            path,
            paths,
            verified,
            ..
        } => {
            for name in path_list(path, paths)? {
                let item = reviewed(rt, id, name).await?;
                ensure!(
                    !verified || item.exact_bytes,
                    "검사본의 인코딩 또는 줄바꿈과 다릅니다"
                );
                source_hashes.insert(name.into(), item.fork);
                files.push(file_arg(&item.update.call)?);
            }
            rt.local.clone()
        }
        Request::Import { paths, .. } => {
            ensure!((1..=32).contains(&paths.len()), "원본 파일 수 확인");
            for name in paths {
                let source = read_text(&rt.local, name)?;
                let before = optional_file(&child, name)?;
                ensure!(
                    before.as_deref().map(|s| digest(s.as_bytes())).as_ref()
                        == base.imported.get(name).or_else(|| base.files.get(name)),
                    "작업 트리에서 이미 변경된 파일"
                );
                let hash = digest(source.as_bytes());
                imported.insert(name.clone(), hash.clone());
                source_hashes.insert(name.clone(), hash);
                files.push(file_arg(&proposal(name, before.as_deref(), &source))?);
            }
            child
        }
        Request::Stage { sources, .. } => {
            ensure!(
                (1..=3).contains(&sources.len()),
                "한 번에 1~3개 작업 트리만 선택할 수 있습니다"
            );
            for selection in sources {
                ensure!(
                    selection.id != id
                        && !selection.paths.is_empty()
                        && files.len() + selection.paths.len() <= 32,
                    "독립 대상과 파일 수 확인"
                );
                let other = folder(rt, &selection.id)?;
                ensure!(
                    base_for(rt, &other)?.head == base.head,
                    "공통 기준 커밋 불일치"
                );
                for path in &selection.paths {
                    let item = reviewed(rt, &selection.id, path).await?;
                    let current = optional_file(&child, path)?.map(|s| digest(s.as_bytes()));
                    ensure!(
                        current == item.current
                            && current.as_ref()
                                == base.imported.get(path).or_else(|| base.files.get(path)),
                        "통합 작업 트리와 원본이 다릅니다. 변경을 검토한 뒤 다시 선택하세요"
                    );
                    source_hashes.insert(path.clone(), item.fork);
                    files.push(file_arg(&item.update.call)?);
                }
            }
            child
        }
        _ => anyhow::bail!("지원하지 않는 변경"),
    };
    let update = target
        .prepare(&ToolCall {
            name: "apply_changes".into(),
            args: json!({"files":files}),
        })
        .await?;
    let verification = if matches!(request, Request::Apply { verified: true, .. }) {
        Some(verified::authorize(rt, &dir, &source_hashes, cancel).await?)
    } else {
        None
    };
    Ok(Transfer {
        target,
        update,
        imported,
        source_hashes,
        verification,
    })
}

pub(super) fn status(rt: &Runtime) -> Result<ToolResult> {
    let parent = rt.config.data_dir.canonicalize()?.join("worktrees");
    let mut items = Vec::new();
    if parent.try_exists()? {
        ensure!(parent.canonicalize()? == parent, "작업 트리 위치 변경");
        for entry in fs::read_dir(parent)? {
            let id = entry?.file_name().to_string_lossy().into_owned();
            let Ok(dir) = folder(rt, &id) else {
                continue;
            };
            if let Ok(base) = base_for(rt, &dir) {
                let valid = check_owner(rt, &dir, &id).is_ok();
                items.push(json!({"id":id,"base":base.head,"verified":valid,"review_available":valid && dir.join("review.json").is_file(),
                    "imports":base.imported.len(),"uncommitted_at_start":base.uncommitted.len()}));
            } else if let Ok(owner) = load::<Owner>(&dir.join("owner.json"))
                && owner.id == id
                && owner.workspace == rt.config.workspace
            {
                items.push(json!({"id":id,"orphan":true,"preserved":true}));
            }
            if items.len() == 64 {
                break;
            }
        }
    }
    let truncated = items.len() == 64;
    Ok(ToolResult {
        truncated,
        ..ToolResult::ok(json!({"items":items,"truncated":truncated}).to_string())
    })
}
