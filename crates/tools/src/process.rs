use crate::{Action, MAX_OUTPUT, workspace::linked};
use agent_core::ToolResult;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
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
    sync::mpsc::Sender,
};
use tokio_util::sync::CancellationToken;

const LIMIT_SECONDS: u64 = 120;
const REAP_LIMIT: Duration = Duration::from_secs(2);

/// Restrictions are additive. Neither the caller nor the project can relax
/// policy. Windows jobs bound resources, not filesystem or network authority.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProcessRequirements {
    pub workspace_only: bool,
    pub offline: bool,
    pub memory_mib: Option<u32>,
    pub cpu_seconds: Option<u32>,
}

impl ProcessRequirements {
    fn restricted(self, request: Self) -> Result<Self> {
        ensure!(
            !self.workspace_only && !request.workspace_only,
            "workspace-only process isolation unavailable, command not started"
        );
        ensure!(
            !self.offline && !request.offline,
            "network isolation unavailable, command not started"
        );
        let memory_mib = self.memory_mib.into_iter().chain(request.memory_mib).min();
        let cpu_seconds = self
            .cpu_seconds
            .into_iter()
            .chain(request.cpu_seconds)
            .min();
        ensure!(
            memory_mib.is_none_or(|n| n > 0 && (n as usize).checked_mul(1024 * 1024).is_some()),
            "invalid job memory limit"
        );
        ensure!(cpu_seconds != Some(0), "invalid job CPU limit");
        ensure!(
            cfg!(windows) || (memory_mib.is_none() && cpu_seconds.is_none()),
            "resource isolation unavailable, command not started"
        );
        Ok(Self {
            memory_mib,
            cpu_seconds,
            ..Self::default()
        })
    }
}

#[derive(Serialize)]
pub(crate) struct CommandSpec {
    // Opened anew on prepare and again before launch. Never retain this
    // handle across user approval or serialize it into the tool snapshot.
    #[serde(skip)]
    _program_guard: File,
    program: PathBuf,
    args: Vec<String>,
    cwd: PathBuf,
    sha256: String,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    test_inputs: std::collections::BTreeMap<String, String>,
    git: bool,
    requirements: ProcessRequirements,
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

fn program_snapshot(path: &Path) -> Result<(String, File)> {
    let mut opts = File::options();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;
        // Deny executable replacement while hashing and spawning the command.
        opts.share_mode(FILE_SHARE_READ);
    }
    let mut file = opts.open(path)?;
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
    Ok((format!("{:x}", sha.finalize()), file))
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
    pub(crate) fn reviewed(tools: &crate::LocalTools, action: &Action) -> Result<Self> {
        use agent_core::ToolExecutor;
        let mut spec = Self::new(&tools.root, action, tools.requirements)?;
        if let Action::RunProcess { program, args, .. } = action {
            let inputs = agent_core::CheckRun::explicit_test_files(program, args);
            if inputs.is_empty() {
                return Ok(spec);
            }
            let runner = program
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            if runner.trim_end_matches(".exe") == "cargo" {
                // The basename only identifies a file under Cargo's default
                // integration-test layout. Do not guess custom target paths.
                let simple_package = tools
                    .read_attachment("Cargo.toml", 1024 * 1024)
                    .ok()
                    .and_then(|data| String::from_utf8(data).ok())
                    .is_some_and(|s| {
                        let compact = s.split_whitespace().collect::<String>();
                        compact.contains("[package]")
                            && !compact.contains("[[test]]")
                            && !compact.contains("autotests")
                            && !compact.contains("[workspace]")
                    });
                if !simple_package {
                    return Ok(spec);
                }
            }
            for path in inputs {
                if let Some(digest) = tools.file_digest(&path) {
                    spec.test_inputs.insert(path, digest);
                }
            }
        }
        Ok(spec)
    }
    pub(crate) fn new(root: &Path, action: &Action, policy: ProcessRequirements) -> Result<Self> {
        ensure!(root.canonicalize()? == root, "workspace changed");
        let requirements = policy.restricted(match action {
            Action::RunProcess { requirements, .. } => *requirements,
            _ => ProcessRequirements::default(),
        })?;
        let (program, args, git) = match action {
            Action::RunProcess { program, args, .. } => {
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
        let (sha256, guard) = program_snapshot(&program)?;
        Ok(Self {
            _program_guard: guard,
            program,
            args,
            cwd: root.to_owned(),
            sha256,
            test_inputs: Default::default(),
            git,
            requirements,
        })
    }

    pub(crate) fn preview(&self) -> String {
        self.preview_with_limit(LIMIT_SECONDS)
    }

    pub(crate) fn preview_with_limit(&self, seconds: u64) -> String {
        let cpu = self
            .requirements
            .cpu_seconds
            .map_or("제한 없음".into(), |v| format!("{v}초"));
        let memory = self
            .requirements
            .memory_mib
            .map_or("제한 없음".into(), |v| format!("{v} MiB"));
        let group = if cfg!(windows) {
            "Windows Job Object"
        } else {
            "프로세스 그룹 (최선형)"
        };
        let mut preview = format!(
            "파일 쓰기 격리 없음 · 네트워크 격리 없음 · {seconds}초 제한\n자식 회수 {group} · CPU 사용자 시간 {cpu} · 메모리 {memory}\n작업 폴더 {}\n실행 파일 {}\n인자 {}\nSHA-256 {}",
            self.cwd.display(),
            self.program.display(),
            serde_json::json!(self.args),
            self.sha256
        );
        if !self.test_inputs.is_empty() {
            preview.push_str(&format!(
                "\n검사 파일 SHA-256 {}",
                serde_json::json!(self.test_inputs)
            ));
        }
        preview
    }

    pub(crate) async fn launch(
        &self,
        interactive: bool,
        cancel: &CancellationToken,
    ) -> Result<(Child, ProcessGroup)> {
        let mut cmd = Command::new(&self.program);
        cmd.current_dir(&self.cwd)
            .args(&self.args)
            .env_clear()
            .stdin(if interactive {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(if interactive {
                Stdio::null()
            } else {
                Stdio::piped()
            })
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
        ensure!(
            self.cwd.canonicalize()? == self.cwd,
            "command changed after approval"
        );
        ensure!(!cancel.is_cancelled(), "cancelled");
        let mut child = cmd.spawn().context("cannot launch approved command")?;
        let group = match child_group(&child, self.requirements, cancel) {
            Ok(group) => group,
            Err(error) => {
                // Setup can fail before Windows has attached the suspended
                // process to a job. Reap the direct child in either case.
                let _ = child.start_kill();
                reap_child(&mut child)
                    .await
                    .with_context(|| error.to_string())?;
                return Err(error);
            }
        };
        Ok((child, group))
    }

    pub(crate) async fn run(
        self,
        cancel: CancellationToken,
        output: Option<Sender<String>>,
    ) -> Result<ToolResult> {
        self.run_for(cancel, output, Duration::from_secs(LIMIT_SECONDS))
            .await
    }

    async fn run_for(
        self,
        cancel: CancellationToken,
        output: Option<Sender<String>>,
        limit: Duration,
    ) -> Result<ToolResult> {
        let (mut child, group) = self.launch(false, &cancel).await?;
        let mut group = Some(group);
        let stdout = child.stdout.take().context("missing stdout")?;
        let stderr = child.stderr.take().context("missing stderr")?;
        let run = async {
            let wait = async {
                let status = child.wait().await?;
                // Also close inherited pipes held by descendants after the parent exits.
                close_group(&mut group).await?;
                std::io::Result::Ok(status)
            };
            tokio::try_join!(
                wait,
                captured(stdout, "stdout", output.as_ref()),
                captured(stderr, "stderr", output.as_ref())
            )
        };
        let result = tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(anyhow::anyhow!("cancelled")),
            result = tokio::time::timeout(limit,run) => result
                .context("process timed out")
                .and_then(|res| res.context("process execution failed")),
        };
        let (status, (out, a), (err, b)) = match result {
            Ok(result) => result,
            Err(error) => {
                // No new command should race a cancelled test's outstanding
                // file handles. Close-on-drop remains a fallback if probing
                // job membership itself fails or this future is dropped.
                let stopped = close_group(&mut group).await;
                drop(group);
                let reaped = reap_child(&mut child).await;
                if let Err(cleanup) = stopped.context("job cleanup unconfirmed").and(reaped) {
                    return Err(error.context(format!("command cleanup failed: {cleanup:#}")));
                }
                return Err(error);
            }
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

async fn reap_child(child: &mut Child) -> Result<()> {
    tokio::time::timeout(REAP_LIMIT, child.wait())
        .await
        .context("child process did not exit in time")??;
    Ok(())
}

async fn close_group(group: &mut Option<ProcessGroup>) -> std::io::Result<()> {
    #[cfg(windows)]
    if let Some(tree) = group.as_mut() {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::TerminateJobObject;
        let job = &tree.job;
        if tree.closing.is_none() && active_processes(job)? != 0 {
            // Job accounting can reach zero before the last descendant's
            // handles are closed. Pin the live processes before termination.
            let members = job_members(job);
            // SAFETY: the handle is our private job created for this exact
            // command. Keep it alive for accounting until the tree is gone.
            if unsafe { TerminateJobObject(job.as_raw_handle(), 1) } == 0 {
                return Err(std::io::Error::last_os_error());
            }
            // The outer select can drop this future and retry cleanup on
            // cancellation. Keep the handles with the job across that boundary.
            tree.closing = Some(members?);
        }
        let start = tokio::time::Instant::now();
        while active_processes(job)? != 0
            || !members_exited(tree.closing.as_deref().unwrap_or_default())?
        {
            if start.elapsed() >= REAP_LIMIT {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "job processes have not all exited",
                ));
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
    drop(group.take());
    Ok(())
}

#[cfg(windows)]
fn job_members(
    job: &std::os::windows::io::OwnedHandle,
) -> std::io::Result<Vec<std::os::windows::io::OwnedHandle>> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::{
        Foundation::{ERROR_INVALID_PARAMETER, ERROR_MORE_DATA},
        System::{
            JobObjects::{
                IsProcessInJob, JOBOBJECT_BASIC_PROCESS_ID_LIST, JobObjectBasicProcessIdList,
                QueryInformationJobObject,
            },
            Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE},
        },
    };
    let mut buffer = vec![0usize; 16];
    let ids = loop {
        let list = buffer
            .as_mut_ptr()
            .cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>();
        // SAFETY: usize storage has the alignment of the variable-length
        // list and room for the two counters plus at least one process ID.
        let ok = unsafe {
            QueryInformationJobObject(
                job.as_raw_handle(),
                JobObjectBasicProcessIdList,
                list.cast(),
                size_of_val(buffer.as_slice()) as u32,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_MORE_DATA as i32) && buffer.len() < 65536 {
                buffer.resize(buffer.len() * 2, 0);
                continue;
            }
            return Err(error);
        }
        // SAFETY: the successful query initialized the fixed header. Index
        // the backing slice, not the binding's nominal one-element array.
        let count = unsafe { (*list).NumberOfProcessIdsInList } as usize;
        let offset = std::mem::offset_of!(JOBOBJECT_BASIC_PROCESS_ID_LIST, ProcessIdList)
            / size_of::<usize>();
        break buffer[offset..]
            .get(..count)
            .ok_or(std::io::ErrorKind::InvalidData)?;
    };
    let mut members = Vec::with_capacity(ids.len());
    for &pid in ids {
        // SAFETY: no termination rights are acquired. Verify membership in
        // case the ID was recycled after the snapshot. Own each handle once.
        unsafe {
            let raw = OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                pid as u32,
            );
            if raw.is_null() {
                let error = std::io::Error::last_os_error();
                if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) {
                    continue; // already gone
                }
                return Err(error);
            }
            let process = OwnedHandle::from_raw_handle(raw);
            let mut member = 0;
            if IsProcessInJob(process.as_raw_handle(), job.as_raw_handle(), &mut member) == 0 {
                return Err(std::io::Error::last_os_error());
            }
            if member != 0 {
                members.push(process);
            }
        }
    }
    Ok(members)
}

#[cfg(windows)]
fn members_exited(members: &[std::os::windows::io::OwnedHandle]) -> std::io::Result<bool> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::{
        Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
        System::Threading::WaitForSingleObject,
    };
    for process in members {
        // SAFETY: the borrowed process handle stays open during this zero-time poll.
        match unsafe { WaitForSingleObject(process.as_raw_handle(), 0) } {
            WAIT_OBJECT_0 => (),
            WAIT_TIMEOUT => return Ok(false),
            _ => return Err(std::io::Error::last_os_error()),
        }
    }
    Ok(true)
}

#[cfg(windows)]
fn active_processes(job: &std::os::windows::io::OwnedHandle) -> std::io::Result<u32> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::JobObjects::{
        JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JobObjectBasicAccountingInformation,
        QueryInformationJobObject,
    };
    let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
    // SAFETY: our private job stays open, and the buffer matches the
    // requested information class and its full size.
    let ok = unsafe {
        QueryInformationJobObject(
            job.as_raw_handle(),
            JobObjectBasicAccountingInformation,
            std::ptr::from_mut(&mut info).cast(),
            size_of_val(&info) as u32,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(info.ActiveProcesses)
}

async fn captured(
    mut stream: impl AsyncRead + Unpin,
    label: &str,
    tx: Option<&Sender<String>>,
) -> std::io::Result<(String, bool)> {
    const CAP: usize = (MAX_OUTPUT - 256) / 2;
    let mut data = Vec::new();
    let mut cursor = 0;
    let mut chunk = [0; 2048];
    // Retain a bounded prefix. Emit complete lines without ever blocking
    // the child on a slow or disconnected terminal.
    while data.len() <= CAP {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        data.extend_from_slice(&chunk[..n.min(CAP + 1 - data.len())]);
        if let Some(tx) = tx
            && let Some(line_end) = data[cursor..].iter().rposition(|&b| b == b'\n')
        {
            let end = cursor + line_end + 1;
            let _ = tx.try_send(format!("[{label}] {}", printable(&data[cursor..end])));
            cursor = end;
        }
    }
    let truncated = data.len() > CAP;
    if truncated {
        data.truncate(CAP);
        tokio::io::copy(&mut stream, &mut tokio::io::sink()).await?;
    }
    if let Some(tx) = tx
        && cursor < data.len()
    {
        let _ = tx.try_send(format!("[{label}] {}", printable(&data[cursor..])));
    }
    let mut output = printable(&data);
    let truncated = truncated || output.len() > CAP;
    output.truncate(output.floor_char_boundary(CAP));
    Ok((output, truncated))
}

fn printable(raw: &[u8]) -> String {
    let mut out = String::new();
    for line in String::from_utf8_lossy(raw).split_inclusive('\n') {
        let lower = line.to_ascii_lowercase();
        if [
            "authorization:",
            "bearer ",
            "password=",
            "password:",
            "api_key",
            "api-key",
            "access_token",
            "token=",
            "private key",
            "set-cookie:",
        ]
        .iter()
        .any(|marker| lower.contains(marker))
        {
            out.push_str("[redacted]\n");
            continue;
        }
        out.extend(line.chars().filter(|c| {
            matches!(c, '\t' | '\n')
                || (!c.is_control()
                    && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        }));
    }
    out
}

#[cfg(test)]
#[test]
fn terminal_stream_keeps_line_boundaries_but_removes_controls_and_credentials() {
    let data = b"ok\x1b\r\nAuthorization: Bearer fake\nTOKen=demo\nnext\n";
    assert_eq!(printable(data), "ok\n[redacted]\n[redacted]\nnext\n");
}

#[cfg(unix)]
pub(crate) struct ProcessGroup(i32);

#[cfg(unix)]
impl Drop for ProcessGroup {
    fn drop(&mut self) {
        // SAFETY: the child was started in a fresh process group using its own PID.
        unsafe {
            libc::kill(-self.0, libc::SIGKILL);
        }
    }
}

#[cfg(unix)]
fn child_group(
    child: &Child,
    _: ProcessRequirements,
    _: &CancellationToken,
) -> Result<ProcessGroup> {
    Ok(ProcessGroup(
        child.id().context("missing child PID")?.try_into()?,
    ))
}

#[cfg(windows)]
#[derive(Debug)]
pub(crate) struct ProcessGroup {
    job: std::os::windows::io::OwnedHandle,
    closing: Option<Vec<std::os::windows::io::OwnedHandle>>,
}

#[cfg(windows)]
fn child_group(
    child: &Child,
    policy: ProcessRequirements,
    cancel: &CancellationToken,
) -> Result<ProcessGroup> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::{
        Foundation::INVALID_HANDLE_VALUE,
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First,
                Thread32Next,
            },
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_JOB_MEMORY,
                JOB_OBJECT_LIMIT_JOB_TIME, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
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
    if let Some(mib) = policy.memory_mib {
        limits.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_JOB_MEMORY;
        limits.JobMemoryLimit = mib as usize * 1024 * 1024;
    }
    if let Some(seconds) = policy.cpu_seconds {
        limits.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_JOB_TIME;
        limits.BasicLimitInformation.PerJobUserTimeLimit = i64::from(seconds) * 10_000_000;
    }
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
                // Process creation, job setup and thread enumeration can all
                // outlast a cancellation. Check at the last suspension point.
                ensure!(!cancel.is_cancelled(), "cancelled");
                if ResumeThread(thread.as_raw_handle()) == u32::MAX {
                    return Err(std::io::Error::last_os_error().into());
                }
                return Ok(ProcessGroup { job, closing: None });
            }
            more = Thread32Next(snapshot.as_raw_handle(), &mut entry);
        }
        bail!("suspended child thread unavailable")
    }
}

#[cfg(all(test, windows))]
mod job_tests {
    use super::*;
    use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED};

    #[tokio::test]
    async fn interrupted_cleanup_waits_for_pinned_handles_even_after_accounting_reaches_zero()
    -> Result<()> {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        use windows_sys::Win32::System::{
            JobObjects::CreateJobObjectW,
            Threading::{CreateEventW, SetEvent},
        };
        // Model a zero count and a still-unsignalled process deterministically
        // with a waitable event. Drop the first cleanup future mid-wait.
        let owned = |raw: windows_sys::Win32::Foundation::HANDLE| {
            assert!(!raw.is_null());
            // SAFETY: each new handle is wrapped exactly once.
            unsafe { OwnedHandle::from_raw_handle(raw) }
        };
        // SAFETY: both objects are unnamed and use default security attributes.
        let job = owned(unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) });
        let signal = owned(unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) });
        let mut group = Some(ProcessGroup {
            job,
            closing: Some(vec![signal.try_clone()?]),
        });
        for _ in 0..2 {
            tokio::select! {
                biased;
                result = close_group(&mut group) => panic!("returned before signal: {result:?}"),
                _ = std::future::ready(()) => {}
            }
        }
        // SAFETY: this test still owns the event handle.
        assert_ne!(unsafe { SetEvent(signal.as_raw_handle()) }, 0);
        close_group(&mut group).await?;
        assert!(group.is_none());
        Ok(())
    }

    #[tokio::test]
    async fn cancellation_between_spawn_and_resume_never_runs_the_program() -> Result<()> {
        let dir = tempfile::tempdir()?;
        std::fs::write(dir.path().join("fixture.flag"), "tree")?;
        let mut child = Command::new(env::current_exe()?)
            .current_dir(dir.path())
            .args(["--exact", "tests::project_test_command"])
            .creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED)
            .kill_on_drop(true)
            .spawn()?;
        let stop = CancellationToken::new();
        stop.cancel();
        let error = child_group(&child, ProcessRequirements::default(), &stop).unwrap_err();
        assert_eq!(error.to_string(), "cancelled");
        reap_child(&mut child).await?;
        assert!(!dir.path().join("parent.lock").exists());
        assert!(!dir.path().join("leaf.lock").exists());
        Ok(())
    }

    #[tokio::test]
    async fn time_limit_cannot_be_reported_as_a_successful_check() -> Result<()> {
        let dir = tempfile::tempdir()?;
        std::fs::write(dir.path().join("fixture.flag"), "wait")?;
        let action = Action::RunProcess {
            program: env::current_exe()?
                .to_str()
                .context("executable path")?
                .to_owned(),
            args: vec!["--exact".into(), "tests::project_test_command".into()],
            requirements: ProcessRequirements::default(),
        };
        let command = CommandSpec::new(
            &dir.path().canonicalize()?,
            &action,
            ProcessRequirements::default(),
        )?;
        let error = command
            .run_for(CancellationToken::new(), None, Duration::from_millis(120))
            .await
            .unwrap_err();
        assert_eq!(error.to_string(), "process timed out");
        Ok(())
    }
}
