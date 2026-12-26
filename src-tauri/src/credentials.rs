//! Secure credential storage backed by Windows Credential Manager (DPAPI)
//! on Windows and an in-memory fallback map on non-Windows hosts (for Linux
//! CI builds and unit tests).

const TARGET_PREFIX: &str = "Arcus:";

fn prefixed_target(key: &str) -> String {
    format!("{TARGET_PREFIX}{key}")
}

#[cfg(target_os = "windows")]
mod platform {
    use std::ptr;
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_NOT_FOUND};
    use windows_sys::Win32::Security::Credentials::{
        CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE,
        CRED_TYPE_GENERIC,
    };

    fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn save_secret(target: &str, value: &str) -> Result<(), String> {
        let mut target_w = to_wide_null(target);
        let blob = value.as_bytes();
        let cred = CREDENTIALW {
            Flags: 0,
            Type: CRED_TYPE_GENERIC,
            TargetName: target_w.as_mut_ptr(),
            Comment: ptr::null_mut(),
            LastWritten: windows_sys::Win32::Foundation::FILETIME {
                dwLowDateTime: 0,
                dwHighDateTime: 0,
            },
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_ptr() as *mut u8,
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            AttributeCount: 0,
            Attributes: ptr::null_mut(),
            TargetAlias: ptr::null_mut(),
            UserName: ptr::null_mut(),
        };

        let ok = unsafe { CredWriteW(&cred, 0) };
        if ok == 0 {
            let err = unsafe { GetLastError() };
            return Err(format!("CredWriteW failed for '{target}' (error {err})"));
        }
        Ok(())
    }

    pub fn get_secret(target: &str) -> Result<Option<String>, String> {
        let target_w = to_wide_null(target);
        let mut cred_ptr: *mut CREDENTIALW = ptr::null_mut();
        let ok = unsafe { CredReadW(target_w.as_ptr(), CRED_TYPE_GENERIC, 0, &mut cred_ptr) };
        if ok == 0 {
            let err = unsafe { GetLastError() };
            if err == ERROR_NOT_FOUND {
                return Ok(None);
            }
            return Err(format!("CredReadW failed for '{target}' (error {err})"));
        }

        let result = unsafe {
            let cred = &*cred_ptr;
            if cred.CredentialBlob.is_null() || cred.CredentialBlobSize == 0 {
                Ok(Some(String::new()))
            } else {
                let bytes = std::slice::from_raw_parts(
                    cred.CredentialBlob,
                    cred.CredentialBlobSize as usize,
                );
                String::from_utf8(bytes.to_vec())
                    .map(Some)
                    .map_err(|e| format!("Credential '{target}' is not valid UTF-8: {e}"))
            }
        };

        unsafe {
            CredFree(cred_ptr as *const std::ffi::c_void);
        }

        result
    }

    pub fn delete_secret(target: &str) -> Result<(), String> {
        let target_w = to_wide_null(target);
        let ok = unsafe { CredDeleteW(target_w.as_ptr(), CRED_TYPE_GENERIC, 0) };
        if ok == 0 {
            let err = unsafe { GetLastError() };
            if err == ERROR_NOT_FOUND {
                return Ok(());
            }
            return Err(format!("CredDeleteW failed for '{target}' (error {err})"));
        }
        Ok(())
    }
}

#[cfg(not(target_os = "windows"))]
mod platform {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};

    fn store() -> &'static Mutex<HashMap<String, String>> {
        static STORE: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
        STORE.get_or_init(|| Mutex::new(HashMap::new()))
    }

    pub fn save_secret(target: &str, value: &str) -> Result<(), String> {
        let mut guard = store()
            .lock()
            .map_err(|_| "Credential store mutex poisoned".to_string())?;
        guard.insert(target.to_string(), value.to_string());
        Ok(())
    }

    pub fn get_secret(target: &str) -> Result<Option<String>, String> {
        let guard = store()
            .lock()
            .map_err(|_| "Credential store mutex poisoned".to_string())?;
        Ok(guard.get(target).cloned())
    }

    pub fn delete_secret(target: &str) -> Result<(), String> {
        let mut guard = store()
            .lock()
            .map_err(|_| "Credential store mutex poisoned".to_string())?;
        guard.remove(target);
        Ok(())
    }
}

/// Saves or updates a secret under the `Arcus:` prefix.
pub fn save_secret(key: &str, value: &str) -> Result<(), String> {
    if key.trim().is_empty() {
        return Err("Credential key cannot be empty".to_string());
    }
    platform::save_secret(&prefixed_target(key.trim()), value)
}

/// Retrieves a secret stored under the `Arcus:` prefix, if present.
pub fn get_secret(key: &str) -> Result<Option<String>, String> {
    if key.trim().is_empty() {
        return Ok(None);
    }
    platform::get_secret(&prefixed_target(key.trim()))
}

/// Deletes a secret stored under the `Arcus:` prefix (idempotent if absent).
pub fn delete_secret(key: &str) -> Result<(), String> {
    if key.trim().is_empty() {
        return Ok(());
    }
    platform::delete_secret(&prefixed_target(key.trim()))
}

/// Returns `true` if a non-empty secret exists for `key`.
pub fn has_secret(key: &str) -> bool {
    matches!(get_secret(key), Ok(Some(v)) if !v.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_save_get_has_delete() {
        let key = "test_roundtrip_secret_key";
        let _ = delete_secret(key);
        assert!(!has_secret(key));
        assert_eq!(get_secret(key).unwrap(), None);

        save_secret(key, "super-secret-value").unwrap();
        assert!(has_secret(key));
        assert_eq!(get_secret(key).unwrap(), Some("super-secret-value".to_string()));

        save_secret(key, "   ").unwrap();
        assert!(!has_secret(key));

        delete_secret(key).unwrap();
        assert!(!has_secret(key));
        // Deleting an absent key should be a no-op.
        delete_secret(key).unwrap();
    }
}
