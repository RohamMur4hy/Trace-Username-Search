//! Platform-backed credential storage for Trace.
//!
//! Search-provider API keys are encrypted at rest before touching disk:
//! - Windows: DPAPI (`CryptProtectData`, current-user scope).
//! - Linux: ChaCha20-Poly1305 with a random per-user key file stored with
//!   `0600` permissions next to `secrets.dat` (same-user/root can read it, but
//!   other local users cannot).
//!
//! Credentials are never stored in plaintext or in SQLite.

use std::fs;
#[cfg(unix)]
use std::io::Write as _;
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
        let plaintext = unprotect_payload(&self.path, ciphertext)?;
        let credentials: SearchCredentials = serde_json::from_slice(&plaintext)?;
        Ok(Some(credentials.normalized()))
    }

    /// Encrypt and atomically persist credentials.
    pub fn save(&self, credentials: &SearchCredentials) -> Result<(), SecurityError> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_vec(&credentials.clone().normalized())?;
        let ciphertext = protect_payload(&self.path, &json)?;
        let mut blob = Vec::with_capacity(FILE_MAGIC.len() + ciphertext.len());
        blob.extend_from_slice(FILE_MAGIC);
        blob.extend_from_slice(&ciphertext);
        let temp = self.path.with_extension("dat.tmp");
        write_secret_file(&temp, &blob)?;
        // Replace the destination atomically where the platform allows it.
        if let Err(error) = fs::rename(&temp, &self.path) {
            let _ = fs::remove_file(&temp);
            return Err(SecurityError::Io(error));
        }
        Ok(())
    }

    pub fn delete(&self) -> Result<(), SecurityError> {
        #[cfg(target_os = "linux")]
        {
            match fs::remove_file(self.path.with_extension("key")) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(SecurityError::Io(error)),
            }
        }
        match fs::remove_file(&self.path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(SecurityError::Io(error)),
        }
        Ok(())
    }
}

fn write_secret_file(path: &Path, bytes: &[u8]) -> Result<(), SecurityError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let _ = fs::remove_file(path);
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        fs::write(path, bytes)?;
        Ok(())
    }
}

#[cfg(windows)]
fn protect_payload(_path: &Path, plaintext: &[u8]) -> Result<Vec<u8>, SecurityError> {
    dpapi::protect(plaintext).map_err(SecurityError::Crypto)
}

#[cfg(windows)]
fn unprotect_payload(_path: &Path, ciphertext: &[u8]) -> Result<Vec<u8>, SecurityError> {
    dpapi::unprotect(ciphertext).map_err(SecurityError::Crypto)
}

#[cfg(target_os = "linux")]
fn protect_payload(path: &Path, plaintext: &[u8]) -> Result<Vec<u8>, SecurityError> {
    linux_crypto::protect(path, plaintext)
}

#[cfg(target_os = "linux")]
fn unprotect_payload(path: &Path, ciphertext: &[u8]) -> Result<Vec<u8>, SecurityError> {
    linux_crypto::unprotect(path, ciphertext)
}

#[cfg(not(any(windows, target_os = "linux")))]
fn protect_payload(_path: &Path, _plaintext: &[u8]) -> Result<Vec<u8>, SecurityError> {
    Err(SecurityError::Crypto(
        "credential encryption is only implemented for Windows and Linux".into(),
    ))
}

#[cfg(not(any(windows, target_os = "linux")))]
fn unprotect_payload(_path: &Path, _ciphertext: &[u8]) -> Result<Vec<u8>, SecurityError> {
    Err(SecurityError::Crypto(
        "credential encryption is only implemented for Windows and Linux".into(),
    ))
}

#[cfg(target_os = "linux")]
mod linux_crypto {
    use super::{Path, SecurityError};
    use chacha20poly1305::aead::{Aead, KeyInit};
    use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
    use std::fs;
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

    const KEY_BYTES: usize = 32;
    const NONCE_BYTES: usize = 12;

    fn key_path(secrets_path: &Path) -> std::path::PathBuf {
        secrets_path.with_extension("key")
    }

    fn read_key(path: &Path) -> Result<[u8; KEY_BYTES], SecurityError> {
        let bytes = fs::read(path)?;
        if bytes.len() != KEY_BYTES {
            return Err(SecurityError::Crypto(format!(
                "invalid credential key file {}",
                path.display()
            )));
        }
        let mut key = [0u8; KEY_BYTES];
        key.copy_from_slice(&bytes);
        Ok(key)
    }

    fn load_or_create_key(secrets_path: &Path) -> Result<[u8; KEY_BYTES], SecurityError> {
        let path = key_path(secrets_path);
        match fs::read(&path) {
            Ok(bytes) => {
                if bytes.len() != KEY_BYTES {
                    return Err(SecurityError::Crypto(format!(
                        "invalid credential key file {}",
                        path.display()
                    )));
                }
                let mut key = [0u8; KEY_BYTES];
                key.copy_from_slice(&bytes);
                Ok(key)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let mut key = [0u8; KEY_BYTES];
                getrandom::fill(&mut key)
                    .map_err(|error| SecurityError::Crypto(error.to_string()))?;
                match fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(&path)
                {
                    Ok(mut file) => {
                        let write_result: std::io::Result<()> = (|| {
                            file.write_all(&key)?;
                            file.sync_all()?;
                            fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
                            Ok(())
                        })();
                        if let Err(error) = write_result {
                            drop(file);
                            let _ = fs::remove_file(&path);
                            return Err(SecurityError::Io(error));
                        }
                        Ok(key)
                    }
                    // Another process created the key first; reuse it.
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                        read_key(&path)
                    }
                    Err(error) => Err(SecurityError::Io(error)),
                }
            }
            Err(error) => Err(SecurityError::Io(error)),
        }
    }

    pub fn protect(secrets_path: &Path, plaintext: &[u8]) -> Result<Vec<u8>, SecurityError> {
        let key = load_or_create_key(secrets_path)?;
        let cipher = ChaCha20Poly1305::new(&Key::from(key));
        let mut nonce = [0u8; NONCE_BYTES];
        getrandom::fill(&mut nonce).map_err(|error| SecurityError::Crypto(error.to_string()))?;
        let ciphertext = cipher
            .encrypt(&Nonce::from(nonce), plaintext)
            .map_err(|error| SecurityError::Crypto(error.to_string()))?;
        let mut output = Vec::with_capacity(NONCE_BYTES + ciphertext.len());
        output.extend_from_slice(&nonce);
        output.extend_from_slice(&ciphertext);
        Ok(output)
    }

    pub fn unprotect(secrets_path: &Path, ciphertext: &[u8]) -> Result<Vec<u8>, SecurityError> {
        if ciphertext.len() <= NONCE_BYTES {
            return Err(SecurityError::Crypto(
                "encrypted payload is truncated".into(),
            ));
        }
        let path = key_path(secrets_path);
        let key = match fs::read(&path) {
            Ok(_) => read_key(&path)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(SecurityError::Crypto(format!(
                    "missing credential key file {}",
                    path.display()
                )))
            }
            Err(error) => return Err(SecurityError::Io(error)),
        };
        let cipher = ChaCha20Poly1305::new(&Key::from(key));
        let (nonce, body) = ciphertext.split_at(NONCE_BYTES);
        let nonce: [u8; NONCE_BYTES] = nonce
            .try_into()
            .map_err(|_| SecurityError::Crypto("invalid credential nonce length".into()))?;
        cipher
            .decrypt(&Nonce::from(nonce), body)
            .map_err(|error| SecurityError::Crypto(error.to_string()))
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

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_key_file_is_private_and_removed_with_credentials() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let store = SecretStore::new(dir.path().join("secrets.dat"));
        let key_path = store.path().with_extension("key");

        store.save(&sample()).unwrap();
        let metadata = std::fs::metadata(&key_path).unwrap();
        assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
        let key_before = std::fs::read(&key_path).unwrap();

        // A subsequent save reuses the key instead of rotating it.
        store.save(&sample()).unwrap();
        assert_eq!(std::fs::read(&key_path).unwrap(), key_before);

        store.delete().unwrap();
        assert!(!store.path().exists());
        assert!(!key_path.exists());
    }
}
