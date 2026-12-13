//! Keep the emergency hotkey on a thread independent of GPUI, inference,
//! approvals and UIA. Once triggered, the application must be reopened.
use anyhow::{Result, ensure};
use std::sync::{Arc, Mutex, Weak};
use tokio_util::sync::CancellationToken;

pub(crate) struct StopGuard {
    pub(super) browser: tokio::sync::Mutex<Option<super::browser::Session>>,
    pub(super) halted: CancellationToken,
    shutdown: CancellationToken,
    worker: Option<std::thread::JoinHandle<()>>,
}

static ACTIVE: Mutex<Weak<StopGuard>> = Mutex::new(Weak::new());
static LATCHED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

impl StopGuard {
    // Exercise the real registration and message pump without injecting keys
    // into the user's desktop. Only address our own live test worker.
    #[cfg(all(test, windows))]
    pub(super) fn post_test_stop(&self) -> Result<()> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::{
            System::Threading::GetThreadId,
            UI::WindowsAndMessaging::{PostThreadMessageW, WM_HOTKEY},
        };
        let worker = self
            .worker
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("no stop worker"))?;
        ensure!(!worker.is_finished() && !self.halted.is_cancelled());
        // SAFETY: the join handle stays owned for this call. The message
        // carries the registration ID only and has no pointers or input.
        unsafe {
            let id = GetThreadId(worker.as_raw_handle());
            ensure!(id != 0 && PostThreadMessageW(id, WM_HOTKEY, 1, 0) != 0);
        }
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn isolated() -> Arc<Self> {
        Arc::new(Self {
            browser: Default::default(),
            halted: CancellationToken::new(),
            shutdown: CancellationToken::new(),
            worker: None,
        })
    }

    pub(super) fn acquire() -> Result<Arc<Self>> {
        ensure!(
            !LATCHED.load(std::sync::atomic::Ordering::Acquire),
            "PC 조작이 중지되었습니다. 앱을 재실행하세요."
        );
        let mut guard = ACTIVE
            .lock()
            .map_err(|_| anyhow::anyhow!("전역 중지 장치를 확인할 수 없습니다."))?;
        if let Some(active) = guard.upgrade() {
            ensure!(
                !active.halted.is_cancelled(),
                "PC 조작이 중지되었습니다. 다시 시작하려면 앱을 재실행하세요."
            );
            return Ok(active);
        }
        let service = Arc::new(Self::register()?);
        *guard = Arc::downgrade(&service);
        Ok(service)
    }

    #[cfg(not(windows))]
    fn register() -> Result<Self> {
        anyhow::bail!("Windows에서만 지원합니다.")
    }

    #[cfg(windows)]
    fn register() -> Result<Self> {
        use std::{ptr::null_mut, time::Duration};
        use windows_sys::Win32::UI::{
            Input::KeyboardAndMouse::{
                MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_F9,
            },
            WindowsAndMessaging::{MSG, PM_REMOVE, PeekMessageW, WM_HOTKEY},
        };

        let shutdown = CancellationToken::new();
        let halted = CancellationToken::new();
        let guard = shutdown.clone();
        let stop = halted.clone();
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let worker = std::thread::Builder::new()
            .name("desktop-stop".into())
            .spawn(move || {
                // SAFETY: register/unregister and pump only our thread's queue.
                // No keyboard hooks, polling of key state or injection.
                if unsafe {
                    RegisterHotKey(
                        null_mut(),
                        1,
                        MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                        VK_F9.into(),
                    )
                } == 0
                {
                    let _ = tx.send(false);
                    return;
                }
                if tx.send(true).is_ok() {
                    let mut event = MSG::default();
                    while !guard.is_cancelled() {
                        if unsafe {
                            PeekMessageW(&mut event, null_mut(), WM_HOTKEY, WM_HOTKEY, PM_REMOVE)
                        } != 0
                            && event.wParam == 1
                        {
                            stop.cancel();
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(6));
                    }
                }
                unsafe {
                    UnregisterHotKey(null_mut(), 1);
                }
            })?;
        let service = Self {
            halted,
            shutdown,
            worker: Some(worker),
            browser: Default::default(),
        };
        ensure!(
            rx.recv_timeout(Duration::from_secs(2)).unwrap_or(false),
            "Ctrl+Alt+F9 등록 실패 · PC 조작 비활성화"
        );
        Ok(service)
    }
}

impl Drop for StopGuard {
    fn drop(&mut self) {
        // The isolated mock does not register an OS hotkey or own the
        // process-wide latch.
        if self.worker.is_some() && self.halted.is_cancelled() {
            LATCHED.store(true, std::sync::atomic::Ordering::Release);
        }
        self.shutdown.cancel();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
