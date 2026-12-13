//! Explicit preview and digest-bound export. Project names, paths, profiles,
//! endpoints, account identifiers, tokens and event text never enter the report.
use crate::{Config, backup};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Write},
    path::Path,
};

/// The only account setting is a typed OS reference. There is no
/// credential value field or fallback to a file or environment variable.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "store", rename_all = "snake_case", deny_unknown_fields)]
pub enum CredentialRef {
    WindowsCredentialManager { id: uuid::Uuid },
}

#[derive(Serialize)]
pub struct Preview {
    pub sha256: String,
    pub report: Value,
}

fn bytes(report: &Value) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec_pretty(report)?)
}

pub fn preview(home: &Path) -> Result<Preview> {
    ensure!(
        home.is_absolute() && home.is_dir(),
        "앱 홈 절대 경로를 지정하세요"
    );
    let mut errors = Vec::new();
    let inventory = backup::inspect(home)
        .map_err(|_| errors.push("inventory_unavailable"))
        .ok();
    let path = home.join("config.toml");
    let config = if !path.try_exists()? {
        errors.push("using_defaults");
        Some(Config::default())
    } else if inventory.is_some() {
        fs::read_to_string(&path)
            .ok()
            .and_then(|s| toml::from_str::<Config>(&s).ok())
    } else {
        None
    };
    if config.is_none() {
        errors.push("config_unavailable");
    }
    let mut sha = Sha256::new();
    let mut exe = File::open(std::env::current_exe()?)?;
    // Keep the preview digest stable across the preview/confirmation calls.
    let modified = exe
        .metadata()?
        .modified()?
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs();
    let size = io::copy(&mut exe, &mut sha)?;
    let state=config.map(|cfg|json!({
        "runner_connection":if cfg.runner.endpoint.is_some(){"attached"}else{"managed"},
        "runner_features_requested":cfg.runner.features,
        "web_enabled":cfg.web,
        "mcp_configured":!cfg.mcp.is_empty() || !cfg.remote_mcp.is_empty(),
        "language_servers_configured":!cfg.language_servers.is_empty(),
        "desktop_targets_configured":!cfg.desktop_actions.allowed_hosts.is_empty()||!cfg.desktop_actions.allowed_apps.is_empty(),
        "timeout_secs":cfg.timeout_secs,
        "max_tokens":cfg.max_tokens,
        "os_credentials_configured":!cfg.account_credentials.is_empty()
    }));
    let report = json!({"format":1,"version":env!("CARGO_PKG_VERSION"),
        "os":std::env::consts::OS,"architecture":std::env::consts::ARCH,
        "binary_sha256":format!("{:x}",sha.finalize()),"binary_bytes":size,"binary_modified_unix":modified,
        "inventory":inventory,"configuration":state,"error_codes":errors});
    Ok(Preview {
        sha256: format!("{:x}", Sha256::digest(bytes(&report)?)),
        report,
    })
}

/// Recompute the preview at export. A changed installation or configuration
/// requires a new preview. Existing files are never replaced.
pub fn export(home: &Path, to: &Path, expected: &str) -> Result<Preview> {
    let review = preview(home)?;
    ensure!(
        review.sha256 == expected,
        "진단 내용이 바뀌었습니다. 미리보기를 다시 확인하세요"
    );
    ensure!(
        to.is_absolute() && !to.try_exists()? && to.extension().is_some_and(|s| s == "json"),
        "새 .json 파일의 절대 경로를 입력하세요"
    );
    let parent = to
        .parent()
        .ok_or_else(|| anyhow::anyhow!("대상 폴더 없음"))?;
    let mut f = tempfile::NamedTempFile::new_in(parent)?;
    f.write_all(&bytes(&review.report)?)?;
    f.as_file().sync_all()?;
    f.persist_noclobber(to)?;
    Ok(review)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_omits_identifiers_and_export_requires_unchanged_digest() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let home = temp.path().join("private-folder");
        fs::create_dir_all(&home)?;
        let path = home.join("config.toml");
        let sample = Config {
            workspace: home.join("private-project"),
            data_dir: home.clone(),
            account_credentials: vec![CredentialRef::WindowsCredentialManager {
                id: uuid::Uuid::nil(),
            }],
            ..Default::default()
        };
        fs::write(&path, toml::to_string(&sample)?)?;
        fs::create_dir(home.join("notes"))?;
        fs::write(home.join("notes/private-key"), "Bearer secret-token")?;
        let check = preview(&home)?;
        let output = serde_json::to_string(&check)?;
        assert!(check.report["configuration"]["os_credentials_configured"] == true);
        for item in [
            "private-folder",
            "private-project",
            "private-key",
            "secret-token",
            "00000000-0000",
        ] {
            assert!(!output.contains(item));
        }
        let to = temp.path().join("diagnostic.json");
        assert!(export(&home, &to, "wrong").is_err());
        fs::write(&path, "web = true")?;
        assert!(export(&home, &to, &check.sha256).is_err());
        assert!(!to.exists());
        let fresh = preview(&home)?;
        export(&home, &to, &fresh.sha256)?;
        assert_eq!(
            format!("{:x}", Sha256::digest(fs::read(&to)?)),
            fresh.sha256
        );
        assert!(export(&home, &to, &fresh.sha256).is_err());
        Ok(())
    }

    #[test]
    fn account_settings_refuse_credential_values() {
        for raw in [
            r#"account_credentials = ["secret"]"#,
            r#"account_credentials = [{store="file",id="00000000-0000-0000-0000-000000000000"}]"#,
            r#"account_credentials = [{store="windows_credential_manager",id="00000000-0000-0000-0000-000000000000",token="secret"}]"#,
        ] {
            assert!(toml::from_str::<Config>(raw).is_err());
        }
    }
}
