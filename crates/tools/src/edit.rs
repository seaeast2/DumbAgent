use crate::{
    Action, LocalTools, digest,
    workspace::{MAX_FILE, bounded_bytes, identity, text},
};
use agent_core::ToolResult;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use similar::TextDiff;
use std::{
    fs::{self, File},
    io::Write,
    path::Path,
    time::Duration,
};
use tempfile::NamedTempFile;
use tokio_util::sync::CancellationToken;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Snapshot {
    pub path: String,
    pub before: Option<String>,
    pub after_hash: String,
    // v0.1 single-file checkpoints did not contain identities.
    #[serde(default)]
    pub before_id: Option<String>,
    #[serde(default)]
    pub parent_id: String,
    #[serde(default)]
    pub ranges: Vec<(usize, usize)>,
}

pub(crate) struct Change {
    pub snapshot: Snapshot,
    pub after: String,
}

impl Change {
    pub(crate) fn preview(&self) -> Result<String> {
        let snap = &self.snapshot;
        let diff = TextDiff::configure()
            .timeout(Duration::from_millis(250))
            .diff_lines(snap.before.as_deref().unwrap_or_default(), &self.after)
            .unified_diff()
            .header(
                if snap.before.is_some() {
                    &snap.path
                } else {
                    "/dev/null"
                },
                &snap.path,
            )
            .to_string();
        ensure!(diff.len() <= 64 * 1024, "diff too large for approval");
        Ok(format!("{}\n{}", snap.path, diff))
    }

    pub(crate) fn id(&self) -> Result<String> {
        Ok(digest(&serde_json::to_vec(&self.snapshot)?))
    }
}

pub(crate) fn replacement(source: &str, old: &str, new: &str) -> Result<(usize, usize, String)> {
    ensure!(
        !old.is_empty(),
        "old must contain the exact text to replace"
    );
    let body = source.strip_prefix('\u{feff}').unwrap_or(source);
    let crlf = body.contains("\r\n") && !body.replace("\r\n", "").contains('\n');
    let normalize = |s: &str| {
        if crlf {
            s.replace("\r\n", "\n").replace('\n', "\r\n")
        } else {
            s.to_owned()
        }
    };
    let old = normalize(old);
    let start = body.find(&old).context("old text not found")?;
    ensure!(
        body.rfind(&old) == Some(start),
        "ambiguous replacement, include more context"
    );
    let offset = start + source.len() - body.len();
    let new = normalize(new);
    ensure!(new != old, "no change");
    Ok((offset, offset + old.len(), new))
}

pub(crate) fn empty_stage(path: &Path) -> Result<NamedTempFile> {
    Ok(tempfile::Builder::new()
        .prefix(".dumbagent-")
        .tempfile_in(path.parent().context("missing parent")?)?)
}

pub(crate) fn fill_stage(temp: &mut NamedTempFile, content: &[u8]) -> Result<()> {
    temp.write_all(content)?;
    temp.as_file().sync_all()?;
    Ok(())
}

pub(crate) fn stage(path: &Path, content: &[u8]) -> Result<NamedTempFile> {
    let mut temp = empty_stage(path)?;
    fill_stage(&mut temp, content)?;
    Ok(temp)
}

impl LocalTools {
    pub(crate) fn change(&self, action: &Action) -> Result<Change> {
        match action {
            Action::ApplyPatch { path, old, new } => self.make_change(path, None, &[(old, new)]),
            Action::CreateFile { path, content } => self.make_change(path, Some(content), &[]),
            _ => anyhow::bail!("expected a file change"),
        }
    }

    pub(crate) fn make_change(
        &self,
        raw: &str,
        content: Option<&str>,
        edits: &[(&str, &str)],
    ) -> Result<Change> {
        let path = self.resolve(raw)?;
        let parent_id = identity(path.parent().context("missing parent")?)?;
        let mut ranges = Vec::new();
        let (before, before_id, after) = if let Some(content) = content {
            ensure!(!path.try_exists()?, "file exists");
            (None, None, content.to_owned())
        } else {
            ensure!(
                !edits.is_empty() && edits.len() <= 128,
                "expected 1–128 exact replacements"
            );
            let id = identity(&path)?;
            let original = text(&path)?;
            ensure!(id == identity(&path)?, "file replaced while reading");
            let mut changes = edits
                .iter()
                .map(|(old, new)| replacement(&original, old, new))
                .collect::<Result<Vec<_>>>()?;
            changes.sort_by_key(|v| v.0);
            ensure!(
                changes.windows(2).all(|w| w[0].1 <= w[1].0),
                "overlapping edits"
            );
            let mut after = original.clone();
            for (start, end, new) in changes.into_iter().rev() {
                after.replace_range(start..end, &new);
                ranges.push((start, end));
            }
            ensure!(after != original, "no change");
            (Some(original), Some(id), after)
        };
        ensure!(
            after.len() <= MAX_FILE && !after.contains('\0'),
            "UTF-8 text up to 1 MiB required"
        );
        let snapshot = Snapshot {
            path: raw.replace('\\', "/"),
            before,
            after_hash: digest(after.as_bytes()),
            before_id,
            parent_id,
            ranges,
        };
        Ok(Change { snapshot, after })
    }

    pub(crate) fn lock_edits(&self) -> Result<File> {
        fs::create_dir_all(&self.checkpoints)?;
        ensure!(
            self.checkpoints.canonicalize()? == self.checkpoints,
            "checkpoint directory changed"
        );
        let lock = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.checkpoints.join("workspace.lock"))?;
        lock.try_lock()
            .context("another workspace edit is in progress")?;
        Ok(lock)
    }

    pub(crate) fn apply(
        &self,
        action: &Action,
        expected: &str,
        cancel: &CancellationToken,
    ) -> Result<ToolResult> {
        let _lock = self.lock_edits()?;
        let change = self.change(action)?;
        let id = change.id()?;
        ensure!(
            id == expected,
            "file changed after approval, please review the new diff"
        );
        self.commit_changes(vec![change], &id, cancel)
    }

    /// CLI only. Do not expose checkpoint retirement as an agent tool.
    pub fn retire_checkpoint(&self, id: &str, confirm: bool) -> Result<String> {
        ensure!(
            id.len() == 64
                && id
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
            "invalid checkpoint id"
        );
        let _lock = self.lock_edits()?;
        if self.batch_checkpoint(id).try_exists()? {
            return self.retire_batch(id, confirm);
        }
        let path = self.checkpoints.join(format!("{id}.json"));
        let data = bounded_bytes(&path, 8 * MAX_FILE)?;
        ensure!(digest(&data) == id, "corrupt checkpoint");
        let _: Snapshot = serde_json::from_slice(&data)?;
        if !confirm {
            return Ok(format!(
                "복원용 원본 {}바이트 삭제 예정 · {id} · --confirm 필요",
                data.len()
            ));
        }
        fs::remove_file(path)?;
        Ok(format!("복원 원본 삭제됨 · {id}"))
    }

    /// User-initiated recovery only. A checkpoint cannot be invoked by the model.
    pub fn restore(&self, id: &str) -> Result<String> {
        ensure!(
            id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()),
            "invalid checkpoint id"
        );
        let _lock = self.lock_edits()?;
        if self.batch_checkpoint(id).try_exists()? {
            return self.restore_batch(id);
        }
        let data = bounded_bytes(&self.checkpoints.join(format!("{id}.json")), 8 * MAX_FILE)?;
        ensure!(digest(&data) == id, "corrupt checkpoint");
        let snap: Snapshot = serde_json::from_slice(&data)?;
        let path = self.resolve(&snap.path)?;
        let temp = snap
            .before
            .map(|v| stage(&path, v.as_bytes()))
            .transpose()?;
        ensure!(
            digest(text(&path)?.as_bytes()) == snap.after_hash,
            "file changed since checkpoint, preserving user edits"
        );
        if let Some(temp) = temp {
            temp.as_file()
                .set_permissions(path.metadata()?.permissions())?;
            temp.persist(&path)?;
        } else {
            fs::remove_file(&path)?;
        }
        Ok(format!("Restored {}", snap.path))
    }

    pub fn preview_restore(&self, id: &str) -> Result<String> {
        ensure!(
            id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()),
            "invalid checkpoint id"
        );
        if self.batch_checkpoint(id).try_exists()? {
            return self.preview_batch_restore(id);
        }
        let data = bounded_bytes(&self.checkpoints.join(format!("{id}.json")), 8 * MAX_FILE)?;
        ensure!(digest(&data) == id, "corrupt checkpoint");
        let snap: Snapshot = serde_json::from_slice(&data)?;
        let current = text(&self.resolve(&snap.path)?)?;
        ensure!(
            digest(current.as_bytes()) == snap.after_hash,
            "conflict, preserving user edits"
        );
        restore_diff(&snap, &current)
    }
}

pub(crate) fn restore_diff(snap: &Snapshot, current: &str) -> Result<String> {
    let diff = TextDiff::configure()
        .timeout(Duration::from_millis(250))
        .diff_lines(current, snap.before.as_deref().unwrap_or_default())
        .unified_diff()
        .header(
            &snap.path,
            if snap.before.is_some() {
                &snap.path
            } else {
                "/dev/null"
            },
        )
        .to_string();
    ensure!(diff.len() <= 64 * 1024, "restore diff too large");
    Ok(format!(
        "{} {}\n{}",
        if snap.before.is_some() {
            "Restore"
        } else {
            "Remove created file"
        },
        snap.path,
        diff
    ))
}
