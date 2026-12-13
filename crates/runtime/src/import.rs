//! Explicit desktop import. Never exposed as a tool to the model.
use crate::Runtime;
use agent_core::{Mode, ToolCall, ToolExecutor};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    io::Write,
    path::{Path, PathBuf},
};
use tokio_util::sync::CancellationToken;

const MAX_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, PartialEq, Eq)]
pub struct AttachmentReview {
    source: PathBuf,
    destination: String,
    workspace: PathBuf,
    hash: String,
    size: usize,
}

impl AttachmentReview {
    pub fn destination(&self) -> &str {
        &self.destination
    }
    pub fn description(&self) -> String {
        format!(
            "원본\n{}\n\n복사할 위치\n{}\n\n{} bytes\nSHA-256 {}\n\n프로젝트에 복사한 파일은 세션 삭제 후에도 남습니다. 프로젝트에 접근할 수 있는 사람과 도구에 내용이 공개될 수 있습니다.",
            self.source.display(),
            self.workspace.join(&self.destination).display(),
            self.size,
            self.hash
        )
    }
}

impl Runtime {
    pub fn attachment_path(&self, path: &Path) -> Result<Option<String>> {
        ensure!(path.is_absolute(), "절대 경로만 선택하세요.");
        #[cfg(windows)]
        ensure!(
            matches!(path.components().next(), Some(std::path::Component::Prefix(p))
            if matches!(p.kind(), std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_))),
            "로컬 드라이브의 파일만 선택하세요."
        );
        for component in path.ancestors() {
            let meta = component.symlink_metadata()?;
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                ensure!(
                    meta.file_attributes() & 0x400 == 0,
                    "연결 경로는 제외됩니다."
                );
            }
            ensure!(!meta.is_symlink(), "연결 경로는 제외됩니다.");
        }
        let canonical = path.canonicalize()?;
        let Ok(local) = canonical.strip_prefix(&self.config.workspace) else {
            return Ok(None);
        };
        let name = local.to_str().context("잘못된 파일명")?.replace('\\', "/");
        self.local.read_attachment(&name, MAX_BYTES)?;
        Ok(Some(name))
    }

    fn inspect_import(&self, path: &Path) -> Result<(AttachmentReview, Vec<u8>)> {
        ensure!(
            self.attachment_path(path)?.is_none(),
            "프로젝트 안의 파일은 직접 첨부하세요."
        );
        let source = path.canonicalize()?;
        ensure!(
            !source.starts_with(self.config.data_dir.canonicalize()?),
            "앱 데이터는 첨부할 수 없습니다."
        );
        // Use the normal workspace policy for the entire external path, including
        // excluded parent directories, hard links, ignored and sensitive files.
        let bytes = self.local.read_external_attachment(&source, MAX_BYTES)?;
        let extension = source
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let suffix = match extension.as_str() {
            "png" if bytes.starts_with(b"\x89PNG\r\n\x1a\n") => "png",
            "jpg" | "jpeg" if bytes.starts_with(&[0xff, 0xd8, 0xff]) => "jpg",
            "txt" | "md" | "csv" | "json"
                if std::str::from_utf8(&bytes).is_ok() && !bytes.contains(&0) =>
            {
                "txt"
            }
            _ => anyhow::bail!("지원 형식은 UTF-8 TXT·MD·CSV·JSON과 PNG·JPEG입니다."),
        };
        let hash = format!("{:x}", Sha256::digest(&bytes));
        let destination = format!("attachment-{}.{suffix}", &hash[..16]);
        let workspace = self.config.workspace.clone();
        ensure!(
            !workspace.join(&destination).try_exists()?,
            "같은 이름의 파일이 이미 존재합니다. 프로젝트에서 직접 선택하세요."
        );
        Ok((
            AttachmentReview {
                source,
                destination,
                workspace,
                hash,
                size: bytes.len(),
            },
            bytes,
        ))
    }

    pub fn review_import(&self, path: &Path) -> Result<AttachmentReview> {
        Ok(self.inspect_import(path)?.0)
    }

    /// The review is minted only by review_import. Revalidate the workspace,
    /// source and destination immediately before the explicit copy action.
    pub async fn import_attachment(
        &self,
        review: &AttachmentReview,
        mode: Mode,
        cancel: &CancellationToken,
    ) -> Result<String> {
        ensure!(
            mode == Mode::Edit,
            "외부 첨부를 복사하려면 승인 후 편집 모드를 선택하세요."
        );
        ensure!(!cancel.is_cancelled(), "첨부 복사를 취소했습니다.");
        let _lock = self.store.workspace_lock(&self.config.workspace)?;
        let (current, bytes) = self.inspect_import(&review.source)?;
        ensure!(
            current == *review,
            "원본 또는 프로젝트가 바뀌었습니다. 다시 검토하세요."
        );
        self.local
            .prepare(&ToolCall {
                name: "create_file".into(),
                args: serde_json::json!({"path": current.destination, "content": ""}),
            })
            .await?;
        ensure!(
            current.workspace.canonicalize()? == current.workspace,
            "프로젝트 경로가 바뀌었습니다."
        );
        let mut temp = tempfile::NamedTempFile::new_in(&current.workspace)?;
        temp.write_all(&bytes)?;
        temp.as_file().sync_all()?;
        ensure!(!cancel.is_cancelled(), "첨부 복사를 취소했습니다.");
        temp.persist_noclobber(current.workspace.join(&current.destination))?;
        Ok(current.destination)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;
    use std::fs;

    #[tokio::test]
    async fn outside_import_requires_unchanged_review_and_no_overwrite() -> Result<()> {
        let root = tempfile::tempdir()?;
        let workspace = root.path().join("작업");
        fs::create_dir(&workspace)?;
        let runtime = Runtime::open(Config {
            workspace: workspace.clone(),
            data_dir: root.path().join("db"),
            ..Config::default()
        })?;
        let source = root.path().join("외부.txt");
        fs::write(&source, "텍스트")?;
        let old = runtime.review_import(&source)?;
        fs::write(&source, "달라짐")?;
        let cancel = CancellationToken::new();
        assert!(
            runtime
                .import_attachment(&old, Mode::Edit, &cancel)
                .await
                .is_err()
        );
        assert!(!workspace.join(old.destination()).exists());
        let review = runtime.review_import(&source)?;
        assert!(
            runtime
                .import_attachment(&review, Mode::ReadOnly, &cancel)
                .await
                .is_err()
        );
        let stopped = cancel.child_token();
        stopped.cancel();
        assert!(
            runtime
                .import_attachment(&review, Mode::Edit, &stopped)
                .await
                .is_err()
        );
        let file = runtime
            .import_attachment(&review, Mode::Edit, &cancel)
            .await?;
        assert_eq!(fs::read_to_string(workspace.join(&file))?, "달라짐");
        assert!(
            runtime
                .import_attachment(&review, Mode::Edit, &cancel)
                .await
                .is_err()
        );
        assert_eq!(runtime.attachment_path(&workspace.join(&file))?, Some(file));
        let secret = root.path().join(".env.txt");
        fs::write(&secret, "secret")?;
        assert!(runtime.review_import(&secret).is_err());
        let excluded = root.path().join("excluded");
        fs::create_dir(&excluded)?;
        fs::write(root.path().join(".ignore"), "excluded/\n")?;
        let ignored = excluded.join("data.txt");
        fs::write(&ignored, "ignored")?;
        assert!(runtime.review_import(&ignored).is_err());
        let linked = root.path().join("linked.txt");
        fs::hard_link(&source, &linked)?;
        assert!(runtime.review_import(&linked).is_err());
        Ok(())
    }
}
