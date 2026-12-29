//! Windows DPAPI-backed credential storage for Trace.
//!
//! Search-provider API keys are encrypted with `CryptProtectData` (current-user
//! scope) before touching disk, so the secrets file is useless to other Windows
//! accounts and never needs to be stored in plaintext or in SQLite.

use std::fs;
use std::path::{Path, PathBuf};
use thiserror::Error;
use trace_core::SearchCredentials;

const FILE_MAGIC: &[u8] = b"TRACE-SECRETS-V1\n";
const MAX_SECRET_FILE_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Error)]
pub enum SecurityError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid secrets file: {0}")]
    InvalidFormat(String),
    #[error("credential encryption error: {0}")]
    Crypto(String),
    #[error("invalid credential JSON: {0}")]
    Json(#[from] serde_json::Error),
}

/// File-backed store for encrypted search-provider credentials.
#[derive(Debug, Clone)]
pub struct SecretStore {
    path: PathBuf,
}

impl SecretStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn exists(&self) -> bool {
        self.path.is_file()
    }

    /// Load credentials. Returns `Ok(None)` when no secrets file exists yet.
    pub fn load(&self) -> Result<Option<SearchCredentials>, SecurityError> {
        if !self.path.is_file() {
            return Ok(None);
        }
        let metadata = fs::metadata(&self.path)?;
        if metadata.len() > MAX_SECRET_FILE_BYTES {
            return Err(SecurityError::InvalidFormat("file is too large".into()));
        }
        let bytes = fs::read(&self.path)?;
        if bytes.is_empty() {
            return Ok(None);
        }
        if !bytes.starts_with(FILE_MAGIC) {
            return Err(SecurityError::InvalidFormat(
                "missing Trace secrets header".into(),
            ));
        }
        let ciphertext = &bytes[FILE_MAGIC.len()..];
        let plaintext = dpapi::unprotect(ciphertext).map_err(SecurityError::Crypto)?;
        let credentials: SearchCredentials = serde_json::from_slice(&plaintext)?;
        Ok(Some(credentials.normalized()))
    }

    /// Encrypt and atomically persist credentials.
    pub fn save(&self, credentials: &SearchCredentials) -> Result<(), SecurityError> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_vec(&credentials.clone().normalized())?;
        let ciphertext = dpapi::protect(&json).map_err(SecurityError::Crypto)?;
        let mut blob = Vec::with_capacity(FILE_MAGIC.len() + ciphertext.len());
        blob.extend_from_slice(FILE_MAGIC);
        blob.extend_from_slice(&ciphertext);
        let temp = self.path.with_extension("dat.tmp");
        fs::write(&temp, &blob)?;
        // Replace the destination atomically where the platform allows it.
        if let Err(error) = fs::rename(&temp, &self.path) {
            let _ = fs::remove_file(&temp);
            return Err(SecurityError::Io(error));
        }
        Ok(())
    }

    pub fn delete(&self) -> Result<(), SecurityError> {
        match fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(SecurityError::Io(error)),
        }
    }
}

#[cfg(windows)]
mod dpapi {
    use std::ffi::c_void;
    use std::ptr;

    #[repr(C)]
    struct DataBlob {
        cb_data: u32,
        pb_data: *mut u8,
    }

    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;

    #[link(name = "crypt32")]
    extern "system" {
        fn CryptProtectData(
            data_in: *const DataBlob,
            data_description: *const u16,
            optional_entropy: *const DataBlob,
            reserved: *mut c_void,
            prompt_struct: *mut c_void,
            flags: u32,
            data_out: *mut DataBlob,
        ) -> i32;

        fn CryptUnprotectData(
            data_in: *const DataBlob,
            data_description: *mut *mut u16,
            optional_entropy: *const DataBlob,
            reserved: *mut c_void,
            prompt_struct: *mut c_void,
            flags: u32,
            data_out: *mut DataBlob,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(memory: *mut c_void) -> *mut c_void;
    }

    struct BlobGuard(DataBlob);

    impl BlobGuard {
        fn to_vec(&self) -> Vec<u8> {
            if self.0.pb_data.is_null() || self.0.cb_data == 0 {
                return Vec::new();
            }
            // SAFETY: DPAPI returned a pointer with `cb_data` initialized bytes
            // that stays alive until `Drop` calls LocalFree.
            unsafe { std::slice::from_raw_parts(self.0.pb_data, self.0.cb_data as usize) }.to_vec()
        }
    }

    impl Drop for BlobGuard {
        fn drop(&mut self) {
            if !self.0.pb_data.is_null() {
                // SAFETY: pointer was allocated by CryptProtectData /
                // CryptUnprotectData and is only freed once here.
                unsafe {
                    LocalFree(self.0.pb_data as *mut c_void);
                }
                self.0.pb_data = ptr::null_mut();
                self.0.cb_data = 0;
            }
        }
    }

    fn input_blob(data: &[u8]) -> DataBlob {
        DataBlob {
            cb_data: data.len().min(u32::MAX as usize) as u32,
            // DPAPI reads through this pointer; it never writes to it.
            pb_data: data.as_ptr() as *mut u8,
        }
    }

    pub fn protect(data: &[u8]) -> Result<Vec<u8>, String> {
        if data.is_empty() {
            return Err("refusing to encrypt empty credential payload".into());
        }
        let input = input_blob(data);
        let mut output = DataBlob {
            cb_data: 0,
            pb_data: ptr::null_mut(),
        };
        // SAFETY: all pointers are valid for the duration of the call; output
        // is zero-initialized and freed by BlobGuard if allocated.
        let ok = unsafe {
            CryptProtectData(
                &input,
                ptr::null(),
                ptr::null(),
                ptr::null_mut(),
                ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let guard = BlobGuard(output);
        let result = guard.to_vec();
        if result.is_empty() {
            return Err("DPAPI returned an empty payload".into());
        }
        Ok(result)
    }

    pub fn unprotect(data: &[u8]) -> Result<Vec<u8>, String> {
        if data.is_empty() {
            return Err("empty encrypted payload".into());
        }
        let input = input_blob(data);
        let mut output = DataBlob {
            cb_data: 0,
            pb_data: ptr::null_mut(),
        };
        // SAFETY: same contract as `protect`; description output is optional
        // and not requested (null), and output memory is owned by BlobGuard.
        let ok = unsafe {
            CryptUnprotectData(
                &input,
                ptr::null_mut(),
                ptr::null(),
                ptr::null_mut(),
                ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let guard = BlobGuard(output);
        Ok(guard.to_vec())
    }
}

#[cfg(not(windows))]
mod dpapi {
    pub fn protect(_data: &[u8]) -> Result<Vec<u8>, String> {
        Err("Windows DPAPI is unavailable on this platform".into())
    }

    pub fn unprotect(_data: &[u8]) -> Result<Vec<u8>, String> {
        Err("Windows DPAPI is unavailable on this platform".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> SearchCredentials {
        SearchCredentials {
            brave_api_key: "brave-test-key".into(),
            serper_api_key: String::new(),
            tavily_api_key: "tavily-test-key".into(),
            searxng_url: "https://searx.example.test/".into(),
        }
    }

    #[test]
    fn credentials_round_trip_encrypted_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let store = SecretStore::new(dir.path().join("secrets.dat"));
        assert!(store.load().unwrap().is_none());
        let credentials = sample();
        store.save(&credentials).unwrap();
        let raw = std::fs::read(store.path()).unwrap();
        let text = String::from_utf8_lossy(&raw);
        assert!(!text.contains("brave-test-key"));
        assert!(!text.contains("tavily-test-key"));
        let loaded = store.load().unwrap().unwrap();
        assert_eq!(loaded.brave_api_key, "brave-test-key");
        assert_eq!(loaded.tavily_api_key, "tavily-test-key");
        assert_eq!(loaded.searxng_url, "https://searx.example.test");
        assert!(loaded.configured());
    }

    #[test]
    fn tampered_or_invalid_files_are_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let store = SecretStore::new(dir.path().join("secrets.dat"));
        std::fs::write(store.path(), b"not a trace secrets file").unwrap();
        assert!(matches!(store.load(), Err(SecurityError::InvalidFormat(_))));

        store.save(&sample()).unwrap();
        let mut raw = std::fs::read(store.path()).unwrap();
        let last = raw.len() - 1;
        raw[last] ^= 0xff;
        std::fs::write(store.path(), raw).unwrap();
        assert!(matches!(store.load(), Err(SecurityError::Crypto(_))));
    }
}
