use crate::{Action, MAX_OUTPUT, workspace::linked};
use agent_core::ToolResult;
use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::{Child, Command},
};
use tokio_util::sync::CancellationToken;

const LIMIT_SECONDS: u64 = 120;

#[derive(Serialize)]
pub(crate) struct CommandSpec {
    program: PathBuf,
    args: Vec<String>,
    cwd: PathBuf,
    sha256: String,
    git: bool,
}

// No shell, PATHEXT expansion, current-directory lookup or implicit batch file.
fn resolve_program(name: &str) -> Result<PathBuf> {
    let requested = Path::new(name);
    #[cfg(windows)]
    let requested = {
        ensure!(!name.starts_with(['/', '\\']), "local executable required");
        let mut file = requested.to_owned();
        if file.extension().is_none() {
            file.set_extension("exe");
        }
        ensure!(
            file.extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("exe")),
            "only .exe programs are allowed"
        );
        file
    };
    if requested.is_absolute() {
        return Ok(requested.to_owned());
    }
    ensure!(
        !name.contains(['/', '\\', ':']) && !matches!(name, "." | ".."),
        "use a program name or an absolute executable path"
    );
    let path = env::var_os("PATH").context("missing PATH")?;
    env::split_paths(&path)
        .filter(|d| d.is_absolute())
        .map(|d| d.join(&requested))
        .find(|p| p.is_file())
        .with_context(|| format!("executable not found: {name}"))
}

fn file_hash(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= 256 * 1024 * 1024,
        "expected a program of at most 256 MiB"
    );
    let mut sha = Sha256::new();
    let mut chunk = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        sha.update(&chunk[..n]);
    }
    Ok(format!("{:x}", sha.finalize()))
}

fn git_args(action: &Action) -> Result<Vec<String>> {
    let mut args = vec![
        "--no-pager",
        "--no-optional-locks",
        "--no-replace-objects",
        "-c",
        "core.fsmonitor=false",
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "core.untrackedCache=false",
        "-c",
        "color.ui=false",
        "-c",
        "protocol.allow=never",
        "-c",
        "log.showSignature=false",
        "-c",
        "status.submoduleSummary=false",
        "-c",
        "submodule.recurse=false",
    ];
    match action {
        Action::GitStatus {} => args.extend([
            "status",
            "--short",
            "--ignore-submodules=all",
            "--no-renames",
        ]),
        Action::GitDiff {} => args.extend([
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--ignore-submodules=all",
        ]),
        Action::GitLog {} => args.extend([
            "log",
            "--no-show-signature",
            "--no-ext-diff",
            "--no-textconv",
            "-n",
            "15",
            "--format=%h %s",
        ]),
        _ => bail!("invalid Git operation"),
    }
    let mut args: Vec<String> = args.into_iter().map(String::from).collect();
    if !matches!(action, Action::GitLog {}) {
        args.extend(["--".to_owned(), ".".to_owned()]);
        for pattern in [
            ".env*",
            "*.env",
            "*.key",
            "*.pem",
            "*.pfx",
            "*.p12",
            "*secret*",
            "*credential*",
            ".ssh/**",
            ".aws/**",
            ".npmrc",
            ".netrc",
            "id_rsa*",
            "id_ed25519*",
        ] {
            args.push(format!(":(exclude,icase,glob)**/{pattern}"));
        }
    }
    Ok(args)
}

impl CommandSpec {
    pub(crate) fn new(root: &Path, action: &Action) -> Result<Self> {
        ensure!(root.canonicalize()? == root, "workspace changed");
        let (program, args, git) = match action {
            Action::RunProcess { program, args } => {
                (resolve_program(program)?, args.clone(), false)
            }
            _ => {
                let meta = root
                    .join(".git")
                    .symlink_metadata()
                    .context("open the Git repository root first")?;
                ensure!(!linked(&meta), "linked Git directory");
                (resolve_program("git")?, git_args(action)?, true)
            }
        };
        let sha256 = file_hash(&program)?;
        Ok(Self {
            program,
            args,
            cwd: root.to_owned(),
            sha256,
            git,
        })
    }

    pub(crate) fn preview(&self) -> String {
        format!(
            "격리 없음 · 사용자 권한으로 파일 변경 및 네트워크 접근 가능 · {LIMIT_SECONDS}초 제한\n작업 폴더 {}\n실행 파일 {}\n인자 {}\nSHA-256 {}",
            self.cwd.display(),
            self.program.display(),
            serde_json::json!(self.args),
            self.sha256
        )
    }

    pub(crate) async fn run(self, cancel: CancellationToken) -> Result<ToolResult> {
        let mut cmd = Command::new(&self.program);
        cmd.current_dir(&self.cwd)
            .args(&self.args)
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        for name in [
            "PATH",
            "PATHEXT",
            "SYSTEMROOT",
            "WINDIR",
            "COMSPEC",
            "USERPROFILE",
            "HOMEDRIVE",
            "HOMEPATH",
            "APPDATA",
            "LOCALAPPDATA",
            "PROGRAMFILES",
            "PROGRAMFILES(X86)",
            "PROGRAMDATA",
            "TEMP",
            "TMP",
            "TMPDIR",
            "HOME",
            "LANG",
            "LC_ALL",
            "CARGO_HOME",
            "RUSTUP_HOME",
        ] {
            if let Some(value) = env::var_os(name) {
                cmd.env(name, value);
            }
        }
        if self.git {
            cmd.env("GIT_CONFIG_NOSYSTEM", "1")
                .env(
                    "GIT_CONFIG_GLOBAL",
                    if cfg!(windows) { "NUL" } else { "/dev/null" },
                )
                .env("GIT_TERMINAL_PROMPT", "0")
                .env("GIT_NO_LAZY_FETCH", "1");
        }
        #[cfg(windows)]
        cmd.creation_flags(
            windows_sys::Win32::System::Threading::CREATE_NO_WINDOW
                | windows_sys::Win32::System::Threading::CREATE_SUSPENDED,
        );
        #[cfg(unix)]
        cmd.process_group(0);
        ensure!(!cancel.is_cancelled(), "cancelled");
        let mut child = cmd.spawn().context("cannot launch approved command")?;
        let group = child_group(&child)?;
        let stdout = child.stdout.take().context("missing stdout")?;
        let stderr = child.stderr.take().context("missing stderr")?;
        let run = async {
            let wait = async {
                let status = child.wait().await;
                // Also close inherited pipes held by descendants after the parent exits.
                drop(group);
                status
            };
            tokio::try_join!(wait, captured(stdout), captured(stderr))
        };
        let (status, (out, a), (err, b)) = tokio::select! {
            biased;
            _ = cancel.cancelled() => bail!("cancelled"),
            result = tokio::time::timeout(Duration::from_secs(LIMIT_SECONDS),run) => result.context("process timed out")??,
        };
        Ok(ToolResult {
            output: format!("{status}\nstdout\n{out}\nstderr\n{err}"),
            success: status.success(),
            exit_code: status.code(),
            truncated: a || b,
            checkpoint: None,
        })
    }
}

async fn captured(mut stream: impl AsyncRead + Unpin) -> std::io::Result<(String, bool)> {
    const CAP: usize = (MAX_OUTPUT - 256) / 2;
    let mut data = Vec::new();
    (&mut stream)
        .take((CAP + 1) as u64)
        .read_to_end(&mut data)
        .await?;
    let truncated = data.len() > CAP;
    if truncated {
        data.truncate(CAP);
        tokio::io::copy(&mut stream, &mut tokio::io::sink()).await?;
    }
    let mut output = String::from_utf8_lossy(&data).into_owned();
    let truncated = truncated || output.len() > CAP;
    output.truncate(output.floor_char_boundary(CAP));
    Ok((output, truncated))
}

#[cfg(unix)]
fn child_group(child: &Child) -> Result<impl Drop> {
    struct Group(i32);
    impl Drop for Group {
        fn drop(&mut self) {
            // SAFETY: the child was started in a fresh process group using its own PID.
            unsafe {
                libc::kill(-self.0, libc::SIGKILL);
            }
        }
    }
    Ok(Group(child.id().context("missing child PID")?.try_into()?))
}

#[cfg(windows)]
fn child_group(child: &Child) -> Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::{
        Foundation::INVALID_HANDLE_VALUE,
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First,
                Thread32Next,
            },
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
                SetInformationJobObject,
            },
            Threading::{OpenThread, ResumeThread, THREAD_SUSPEND_RESUME},
        },
    };
    let process = child.raw_handle().context("missing child handle")?;
    let pid = child.id().context("missing child PID")?;
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: each non-null handle is transferred once to OwnedHandle. The process
    // remains suspended until it belongs to our job, including on setup failure.
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return Err(std::io::Error::last_os_error().into());
        }
        let job = OwnedHandle::from_raw_handle(job);
        if SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&limits).cast(),
            size_of_val(&limits) as u32,
        ) == 0
            || AssignProcessToJobObject(job.as_raw_handle(), process) == 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(std::io::Error::last_os_error().into());
        }
        let snapshot = OwnedHandle::from_raw_handle(snapshot);
        let mut entry = THREADENTRY32 {
            dwSize: size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        let mut more = Thread32First(snapshot.as_raw_handle(), &mut entry);
        while more != 0 {
            if entry.th32OwnerProcessID == pid {
                let thread = OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID);
                if thread.is_null() {
                    return Err(std::io::Error::last_os_error().into());
                }
                let thread = OwnedHandle::from_raw_handle(thread);
                if ResumeThread(thread.as_raw_handle()) == u32::MAX {
                    return Err(std::io::Error::last_os_error().into());
                }
                return Ok(job);
            }
            more = Thread32Next(snapshot.as_raw_handle(), &mut entry);
        }
        bail!("suspended child thread unavailable")
    }
}
