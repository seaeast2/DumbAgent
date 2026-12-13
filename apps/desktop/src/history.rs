//! The worker is the only writer to the GPUI update lane. Hold a live
//! delivery until every missing sequence has been replayed from storage.
//! Only Update::Event can ever carry a response capability.
mod paging;
pub use paging::TranscriptPage;

use crate::bridge::Update;
use agent_core::{Event, EventData, SessionSummary, TaskOutcome, ToolExecutor};
use anyhow::{Context, Result, ensure};
use dumbagent_runtime::Runtime;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use tokio::sync::mpsc::Sender;

pub const PAGE: usize = 100;

pub fn deferred(event: &Event) -> bool {
    matches!(&event.data, EventData::Note { text } if text.starts_with("[deferred]"))
}

pub fn checked_outcome(event: &Event) -> Option<&TaskOutcome> {
    match &event.data {
        EventData::TurnEnded {
            outcome: Some(result),
            ..
        } if !result.checks.is_empty() => Some(result),
        _ => None,
    }
}

// Run only on explicit inspection, on the worker. A matching subset of hashes
// can never establish that every dependency of an earlier check still matches.
pub fn inputs_changed(runtime: &Runtime, event: &Event) -> bool {
    let Some(result) = checked_outcome(event) else {
        return false;
    };
    // Bound I/O for old and imported records. LocalTools also bounds each
    // read to 1 MiB and enforces workspace and protected-path checks.
    result.changed.len() > 16
        || result.changed.iter().any(|path| {
            result
                .changed_sha256
                .get(path)
                .is_none_or(|expected| runtime.local().file_digest(path).as_ref() != Some(expected))
        })
}

// A display overlay only. Keep the historical evidence intact, including
// its version, counts and the meaning of CheckRun.current at turn end.
#[derive(Default)]
pub struct CheckHistory {
    restores: BTreeMap<PathBuf, i64>,
    changed: BTreeSet<u64>,
}

impl CheckHistory {
    pub fn reset_session(&mut self) {
        self.changed.clear();
    }

    pub fn inspected(&mut self, seq: u64, changed: bool) {
        if changed {
            self.changed.insert(seq);
        }
    }

    pub fn restore_finished(
        &mut self,
        workspace: &Path,
        at: i64,
        result: Result<String, String>,
    ) -> (String, bool) {
        // A batch may have restored some files before another file conflicted.
        // Checks in other sessions can also depend on the restored files.
        self.restores
            .entry(workspace.to_owned())
            .and_modify(|previous| *previous = (*previous).max(at))
            .or_insert(at);
        match result {
            Ok(text) => (
                format!("복원했습니다. 기존 검사를 다시 실행하세요. · {text}"),
                false,
            ),
            Err(error) => (
                format!(
                    "복원 미완료 · 일부 파일이 바뀌었을 수 있습니다. 변경 내용을 확인하고 다시 검사하세요.\n{error}"
                ),
                true,
            ),
        }
    }

    pub fn needs_recheck(&self, workspace: &Path, event: &Event) -> bool {
        checked_outcome(event).is_some()
            && (self.changed.contains(&event.seq)
                || self
                    .restores
                    .get(workspace)
                    .is_some_and(|at| event.timestamp_ms <= *at))
    }
}

pub fn contiguous(session: &str, after: u64, events: &[Event]) -> bool {
    events.iter().enumerate().all(|(i, event)| {
        event.session_id == session && after.checked_add(i as u64 + 1) == Some(event.seq)
    })
}

#[derive(Default)]
pub struct Cursor {
    id: String,
    last: u64,
}

impl Cursor {
    pub fn open(&mut self, id: String, events: &[Event]) -> Result<()> {
        let after = events.first().map_or(0, |e| e.seq.saturating_sub(1));
        ensure!(
            contiguous(&id, after, events),
            "세션 순번이 일치하지 않습니다."
        );
        self.id = id;
        self.last = events.last().map_or(0, |e| e.seq);
        Ok(())
    }

    pub async fn through(
        &mut self,
        runtime: &Runtime,
        end: u64,
        tx: &Sender<Update>,
    ) -> Result<()> {
        while end > self.last {
            let count = (end - self.last).min(PAGE as u64);
            let before = self.last + count;
            let page = runtime.history_heads(&self.id, before.checked_add(1), count as usize)?;
            ensure!(
                page.len() == count as usize && contiguous(&self.id, self.last, &page),
                "누락된 이력을 복구할 수 없습니다. 세션을 다시 여세요."
            );
            tx.send(Update::Replay(self.id.clone(), page))
                .await
                .map_err(|_| anyhow::anyhow!("창이 닫혔습니다."))?;
            self.last = before;
        }
        Ok(())
    }

    pub async fn refresh(&mut self, runtime: &Runtime, tx: &Sender<Update>) -> Result<()> {
        if self.id.is_empty() {
            return Ok(());
        }
        let tail = runtime.history_heads(&self.id, None, 1)?;
        let end = tail.last().map_or(0, |e| e.seq);
        ensure!(
            end >= self.last,
            "세션이 삭제되었거나 이력이 변경되었습니다."
        );
        self.through(runtime, end, tx).await
    }

    pub async fn live(
        &mut self,
        runtime: &Runtime,
        event: Event,
        tx: &Sender<Update>,
    ) -> Result<()> {
        ensure!(event.session_id == self.id, "다른 세션의 응답입니다.");
        if event.seq <= self.last {
            return Ok(());
        }
        self.through(runtime, event.seq - 1, tx).await?;
        let seq = event.seq;
        tx.send(Update::Event(event))
            .await
            .map_err(|_| anyhow::anyhow!("창이 닫혔습니다."))?;
        self.last = seq;
        Ok(())
    }
}

// Display preferences stay outside the transcript. They cannot influence
// prompts, project membership or permissions.
pub type Preferences = std::collections::BTreeMap<String, Value>;

pub fn preferences(
    runtime: &Runtime,
    edit: Option<(String, Option<String>, bool)>,
) -> Result<Preferences> {
    let dir = &runtime.config.data_dir;
    let path = dir.join("desktop-history.json");
    let _guard = if edit.is_some() {
        let lock = fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("desktop-history.lock"))?;
        fs2::FileExt::try_lock_exclusive(&lock)?;
        Some(lock)
    } else {
        None
    };
    let mut prefs: Preferences = if path.try_exists()? {
        serde_json::from_slice(&fs::read(&path)?)?
    } else {
        Preferences::new()
    };
    if let Some((id, title, pinned)) = edit {
        if let Some(title) = title {
            ensure!(
                runtime
                    .sessions()?
                    .iter()
                    .any(|s| s.id == id && s.workspace == runtime.config.workspace),
                "현재 프로젝트의 대화만 편집할 수 있습니다."
            );
            ensure!(
                title.chars().count() <= 100 && !title.chars().any(char::is_control),
                "이름은 100자 이내로 입력하세요."
            );
            prefs.insert(
                id,
                serde_json::json!({"title": title.trim(), "pinned": pinned}),
            );
        } else {
            prefs.remove(&id);
        }
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(&serde_json::to_vec(&prefs)?)?;
        file.as_file().sync_all()?;
        file.persist(path)
            .context("표시 설정을 저장할 수 없습니다.")?;
    }
    Ok(prefs)
}

pub fn title(session: &SessionSummary, prefs: &Preferences) -> String {
    prefs
        .get(&session.id)
        .and_then(|p| p["title"].as_str())
        .filter(|t| !t.is_empty())
        .unwrap_or(&session.title)
        .to_owned()
}

pub fn pinned(id: &str, prefs: &Preferences) -> bool {
    prefs.get(id).is_some_and(|p| p["pinned"] == true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_core::Mode;
    use dumbagent_runtime::Config;
    use tokio::sync::mpsc;

    #[tokio::test]
    async fn live_gap_is_replayed_once_without_reactivating_a_prompt() -> Result<()> {
        let root = tempfile::tempdir()?;
        let workspace = root.path().join("project");
        fs::create_dir(&workspace)?;
        let runtime = Runtime::open(Config {
            workspace,
            data_dir: root.path().join("state"),
            ..Config::default()
        })?;
        let mut handle = runtime
            .start(
                None,
                r#"/tool create_file {"path":"no.txt","content":"x"}"#.into(),
                Mode::Edit,
            )
            .await?;
        while let Some(event) = handle.events.recv().await {
            if let EventData::ApprovalRequested { approval_id, .. } = event.data {
                handle.control.approve(approval_id, false);
            }
        }
        let all = runtime.history(&handle.session_id)?;
        let mut cursor = Cursor::default();
        cursor.open(handle.session_id.clone(), &all[..1])?;
        let (tx, mut rx) = mpsc::channel(8);
        let last = all.last().unwrap().clone();
        cursor.live(&runtime, last.clone(), &tx).await?;
        cursor.live(&runtime, last.clone(), &tx).await?;
        let Some(Update::Replay(_, events)) = rx.recv().await else {
            panic!("missing replay")
        };
        assert!(contiguous(&handle.session_id, 1, &events));
        assert!(
            events
                .iter()
                .any(|e| matches!(e.data, EventData::ApprovalRequested { .. }))
        );
        assert!(matches!(rx.recv().await, Some(Update::Event(e)) if e.seq == last.seq));
        assert!(rx.try_recv().is_err());
        let mut foreign = last;
        foreign.session_id = "other".into();
        assert!(cursor.live(&runtime, foreign, &tx).await.is_err());
        assert!(!runtime.config.workspace.join("no.txt").exists());
        Ok(())
    }
}
