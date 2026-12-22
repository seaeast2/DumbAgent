//! DumbRunner registrations. Keep auxiliary roles, shard manifests and generator settings intact.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{Read, Write},
    path::Path,
};
use tempfile::TempPath;
use tokio_util::sync::CancellationToken;

pub const ROLES: [&str; 4] = ["text", "radio", "speech", "vision"];
pub const BACKENDS: [&str; 4] = ["auto", "cpu", "cuda", "scalar"];

pub fn load(path: &Path) -> Result<Value> {
    if !path.try_exists()? {
        return Ok(json!({}));
    }
    let meta = path.metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= 8 * 1024 * 1024,
        "러너 JSON 파일을 확인하세요."
    );
    let mut root: Value = serde_json::from_reader(File::open(path)?)?;
    ensure!(root.is_object(), "러너 설정은 JSON 객체여야 합니다.");
    let absolute = std::path::absolute(path)?;
    let base = absolute.parent().context("설정 파일 위치를 확인하세요.")?;
    for role in ROLES {
        if let Some(item) = root.get_mut(role) {
            resolve(item, base)?;
        }
    }
    for key in ["languages", "generators"] {
        if let Some(items) = root.get_mut(key) {
            for item in items.as_array_mut().context("모델 목록 형식 오류")? {
                resolve(item, base)?;
            }
        }
    }
    Ok(root)
}

fn resolve(item: &mut Value, base: &Path) -> Result<()> {
    ensure!(item.is_object(), "모델 설정 형식 오류");
    for key in ["path", "manifest"] {
        if let Some(path) = item[key].as_str().filter(|s| !s.is_empty()) {
            item[key] = json!(base.join(path));
        }
    }
    Ok(())
}

fn hash_file(path: &Path, token: &CancellationToken) -> Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0; 1024 * 1024];
    loop {
        ensure!(!token.is_cancelled(), "모델 파일 확인을 취소했습니다.");
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

// The file is private and provisional until the worker has accepted this configuration.
// An unsuccessful probe, cancellation or validation error leaves the previous JSON untouched.
pub fn stage(mut root: Value, dir: &Path, token: &CancellationToken) -> Result<TempPath> {
    let mut ids = HashSet::new();
    for item in root["generators"].as_array().into_iter().flatten() {
        if let Some(id) = item["id"].as_str() {
            ids.insert(id.to_owned());
        }
    }
    if let Some(vision) = root.get("vision") {
        ensure!(
            vision["revision"].as_str().is_some_and(|v| !v.is_empty())
                && vision["revision"] == root["text"]["revision"],
            "비전 모델과 첫 번째 대화 모델의 리비전이 일치해야 합니다."
        );
    }
    let mut check = |item: &mut Value| -> Result<()> {
        let id = item["id"].as_str().unwrap_or_default();
        ensure!(
            !id.is_empty() && !id.chars().any(char::is_control),
            "모델 이름을 입력하세요."
        );
        ensure!(ids.insert(id.to_owned()), "모델 이름이 중복됩니다. {id}");
        ensure!(
            BACKENDS.contains(&item["backend"].as_str().unwrap_or_default()),
            "{id} · 실행 방식을 선택하세요."
        );
        let path = Path::new(item["path"].as_str().unwrap_or_default());
        ensure!(
            path.is_absolute(),
            "{id} · 모델 파일을 선택하거나 절대 경로를 입력하세요."
        );
        let hash = item["sha256"].as_str().unwrap_or_default();
        if hash.is_empty() {
            ensure!(
                path.is_file(),
                "{id} · 파일을 찾을 수 없습니다. {}",
                path.display()
            );
            let digest = hash_file(path, token)
                .with_context(|| format!("{id} · 파일을 읽지 못했습니다."))?;
            item["sha256"] = json!(digest);
        } else {
            ensure!(
                hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit()),
                "{id} · SHA-256은 64자리 16진수입니다. 자동 계산하려면 비우세요."
            );
        }
        Ok(())
    };
    for role in ROLES {
        if let Some(item) = root.get_mut(role) {
            check(item)?;
        }
    }
    if let Some(items) = root.get_mut("languages").and_then(Value::as_array_mut) {
        for item in items {
            check(item)?;
        }
    }
    fs::create_dir_all(dir)?;
    let mut file = tempfile::Builder::new()
        .prefix("models-")
        .suffix(".json")
        .tempfile_in(dir)?;
    serde_json::to_writer_pretty(&mut file, &root)?;
    file.write_all(b"\n")?;
    file.as_file().sync_all()?;
    Ok(file.into_temp_path())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relocates_relative_paths_and_preserves_other_settings() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        let source = dir.join("text.json");
        let original = json!({
            "text":{"id":"one","path":"first.gguf","backend":"cpu","sha256":"a".repeat(64),
                    "shard_sha256":{"second.gguf":"d".repeat(64)}},
            "languages":[{"id":"two","path":"two.gguf","backend":"auto","sha256":"b".repeat(64)}],
            "speech":{"id":"stt","path":"음성/whisper.gguf","backend":"cpu","sha256":"c".repeat(64)},
            "generators":[{"id":"tts","path":"weights","manifest":"manifest.json"}],
            "max_waiting":7
        });
        fs::write(&source, original.to_string())?;
        let staged = stage(
            load(&source)?,
            &dir.join("profile"),
            &CancellationToken::new(),
        )?;
        let copy = load(&staged)?;
        assert_eq!(copy["languages"][0]["path"], json!(dir.join("two.gguf")));
        assert_eq!(copy["speech"]["path"], json!(dir.join("음성/whisper.gguf")));
        assert_eq!(
            copy["generators"][0]["manifest"],
            json!(dir.join("manifest.json"))
        );
        assert_eq!(copy["generators"][0]["path"], json!(dir.join("weights")));
        assert_eq!(
            copy["text"]["shard_sha256"],
            original["text"]["shard_sha256"]
        );
        assert_eq!(copy["max_waiting"], 7);
        assert_eq!(fs::read_to_string(source)?, original.to_string());
        Ok(())
    }

    #[test]
    fn hashes_new_file_and_discards_provisional_config_only() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let weights = temp.path().join("한글 모델.gguf");
        fs::write(&weights, b"abc")?;
        let model = json!({"text":{"id":"model","backend":"auto","path":weights}});
        let token = CancellationToken::new();
        let staged = stage(model.clone(), temp.path(), &token)?;
        let path = staged.to_path_buf();
        assert_eq!(
            load(&path)?["text"]["sha256"],
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        drop(staged);
        assert!(!path.exists());
        token.cancel();
        assert!(stage(model, temp.path(), &token).is_err());
        assert_eq!(fs::read(weights)?, b"abc");
        Ok(())
    }

    #[test]
    fn rejects_duplicate_ids_invalid_hash_missing_weights_and_unpaired_vision() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        let item = json!({"id":"one","backend":"auto","path":dir.join("missing.gguf"),"sha256":"a".repeat(64)});
        for root in [
            json!({"text":item,"languages":[item]}),
            json!({"text":item,"generators":[{"id":"one"}]}),
            json!({"text":item,"vision":{"revision":"unpaired"}}),
            json!({"text":{"id":"x","path":dir.join("missing.gguf"),"backend":"cpu"}}),
            json!({"text":{"id":"x","path":dir.join("x.gguf"),"backend":"cpu","sha256":"invalid"}}),
        ] {
            assert!(stage(root, dir, &CancellationToken::new()).is_err());
        }
        assert_eq!(dir.read_dir()?.count(), 0);
        Ok(())
    }
}
