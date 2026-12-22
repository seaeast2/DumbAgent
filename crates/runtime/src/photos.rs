//! Desktop-only photo selection. Never interpret model text as a file path.
use crate::Runtime;
use agent_core::Photo;
use anyhow::{Context, Result, ensure};
use image::{ImageFormat, ImageReader, Limits};
use sha2::{Digest, Sha256};
use std::{io::Cursor, path::Path, sync::Arc};

pub const MAX: usize = 8 * 1024 * 1024;

fn reader(bytes: &[u8]) -> Result<ImageReader<Cursor<&[u8]>>> {
    ensure!(bytes.len() <= MAX, "8 MiB 이하의 파일을 선택하세요.");
    let format = image::guess_format(bytes)?;
    ensure!(
        matches!(format, ImageFormat::Png | ImageFormat::Jpeg),
        "PNG·JPEG만 지원합니다."
    );
    let mut r = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(96 * 1024 * 1024);
    r.limits(limits);
    Ok(r)
}

pub fn decode(bytes: &[u8], edge: u32) -> Result<image::RgbaImage> {
    let (w, h) = reader(bytes)?.into_dimensions()?;
    ensure!(
        w != 0 && h != 0 && u64::from(w) * u64::from(h) <= 16_000_000,
        "사진은 1,600만 화소까지 지원합니다."
    );
    let mut decoder = reader(bytes)?.into_decoder()?;
    use image::ImageDecoder;
    let orientation = decoder.orientation()?;
    let mut pixels = image::DynamicImage::from_decoder(decoder)?;
    pixels.apply_orientation(orientation);
    let edge = edge.clamp(1, 2048);
    if pixels.width().max(pixels.height()) > edge {
        pixels = pixels.thumbnail(edge, edge);
    }
    Ok(pixels.into_rgba8())
}

impl Runtime {
    pub fn select_photo(&self, path: &Path, persist: bool) -> Result<Photo> {
        ensure!(self.config.rich_content, "사진 표시가 꺼져 있습니다.");
        let before = path.canonicalize()?;
        let relative = self.attachment_path(path)?;
        ensure!(
            path.canonicalize()? == before,
            "선택한 사진 경로가 바뀌었습니다."
        );
        let bytes = if let Some(path) = relative {
            self.local().read_attachment(&path, MAX)?
        } else {
            ensure!(
                !before.starts_with(self.config.data_dir.canonicalize()?),
                "앱 데이터는 첨부할 수 없습니다."
            );
            self.local().read_external_attachment(&before, MAX)?
        };
        let name = path
            .file_name()
            .and_then(|v| v.to_str())
            .context("사진 파일 이름 오류")?;
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        ensure!(
            matches!(
                (ext.as_str(), image::guess_format(&bytes)?),
                ("png", ImageFormat::Png) | ("jpg" | "jpeg", ImageFormat::Jpeg)
            ),
            "파일 형식과 확장자를 확인하세요."
        );
        let (w, h) = reader(&bytes)?.into_dimensions()?;
        ensure!(
            w > 0 && h > 0 && u64::from(w) * u64::from(h) <= 16_000_000,
            "1,600만 화소를 초과합니다."
        );
        // Do not retain malformed images in a session or its backups.
        if persist {
            decode(&bytes, 1)?;
        }
        ensure!(
            !name.chars().any(char::is_control),
            "사진 파일 이름에 제어 문자가 있습니다."
        );
        Ok(Photo {
            name: agent_core::redact(name),
            sha256: format!("{:x}", Sha256::digest(&bytes)),
            persist,
            bytes: Some(Arc::new(bytes)),
        })
    }
}

#[derive(Clone)]
pub struct PhotoReader {
    store: Arc<dumbagent_store::Store>,
    workspace: std::path::PathBuf,
}
impl Runtime {
    pub fn photo_reader(&self) -> PhotoReader {
        PhotoReader {
            store: self.store.clone(),
            workspace: self.config.workspace.clone(),
        }
    }
}
impl PhotoReader {
    pub fn read(
        &self,
        session: &str,
        seq: u64,
        index: usize,
        photo: &Photo,
    ) -> Result<Arc<Vec<u8>>> {
        if !photo.persist {
            return photo.bytes.clone().context("임시 사진이 만료되었습니다.");
        }
        Ok(Arc::new(self.store.photo(
            &self.workspace,
            session,
            seq,
            index,
            &photo.sha256,
        )?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Config, backup};
    use agent_core::{EventData, Mode, Status};
    use std::fs;

    fn config(root: &Path) -> Result<Config> {
        let workspace = root.join("project");
        fs::create_dir_all(&workspace)?;
        Ok(Config {
            workspace,
            data_dir: root.join("data"),
            rich_content: true,
            ..Default::default()
        })
    }

    async fn show(rt: &Runtime, photos: Vec<Photo>) -> Result<(String, u64)> {
        let mut handle = rt
            .start_with_photos(
                None,
                "선택한 사진 보기".into(),
                Mode::Chat,
                photos.clone(),
                true,
            )
            .await?;
        let mut answer = None;
        let mut success = false;
        while let Some(e) = handle.events.recv().await {
            match e.data {
                EventData::ModelStarted { .. } | EventData::ToolStarted { .. } => {
                    panic!("offline gallery cannot use a model or tools")
                }
                EventData::AnswerReady {
                    presentation: Some(p),
                    ..
                } => {
                    assert_eq!(p.photos.len(), photos.len());
                    assert!(p.photos.iter().all(|photo| photo.bytes.is_some()));
                    assert!(answer.replace(e.seq).is_none());
                }
                EventData::TurnEnded { status, .. } => success = status == Status::Success,
                _ => {}
            }
        }
        assert!(success);
        Ok((handle.session_id, answer.unwrap()))
    }

    #[tokio::test]
    async fn gallery_lifetime_fork_scope_backup_and_last_reference() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let cfg = config(tmp.path())?;
        let rt = Runtime::open(cfg.clone())?;
        let path = cfg.workspace.join("한글 사진.png");
        let jpeg = cfg.workspace.join("다른 사진.jpg");
        let pixels = image::RgbImage::from_pixel(40, 20, image::Rgb([12, 89, 255]));
        pixels.save(&path)?;
        pixels.save(&jpeg)?;
        let bytes = fs::read(&path)?;
        let temp = rt.select_photo(&path, false)?;
        let (one, seq) = show(&rt, vec![temp.clone()]).await?;
        let export = rt.export(&one)?;
        assert!(
            !export.contains("presentation")
                && !export.contains("사진.png")
                && !export.contains(&temp.sha256)
        );
        let (id, s) = show(
            &rt,
            vec![rt.select_photo(&path, true)?, rt.select_photo(&jpeg, true)?],
        )
        .await?;
        let EventData::AnswerReady {
            presentation: Some(p),
            ..
        } = rt.history_event(&id, s)?.data
        else {
            panic!()
        };
        assert_eq!(
            p.description(),
            "[사진 1 · 한글 사진.png]\n[사진 2 · 다른 사진.jpg]"
        );
        assert!(p.photos.iter().all(|photo| photo.bytes.is_none()));
        assert!(!rt.export(&id)?.contains("\"bytes\""));
        assert!(rt.photo_reader().read(&one, seq, 0, &p.photos[0]).is_err());
        assert!(rt.photo_reader().read(&id, s, 1, &p.photos[0]).is_err());
        assert!(rt.store.photo(tmp.path(), &id, s, 0, &temp.sha256).is_err());
        for (index, photo) in p.photos.iter().enumerate() {
            let data = rt.photo_reader().read(&id, s, index, photo)?;
            assert_eq!(decode(&data, 10)?.dimensions(), (10, 5));
        }
        let branch = rt.fork(&id, None)?;
        rt.delete(&id)?;
        drop(rt);
        let snapshot = tmp.path().join("backup");
        backup::create(&cfg.data_dir, &snapshot)?;
        let restored = tmp.path().join("restore");
        backup::restore(&snapshot, &restored)?;
        let rt = Runtime::open(Config {
            data_dir: restored.clone(),
            ..cfg
        })?;
        assert_eq!(
            rt.photo_reader()
                .read(&branch, s, 0, &p.photos[0])?
                .as_slice(),
            bytes
        );
        let db = rusqlite::Connection::open(restored.join("sessions.sqlite3"))?;
        db.execute("UPDATE photo_blobs SET payload=x'01'", [])?;
        assert!(rt.photo_reader().read(&branch, s, 0, &p.photos[0]).is_err());
        rt.delete(&branch)?;
        assert_eq!(
            db.query_row("SELECT count(*) FROM photo_blobs", [], |r| r
                .get::<_, i64>(0))?,
            0
        );
        assert_eq!(fs::read(path)?, bytes);
        Ok(())
    }

    #[test]
    fn invalid_format_oversize_and_unauthorized_paths_are_rejected() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let cfg = config(tmp.path())?;
        let path = cfg.workspace.join("photo.png");
        image::RgbImage::new(50, 80).save(&path)?;
        let mut rt = Runtime::open(cfg.clone())?;
        let bytes = fs::read(&path)?;
        assert!(decode(&bytes[..40], 10).is_err());
        assert!(decode(&vec![0; MAX + 1], 10).is_err());
        let wrong = cfg.workspace.join("photo.jpeg");
        fs::write(&wrong, &bytes)?;
        assert!(rt.select_photo(&wrong, false).is_err());
        let large = cfg.workspace.join("wide.png");
        image::RgbImage::new(8200, 1).save(&large)?;
        assert!(rt.select_photo(&large, true).is_err());
        assert!(rt.select_photo(Path::new("photo.png"), false).is_err());
        #[cfg(unix)]
        {
            let link = cfg.workspace.join("link.png");
            std::os::unix::fs::symlink(&path, &link)?;
            assert!(rt.select_photo(&link, true).is_err());
        }
        rt.config.rich_content = false;
        assert!(rt.select_photo(&path, false).is_err());
        Ok(())
    }
}
