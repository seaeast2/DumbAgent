//! A batch is a recoverable sequence of single-file renames. Never infer
//! completion from the last journal entry alone, even after a clean shutdown.
use crate::{
    LocalTools, MAX_OUTPUT, digest,
    edit::{Change, Snapshot, empty_stage, fill_stage, restore_diff, stage},
    workspace::{MAX_FILE, bounded_bytes, identity, relative, text},
};
use agent_core::ToolResult;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use tokio_util::sync::CancellationToken;

const MAX_FILES: usize = 32;
const MAX_PREVIEW: usize = 64 * 1024;
const MAX_TOTAL: usize = 4 * MAX_FILE;
const MAX_CHECKPOINT: usize = 8 * MAX_TOTAL;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ChangeRequest {
    files: Vec<RequestFile>,
    selected: Option<Vec<String>>,
    #[serde(default)]
    checks: Vec<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RequestFile {
    path: String,
    edits: Option<Vec<Edit>>,
    content: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    old: String,
    new: String,
}

#[derive(Serialize)]
struct FileDescription {
    path: String,
    operation: &'static str,
    encoding: &'static str,
    line_endings: &'static str,
    before: Option<String>,
    after: String,
    ranges: Vec<(usize, usize)>,
    snapshot: String,
    selected: bool,
}

fn file_kind(source: &str) -> (&'static str, &'static str) {
    let encoding = if source.starts_with('\u{feff}') {
        "UTF-8 BOM"
    } else {
        "UTF-8"
    };
    let crlf = source.contains("\r\n");
    let lf = source.replace("\r\n", "").contains('\n');
    let ending = match (crlf, lf) {
        (true, true) => "mixed",
        (true, false) => "CRLF",
        (false, true) => "LF",
        (false, false) => "no newline",
    };
    (encoding, ending)
}
fn is_check(path: &str) -> bool {
    agent_core::CheckRun::test_path(path)
}

pub(crate) struct ChangeSet {
    root: PathBuf,
    files: Vec<FileDescription>,
    changes: Vec<Change>,
    checks: Vec<String>,
}
impl ChangeSet {
    pub fn id(&self) -> Result<String> {
        Ok(digest(&serde_json::to_vec(&(
            &self.root,
            &self.files,
            &self.checks,
        ))?))
    }
    pub fn preview(&self) -> Result<String> {
        let mut out = format!("Change set {}\n{}\n", self.id()?, self.root.display());
        for file in &self.files {
            let state = if file.selected {
                file.operation
            } else {
                "excluded dependency candidate"
            };
            let test = if is_check(&file.path) {
                " [test file]"
            } else {
                ""
            };
            out.push_str(&format!(
                "{state} {}{test} · {} · {}\n",
                file.path, file.encoding, file.line_endings
            ));
        }
        for change in &self.changes {
            out.push_str(&change.preview()?);
            out.push('\n');
        }
        if !self.checks.is_empty() {
            out.push_str(&format!(
                "Suggested checks only (separate approval required): {}\n",
                serde_json::to_string(&self.checks)?
            ));
        }
        ensure!(
            out.len() <= MAX_PREVIEW,
            "split this batch to review every change"
        );
        Ok(out)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Checkpoint {
    root: PathBuf,
    operation_id: String,
    proposal: String,
    files: Vec<Snapshot>,
}
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Preparing,
    Applying,
    Committed,
    Restoring,
    Conflict,
    Restored,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    checkpoint: String,
    phase: Phase,
    staged: Vec<Staged>,
    applied: usize,
}

#[derive(Serialize, Deserialize)]
struct Staged {
    // Keep the original name and identity at the top level so that both
    // old and new journals describe the same replacement.
    #[serde(flatten)]
    replacement: TempIdentity,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    restoring: Option<TempIdentity>,
}

#[derive(Serialize, Deserialize)]
struct TempIdentity {
    name: String,
    identity: String,
}

impl TempIdentity {
    fn capture(temp: &NamedTempFile) -> Result<Self> {
        Ok(Self {
            name: temp
                .path()
                .file_name()
                .context("missing temp name")?
                .to_str()
                .context("invalid temp name")?
                .to_owned(),
            identity: identity(temp.path())?,
        })
    }

    fn path(&self, target: &Path) -> Result<PathBuf> {
        ensure!(
            self.name.strip_prefix(".dumbagent-").is_some_and(|suffix| {
                !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_alphanumeric())
            }),
            "invalid staging file name"
        );
        Ok(target.with_file_name(&self.name))
    }

    fn verify_empty(&self, temp: &NamedTempFile) -> Result<()> {
        ensure!(
            identity(temp.path())? == self.identity && text(temp.path())?.is_empty(),
            "staging file replaced or modified before write"
        );
        Ok(())
    }
}

#[derive(PartialEq, Eq)]
enum State {
    Original,
    Applied(String),
    Conflict,
}

fn normalize(path: &str) -> Result<String> {
    relative(path)?;
    Ok(path.replace('\\', "/"))
}

/// On Windows a scanner can briefly hold a freshly created file without
/// FILE_SHARE_DELETE. Only retry a failed rename, never the whole operation.
/// Each attempt must pass exactly the same snapshot checks as the first.
fn persist_checked(
    mut temp: tempfile::NamedTempFile,
    path: &std::path::Path,
    create: bool,
    mut validate: impl FnMut(&std::path::Path) -> Result<()>,
) -> Result<()> {
    let mut backoff = [10, 30, 70, 150].into_iter();
    loop {
        validate(temp.path())?;
        let result = if create {
            temp.persist_noclobber(path)
        } else {
            temp.persist(path)
        };
        match result {
            Ok(_) => return Ok(()),
            Err(e) if cfg!(windows) && matches!(e.error.raw_os_error(), Some(5 | 32 | 33)) => {
                let Some(delay) = backoff.next() else {
                    return Err(e.error.into());
                };
                temp = e.file;
                std::thread::sleep(std::time::Duration::from_millis(delay));
            }
            Err(e) => return Err(e.error.into()),
        }
    }
}

impl LocalTools {
    pub(crate) fn plan_batch(&self, request: &ChangeRequest) -> Result<ChangeSet> {
        ensure!(
            (1..=MAX_FILES).contains(&request.files.len()),
            "expected 1–32 files"
        );
        ensure!(
            request.checks.len() <= 16
                && request.checks.iter().all(|c| !c.trim().is_empty()
                    && c.len() <= 512
                    && !c.chars().any(char::is_control)),
            "invalid check labels"
        );
        let mut inputs = BTreeMap::new();
        let mut distinct = BTreeSet::new();
        let mut request_size = 0;
        for file in &request.files {
            let path = normalize(&file.path)?;
            ensure!(
                distinct.insert(path.to_lowercase()),
                "duplicate path or case alias"
            );
            ensure!(
                file.edits.is_some() != file.content.is_some(),
                "supply either edits or content for each file"
            );
            request_size += file.content.as_ref().map_or(0, String::len)
                + file
                    .edits
                    .iter()
                    .flatten()
                    .map(|e| e.old.len() + e.new.len())
                    .sum::<usize>();
            ensure!(request_size <= MAX_TOTAL, "batch too large");
            inputs.insert(path, file);
        }
        let mut selected = BTreeSet::new();
        if let Some(paths) = &request.selected {
            ensure!(!paths.is_empty(), "empty selection");
            for path in paths {
                let path = normalize(path)?;
                ensure!(
                    inputs.contains_key(&path) && selected.insert(path),
                    "unknown or duplicate selection"
                );
            }
        } else {
            selected.extend(inputs.keys().cloned());
        }
        let mut plan = ChangeSet {
            root: self.root.clone(),
            files: Vec::new(),
            changes: Vec::new(),
            checks: request.checks.clone(),
        };
        let mut size = 0;
        for (path, input) in inputs {
            let edits = input
                .edits
                .iter()
                .flatten()
                .map(|e| (e.old.as_str(), e.new.as_str()))
                .collect::<Vec<_>>();
            let change = self.make_change(&path, input.content.as_deref(), &edits)?;
            let snapshot = &change.snapshot;
            size += snapshot.before.as_ref().map_or(0, String::len);
            ensure!(size <= MAX_TOTAL, "originals too large for one batch");
            let (encoding, line_endings) = file_kind(&change.after);
            let include = selected.contains(&path);
            plan.files.push(FileDescription {
                path,
                operation: if snapshot.before.is_some() {
                    "modify"
                } else {
                    "create"
                },
                encoding,
                line_endings,
                before: snapshot.before.as_deref().map(|s| digest(s.as_bytes())),
                after: snapshot.after_hash.clone(),
                ranges: snapshot.ranges.clone(),
                snapshot: change.id()?,
                selected: include,
            });
            if include {
                plan.changes.push(change);
            }
        }
        Ok(plan)
    }

    pub(crate) fn apply_batch(
        &self,
        request: &ChangeRequest,
        expected: &str,
        cancel: &CancellationToken,
    ) -> Result<ToolResult> {
        let _guard = self.lock_edits()?;
        let plan = self.plan_batch(request)?;
        ensure!(
            plan.id()? == expected,
            "batch changed since review, submit a new proposal"
        );
        let mut result = self.commit_changes(plan.changes, expected, cancel)?;
        let excluded: Vec<_> = plan
            .files
            .iter()
            .filter(|f| !f.selected)
            .map(|f| &f.path)
            .collect();
        if !excluded.is_empty() {
            result.output.push_str(&format!(
                "\nIf dependencies fail, review omitted files with new approval: {}",
                serde_json::to_string(&excluded)?
            ));
        }
        if plan.files.iter().any(|f| f.selected && is_check(&f.path)) {
            result
                .output
                .push_str("\nTest files changed. Independently verify behavior.");
        }
        result.output.push_str(&format!("\nChecks not run. Re-run affected tests and regression tests separately. Suggested: {}",serde_json::to_string(&plan.checks)?));
        if result.output.len() > MAX_OUTPUT {
            result
                .output
                .truncate(result.output.floor_char_boundary(MAX_OUTPUT));
            result.truncated = true;
        }
        Ok(result)
    }

    pub(crate) fn batch_checkpoint(&self, id: &str) -> PathBuf {
        self.checkpoints.join(format!("{id}.batch.json"))
    }

    /// The caller holds the workspace edit lock. Never drop recovery information
    /// for an interrupted write or a batch that still has unresolved conflicts.
    pub(crate) fn retire_batch(&self, id: &str, confirm: bool) -> Result<String> {
        let cp = self.read_batch(id)?;
        let journal = self.read_journal(id, &cp)?;
        ensure!(
            matches!(journal.phase, Phase::Committed | Phase::Restored),
            "중단 또는 충돌 상태의 변경 묶음은 정리할 수 없습니다"
        );
        if !confirm {
            return Ok(format!(
                "복원용 원본 {}개와 완료된 저널 삭제 예정 · {id} · --confirm 필요",
                cp.files.len()
            ));
        }
        std::fs::remove_file(self.batch_checkpoint(id))?;
        if std::fs::remove_file(self.journal_path(id)).is_err() {
            return Ok(format!(
                "복원 원본 삭제됨 · 완료된 저널이 남았습니다 · {id}"
            ));
        }
        Ok(format!("복원 원본과 저널 삭제됨 · {id}"))
    }

    fn read_batch(&self, id: &str) -> Result<Checkpoint> {
        let data = bounded_bytes(&self.batch_checkpoint(id), MAX_CHECKPOINT)?;
        ensure!(digest(&data) == id, "corrupt batch checkpoint");
        let cp: Checkpoint = serde_json::from_slice(&data)?;
        ensure!(
            cp.root == self.root && (1..=MAX_FILES).contains(&cp.files.len()),
            "invalid checkpoint scope"
        );
        Ok(cp)
    }

    fn journal_path(&self, id: &str) -> PathBuf {
        self.checkpoints.join(format!("{id}.journal"))
    }
    fn save_journal(&self, journal: &Journal) -> Result<()> {
        let path = self.journal_path(&journal.checkpoint);
        let data = serde_json::to_vec(journal)?;
        persist_checked(stage(&path, &data)?, &path, false, |temp| {
            ensure!(
                self.checkpoints.canonicalize()? == self.checkpoints
                    && bounded_bytes(temp, data.len())? == data,
                "journal directory or content changed"
            );
            Ok(())
        })
    }
    fn read_journal(&self, id: &str, cp: &Checkpoint) -> Result<Journal> {
        let path = self.journal_path(id);
        let journal: Journal = serde_json::from_slice(&bounded_bytes(&path, MAX_FILE)?)?;
        ensure!(
            journal.checkpoint == id
                && journal.applied <= cp.files.len()
                && (journal.staged.len() == cp.files.len()
                    || (journal.staged.is_empty() && journal.applied == 0)),
            "invalid recovery journal"
        );
        Ok(journal)
    }
    fn preflight(&self, snap: &Snapshot) -> Result<PathBuf> {
        let path = self.resolve(&snap.path)?;
        ensure!(
            identity(path.parent().context("missing parent")?)? == snap.parent_id,
            "parent changed after approval"
        );
        if let Some(original) = &snap.before {
            ensure!(
                text(&path)? == *original && Some(identity(&path)?) == snap.before_id,
                "file changed after approval"
            );
        } else {
            ensure!(!path.try_exists()?, "file now exists");
        }
        Ok(path)
    }

    pub(crate) fn commit_changes(
        &self,
        changes: Vec<Change>,
        proposal: &str,
        cancel: &CancellationToken,
    ) -> Result<ToolResult> {
        self.commit_with(changes, proposal, cancel, |_, _| Ok(()))
    }

    // A power loss during preparation must not strand untracked copies of
    // workspace data. First reserve only empty files, record their identities
    // in one durable journal, and only then allow writing the proposed bytes.
    fn reserve_replacements(
        &self,
        cp: &Checkpoint,
        journal: &mut Journal,
        cancel: &CancellationToken,
    ) -> Result<Vec<NamedTempFile>> {
        let mut reserved = Vec::with_capacity(cp.files.len());
        for snap in &cp.files {
            ensure!(!cancel.is_cancelled(), "cancelled");
            let temp = empty_stage(&self.preflight(snap)?)?;
            journal.staged.push(Staged {
                replacement: TempIdentity::capture(&temp)?,
                restoring: None,
            });
            reserved.push(temp);
        }
        self.save_journal(journal)?;
        // A name can be reused by another writer. Only clean up through the
        // journal's identity and content checks, including on unwinding.
        for temp in &mut reserved {
            temp.disable_cleanup(true);
        }
        Ok(reserved)
    }

    fn commit_with(
        &self,
        changes: Vec<Change>,
        proposal: &str,
        cancel: &CancellationToken,
        mut after_rename: impl FnMut(usize, &str) -> Result<()>,
    ) -> Result<ToolResult> {
        ensure!(!cancel.is_cancelled(), "cancelled");
        let (files, results) = changes
            .into_iter()
            .map(|c| (c.snapshot, c.after))
            .unzip::<_, _, Vec<_>, Vec<_>>();
        for snap in &files {
            self.preflight(snap)?;
        }
        let cp = Checkpoint {
            root: self.root.clone(),
            operation_id: agent_core::id(),
            proposal: proposal.to_owned(),
            files,
        };
        let data = serde_json::to_vec(&cp)?;
        ensure!(data.len() <= MAX_CHECKPOINT, "checkpoint too large");
        let id = digest(&data);
        let checkpoint = self.batch_checkpoint(&id);
        stage(&checkpoint, &data)?.persist_noclobber(&checkpoint)?;
        let mut journal = Journal {
            checkpoint: id.clone(),
            phase: Phase::Preparing,
            staged: Vec::new(),
            applied: 0,
        };
        self.save_journal(&journal)?;
        let write = || -> Result<()> {
            let mut staged = self.reserve_replacements(&cp, &mut journal, cancel)?;
            for (i, ((snap, after), temp)) in
                cp.files.iter().zip(results).zip(&mut staged).enumerate()
            {
                ensure!(!cancel.is_cancelled(), "cancelled");
                let path = self.preflight(snap)?;
                journal.staged[i].replacement.verify_empty(temp)?;
                fill_stage(temp, after.as_bytes())?;
                if snap.before.is_some() {
                    temp.as_file()
                        .set_permissions(path.metadata()?.permissions())?;
                }
            }
            journal.phase = Phase::Applying;
            self.save_journal(&journal)?;
            for (i, (snap, temp)) in cp.files.iter().zip(staged).enumerate() {
                let path = self.resolve(&snap.path)?;
                persist_checked(temp, &path, snap.before.is_none(), |staged| {
                    ensure!(
                        identity(staged)? == journal.staged[i].replacement.identity
                            && digest(text(staged)?.as_bytes()) == snap.after_hash,
                        "staged file changed"
                    );
                    ensure!(self.preflight(snap)? == path, "path changed");
                    ensure!(!cancel.is_cancelled(), "cancelled");
                    Ok(())
                })?;
                after_rename(i, &id)?;
                ensure!(
                    matches!(
                        self.on_disk(snap, journal.staged.get(i))?,
                        State::Applied(_)
                    ),
                    "file changed after replacement"
                );
                journal.applied = i + 1;
                self.save_journal(&journal)?;
            }
            for (snap, stage) in cp.files.iter().zip(&journal.staged) {
                ensure!(
                    matches!(self.on_disk(snap, Some(stage))?, State::Applied(_)),
                    "external edit during batch"
                );
            }
            ensure!(!cancel.is_cancelled(), "cancelled");
            journal.phase = Phase::Committed;
            self.save_journal(&journal)?;
            Ok(())
        };
        if let Err(error) = write() {
            match self.restore_batch(&id) {
                Ok(_) => bail!("{error}; rolled back, checkpoint {id}"),
                Err(rollback) => bail!("{error}; check recovery {id}: {rollback}"),
            }
        }
        let mut result = ToolResult::ok(
            cp.files
                .iter()
                .map(|f| {
                    format!(
                        "Updated {} (SHA-256 {}). Checkpoint {id}",
                        f.path, f.after_hash
                    )
                })
                .collect::<Vec<_>>()
                .join("\n"),
        );
        result.checkpoint = Some(id);
        Ok(result)
    }

    fn on_disk(&self, snap: &Snapshot, staged: Option<&Staged>) -> Result<State> {
        let path = self.resolve(&snap.path)?;
        if identity(path.parent().context("missing parent")?)? != snap.parent_id {
            return Ok(State::Conflict);
        }
        if !path.try_exists()? {
            return Ok(if snap.before.is_none() {
                State::Original
            } else {
                State::Conflict
            });
        }
        let current = text(&path)?;
        if snap.before.as_deref() == Some(&current) {
            return Ok(State::Original);
        }
        if digest(current.as_bytes()) == snap.after_hash
            && Some(identity(&path)?).as_ref() == staged.map(|s| &s.replacement.identity)
        {
            return Ok(State::Applied(current));
        }
        Ok(State::Conflict)
    }

    /// Only inspect files named by this operation. A partial or foreign
    /// copy needs manual review; it is never a candidate for blind deletion.
    fn pending_temps(&self, snap: &Snapshot, staged: &Staged) -> Result<Vec<PathBuf>> {
        let target = self.resolve(&snap.path)?;
        let parent = target.parent().context("missing parent")?;
        ensure!(
            identity(parent)? == snap.parent_id,
            "staging directory changed"
        );
        let mut pending = Vec::new();
        let mut inspect = |entry: &TempIdentity, expected: &str| -> Result<()> {
            let path = entry.path(&target)?;
            match path.symlink_metadata() {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                result => {
                    result?;
                }
            }
            ensure!(identity(&path)? == entry.identity, "staging file replaced");
            let current = text(&path)?;
            ensure!(
                (current.is_empty() || digest(current.as_bytes()) == expected)
                    && identity(&path)? == entry.identity,
                "staging file modified or partially written"
            );
            pending.push(path);
            Ok(())
        };
        inspect(&staged.replacement, &snap.after_hash)?;
        if let Some(undo) = &staged.restoring {
            let original = snap.before.as_deref().context("unexpected restore stage")?;
            inspect(undo, &digest(original.as_bytes()))?;
        }
        Ok(pending)
    }

    fn stage_restore(
        &self,
        path: &Path,
        original: &str,
        journal: &mut Journal,
        i: usize,
    ) -> Result<NamedTempFile> {
        let mut temp = empty_stage(path)?;
        journal
            .staged
            .get_mut(i)
            .context("missing applied stage")?
            .restoring = Some(TempIdentity::capture(&temp)?);
        self.save_journal(journal)?;
        temp.disable_cleanup(true);
        journal.staged[i]
            .restoring
            .as_ref()
            .context("missing restore stage")?
            .verify_empty(&temp)?;
        fill_stage(&mut temp, original.as_bytes())?;
        temp.as_file()
            .set_permissions(path.metadata()?.permissions())?;
        Ok(temp)
    }

    fn undo_one(&self, snap: &Snapshot, journal: &mut Journal, i: usize) -> Result<()> {
        if let Some(staged) = journal.staged.get(i) {
            for path in self.pending_temps(snap, staged)? {
                fs::remove_file(path)?;
            }
        }
        match self.on_disk(snap, journal.staged.get(i))? {
            State::Original => return Ok(()),
            State::Conflict => bail!("external change"),
            State::Applied(_) => {}
        }
        let path = self.resolve(&snap.path)?;
        let temp = snap
            .before
            .as_deref()
            .map(|s| self.stage_restore(&path, s, journal, i))
            .transpose()?;
        let staged = journal.staged.get(i);
        ensure!(
            matches!(self.on_disk(snap, staged)?, State::Applied(_)),
            "file changed while restoring"
        );
        if let Some(file) = temp {
            let undo = staged
                .and_then(|s| s.restoring.as_ref())
                .context("missing restore stage")?;
            persist_checked(file, &path, false, |temp| {
                ensure!(
                    identity(temp)? == undo.identity
                        && Some(text(temp)?) == snap.before
                        && matches!(self.on_disk(snap, staged)?, State::Applied(_)),
                    "file changed while restoring"
                );
                Ok(())
            })?;
        } else {
            fs::remove_file(&path)?;
        }
        ensure!(
            self.on_disk(snap, staged)? == State::Original,
            "restore verification failed"
        );
        Ok(())
    }

    pub(crate) fn restore_batch(&self, id: &str) -> Result<String> {
        let cp = self.read_batch(id)?;
        let mut journal = self.read_journal(id, &cp)?;
        ensure!(journal.phase != Phase::Restored, "already restored");
        journal.phase = Phase::Restoring;
        self.save_journal(&journal)?;
        let mut conflicts = Vec::new();
        for (i, snap) in cp.files.iter().enumerate().rev() {
            if self.undo_one(snap, &mut journal, i).is_err() {
                conflicts.push(snap.path.as_str());
            }
        }
        journal.phase = if conflicts.is_empty() {
            Phase::Restored
        } else {
            Phase::Conflict
        };
        self.save_journal(&journal)?;
        ensure!(
            conflicts.is_empty(),
            "conflict, preserving user edits: {}",
            conflicts.join(", ")
        );
        Ok(format!(
            "Restored {}. Re-run checks for this version.",
            cp.files
                .iter()
                .map(|f| f.path.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ))
    }

    // Keep recovery inspection read-only. A conflicting temporary file also
    // blocks restoring that destination, even when the destination matches.
    fn inspect_recovery(
        &self,
        snap: &Snapshot,
        staged: Option<&Staged>,
        out: &mut String,
    ) -> Result<State> {
        if let Some(staged) = staged {
            match self.pending_temps(snap, staged) {
                Ok(files) => {
                    for file in files {
                        let name = file
                            .file_name()
                            .context("missing temp name")?
                            .to_string_lossy();
                        out.push_str(&format!("Pending cleanup for {}: {name}\n", snap.path));
                    }
                }
                Err(_) => {
                    out.push_str(&format!(
                        "Inspect staging files for {} before recovery\n",
                        snap.path
                    ));
                    return Ok(State::Conflict);
                }
            }
        }
        self.on_disk(snap, staged)
    }

    pub(crate) fn preview_batch_restore(&self, id: &str) -> Result<String> {
        let cp = self.read_batch(id)?;
        let journal = self.read_journal(id, &cp)?;
        ensure!(journal.phase != Phase::Restored, "already restored");
        let mut out = String::new();
        for (i, snap) in cp.files.iter().enumerate().rev() {
            match self.inspect_recovery(snap, journal.staged.get(i), &mut out) {
                Ok(State::Original) => out.push_str(&format!("Unchanged {}\n", snap.path)),
                Ok(State::Applied(current)) => out.push_str(&restore_diff(snap, &current)?),
                _ => out.push_str(&format!("Conflict, preserving {}\n", snap.path)),
            }
            ensure!(out.len() <= MAX_PREVIEW, "restore diff too large");
        }
        Ok(out)
    }

    /// Read-only recovery inventory. Never replay a half-written batch.
    pub fn recovery_status(&self) -> Result<String> {
        if !self.checkpoints.try_exists()? {
            return Ok("No interrupted batches.".into());
        }
        ensure!(
            self.checkpoints.canonicalize()? == self.checkpoints,
            "checkpoint directory changed"
        );
        let mut out = String::new();
        for entry in fs::read_dir(&self.checkpoints)? {
            let name = entry?.file_name();
            let Some(id) = name
                .to_str()
                .and_then(|s| s.strip_suffix(".batch.json"))
                .filter(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit()))
            else {
                continue;
            };
            let Ok(cp) = self.read_batch(id) else {
                out.push_str(&format!("{id}: damaged checkpoint\n"));
                continue;
            };
            let Ok(journal) = self.read_journal(id, &cp) else {
                out.push_str(&format!(
                    "{id}: missing or damaged journal, inspect manually\n"
                ));
                continue;
            };
            if matches!(journal.phase, Phase::Committed | Phase::Restored) {
                continue;
            }
            out.push_str(&format!(
                "{id}: {:?}, {} recorded\n",
                journal.phase, journal.applied
            ));
            for (i, snap) in cp.files.iter().enumerate() {
                let state = match self.inspect_recovery(snap, journal.staged.get(i), &mut out) {
                    Ok(State::Original) => "original",
                    Ok(State::Applied(_)) => "applied",
                    _ => "conflict",
                };
                out.push_str(&format!("{}: {state}\n", snap.path));
            }
            if out.len() >= MAX_OUTPUT - 128 {
                break;
            }
        }
        if out.is_empty() {
            out.push_str("No interrupted batches.");
        }
        if out.len() > MAX_OUTPUT {
            out.truncate(out.floor_char_boundary(MAX_OUTPUT - 64));
            out.push_str("\nRecovery list truncated.");
        }
        Ok(out)
    }
}

#[cfg(test)]
mod fault_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn interrupted_preparation_tracks_filled_and_empty_files_before_any_rename() -> Result<()> {
        for fault in ["none", "partial", "replaced"] {
            let dir = tempfile::tempdir()?;
            let root = dir.path().join("project");
            let db = dir.path().join("db");
            fs::create_dir(&root)?;
            let local = LocalTools::with_checkpoints(root.clone(), db.clone())?;
            let request: ChangeRequest = serde_json::from_value(json!({"files":[
                {"path":"a","content":"sensitive example"},
                {"path":"b","content":"not yet written"}
            ]}))?;
            let cp = Checkpoint {
                root: local.root.clone(),
                operation_id: agent_core::id(),
                proposal: "review".into(),
                files: local
                    .plan_batch(&request)?
                    .changes
                    .into_iter()
                    .map(|c| c.snapshot)
                    .collect(),
            };
            let data = serde_json::to_vec(&cp)?;
            let id = digest(&data);
            let paths = {
                let _guard = local.lock_edits()?;
                fs::write(local.batch_checkpoint(&id), data)?;
                let mut journal = Journal {
                    checkpoint: id.clone(),
                    phase: Phase::Preparing,
                    staged: vec![],
                    applied: 0,
                };
                let mut temps =
                    local.reserve_replacements(&cp, &mut journal, &CancellationToken::new())?;
                let durable = local.read_journal(&id, &cp)?;
                assert_eq!(durable.phase, Phase::Preparing);
                assert_eq!(durable.staged.len(), 2);
                for (stage, temp) in durable.staged.iter().zip(&temps) {
                    stage.replacement.verify_empty(temp)?;
                }
                fill_stage(&mut temps[0], b"sensitive example")?;
                [temps[0].path().to_owned(), temps[1].path().to_owned()]
            };
            let reopened = LocalTools::with_checkpoints(root.clone(), db)?;
            let status = reopened.recovery_status()?;
            assert_eq!(status.matches("Pending cleanup").count(), 2);
            assert!(!status.contains("sensitive example"));
            assert!(paths.iter().all(|p| p.exists()));
            match fault {
                "partial" => fs::write(&paths[0], "sensitive")?,
                "replaced" => {
                    fs::rename(&paths[0], root.join("moved"))?;
                    fs::write(&paths[0], "sensitive example")?;
                }
                _ => {}
            }
            if fault == "none" {
                reopened.restore(&id)?;
                assert!(!paths[0].exists());
            } else {
                let before = fs::read(&paths[0])?;
                assert!(
                    reopened
                        .preview_restore(&id)?
                        .contains("Conflict, preserving a")
                );
                assert!(reopened.restore(&id).is_err());
                assert!(reopened.recovery_status()?.contains("a: conflict"));
                assert_eq!(fs::read(&paths[0])?, before);
                assert!(reopened.retire_checkpoint(&id, true).is_err());
            }
            assert!(!paths[1].exists() && !root.join("a").exists() && !root.join("b").exists());
        }
        Ok(())
    }

    #[test]
    fn interrupted_restore_tracks_the_original_copy_and_resumes_safely() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("project");
        let db = dir.path().join("db");
        fs::create_dir(&root)?;
        fs::write(root.join("source"), "original")?;
        let local = LocalTools::with_checkpoints(root.clone(), db.clone())?;
        let request: ChangeRequest = serde_json::from_value(json!({"files":[
            {"path":"source","edits":[{"old":"original","new":"changed"}]}
        ]}))?;
        let id = local
            .apply_batch(
                &request,
                &local.plan_batch(&request)?.id()?,
                &CancellationToken::new(),
            )?
            .checkpoint
            .unwrap();
        let path = {
            let _guard = local.lock_edits()?;
            let cp = local.read_batch(&id)?;
            let mut journal = local.read_journal(&id, &cp)?;
            let old = serde_json::to_value(&journal.staged[0])?;
            assert!(old["name"].is_string() && old["identity"].is_string());
            assert!(old.get("restoring").is_none());
            journal.phase = Phase::Restoring;
            let source = local.resolve("source")?;
            let saved = local.stage_restore(&source, "original", &mut journal, 0)?;
            saved.path().to_owned()
        };
        let reopened = LocalTools::with_checkpoints(root.clone(), db)?;
        assert!(
            reopened
                .recovery_status()?
                .contains("Pending cleanup for source")
        );
        assert_eq!(fs::read_to_string(&path)?, "original");
        assert_eq!(fs::read_to_string(root.join("source"))?, "changed");
        reopened.restore(&id)?;
        assert!(!path.exists());
        assert_eq!(fs::read_to_string(root.join("source"))?, "original");
        assert_eq!(reopened.recovery_status()?, "No interrupted batches.");
        Ok(())
    }

    #[test]
    fn interrupted_renames_reconcile_by_hash_without_replay() -> Result<()> {
        // Stop at the most dangerous boundary, after the rename but before
        // writing its progress record. Reopen with a fresh tools instance.
        for cut in 0..3 {
            let temp = tempfile::tempdir()?;
            let root = temp.path().join("src");
            fs::create_dir(&root)?;
            fs::write(root.join("a"), "old")?;
            fs::write(root.join("b"), "old")?;
            let db = temp.path().join("db");
            let local = LocalTools::with_checkpoints(root.clone(), db.clone())?;
            let request: ChangeRequest = serde_json::from_value(json!({"files":[
                {"path":"a","edits":[{"old":"old","new":"new"}]},
                {"path":"b","edits":[{"old":"old","new":"new"}]},
                {"path":"c","content":"created"}
            ]}))?;
            let plan = local.plan_batch(&request)?;
            let mut id = String::new();
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _guard = local.lock_edits().unwrap();
                local.commit_with(
                    plan.changes,
                    "review",
                    &CancellationToken::new(),
                    |i, key| {
                        if i == cut {
                            id = key.to_owned();
                            panic!("injected interruption");
                        }
                        Ok(())
                    },
                )
            }));
            assert!(outcome.is_err() && !id.is_empty());
            let reopened = LocalTools::with_checkpoints(root.clone(), db)?;
            let status = reopened.recovery_status()?;
            assert!(
                status.contains("a: applied") && status.contains(&format!("{cut} recorded")),
                "{status}"
            );
            assert_eq!(fs::read_to_string(root.join("a"))?, "new");
            reopened.restore(&id)?;
            assert_eq!(fs::read_to_string(root.join("a"))?, "old");
            assert_eq!(fs::read_to_string(root.join("b"))?, "old");
            assert!(!root.join("c").exists());
            assert!(reopened.restore(&id).is_err());
        }
        Ok(())
    }

    #[test]
    fn races_disk_failure_and_cancel_roll_back_only_recorded_objects() -> Result<()> {
        for fault in ["second", "third", "disk", "cancel", "create"] {
            let temp = tempfile::tempdir()?;
            let root = temp.path().join("src");
            fs::create_dir(&root)?;
            fs::write(root.join("a"), "old")?;
            fs::write(root.join("b"), "old")?;
            let tools = LocalTools::with_checkpoints(root.clone(), temp.path().join("db"))?;
            let request: ChangeRequest = serde_json::from_value(json!({"files":[
                {"path":"a","edits":[{"old":"old","new":"new"}]},
                {"path":"b","edits":[{"old":"old","new":"new"}]},
                {"path":"c","content":"created"}
            ]}))?;
            let plan = tools.plan_batch(&request)?;
            let _guard = tools.lock_edits()?;
            let cancel = CancellationToken::new();
            let failed = tools.commit_with(plan.changes, "approval", &cancel, |i, _| {
                match (fault, i) {
                    ("second", 0) => fs::write(root.join("b"), "user")?,
                    ("third", 1) => fs::create_dir(root.join("c"))?,
                    ("disk", 1) => {
                        return Err(std::io::Error::from(std::io::ErrorKind::StorageFull).into());
                    }
                    ("cancel", 0) => cancel.cancel(),
                    ("create", 1) => fs::write(root.join("c"), "created")?,
                    _ => {}
                }
                Ok(())
            });
            assert!(failed.is_err());
            assert_eq!(fs::read_to_string(root.join("a"))?, "old");
            assert_eq!(
                fs::read_to_string(root.join("b"))?,
                if fault == "second" { "user" } else { "old" }
            );
            if fault == "create" {
                assert_eq!(fs::read_to_string(root.join("c"))?, "created");
            }
            if fault == "third" {
                assert!(root.join("c").is_dir());
            }
        }
        Ok(())
    }
}
