//! Credentials are addressed exclusively by opaque, app-generated IDs.
//! No environment, file or command-line fallback. Do not expose this as a tool.
use crate::diagnostics::CredentialRef;
use anyhow::{Result, ensure};
use std::io;
use windows_sys::Win32::{Foundation::ERROR_NOT_FOUND, Security::Credentials::*};
use zeroize::{Zeroize, Zeroizing};

struct OwnedCredential(*mut CREDENTIALW);
impl Drop for OwnedCredential {
    fn drop(&mut self) {
        // SAFETY: CredReadW allocated the blob and structure as a single block.
        // This guard is their only owner and releases them even on unwinding.
        unsafe {
            let c = &*self.0;
            if !c.CredentialBlob.is_null() {
                std::slice::from_raw_parts_mut(c.CredentialBlob, c.CredentialBlobSize as usize)
                    .zeroize();
            }
            CredFree(self.0.cast());
        }
    }
}
impl CredentialRef {
    fn windows_target(&self) -> Vec<u16> {
        let Self::WindowsCredentialManager { id } = self;
        format!("DumbAgent/account/v1/{id}")
            .encode_utf16()
            .chain([0])
            .collect()
    }

    /// Enrol a new account without accepting an existing target from a caller.
    /// Only save the returned reference after a successful write.
    pub fn enroll(secret: Zeroizing<Vec<u8>>) -> Result<Self> {
        ensure!(
            (1..=2560).contains(&secret.len()),
            "자격 값의 길이를 확인하세요"
        );
        let reference = Self::WindowsCredentialManager {
            id: uuid::Uuid::new_v4(),
        };
        let mut target = reference.windows_target();
        let c = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: target.as_mut_ptr(),
            CredentialBlob: secret.as_ptr().cast_mut(),
            CredentialBlobSize: secret.len() as u32,
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        // SAFETY: both input buffers live through the synchronous API call.
        if unsafe { CredWriteW(&c, 0) } == 0 {
            return Err(io::Error::last_os_error().into());
        }
        Ok(reference)
    }

    /// No credential is returned as a string, logged, or made available to the agent.
    pub fn with_account_secret<T>(&self, use_secret: impl FnOnce(&[u8]) -> Result<T>) -> Result<T> {
        let mut raw = std::ptr::null_mut();
        // SAFETY: the target is NUL terminated, and raw is an out pointer.
        if unsafe {
            CredReadW(
                self.windows_target().as_ptr(),
                CRED_TYPE_GENERIC,
                0,
                &mut raw,
            )
        } == 0
        {
            return Err(io::Error::last_os_error().into());
        }
        ensure!(!raw.is_null(), "자격 값 없음");
        let owner = OwnedCredential(raw);
        // SAFETY: this borrow cannot outlive the guard. Only expose non-empty blobs.
        let c = unsafe { &*owner.0 };
        ensure!(
            !c.CredentialBlob.is_null() && (1..=2560).contains(&c.CredentialBlobSize),
            "잘못된 자격 값"
        );
        use_secret(unsafe {
            std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize)
        })
    }

    /// Idempotent cleanup, including after a crash between deletion and saving settings.
    pub fn disconnect(&self) -> Result<()> {
        // SAFETY: only the fixed application prefix and typed UUID form the target.
        if unsafe { CredDeleteW(self.windows_target().as_ptr(), CRED_TYPE_GENERIC, 0) } == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(ERROR_NOT_FOUND as i32) {
                return Err(error.into());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "Creates and removes one random synthetic DumbAgent credential in the current Windows profile"]
    fn temporary_account_round_trip() -> Result<()> {
        struct Cleanup(CredentialRef);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = self.0.disconnect();
            }
        }
        let demo = format!("synthetic-only-{}", uuid::Uuid::new_v4());
        let entry = Cleanup(CredentialRef::enroll(Zeroizing::new(
            demo.as_bytes().to_vec(),
        ))?);
        let saved = toml::to_string(&crate::Config {
            account_credentials: vec![entry.0.clone()],
            ..Default::default()
        })?;
        assert!(!saved.contains(&demo));
        let parsed = toml::from_str::<crate::Config>(&saved)?;
        let reference = &parsed.account_credentials[0];
        assert!(reference.with_account_secret(|value| Ok(value == demo.as_bytes()))?);
        reference.disconnect()?;
        assert!(reference.with_account_secret(|_| Ok(())).is_err());
        reference.disconnect()
    }
}
