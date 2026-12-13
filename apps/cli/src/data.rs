use anyhow::Result;
use dumbagent_runtime::backup;
use std::path::PathBuf;

/// Inspect, back up, or restore to a new home. Existing destinations are never overwritten.
#[derive(Debug, clap::Subcommand)]
pub enum Data {
    /// Show a privacy-filtered report. Export only to a new JSON file matching the preview.
    Diagnostics {
        #[arg(long)]
        home: PathBuf,
        #[arg(long, requires = "confirm_sha256")]
        export: Option<PathBuf>,
        #[arg(long, requires = "export")]
        confirm_sha256: Option<String>,
    },
    /// Count local data without opening databases or creating locks.
    Inspect {
        #[arg(long)]
        home: PathBuf,
    },
    /// Close the app and worker first. The snapshot contains private plaintext data.
    Backup {
        #[arg(long)]
        home: PathBuf,
        #[arg(long)]
        to: PathBuf,
    },
    /// Restore only a trusted snapshot into a new directory, without activating it.
    Restore {
        #[arg(long)]
        from: PathBuf,
        #[arg(long)]
        to: PathBuf,
    },
}

pub fn run(action: Data) -> Result<u8> {
    let result = match action {
        Data::Diagnostics {
            home,
            export,
            confirm_sha256,
        } => {
            use dumbagent_runtime::diagnostics;
            let report = match (export, confirm_sha256) {
                (Some(path), Some(hash)) => diagnostics::export(&home, &path, &hash)?,
                (None, None) => diagnostics::preview(&home)?,
                _ => anyhow::bail!("내보낼 경로와 검토한 SHA-256을 함께 입력하세요"),
            };
            println!("{}", serde_json::to_string(&report)?);
            return Ok(0);
        }
        Data::Inspect { home } => backup::inspect(&home)?,
        Data::Backup { home, to } => backup::create(&home, &to)?,
        Data::Restore { from, to } => backup::restore(&from, &to)?,
    };
    println!("{}", serde_json::to_string(&result)?);
    Ok(0)
}
