//! Offline snapshots. Never run a migration against the source or activate a
//! restored directory. The only writable SQLite handles point at staged copies.
#[cfg(test)]
mod tests;
use anyhow::{Context, Result, ensure};
use dumbagent_store::data_lease;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};

const DBS: &[&str] = &[
    "sessions.sqlite3",
    "schedule/ledger.sqlite3",
    "memory.sqlite3",
    "drafts.sqlite3",
];
const DIRS: &[&str] = &[
    "artifacts",
    "checkpoints",
    "notes",
    "mcp-pins",
    "attachments",
];
const MANIFEST: &str = "snapshot.json";

#[derive(Serialize, Deserialize, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
struct Entry {
    bytes: u64,
    sha256: String,
}
type Index = BTreeMap<String, Entry>;
type Inputs = BTreeMap<String, PathBuf>;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format: u32,
    application: String,
    created_utc: String,
    files: Index,
}

#[derive(Debug, Serialize)]
pub struct Inventory {
    pub files: usize,
    pub bytes: u64,
    pub databases: usize,
    pub config: bool,
    pub categories: BTreeMap<String, u64>,
    pub worktrees_excluded: bool,
    // Snapshot reports describe only the files actually copied. Inspection
    // also shows zero-sized categories and disposable local data.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub retention: BTreeMap<&'static str, Retention>,
}

#[derive(Debug, Serialize)]
pub struct Retention {
    pub bytes: u64,
    pub policy: &'static str,
    pub included_in_backup: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub configured_days: Option<u16>,
}

fn metadata(path: &Path) -> Result<fs::Metadata> {
    let meta = path.symlink_metadata()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(
            meta.file_attributes() & 0x400 == 0,
            "연결된 파일과 정션은 백업할 수 없습니다"
        );
    }
    ensure!(
        !meta.is_symlink() && (meta.is_file() || meta.is_dir()),
        "일반 파일·폴더만 지원합니다"
    );
    Ok(meta)
}

fn folder(path: &Path) -> Result<PathBuf> {
    ensure!(
        path.is_absolute() && metadata(path)?.is_dir(),
        "절대 폴더 경로가 필요합니다"
    );
    path.canonicalize().map_err(Into::into)
}

fn config(home: &Path) -> Result<Option<toml::Table>> {
    let path = home.join("config.toml");
    if !path.try_exists()? {
        return Ok(None);
    }
    ensure!(
        metadata(&path)?.len() <= 4 * 1024 * 1024,
        "설정 파일 크기 초과"
    );
    Ok(Some(
        toml::from_str(&fs::read_to_string(path)?)
            .map_err(|_| anyhow::anyhow!("설정 TOML 오류"))?,
    ))
}
fn data_root(home: &Path) -> Result<PathBuf> {
    match config(home)?.as_ref().and_then(|t| t.get("data_dir")) {
        Some(value) => folder(Path::new(value.as_str().context("data_dir 설정 오류")?)),
        None => Ok(home.to_owned()),
    }
}

fn include(root: &Path, relative: &str, files: &mut Inputs, depth: u8) -> Result<()> {
    ensure!(
        depth <= 32 && files.len() < 100_000,
        "백업 파일 수 또는 깊이 초과"
    );
    let path = root.join(relative);
    if depth == 0 && !path.try_exists()? {
        return Ok(());
    }
    if metadata(&path)?.is_dir() {
        ensure!(
            depth != 0 || DIRS.contains(&relative),
            "일반 파일이 필요합니다"
        );
        for entry in fs::read_dir(path)? {
            let name = entry?
                .file_name()
                .into_string()
                .map_err(|_| anyhow::anyhow!("백업 파일 이름 인코딩 오류"))?;
            ensure!(!name.contains(['\\', '/', ':']), "지원하지 않는 파일 이름");
            include(root, &format!("{relative}/{name}"), files, depth + 1)?;
        }
    } else {
        ensure!(
            depth != 0 || !DIRS.contains(&relative),
            "백업 대상 폴더가 파일로 바뀌었습니다"
        );
        files.insert(relative.to_owned(), path);
    }
    Ok(())
}

fn inputs(home: &Path, data: &Path) -> Result<Inputs> {
    let mut files = Inputs::new();
    include(home, "config.toml", &mut files, 0)?;
    include(data, "desktop-history.json", &mut files, 0)?;
    if data.join("schedule").try_exists()? {
        ensure!(
            metadata(&data.join("schedule"))?.is_dir(),
            "잘못된 예약 폴더"
        );
    }
    for name in DIRS
        .iter()
        .chain(&["schedule/jobs.json", "schedule/runs.jsonl"])
    {
        include(data, name, &mut files, 0)?;
    }
    for db in DBS {
        include(data, db, &mut files, 0)?;
        // -shm is a process-local index. Rebuild it from the WAL on the copy.
        for suffix in ["-wal", "-journal"] {
            let name = format!("{db}{suffix}");
            include(data, &name, &mut files, 0)?;
            ensure!(
                !files.contains_key(&name) || files.contains_key(*db),
                "기본 DB 없는 저널입니다"
            );
        }
    }
    Ok(files)
}

fn inventory(files: &Inputs, data: &Path) -> Result<Inventory> {
    let mut report = Inventory {
        files: files.len(),
        bytes: 0,
        databases: 0,
        config: files.contains_key("config.toml"),
        categories: BTreeMap::new(),
        worktrees_excluded: data.join("worktrees").try_exists()?,
        retention: BTreeMap::new(),
    };
    for (name, path) in files {
        let len = metadata(path)?.len();
        report.bytes = report.bytes.checked_add(len).context("백업 크기 초과")?;
        report.databases += usize::from(DBS.contains(&name.as_str()));
        *report
            .categories
            .entry(name.split('/').next().unwrap().to_owned())
            .or_default() += len;
    }
    Ok(report)
}

// Never include the project hash, file name, URL or saved text. Only count
// files using the same fixed-length digest format as web_cache::database_path.
fn web_cache_bytes(data: &Path) -> Result<u64> {
    let mut bytes = 0_u64;
    for item in fs::read_dir(data)? {
        let item = item?;
        let name = item.file_name();
        let Some((scope, suffix)) = name
            .to_str()
            .and_then(|s| s.strip_prefix("web-"))
            .and_then(|s| s.split_once(".sqlite3"))
        else {
            continue;
        };
        if scope.len() == 64
            && scope.bytes().all(|b| b.is_ascii_hexdigit())
            && matches!(suffix, "" | "-wal" | "-journal" | "-shm")
        {
            let meta = metadata(&item.path())?;
            ensure!(meta.is_file(), "잘못된 웹 캐시 파일");
            bytes = bytes.checked_add(meta.len()).context("웹 캐시 크기 초과")?;
        }
    }
    Ok(bytes)
}

pub fn inspect(home: &Path) -> Result<Inventory> {
    let home = folder(home)?;
    let data = data_root(&home)?;
    let mut report = inventory(&inputs(&home, &data)?, &data)?;
    for (key, category, policy) in [
        ("sessions", "sessions.sqlite3", "세션을 직접 삭제할 때까지"),
        ("artifacts", "artifacts", "마지막 참조 세션 삭제 시 정리"),
        (
            "attachments",
            "attachments",
            "앱에 복사한 파일만 집계, 자동 만료 없음",
        ),
        ("notes", "notes", "delete_note로 직접 삭제할 때까지"),
        ("memory", "memory.sqlite3", "forget으로 직접 삭제할 때까지"),
        ("drafts", "drafts.sqlite3", "초안을 직접 폐기할 때까지"),
        (
            "checkpoints",
            "checkpoints",
            "자동 만료 없음, 복구에 필요한 사본은 보관",
        ),
        ("schedules", "schedule", "예약과 실행 기록은 자동 만료 없음"),
        ("desktop_history", "desktop-history.json", "자동 만료 없음"),
        ("mcp_pins", "mcp-pins", "자동 만료 없음"),
        (
            "configuration",
            "config.toml",
            "설정을 직접 수정하거나 삭제할 때까지",
        ),
    ] {
        let bytes = report
            .categories
            .iter()
            .filter(|(name, _)| {
                name.as_str() == category
                    || (category.ends_with(".sqlite3")
                        && matches!(name.strip_prefix(category), Some("-wal" | "-journal")))
            })
            .map(|(_, len)| *len)
            .sum();
        report.retention.insert(
            key,
            Retention {
                bytes,
                policy,
                included_in_backup: true,
                configured_days: None,
            },
        );
    }
    let days = match config(&home)?
        .as_ref()
        .and_then(|t| t.get("web_cache_days"))
    {
        Some(v) => u16::try_from(v.as_integer().context("web_cache_days 설정 오류")?)?,
        None => 0,
    };
    report.retention.insert("web_cache", Retention {
        bytes: web_cache_bytes(&data)?,
        policy: "설정 일수 후 만료, 다음 저장 시 정리. 0은 새 저장 중지. web_cache_delete로 직접 삭제 가능",
        included_in_backup: false,
        configured_days: Some(days),
    });
    Ok(report)
}

fn source(path: &Path) -> Result<File> {
    ensure!(metadata(path)?.is_file(), "백업 대상이 변경되었습니다");
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Refuse old clients with an existing write handle, including v0.1.
        options.share_mode(1).custom_flags(0x0020_0000);
    }
    options
        .open(path)
        .context("사용 중이거나 접근할 수 없는 백업 파일")
}

fn digest(files: &Inputs) -> Result<Index> {
    let mut index = Index::new();
    for (name, path) in files {
        let mut hasher = Sha256::new();
        let bytes = io::copy(&mut source(path)?, &mut hasher)?;
        index.insert(
            name.clone(),
            Entry {
                bytes,
                sha256: format!("{:x}", hasher.finalize()),
            },
        );
    }
    Ok(index)
}

fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut f = File::create_new(path)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}

fn copy(files: &Inputs, target: &Path) -> Result<()> {
    fs::create_dir_all(target)?;
    for (name, path) in files {
        let dest = target.join(name);
        fs::create_dir_all(dest.parent().context("복사 경로 오류")?)?;
        let mut file = File::create_new(dest)?;
        io::copy(&mut source(path)?, &mut file)?;
        file.sync_all()?;
    }
    Ok(())
}

// Integrity checks and crash recovery run on staged copies only. Missing or
// altered shared payloads invalidate every snapshot that refers to them.
fn validate(root: &Path, index: &Index) -> Result<()> {
    for name in DBS {
        if !index.contains_key(*name) {
            continue;
        }
        ensure!(
            index[*name].bytes > 0 || index.contains_key(&format!("{name}-wal")),
            "빈 데이터베이스"
        );
        let db = Connection::open_with_flags(root.join(name), OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA wal_checkpoint(TRUNCATE);")?;
        let integrity: String = db.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        ensure!(
            integrity == "ok" && !db.prepare("PRAGMA foreign_key_check")?.exists([])?,
            "데이터베이스 무결성 오류"
        );
        if *name == "sessions.sqlite3" {
            let mut query=db.prepare("SELECT DISTINCT json_extract(body,'$.artifact.sha256'),json_extract(body,'$.artifact.bytes')
                FROM events WHERE json_type(body,'$.artifact') IS NOT NULL")?;
            let refs = query.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, u64>(1)?))
            })?;
            for pair in refs {
                let (sha, bytes) = pair?;
                ensure!(
                    index
                        .get(&format!("artifacts/{sha}.json"))
                        .is_some_and(|f| f.sha256 == sha && f.bytes == bytes),
                    "공유 산출물 누락 또는 손상"
                );
            }
        }
    }
    if !index.contains_key("schedule/ledger.sqlite3") {
        if index.contains_key("schedule/jobs.json") {
            let _: Vec<crate::schedule::Job> =
                serde_json::from_slice(&fs::read(root.join("schedule/jobs.json"))?)?;
        }
        if index.contains_key("schedule/runs.jsonl") {
            for line in fs::read_to_string(root.join("schedule/runs.jsonl"))?.lines() {
                let _: crate::schedule::Entry = serde_json::from_str(line)?;
            }
        }
    }
    Ok(())
}

fn staging(to: &Path, exclude: &[&Path], required: u64) -> Result<tempfile::TempDir> {
    ensure!(
        to.is_absolute() && !to.try_exists()? && to.file_name().is_some(),
        "새 절대 경로를 지정하세요. 기존 폴더를 덮어쓰지 않습니다"
    );
    let parent = folder(to.parent().context("대상 상위 폴더 없음")?)?;
    ensure!(
        !exclude.iter().any(|src| parent.starts_with(src)),
        "원본과 대상 폴더를 분리하세요"
    );
    ensure!(
        fs2::available_space(&parent)? >= required.saturating_add(1024 * 1024),
        "백업 공간 부족"
    );
    Ok(tempfile::Builder::new()
        .prefix(".partial-")
        .tempdir_in(parent)?)
}
fn publish(tmp: tempfile::TempDir, to: &Path) -> Result<()> {
    ensure!(!to.try_exists()?, "대상 폴더가 이미 있습니다");
    fs::rename(tmp.path(), to)?;
    let _ = tmp.keep();
    Ok(())
}

pub fn create(home: &Path, to: &Path) -> Result<Inventory> {
    let home = folder(home)?;
    let _home_lease = data_lease(&home, true)?;
    let data = data_root(&home)?;
    let _data_lease = if home != data {
        Some(data_lease(&data, true)?)
    } else {
        None
    };
    let files = inputs(&home, &data)?;
    ensure!(!files.is_empty(), "백업할 앱 데이터가 없습니다");
    let worker = data.join("schedule/worker.lock");
    let _legacy = if worker.try_exists()? {
        let f = source(&worker)?;
        fs2::FileExt::try_lock_exclusive(&f).context("기존 예약 워커가 실행 중입니다")?;
        Some(f)
    } else {
        None
    };
    let report = inventory(&files, &data)?;
    let tmp = staging(to, &[&home, &data], report.bytes)?;
    let root = tmp.path().join("data");
    let original = digest(&files)?;
    copy(&files, &root)?;
    let copied = digest(&inputs(&root, &root)?)?;
    ensure!(
        original == copied && original == digest(&inputs(&home, &data)?)?,
        "백업 중 원본이 바뀌었습니다"
    );
    validate(&root, &copied)?;
    let manifest = Manifest {
        format: 1,
        application: env!("CARGO_PKG_VERSION").into(),
        created_utc: chrono::Utc::now().to_rfc3339(),
        files: digest(&inputs(&root, &root)?)?,
    };
    write(
        &tmp.path().join(MANIFEST),
        &serde_json::to_vec_pretty(&manifest)?,
    )?;
    publish(tmp, to)?;
    Ok(report)
}

pub fn restore(snapshot: &Path, to: &Path) -> Result<Inventory> {
    let snapshot = folder(snapshot)?;
    let root = folder(&snapshot.join("data"))?;
    let manifest = snapshot.join(MANIFEST);
    ensure!(
        metadata(&manifest)?.len() <= 32 * 1024 * 1024,
        "백업 목록 크기 초과"
    );
    let expected: Manifest = serde_json::from_reader(source(&manifest)?)?;
    // Enumerate trusted categories from disk. Never resolve a manifest key as a path.
    let files = inputs(&root, &root)?;
    ensure!(
        expected.format == 1 && !files.is_empty() && expected.files == digest(&files)?,
        "백업 목록 또는 해시 불일치"
    );
    let report = inventory(&files, &root)?;
    let tmp = staging(to, &[&snapshot], report.bytes)?;
    copy(&files, tmp.path())?;
    ensure!(
        digest(&inputs(tmp.path(), tmp.path())?)? == expected.files,
        "복원 중 파일 변경"
    );
    validate(tmp.path(), &expected.files)?;
    if let Some(mut cfg) = config(tmp.path())?
        && cfg.contains_key("data_dir")
    {
        cfg.insert(
            "data_dir".into(),
            toml::Value::String(to.to_str().context("경로 인코딩 오류")?.to_owned()),
        );
        let mut file = File::create(tmp.path().join("config.toml"))?;
        file.write_all(toml::to_string_pretty(&cfg)?.as_bytes())?;
        file.sync_all()?;
    }
    publish(tmp, to)?;
    Ok(report)
}
