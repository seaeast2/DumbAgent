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
    pub(crate) async fn start(exe: &Path, config: &Path) -> Result<(Self, String)> {
        let exe = std::path::absolute(exe)?;
        let config = std::path::absolute(config)?;
        ensure!(
            exe.is_file(),
            "DumbRunner 실행 파일이 없습니다. {}",
            exe.display()
        );
        ensure!(
            config.is_file(),
            "DumbRunner 설정 파일이 없습니다. {}",
            config.display()
        );

        // DumbRunner does not accept port 0. Allocate a candidate, then require
        // the child's own post-bind confirmation before issuing any HTTP calls.
        for _ in 0..3 {
            let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
            let address = listener.local_addr()?;
            let mut command = Command::new(&exe);
            command
                .args(["serve", "--config"])
                .arg(&config)
                .args(["--host", "127.0.0.1", "--port", &address.port().to_string()])
                .current_dir(exe.parent().context("실행 파일 폴더가 없습니다")?)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true);
            #[cfg(windows)]
            command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
            drop(listener);
            let child = command
                .spawn()
                .with_context(|| format!("DumbRunner 기동 실패. {}", exe.display()))?;
            let mut server = Self {
                #[cfg(windows)]
                _job: job_for(&child).context("DumbRunner 자식 프로세스 수명 설정 실패")?,
                child,
            };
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
            bail!("DumbRunner가 종료되었습니다 ({status})");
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
        .context("DumbRunner가 기동 중에 종료되었습니다")?;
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
