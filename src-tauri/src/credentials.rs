//! Secure credential storage backed by Windows Credential Manager (DPAPI)
//! on Windows and an in-memory fallback map on non-Windows hosts (for Linux
//! CI builds and unit tests).

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

const TARGET_PREFIX: &str = "Arcus:";

fn prefixed_target(key: &str) -> String {
    format!("{TARGET_PREFIX}{key}")
}

fn validate_key(key: &str) -> Result<&str, String> {
    let trimmed = key.trim();
    if trimmed.is_empty() {
        return Err("Credential key cannot be empty".to_string());
    }
    if trimmed.chars().any(|c| c == '\0' || c.is_control()) {
        return Err("Credential key contains invalid control or NUL characters".to_string());
    }
    Ok(trimmed)
}

fn auth_generations() -> &'static Mutex<HashMap<String, u64>> {
    static GENS: OnceLock<Mutex<HashMap<String, u64>>> = OnceLock::new();
    GENS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Returns the current monotonic auth generation for `store`.
/// Used to abort in-flight token refreshes or OAuth logins after disconnect.
pub fn auth_generation(store: &str) -> u64 {
    let key = store.trim().to_ascii_lowercase();
    let guard = auth_generations()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    guard.get(&key).copied().unwrap_or(0)
}

/// Increments and returns the monotonic auth generation for `store`.
pub fn bump_auth_generation(store: &str) -> u64 {
    let key = store.trim().to_ascii_lowercase();
    let mut guard = auth_generations()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let next = guard.get(&key).copied().unwrap_or(0).wrapping_add(1);
    guard.insert(key, next);
    next
}

#[cfg(target_os = "windows")]
mod platform {
    use std::path::PathBuf;
    use std::ptr;
    use windows_sys::Win32::Foundation::{GetLastError, LocalFree, ERROR_NOT_FOUND, FILETIME};
    use windows_sys::Win32::Security::Credentials::{
        CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE,
        CRED_TYPE_GENERIC,
    };
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    const CRED_DPAPI_THRESHOLD: usize = 2400;

    fn to_wide_null(s: &str) -> Result<Vec<u16>, String> {
        if s.contains('\0') {
            return Err("Credential target contains interior NUL character".to_string());
        }
        Ok(s.encode_utf16().chain(std::iter::once(0)).collect())
    }

    fn dpapi_file_path(target: &str) -> PathBuf {
        let raw_key = target.strip_prefix(super::TARGET_PREFIX).unwrap_or(target);
        let sanitized: String = raw_key
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        crate::db::app_data_dir()
            .join("secrets")
            .join(format!("{sanitized}.dpapi"))
    }

    fn dpapi_encrypt(plaintext: &[u8]) -> Result<Vec<u8>, String> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: plaintext.len() as u32,
            pbData: plaintext.as_ptr() as *mut u8,
        };
        let mut output = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: ptr::null_mut(),
        };
        let ok = unsafe {
            CryptProtectData(
                &input,
                ptr::null(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 {
            let err = unsafe { GetLastError() };
            return Err(format!("CryptProtectData failed (error {err})"));
        }
        let encrypted = if output.pbData.is_null() || output.cbData == 0 {
            Vec::new()
        } else {
            unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec() }
        };
        if !output.pbData.is_null() {
            unsafe {
                LocalFree(output.pbData as *mut std::ffi::c_void);
            }
        }
        Ok(encrypted)
    }

    fn dpapi_decrypt(ciphertext: &[u8]) -> Result<Vec<u8>, String> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: ciphertext.len() as u32,
            pbData: ciphertext.as_ptr() as *mut u8,
        };
        let mut output = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: ptr::null_mut(),
        };
        let ok = unsafe {
            CryptUnprotectData(
                &input,
                ptr::null_mut(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 {
            let err = unsafe { GetLastError() };
            return Err(format!("CryptUnprotectData failed (error {err})"));
        }
        let plaintext = if output.pbData.is_null() || output.cbData == 0 {
            Vec::new()
        } else {
            unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec() }
        };
        if !output.pbData.is_null() {
            unsafe {
                LocalFree(output.pbData as *mut std::ffi::c_void);
            }
        }
        Ok(plaintext)
    }

    fn delete_cred_manager_entry(target: &str) -> Result<(), String> {
        let target_w = to_wide_null(target)?;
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

    pub fn save_secret(target: &str, value: &str) -> Result<(), String> {
        let blob = value.as_bytes();
        let file_path = dpapi_file_path(target);

        if blob.len() > CRED_DPAPI_THRESHOLD {
            let encrypted = dpapi_encrypt(blob)?;
            if let Some(parent) = file_path.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed to create secrets directory: {e}"))?;
            }
            std::fs::write(&file_path, &encrypted)
                .map_err(|e| format!("Failed to write DPAPI secret for '{target}': {e}"))?;
            if let Err(e) = delete_cred_manager_entry(target) {
                eprintln!("[credentials] Failed to clear old CredMan entry for '{target}': {e}");
            }
            return Ok(());
        }

        let mut target_w = to_wide_null(target)?;
        let cred = CREDENTIALW {
            Flags: 0,
            Type: CRED_TYPE_GENERIC,
            TargetName: target_w.as_mut_ptr(),
            Comment: ptr::null_mut(),
            LastWritten: FILETIME {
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
        match std::fs::remove_file(&file_path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                eprintln!("[credentials] Failed to remove stale DPAPI secret for '{target}': {e}");
            }
        }
        Ok(())
    }

    pub fn get_secret(target: &str) -> Result<Option<String>, String> {
        let target_w = to_wide_null(target)?;
        let mut cred_ptr: *mut CREDENTIALW = ptr::null_mut();
        let ok = unsafe { CredReadW(target_w.as_ptr(), CRED_TYPE_GENERIC, 0, &mut cred_ptr) };
        if ok != 0 {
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

            return result;
        }

        let err = unsafe { GetLastError() };
        if err != ERROR_NOT_FOUND {
            return Err(format!("CredReadW failed for '{target}' (error {err})"));
        }

        let file_path = dpapi_file_path(target);
        let encrypted = match std::fs::read(&file_path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("Failed to read DPAPI secret for '{target}': {e}")),
        };
        let plaintext = dpapi_decrypt(&encrypted)?;
        String::from_utf8(plaintext)
            .map(Some)
            .map_err(|e| format!("DPAPI secret '{target}' is not valid UTF-8: {e}"))
    }

    pub fn delete_secret(target: &str) -> Result<(), String> {
        let cred_res = delete_cred_manager_entry(target);
        let file_path = dpapi_file_path(target);
        let file_res = match std::fs::remove_file(&file_path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("Failed to delete DPAPI secret for '{target}': {e}")),
        };
        cred_res.and(file_res)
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
    let trimmed = validate_key(key)?;
    platform::save_secret(&prefixed_target(trimmed), value)
}

/// Retrieves a secret stored under the `Arcus:` prefix, if present.
pub fn get_secret(key: &str) -> Result<Option<String>, String> {
    if key.trim().is_empty() {
        return Ok(None);
    }
    let trimmed = validate_key(key)?;
    platform::get_secret(&prefixed_target(trimmed))
}

/// Deletes a secret stored under the `Arcus:` prefix (idempotent if absent).
pub fn delete_secret(key: &str) -> Result<(), String> {
    if key.trim().is_empty() {
        return Ok(());
    }
    let trimmed = validate_key(key)?;
    platform::delete_secret(&prefixed_target(trimmed))
}

/// Returns `true` if a non-empty secret exists for `key`.
pub fn has_secret(key: &str) -> bool {
    match get_secret(key) {
        Ok(Some(v)) => !v.trim().is_empty(),
        Ok(None) => false,
        Err(e) => {
            eprintln!("[credentials] Failed to read secret '{key}': {e}");
            false
        }
    }
}

/// Returns `true` if the given store has valid credentials stored in the credential vault.
pub fn is_store_connected(store: &str) -> bool {
    match store.trim().to_ascii_lowercase().as_str() {
        "steam" => {
            has_secret("steam_login_secure")
                || has_secret("steam_web_token")
                || (has_secret("steam_api_key") && has_secret("steam_id"))
        }
        "epic" => has_secret("epic_access_token") || has_secret("epic_refresh_token"),
        "gog" => has_secret("gog_access_token") || has_secret("gog_refresh_token"),
        "ea" => has_secret("ea_access_token"),
        "xbox" => has_secret("xbox_xsts_token") || has_secret("xbox_msa_token"),
        "ubisoft" => has_secret("ubisoft_access_token"),
        _ => false,
    }
}

/// Deletes all credential keys associated with the given store.
pub fn clear_store_credentials(store: &str) {
    let keys: &[&str] = match store.trim().to_ascii_lowercase().as_str() {
        "steam" => &[
            "steam_login_secure",
            "steam_web_token",
            "steam_account_id",
            "steam_session_id",
            "steam_api_key",
            "steam_id",
            "steam_token",
        ],
        "epic" => &[
            "epic_access_token",
            "epic_refresh_token",
            "epic_account_id",
            "epic_token",
        ],
        "gog" => &[
            "gog_access_token",
            "gog_refresh_token",
            "gog_user_id",
            "gog_token",
        ],
        "ea" => &["ea_access_token", "ea_token"],
        "xbox" => &["xbox_xsts_token", "xbox_uhs", "xbox_xuid", "xbox_msa_token", "xbox_token"],
        "ubisoft" => &["ubisoft_access_token", "ubisoft_token"],
        _ => &[],
    };
    for key in keys {
        if let Err(e) = delete_secret(key) {
            eprintln!("[credentials] Failed to delete secret '{key}' while clearing '{store}': {e}");
        }
    }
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

    #[test]
    fn rejects_nul_and_control_chars_in_keys() {
        assert!(save_secret("bad\0key", "val").is_err());
        assert!(get_secret("bad\0key").is_err());
        assert!(delete_secret("bad\0key").is_err());
        assert!(save_secret("bad\nkey", "val").is_err());
        assert!(save_secret("bad\rkey", "val").is_err());
        assert!(save_secret("   ", "val").is_err());
        assert!(!has_secret("bad\0key"));
    }

    #[test]
    fn auth_generation_tracks_normalized_store_keys() {
        let store_name = "Test_Gen_Store";
        let initial = auth_generation(store_name);
        assert_eq!(auth_generation("  test_gen_store "), initial);
        let bumped = bump_auth_generation("TEST_GEN_STORE");
        assert_eq!(bumped, initial + 1);
        assert_eq!(auth_generation(store_name), bumped);
        assert_eq!(auth_generation("other_unbumped_store_xyz"), 0);
    }

    #[test]
    fn store_connected_and_clear_credentials() {
        // Use a dedicated store sequence; note non-windows tests share the global Mutex map.
        for s in ["steam", "epic", "gog", "ea", "xbox", "ubisoft"] {
            clear_store_credentials(s);
            assert!(!is_store_connected(s), "{s} should start disconnected");
        }
        assert!(!is_store_connected("unknown_store"));

        // Steam requires either login_secure, web_token, or BOTH api_key + steam_id.
        save_secret("steam_api_key", "key123").unwrap();
        assert!(!is_store_connected("steam"));
        save_secret("steam_id", "76561198000000000").unwrap();
        assert!(is_store_connected("steam"));
        clear_store_credentials("steam");
        assert!(!is_store_connected("steam"));

        save_secret("steam_web_token", "jwt-token").unwrap();
        assert!(is_store_connected("steam"));
        clear_store_credentials("steam");
        assert!(!is_store_connected("steam"));

        save_secret("epic_refresh_token", "r").unwrap();
        assert!(is_store_connected("epic"));
        clear_store_credentials("epic");
        assert!(!is_store_connected("epic"));

        save_secret("gog_access_token", "a").unwrap();
        assert!(is_store_connected("gog"));
        clear_store_credentials("gog");
        assert!(!is_store_connected("gog"));

        save_secret("ea_access_token", "ea").unwrap();
        assert!(is_store_connected("ea"));
        clear_store_credentials("ea");
        assert!(!is_store_connected("ea"));

        save_secret("xbox_msa_token", "msa").unwrap();
        assert!(is_store_connected("xbox"));
        clear_store_credentials("xbox");
        assert!(!is_store_connected("xbox"));

        save_secret("ubisoft_access_token", "ubi").unwrap();
        assert!(is_store_connected("ubisoft"));
        clear_store_credentials("ubisoft");
        assert!(!is_store_connected("ubisoft"));
    }
}
