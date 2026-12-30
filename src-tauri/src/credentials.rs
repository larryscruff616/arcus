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

#[cfg(any(target_os = "windows", test))]
fn is_reserved_dos_name(stem: &str) -> bool {
    let base = stem.split('.').next().unwrap_or(stem);
    matches!(
        base.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

#[cfg(any(target_os = "windows", test))]
fn dpapi_filename_for_target(target: &str) -> String {
    use std::fmt::Write;
    let raw_key = target.strip_prefix(TARGET_PREFIX).unwrap_or(target);
    let bytes = raw_key.as_bytes();
    let mut hex = String::with_capacity(bytes.len() * 2 + 8);
    hex.push_str("k_");
    for b in bytes {
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex.push_str(".dpapi");
    hex
}

#[cfg(any(target_os = "windows", test))]
fn legacy_dpapi_filename_for_target(target: &str) -> Option<String> {
    let raw_key = target.strip_prefix(TARGET_PREFIX).unwrap_or(target);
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
    if sanitized.is_empty()
        || sanitized == "."
        || sanitized == ".."
        || is_reserved_dos_name(&sanitized)
    {
        return None;
    }
    Some(format!("{sanitized}.dpapi"))
}

#[cfg(any(target_os = "windows", test))]
fn write_file_atomic(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("Invalid DPAPI secret path: {}", path.display()))?;
    std::fs::create_dir_all(parent)
        .map_err(|e| format!("Failed to create secrets directory: {e}"))?;
    let tmp_name = format!(".{}.tmp", uuid::Uuid::new_v4());
    let tmp_path = parent.join(tmp_name);
    if let Err(e) = std::fs::write(&tmp_path, bytes) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("Failed to write temp DPAPI secret: {e}"));
    }
    if let Err(e) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!(
            "Failed to atomically move DPAPI secret into place: {e}"
        ));
    }
    Ok(())
}

#[cfg(any(target_os = "windows", test))]
fn save_dpapi_with_cleanup<F>(
    file_path: &std::path::Path,
    encrypted: &[u8],
    cleanup_cred_manager: F,
) -> Result<(), String>
where
    F: FnOnce() -> Result<(), String>,
{
    let previous = match std::fs::read(file_path) {
        Ok(b) => Some(b),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            return Err(format!(
                "Failed to read existing DPAPI secret before overwrite: {e}"
            ));
        }
    };
    write_file_atomic(file_path, encrypted)?;
    if let Err(e) = cleanup_cred_manager() {
        match previous {
            Some(prev_bytes) => {
                if let Err(re) = write_file_atomic(file_path, &prev_bytes) {
                    eprintln!(
                        "[credentials] Failed to restore previous DPAPI secret '{}': {re}",
                        file_path.display()
                    );
                }
            }
            None => {
                if let Err(re) = std::fs::remove_file(file_path) {
                    if re.kind() != std::io::ErrorKind::NotFound {
                        eprintln!(
                            "[credentials] Failed to roll back DPAPI secret '{}': {re}",
                            file_path.display()
                        );
                    }
                }
            }
        }
        return Err(e);
    }
    Ok(())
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
        crate::db::app_data_dir()
            .join("secrets")
            .join(super::dpapi_filename_for_target(target))
    }

    fn legacy_dpapi_file_path(target: &str) -> Option<PathBuf> {
        super::legacy_dpapi_filename_for_target(target)
            .map(|name| crate::db::app_data_dir().join("secrets").join(name))
    }

    fn remove_file_if_exists(path: &std::path::Path, label: &str) -> Result<(), String> {
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("Failed to delete {label}: {e}")),
        }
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
        let legacy_path = legacy_dpapi_file_path(target);

        if blob.len() > CRED_DPAPI_THRESHOLD {
            let encrypted = dpapi_encrypt(blob)?;
            super::save_dpapi_with_cleanup(&file_path, &encrypted, || {
                delete_cred_manager_entry(target)
            })?;
            if let Some(ref lp) = legacy_path {
                if lp != &file_path {
                    if let Err(e) = remove_file_if_exists(lp, &format!("legacy DPAPI secret for '{target}'")) {
                        eprintln!("[credentials] {e}");
                    }
                }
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
        if let Err(e) = remove_file_if_exists(&file_path, &format!("stale DPAPI secret for '{target}'")) {
            eprintln!("[credentials] {e}");
        }
        if let Some(ref lp) = legacy_path {
            if lp != &file_path {
                if let Err(e) = remove_file_if_exists(lp, &format!("stale legacy DPAPI secret for '{target}'")) {
                    eprintln!("[credentials] {e}");
                }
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
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // Seamless fallback to legacy sanitized filename if safe.
                let Some(legacy_path) = legacy_dpapi_file_path(target) else {
                    return Ok(None);
                };
                match std::fs::read(&legacy_path) {
                    Ok(bytes) => bytes,
                    Err(le) if le.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                    Err(le) => {
                        return Err(format!(
                            "Failed to read legacy DPAPI secret for '{target}': {le}"
                        ));
                    }
                }
            }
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
        let file_res = remove_file_if_exists(&file_path, &format!("DPAPI secret for '{target}'"));
        let legacy_res = match legacy_dpapi_file_path(target) {
            Some(lp) if lp != file_path => {
                remove_file_if_exists(&lp, &format!("legacy DPAPI secret for '{target}'"))
            }
            _ => Ok(()),
        };
        cred_res.and(file_res).and(legacy_res)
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
        "xbox" => {
            has_secret("xbox_xsts_token")
                || has_secret("xbox_msa_token")
                || has_secret("xbox_refresh_token")
        }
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
        "xbox" => &[
            "xbox_xsts_token",
            "xbox_uhs",
            "xbox_xuid",
            "xbox_msa_token",
            "xbox_refresh_token",
            "xbox_token",
        ],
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

    #[test]
    fn dpapi_filenames_are_collision_free_case_safe_and_dos_safe() {
        let a = dpapi_filename_for_target("Arcus:foo:bar");
        let b = dpapi_filename_for_target("Arcus:foo/bar");
        assert_ne!(a, b);
        assert!(a.starts_with("k_") && a.ends_with(".dpapi"));

        let lower = dpapi_filename_for_target("Arcus:SteamToken");
        let upper = dpapi_filename_for_target("Arcus:steamtoken");
        assert_ne!(lower, upper);

        let con = dpapi_filename_for_target("Arcus:CON");
        assert_ne!(con.to_ascii_uppercase(), "CON.DPAPI");
        assert!(con.starts_with("k_"));

        assert_eq!(legacy_dpapi_filename_for_target("Arcus:CON"), None);
        assert_eq!(legacy_dpapi_filename_for_target("Arcus:nul.txt"), None);
        assert_eq!(legacy_dpapi_filename_for_target("Arcus:.."), None);
        assert_eq!(
            legacy_dpapi_filename_for_target("Arcus:steam_login_secure").as_deref(),
            Some("steam_login_secure.dpapi")
        );
    }

    #[test]
    fn save_dpapi_atomic_write_and_rollback_on_credman_delete_failure() {
        let tmp = std::env::temp_dir().join(format!("arcus_dpapi_test_{}", uuid::Uuid::new_v4()));
        let file = tmp.join("secret.dpapi");

        // Rollback removes newly created file if cleanup fails.
        let err = save_dpapi_with_cleanup(&file, b"new-bytes", || {
            Err("simulated CredDeleteW error".to_string())
        })
        .unwrap_err();
        assert!(err.contains("simulated CredDeleteW error"));
        assert!(!file.exists());

        // Successful save writes atomically.
        save_dpapi_with_cleanup(&file, b"old-bytes", || Ok(())).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"old-bytes");

        // Rollback restores previous bytes if subsequent cleanup fails.
        let err2 = save_dpapi_with_cleanup(&file, b"replacement-bytes", || {
            Err("simulated failure 2".to_string())
        })
        .unwrap_err();
        assert!(err2.contains("simulated failure 2"));
        assert_eq!(std::fs::read(&file).unwrap(), b"old-bytes");

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
