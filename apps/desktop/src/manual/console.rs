//! A user-attached, line-oriented CMD. All three standard handles are private
//! pipes. No commands are accepted from the agent or via startup arguments.
use anyhow::{Result, ensure};
use std::{
    ffi::OsString,
    io::{Read, Write},
    os::windows::{
        ffi::OsStringExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    ptr::{null, null_mut},
    sync::mpsc::{SyncSender, sync_channel},
    thread,
};
use tokio::sync::mpsc;
use windows_sys::Win32::{
    Globalization::{GetOEMCP, IsDBCSLeadByteEx, MultiByteToWideChar, WideCharToMultiByte},
    System::{
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        },
        SystemInformation::GetSystemDirectoryW,
        Threading::CREATE_NO_WINDOW,
    },
};

fn job() -> Result<OwnedHandle> {
    // SAFETY: unnamed non-inheritable job, uniquely held by the GPUI view.
    unsafe {
        let raw = CreateJobObjectW(null(), null());
        if raw.is_null() {
            return Err(std::io::Error::last_os_error().into());
        }
        let job = OwnedHandle::from_raw_handle(raw);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            raw,
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            size_of_val(&limits) as u32,
        ) == 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(job)
    }
}

fn decode(cp: u32, data: &[u8]) -> String {
    let mut wide = vec![0; data.len()];
    // SAFETY: lengths are bounded by the 4096-byte pipe buffer or one line.
    let n = unsafe {
        MultiByteToWideChar(
            cp,
            0,
            data.as_ptr(),
            data.len() as i32,
            wide.as_mut_ptr(),
            wide.len() as i32,
        )
    };
    String::from_utf16_lossy(&wide[..n as usize])
}

fn encode(text: &str) -> Result<Vec<u8>> {
    super::line_bytes(text)?;
    let chars: Vec<_> = text.encode_utf16().chain([13, 10]).collect();
    let mut bytes = vec![0; chars.len() * 4];
    // SAFETY: bounds cover the complete input and writable output. Reject
    // lossy substitutions because they can change the meaning of a command.
    let cp = unsafe { GetOEMCP() };
    let n = unsafe {
        WideCharToMultiByte(
            cp,
            0,
            chars.as_ptr(),
            chars.len() as i32,
            bytes.as_mut_ptr(),
            bytes.len() as i32,
            null(),
            null_mut(),
        )
    };
    bytes.truncate(n as usize);
    ensure!(
        n > 0 && decode(cp, &bytes) == format!("{text}\r\n"),
        "현재 Windows 콘솔 문자 집합에서 지원하지 않는 입력입니다."
    );
    Ok(bytes)
}

fn reader(mut source: impl Read + Send + 'static, tx: mpsc::Sender<String>) -> Result<()> {
    thread::Builder::new()
        .name("manual-output".into())
        .spawn(move || {
            let mut buf = [0; 4096];
            let mut filter = super::Filter::default();
            let mut pending = Vec::new();
            // SAFETY: query the console code page, no caller-owned pointers.
            let cp = unsafe { GetOEMCP() };
            while let Ok(n) = source.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let clean = if cp == 65001 {
                    filter.push(&buf[..n])
                } else {
                    pending.extend_from_slice(&buf[..n]);
                    let mut pos = 0;
                    while pos < pending.len() {
                        // SAFETY: the byte and code page are passed by value.
                        let size = if unsafe { IsDBCSLeadByteEx(cp, pending[pos]) } != 0 {
                            2
                        } else {
                            1
                        };
                        if pos + size > pending.len() {
                            break;
                        }
                        pos += size;
                    }
                    let text = decode(cp, &pending[..pos]);
                    pending.drain(..pos);
                    filter.push(text.as_bytes())
                };
                if !clean.is_empty() && tx.blocking_send(clean).is_err() {
                    break;
                }
            }
        })?;
    Ok(())
}

pub(super) struct Session {
    _job: OwnedHandle,
    input: SyncSender<Vec<u8>>,
}

impl Session {
    pub(super) fn attach(workspace: &Path) -> Result<(Self, mpsc::Receiver<String>)> {
        let job = job()?;
        let folder = workspace.canonicalize()?;
        ensure!(folder.is_dir(), "프로젝트 폴더를 찾을 수 없습니다.");
        // CMD interprets the verbatim drive prefix as a network path and silently
        // falls back to the Windows directory. Refuse paths it cannot represent.
        let local = folder
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("잘못된 작업 경로"))?;
        let local = local.strip_prefix(r"\\?\").unwrap_or(local);
        ensure!(
            matches!(local.as_bytes(), [drive, b':', b'\\', ..] if drive.is_ascii_alphabetic())
                && local.encode_utf16().count() < 260
                && Path::new(local).canonicalize()? == folder,
            "CMD는 일반 로컬 드라이브 경로에서만 사용할 수 있습니다."
        );
        let mut sysdir = vec![0u16; 32768];
        // SAFETY: writable buffer and size expressed as UTF-16 code units.
        let size =
            unsafe { GetSystemDirectoryW(sysdir.as_mut_ptr(), sysdir.len() as u32) } as usize;
        ensure!(
            size != 0 && size < sysdir.len(),
            "Windows 시스템 폴더를 찾을 수 없습니다."
        );
        let binary = PathBuf::from(OsString::from_wide(&sysdir[..size])).join("cmd.exe");

        let mut child = Command::new(binary)
            .args(["/D", "/A"])
            .current_dir(local)
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        // SAFETY: both handles remain live. CMD starts idle with AutoRun off.
        // No input channel is exposed until the entire process tree is bound.
        if unsafe { AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) } == 0 {
            let error = std::io::Error::last_os_error();
            let _ = child.kill();
            let _ = child.wait();
            return Err(error.into());
        }
        let (tx, rx) = mpsc::channel(24);
        let (input, outgoing) = sync_channel::<Vec<u8>>(1);
        reader(child.stdout.take().unwrap(), tx.clone())?;
        reader(child.stderr.take().unwrap(), tx)?;
        let mut writer = child.stdin.take().unwrap();
        thread::Builder::new()
            .name("manual-input".into())
            .spawn(move || {
                while let Ok(line) = outgoing.recv() {
                    if writer.write_all(&line).is_err() {
                        break;
                    }
                }
            })?;
        Ok((Self { _job: job, input }, rx))
    }

    pub(super) fn send(&self, line: &str) -> Result<()> {
        self.input.try_send(encode(line)?).map_err(|_| {
            anyhow::anyhow!("입력 처리 중이거나 셸이 종료되었습니다. 다시 확인하세요.")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "Starts an isolated Windows CMD with no command and sends no input"]
    async fn idle_shell_drops_without_input() -> Result<()> {
        let root = tempfile::tempdir()?;
        let (session, mut output) = Session::attach(root.path())?;
        let timeout = std::time::Duration::from_secs(15);
        let banner = tokio::time::timeout(timeout, output.recv()).await?;
        assert!(banner.is_some_and(|s| !s.is_empty() && !s.contains('\x1b')));
        drop(session);
        tokio::time::timeout(timeout, async { while output.recv().await.is_some() {} }).await?;
        assert_eq!(root.path().read_dir()?.count(), 0);
        Ok(())
    }
}
