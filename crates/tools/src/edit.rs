use crate::{
    Action, LocalTools, digest,
    workspace::{MAX_FILE, bounded_bytes, text},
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
struct Snapshot {
    path: String,
    before: Option<String>,
    after_hash: String,
}

pub(crate) struct Change {
    snapshot: Snapshot,
    after: String,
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

fn replace(source: &str, old: &str, new: &str) -> Result<String> {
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
    let mut updated = source.to_owned();
    updated.replace_range(offset..offset + old.len(), &normalize(new));
    ensure!(updated != source, "no change");
    Ok(updated)
}

fn stage(path: &Path, content: &[u8]) -> Result<NamedTempFile> {
    let mut temp = NamedTempFile::new_in(path.parent().context("missing parent")?)?;
    temp.write_all(content)?;
    temp.as_file().sync_all()?;
    Ok(temp)
}

impl LocalTools {
    pub(crate) fn change(&self, action: &Action) -> Result<Change> {
        let (raw, before, after) = match action {
            Action::ApplyPatch { path, old, new } => {
                let original = text(&self.resolve(path)?)?;
                let after = replace(&original, old, new)?;
                (path, Some(original), after)
            }
            Action::CreateFile { path, content } => {
                ensure!(!self.resolve(path)?.try_exists()?, "file exists");
                (path, None, content.clone())
            }
            _ => anyhow::bail!("expected a file change"),
        };
        ensure!(
            after.len() <= MAX_FILE && !after.contains('\0'),
            "UTF-8 text up to 1 MiB required"
        );
        let snapshot = Snapshot {
            path: raw.clone(),
            before,
            after_hash: digest(after.as_bytes()),
        };
        Ok(Change { snapshot, after })
    }

    fn lock_edits(&self) -> Result<File> {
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
        let snap = change.snapshot;
        let path = self.resolve(&snap.path)?;
        let temp = stage(&path, change.after.as_bytes())?;
        let checkpoint = self.checkpoints.join(format!("{id}.json"));
        let data = serde_json::to_vec(&snap)?;
        if checkpoint.try_exists()? {
            ensure!(
                bounded_bytes(&checkpoint, data.len())? == data,
                "corrupt checkpoint"
            );
        } else {
            stage(&checkpoint, &data)?.persist_noclobber(&checkpoint)?;
        }
        ensure!(self.resolve(&snap.path)? == path, "path changed");
        if let Some(original) = snap.before {
            temp.as_file()
                .set_permissions(path.metadata()?.permissions())?;
            ensure!(
                text(&path)? == original,
                "file changed while preparing the write"
            );
            ensure!(!cancel.is_cancelled(), "cancelled");
            temp.persist(&path)?;
        } else {
            ensure!(!cancel.is_cancelled(), "cancelled");
            temp.persist_noclobber(&path)?;
        }
        let mut result = ToolResult::ok(format!(
            "Updated {} (SHA-256 {}). Checkpoint {id}",
            snap.path, snap.after_hash
        ));
        result.checkpoint = Some(id);
        Ok(result)
    }

    /// User-initiated recovery only. A checkpoint cannot be invoked by the model.
    pub fn restore(&self, id: &str) -> Result<String> {
        ensure!(
            id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()),
            "invalid checkpoint id"
        );
        let _lock = self.lock_edits()?;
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
}
