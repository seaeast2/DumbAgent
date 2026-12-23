//! Start only an explicitly configured binary. Never attach to whatever is
//! already listening on a port chosen for a new child.
use std::{path::Path, process::Stdio, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, BufReader},
    net::TcpListener,
    process::{Child, Command},
    time::timeout,
};

pub(crate) struct Server {
    child: Child,
    #[cfg(windows)]
    _job: std::os::windows::io::OwnedHandle,
}

impl Server {
    pub(crate) async fn start(
        exe: &Path,
        config: &Path,
        llama_cpp: bool,
    ) -> Result<(Self, String)> {
        if llama_cpp {
            ensure!(
                exe.is_absolute() && config.is_absolute(),
                "llama-server와 GGUF에 절대 경로를 지정하세요"
            );
        }
        let exe = std::path::absolute(exe)?;
        let config = std::path::absolute(config)?;
        ensure!(
            exe.is_file(),
            "러너 실행 파일이 없습니다. {}",
            exe.display()
        );
        ensure!(
            config.is_file(),
            "모델 또는 설정 파일이 없습니다. {}",
            config.display()
        );

        // DumbRunner does not accept port 0. Allocate a candidate, then require
        // the child's own post-bind confirmation before issuing any HTTP calls.
        for _ in 0..3 {
            let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
            let address = listener.local_addr()?;
            let mut command = Command::new(&exe);
            if llama_cpp {
                // A managed server must not inherit other listeners, tunnels or tools
                // configured for a standalone llama-server in the parent shell.
                for (key, _) in std::env::vars_os() {
                    if key
                        .to_string_lossy()
                        .to_ascii_uppercase()
                        .starts_with("LLAMA_ARG_")
                    {
                        command.env_remove(key);
                    }
                }
                command
                    .arg("--alias")
                    .arg(config.file_name().context("GGUF 파일명 누락")?);
                command.arg("--model").arg(&config).args([
                    "--cors-origins",
                    "localhost",
                    "--ctx-size",
                    "16384",
                    "--parallel",
                    "1",
                    "--reasoning",
                    "auto",
                    "--offline",
                    "--no-webui",
                    "--no-slots",
                    "--cache-ram",
                    "0",
                    "--log-colors",
                    "off",
                ]);
            } else {
                command.args(["serve", "--config"]).arg(&config);
            }
            command
                .args(["--host", "127.0.0.1", "--port", &address.port().to_string()])
                .current_dir(exe.parent().context("실행 파일 폴더가 없습니다")?)
                .stdin(Stdio::null())
                .stdout(if llama_cpp {
                    Stdio::null()
                } else {
                    Stdio::piped()
                })
                .stderr(Stdio::piped())
                .kill_on_drop(true);
            #[cfg(target_os = "linux")]
            if llama_cpp {
                // kill_on_drop cannot run if the desktop crashes or is killed.
                // Check for parent death during fork before the signal was armed.
                let parent = std::process::id();
                // SAFETY: Only direct system calls and errno handling between fork and exec.
                unsafe {
                    command.pre_exec(move || {
                        if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) != 0 {
                            return Err(std::io::Error::last_os_error());
                        }
                        if libc::getppid() as u32 != parent {
                            return Err(std::io::Error::from_raw_os_error(libc::ESRCH));
                        }
                        Ok(())
                    });
                }
            }
            #[cfg(windows)]
            command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
            drop(listener);
            let child = command
                .spawn()
                .with_context(|| format!("로컬 러너 기동 실패. {}", exe.display()))?;
            let mut server = Self {
                #[cfg(windows)]
                _job: job_for(&child).context("로컬 러너 자식 프로세스 수명 설정 실패")?,
                child,
            };
            if llama_cpp {
                let endpoint = format!("http://{address}");
                timeout(Duration::from_secs(180), server.await_llama(&endpoint))
                    .await
                    .context("llama-server 모델 로딩 시간 초과")??;
                return Ok((server, endpoint));
            }
            let banner = format!("DumbRunner listening on {address}");
            let startup = timeout(Duration::from_secs(20), server.await_banner(&banner))
                .await
                .context("DumbRunner 시작 시간 초과")?;
            match startup {
                Ok(()) => return Ok((server, format!("http://{address}"))),
                Err(e) if e.to_string().contains("cannot bind local HTTP port") => continue,
                Err(e) => return Err(e),
            }
        }
        bail!("DumbRunner에 사용할 수 있는 포트가 없습니다")
    }

    // llama-server announces the bound address on stderr after loading the GGUF.
    async fn await_llama(&mut self, endpoint: &str) -> Result<()> {
        let stderr = self.child.stderr.take().context("llama-server 로그 누락")?;
        let mut reader = BufReader::new(stderr);
        let expected = format!("listening on {endpoint}");
        let mut line = Vec::new();
        let mut last = String::new();
        while (&mut reader)
            .take(16384)
            .read_until(b'\n', &mut line)
            .await?
            != 0
        {
            let text = String::from_utf8_lossy(&line);
            if text.trim_end().ends_with(&expected) {
                self.check_alive()?;
                tokio::spawn(async move {
                    let _ = tokio::io::copy(&mut reader, &mut tokio::io::sink()).await;
                });
                return Ok(());
            }
            if !text.trim().is_empty() {
                last = text.trim().chars().take(512).collect();
            }
            line.clear();
        }
        bail!(
            "llama-server 시작 확인 실패 ({}). {last}",
            self.child.wait().await?
        )
    }

    async fn await_banner(&mut self, expected: &str) -> Result<()> {
        let stdout = self.child.stdout.take().context("서버 출력 누락")?;
        let mut stderr = self.child.stderr.take().context("서버 오류 출력 누락")?;
        let errors = tokio::spawn(async move {
            let mut first = Vec::new();
            let _ = (&mut stderr).take(4096).read_to_end(&mut first).await;
            let _ = tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await;
            String::from_utf8_lossy(&first).trim().to_owned()
        });
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        while (&mut reader).take(4096).read_line(&mut line).await? != 0 {
            if line.trim_end() == expected {
                self.check_alive()?;
                tokio::spawn(async move {
                    let _ = tokio::io::copy(&mut reader, &mut tokio::io::sink()).await;
                });
                return Ok(());
            }
            line.clear();
        }
        let status = self.child.wait().await?;
        let details = errors.await?;
        #[cfg(windows)]
        if status.code() == Some(0xC000_0135_u32 as i32) {
            bail!(
                "DumbRunner DLL 누락. 실행 파일 옆에 필요한 런타임과 FFmpeg DLL이 있는지 확인하세요"
            );
        }
        bail!(
            "DumbRunner 기동 실패 ({status}). -Server 또는 -Multimodal 빌드와 설정을 확인하세요. {details}"
        )
    }

    pub(crate) fn check_alive(&mut self) -> Result<()> {
        if let Some(status) = self.child.try_wait()? {
            bail!("로컬 러너가 종료되었습니다 ({status})");
        }
        Ok(())
    }

    pub(crate) async fn stop(mut self) {
        // kill() also waits for the child. kill_on_drop covers cancelled startup
        // and an application exiting without a normal shutdown call.
        let _ = self.child.kill().await;
    }
}

#[cfg(windows)]
fn job_for(child: &Child) -> Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };
    let process = child
        .raw_handle()
        .context("로컬 러너가 기동 중에 종료되었습니다")?;
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: Own the fresh, non-null job handle exactly once. The child is
    // borrowed for both calls and the info buffer lives through the setter.
    unsafe {
        let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if handle.is_null() {
            return Err(std::io::Error::last_os_error().into());
        }
        let job = OwnedHandle::from_raw_handle(handle);
        if SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&limits).cast(),
            std::mem::size_of_val(&limits) as u32,
        ) == 0
            || AssignProcessToJobObject(job.as_raw_handle(), process) == 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(job)
    }
}
