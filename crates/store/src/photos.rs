//! Image payloads are separate from the version-1 JSON event log. Older
//! readers ignore presentation metadata. Only explicit opt-in saves bytes.
use super::*;

pub(super) fn init(db: &Connection) -> Result<()> {
    db.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS photo_blobs(
            digest TEXT PRIMARY KEY, payload BLOB NOT NULL);
        CREATE TABLE IF NOT EXISTS photo_refs(
            session TEXT NOT NULL, seq INTEGER NOT NULL, ordinal INTEGER NOT NULL,
            digest TEXT NOT NULL REFERENCES photo_blobs(digest),
            PRIMARY KEY(session,seq,ordinal),
            FOREIGN KEY(session,seq) REFERENCES events(session,seq) ON DELETE CASCADE);
        CREATE INDEX IF NOT EXISTS photo_digest ON photo_refs(digest);
        CREATE TRIGGER IF NOT EXISTS photo_cleanup AFTER DELETE ON photo_refs
            BEGIN DELETE FROM photo_blobs WHERE digest=OLD.digest
            AND NOT EXISTS(SELECT 1 FROM photo_refs WHERE digest=OLD.digest); END;",
    )?;
    Ok(())
}
pub(super) fn attach(db: &Connection, event: &Event) -> Result<()> {
    let EventData::AnswerReady {
        presentation: Some(p),
        ..
    } = &event.data
    else {
        return Ok(());
    };
    ensure!(p.photos.len() <= 8, "사진은 한 번에 8장까지입니다.");
    for (idx, photo) in p.photos.iter().enumerate() {
        if !photo.persist {
            continue;
        }
        let data = photo.bytes.as_deref().context("저장할 원본 없음")?;
        ensure!(
            data.len() <= 8 * 1024 * 1024 && photo.sha256 == format!("{:x}", Sha256::digest(data)),
            "사진 크기 또는 해시 오류"
        );
        db.execute(
            "INSERT OR IGNORE INTO photo_blobs VALUES(?1,?2)",
            params![photo.sha256, data],
        )?;
        db.execute(
            "INSERT INTO photo_refs VALUES(?1,?2,?3,?4)",
            params![event.session_id, event.seq, idx, photo.sha256],
        )?;
    }
    if !p.photos.is_empty() {
        let used: u64 = db.query_row(
            "SELECT COALESCE(SUM(length(payload)),0) FROM photo_blobs",
            [],
            |r| r.get(0),
        )?;
        ensure!(
            used <= 256 * 1024 * 1024,
            "보관한 사진 용량 한도 256 MiB를 넘었습니다."
        );
    }
    Ok(())
}
impl Store {
    pub fn photo(
        &self,
        workspace: &Path,
        session: &str,
        seq: u64,
        idx: usize,
        digest: &str,
    ) -> Result<Vec<u8>> {
        validate(session)?;
        let path = workspace.canonicalize()?;
        let data: Vec<u8> = self.db()?.query_row(
            "SELECT b.payload FROM photo_refs r JOIN photo_blobs b USING(digest)
             JOIN sessions s ON s.id=r.session WHERE s.workspace=?1 AND r.session=?2
             AND r.seq=?3 AND r.ordinal=?4 AND r.digest=?5 AND length(b.payload)<=8388608",
            params![
                path.to_str().context("잘못된 경로")?,
                session,
                seq,
                idx,
                digest
            ],
            |r| r.get(0),
        )?;
        ensure!(
            format!("{:x}", Sha256::digest(&data)) == digest,
            "손상된 원본"
        );
        Ok(data)
    }
}
