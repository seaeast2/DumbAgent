//! Payloads are keyed by the SHA-256 of serialized EventData, never by the
//! session envelope. A fork can therefore keep the same immutable payload.
use agent_core::{Event, EventData, id};
use anyhow::{Context, Result, ensure};
use fs2::FileExt;
use rusqlite::Connection;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};

pub(super) const INLINE: usize = 16 * 1024;
pub(super) const CAPACITY: u64 = 256 * 1024 * 1024;

#[cfg(test)]
thread_local! {
    pub(super) static READ_ATTEMPTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(super) struct Artifacts {
    dir: PathBuf,
    lock: PathBuf,
}

/// A failed INSERT or COMMIT must not consume space. This only ever holds
/// a path created in the current transaction, never a reused artifact.
pub(super) struct Pending(Option<PathBuf>);

impl Pending {
    pub(super) fn commit(mut self) {
        self.0 = None;
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = fs::remove_file(path);
        }
    }
}

fn linked(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

fn summary(data: &EventData, kind: &str) -> String {
    match data {
        EventData::ToolFinished { name, result, .. } => format!(
            "{kind} · {} · {}",
            name.chars().take(64).collect::<String>(),
            if result.success { "성공" } else { "실패" }
        ),
        EventData::ToolStarted { call, .. } | EventData::ApprovalRequested { call, .. } => format!(
            "{kind} · {}",
            call.name.chars().take(64).collect::<String>()
        ),
        _ => kind.to_owned(),
    }
}

impl Artifacts {
    pub(super) fn open(root: &Path) -> Result<Self> {
        let dir = root.join("artifacts");
        fs::create_dir_all(&dir)?;
        let store = Self {
            dir,
            lock: root.join("locks").join("artifacts.lock"),
        };
        store.check_dir()?;
        Ok(store)
    }

    fn check_dir(&self) -> Result<()> {
        let meta = self.dir.symlink_metadata()?;
        ensure!(meta.is_dir() && !linked(&meta), "잘못된 산출물 폴더");
        Ok(())
    }

    // Always acquire the connection mutex first. WAL readers can otherwise
    // see an old SQLite row after another process has deleted its file.
    pub(super) fn lock(&self, write: bool) -> Result<File> {
        let file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&self.lock)?;
        if write {
            FileExt::lock_exclusive(&file)?;
        } else {
            FileExt::lock_shared(&file)?;
        }
        self.check_dir()?;
        Ok(file)
    }

    fn path(&self, hash: &str) -> Result<PathBuf> {
        ensure!(
            hash.len() == 64
                && hash
                    .bytes()
                    .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)),
            "잘못된 산출물 SHA-256"
        );
        Ok(self.dir.join(format!("{hash}.json")))
    }

    fn read(&self, hash: &str, bytes: u64) -> Result<Vec<u8>> {
        #[cfg(test)]
        READ_ATTEMPTS.set(READ_ATTEMPTS.get() + 1);
        ensure!(bytes <= CAPACITY, "산출물 크기 한도 초과");
        let path = self.path(hash)?;
        let meta = path
            .symlink_metadata()
            .with_context(|| format!("산출물 없음 · {hash}"))?;
        ensure!(
            meta.is_file() && !linked(&meta) && meta.len() == bytes,
            "산출물 크기 또는 유형 불일치 · {hash}"
        );
        let mut content = Vec::new();
        File::open(path)?
            .take(bytes + 1)
            .read_to_end(&mut content)?;
        ensure!(
            content.len() as u64 == bytes && format!("{:x}", Sha256::digest(&content)) == hash,
            "산출물 SHA-256 불일치 · {hash}"
        );
        Ok(content)
    }

    fn used(&self) -> Result<u64> {
        let mut size = 0u64;
        for entry in fs::read_dir(&self.dir)? {
            let meta = entry?.path().symlink_metadata()?;
            ensure!(
                !linked(&meta) && meta.is_file(),
                "산출물 폴더에 지원하지 않는 항목이 있습니다"
            );
            size = size.saturating_add(meta.len());
        }
        Ok(size)
    }

    fn store(&self, hash: &str, payload: &[u8]) -> Result<Pending> {
        let target = self.path(hash)?;
        if target.try_exists()? {
            self.read(hash, payload.len() as u64)?;
            return Ok(Pending(None));
        }
        ensure!(
            self.used()?.saturating_add(payload.len() as u64) <= CAPACITY,
            "산출물 폴더 용량 256 MiB 초과 · 이전 세션을 내보낸 후 정리하세요"
        );
        let temp = self.dir.join(format!("{}.tmp", id()));
        let mut file = File::options().write(true).create_new(true).open(&temp)?;
        let mut pending = Pending(Some(temp.clone()));
        file.write_all(payload)?;
        file.sync_all()?;
        drop(file);
        fs::rename(temp, &target)?;
        pending.0 = Some(target);
        Ok(pending)
    }

    pub(super) fn encode(&self, event: &Event) -> Result<(String, Pending)> {
        let inline = serde_json::to_string(event)?;
        if inline.len() <= INLINE {
            return Ok((inline, Pending(None)));
        }
        let payload = serde_json::to_vec(&event.data)?;
        let hash = format!("{:x}", Sha256::digest(&payload));
        let pending = self.store(&hash, &payload)?;
        let value: Value = serde_json::from_str(&inline)?;
        let kind = value["type"].as_str().context("이벤트 유형 누락")?;
        let reference = json!({
            "schema_version": event.schema_version,
            "session_id": event.session_id,
            "turn_id": event.turn_id,
            "seq": event.seq,
            "timestamp_ms": event.timestamp_ms,
            "artifact": {
                "sha256": hash,
                "bytes": payload.len(),
                "summary": summary(&event.data, kind),
            }
        });
        Ok((reference.to_string(), pending))
    }

    pub(super) fn decode(&self, body: &str) -> Result<Event> {
        // Version 1 logs stored the entire event in a single JSON record.
        let mut envelope: Value = serde_json::from_str(body)?;
        if let Some(reference) = envelope
            .as_object_mut()
            .and_then(|map| map.remove("artifact"))
        {
            let hash = reference["sha256"].as_str().context("산출물 해시 누락")?;
            let bytes = reference["bytes"].as_u64().context("산출물 크기 누락")?;
            let payload = self.read(hash, bytes)?;
            let data: serde_json::Map<String, Value> = serde_json::from_slice(&payload)?;
            let fields = envelope.as_object_mut().context("잘못된 이벤트 형식")?;
            for (name, value) in data {
                ensure!(
                    fields.insert(name, value).is_none(),
                    "이벤트 메타데이터 충돌"
                );
            }
        }
        let mut event: Event = serde_json::from_value(envelope)?;
        event.data = agent_core::durable(event.data);
        Ok(event)
    }

    /// Called only after the session deletion commits, while the exclusive
    /// lock still excludes readers and new references from other processes.
    pub(super) fn remove_unused(&self, db: &Connection, hashes: Vec<String>) -> Result<()> {
        let mut query = db.prepare(
            "SELECT EXISTS(SELECT 1 FROM events WHERE json_extract(body,'$.artifact.sha256')=?1)",
        )?;
        for hash in hashes {
            let referenced: bool = query.query_row([&hash], |row| row.get(0))?;
            if !referenced {
                let path = self.path(&hash)?;
                if path.try_exists()? {
                    let meta = path.symlink_metadata()?;
                    ensure!(!linked(&meta) && meta.is_file(), "잘못된 산출물 유형");
                    fs::remove_file(path)?;
                }
            }
        }
        Ok(())
    }
}
