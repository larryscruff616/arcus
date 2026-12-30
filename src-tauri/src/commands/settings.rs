//! App settings, generation recomputation, backup/restore, and app updater commands.

use super::{
    auto_backups_dir, db_path, emit_flush_and_wait, emit_library_updated, open_default_db,
    populate_credential_flags, request_shutdown_cleanup, schedule_shell_refresh,
    update_app_settings_json, JobGuard, DB_EPOCH, SYNC_CANCEL,
};
use crate::artwork;
use crate::db;
use crate::models::{AppSettings, AppUpdateInfo, AutoBackupEntry, BackupResult};
use crate::updater;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Manager};

// ---------------------------------------------------------------------------
// Settings, Generations & Backup / Restore
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn get_app_settings() -> Result<AppSettings, String> {
    let conn = open_default_db()?;
    let mut settings = db::get_app_settings(&conn)?;
    populate_credential_flags(&mut settings);
    Ok(settings)
}

fn apply_windows_autostart(enabled: bool, start_minimized: bool) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::io::ErrorKind;
        use winreg::enums::HKEY_CURRENT_USER;
        use winreg::RegKey;

        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let (run_key, _) = hkcu
            .create_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Run")
            .map_err(|e| format!("Failed to open Windows Run registry key: {e}"))?;

        if enabled {
            let exe = std::env::current_exe()
                .map_err(|e| format!("Failed to resolve current executable path: {e}"))?;
            let exe_str = exe.to_string_lossy();
            let value = if start_minimized {
                format!("\"{exe_str}\" --minimized")
            } else {
                format!("\"{exe_str}\"")
            };
            run_key
                .set_value("Arcus", &value)
                .map_err(|e| format!("Failed to write Windows autostart value: {e}"))?;
        } else if let Err(e) = run_key.delete_value("Arcus") {
            if e.kind() != ErrorKind::NotFound {
                return Err(format!("Failed to remove Windows autostart value: {e}"));
            }
        }
        Ok(())
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (enabled, start_minimized);
        Ok(())
    }
}

#[tauri::command]
pub fn save_app_settings(app: AppHandle, settings: AppSettings) -> Result<(), String> {
    let conn = open_default_db()?;
    let prev = db::get_app_settings(&conn).ok();
    let generations_changed = prev
        .as_ref()
        .map(|p| p.generations != settings.generations)
        .unwrap_or(false);
    let autostart_changed = prev
        .as_ref()
        .map(|p| {
            p.start_with_windows != settings.start_with_windows
                || p.start_minimized != settings.start_minimized
        })
        .unwrap_or(true);
    if autostart_changed {
        apply_windows_autostart(settings.start_with_windows, settings.start_minimized)?;
    }
    db::save_app_settings(&conn, &settings)?;
    crate::set_cached_close_to_tray(settings.close_to_tray);
    if generations_changed {
        if let Ok(updated) = db::recompute_all_generations(&conn, &settings.generations) {
            if updated > 0 {
                emit_library_updated(&app);
            }
        }
    }
    Ok(())
}

#[tauri::command]
pub fn patch_app_settings(
    app: AppHandle,
    patch: serde_json::Value,
) -> Result<AppSettings, String> {
    let conn = open_default_db()?;
    let prev = db::get_app_settings(&conn).ok();
    let mut updated = db::patch_app_settings(&conn, &patch)?;
    populate_credential_flags(&mut updated);
    crate::set_cached_close_to_tray(updated.close_to_tray);

    let generations_changed = prev
        .as_ref()
        .map(|p| p.generations != updated.generations)
        .unwrap_or(false);
    if generations_changed {
        if let Ok(count) = db::recompute_all_generations(&conn, &updated.generations) {
            if count > 0 {
                emit_library_updated(&app);
            }
        }
    }

    let autostart_changed = patch
        .as_object()
        .map(|o| o.contains_key("start_with_windows") || o.contains_key("start_minimized"))
        .unwrap_or(false)
        || prev
            .as_ref()
            .map(|p| {
                p.start_with_windows != updated.start_with_windows
                    || p.start_minimized != updated.start_minimized
            })
            .unwrap_or(false);
    if autostart_changed {
        apply_windows_autostart(updated.start_with_windows, updated.start_minimized)?;
    }

    Ok(updated)
}

#[tauri::command]
pub fn recompute_generations() -> Result<usize, String> {
    let conn = open_default_db()?;
    let settings = db::get_app_settings(&conn)?;
    db::recompute_all_generations(&conn, &settings.generations)
}

fn canonicalize_or_ancestor(path: &Path) -> Result<PathBuf, String> {
    let mut current = path.to_path_buf();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    while !current.exists() {
        let Some(name) = current.file_name() else {
            return Err(format!("Cannot resolve path {}", path.display()));
        };
        tail.push(name.to_os_string());
        if !current.pop() {
            return Err(format!("Cannot resolve path {}", path.display()));
        }
    }
    let mut resolved = current
        .canonicalize()
        .map_err(|e| format!("Failed to canonicalize {}: {e}", current.display()))?;
    for part in tail.into_iter().rev() {
        resolved.push(part);
    }
    Ok(resolved)
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    let src_canon = src
        .canonicalize()
        .map_err(|e| format!("Failed to canonicalize source directory {}: {e}", src.display()))?;
    let dst_canon = canonicalize_or_ancestor(dst)?;
    if dst_canon == src_canon || dst_canon.starts_with(&src_canon) || src_canon.starts_with(&dst_canon) {
        return Err(format!(
            "Refusing to copy between overlapping directories: {} -> {}",
            src.display(),
            dst.display()
        ));
    }
    copy_dir_recursive_inner(&src_canon, &dst_canon)
}

fn copy_dir_recursive_inner(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst)
        .map_err(|e| format!("Failed to create directory {}: {e}", dst.display()))?;
    for entry in std::fs::read_dir(src)
        .map_err(|e| format!("Failed to read directory {}: {e}", src.display()))?
    {
        let entry = entry.map_err(|e| format!("Failed to read directory entry: {e}"))?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        let file_type = entry
            .file_type()
            .map_err(|e| format!("Failed to inspect {}: {e}", from.display()))?;
        if file_type.is_dir() {
            copy_dir_recursive_inner(&from, &to)?;
        } else if file_type.is_file() {
            std::fs::copy(&from, &to).map_err(|e| {
                format!(
                    "Failed to copy {} to {}: {e}",
                    from.display(),
                    to.display()
                )
            })?;
        }
    }
    Ok(())
}

fn sibling_artwork_dir(backup_path: &Path) -> Option<PathBuf> {
    let stem = backup_path.file_stem()?.to_string_lossy();
    if stem.is_empty() {
        return None;
    }
    let parent = backup_path.parent().unwrap_or_else(|| Path::new("."));
    Some(parent.join(format!("{stem}_artwork")))
}

#[tauri::command]
pub async fn backup_library(
    dest_path: String,
    include_artwork: bool,
) -> Result<BackupResult, String> {
    let _job = JobGuard::try_acquire()?;
    let dest_for_return = dest_path.clone();
    tokio::task::spawn_blocking(move || -> Result<BackupResult, String> {
        let src = db_path();
        if !src.exists() {
            let _ = open_default_db()?;
        }
        let dest = PathBuf::from(&dest_path);
        let size_bytes = db::backup_database(&src, &dest)?;
        let mut included_artwork = false;
        if include_artwork {
            let art_src = artwork::artwork_cache_dir();
            if art_src.exists() && art_src.is_dir() {
                if let Some(art_dest) = sibling_artwork_dir(&dest) {
                    copy_dir_recursive(&art_src, &art_dest)?;
                    included_artwork = true;
                }
            }
        }
        Ok(BackupResult {
            backup_path: dest_for_return,
            included_artwork,
            size_bytes,
        })
    })
    .await
    .map_err(|e| format!("Failed to join backup task: {e}"))?
}

#[tauri::command]
pub async fn restore_library(app: AppHandle, src_path: String) -> Result<u64, String> {
    let _job = JobGuard::try_acquire()?;
    SYNC_CANCEL.store(false, Ordering::SeqCst);

    // Bump DB_EPOCH BEFORE swapping the live database so in-flight watchers exit cleanly mid-swap.
    DB_EPOCH.fetch_add(1, Ordering::SeqCst);

    let (size_bytes, artwork_warning) =
        tokio::task::spawn_blocking(move || -> Result<(u64, Option<String>), String> {
            let src = Path::new(&src_path);
            let size_bytes = db::restore_database(src, &db_path())?;
            let mut art_warning: Option<String> = None;
            if let Some(art_src) = sibling_artwork_dir(src) {
                if art_src.exists() && art_src.is_dir() {
                    let art_dest = artwork::artwork_cache_dir();
                    if let Err(e) = copy_dir_recursive(&art_src, &art_dest) {
                        eprintln!("[arcus] Artwork copy failed after DB restore: {e}");
                        art_warning = Some(e);
                    }
                }
            }
            Ok((size_bytes, art_warning))
        })
        .await
        .map_err(|e| format!("Failed to join restore task: {e}"))??;

    for (label, win) in app.webview_windows() {
        if label.starts_with("store-login-") {
            let _ = win.close();
        }
    }

    if let Ok(conn) = open_default_db() {
        let _ = db::reset_stale_sync_states(&conn);
        if let Ok(settings) = db::get_app_settings(&conn) {
            crate::set_cached_close_to_tray(settings.close_to_tray);
            let _ = apply_windows_autostart(settings.start_with_windows, settings.start_minimized);
        }
        let _ = crate::jump_list::update_jump_list(&conn);
    }
    crate::rebuild_tray_menu(&app);
    emit_library_updated(&app);
    if let Some(warn) = artwork_warning {
        return Err(format!(
            "Database restored, but artwork copy failed: {warn}"
        ));
    }
    Ok(size_bytes)
}

#[tauri::command]
pub fn list_auto_backups() -> Result<Vec<AutoBackupEntry>, String> {
    db::list_auto_backups(&auto_backups_dir())
}

#[tauri::command]
pub async fn run_auto_backup_now() -> Result<Option<AutoBackupEntry>, String> {
    let _job = JobGuard::try_acquire()?;
    tokio::task::spawn_blocking(|| -> Result<Option<AutoBackupEntry>, String> {
        let src = db_path();
        if !src.exists() {
            let _ = open_default_db()?;
        }
        db::run_daily_auto_backup(&src, &auto_backups_dir(), 5, true)
    })
    .await
    .map_err(|e| format!("Failed to join auto-backup task: {e}"))?
}

// ---------------------------------------------------------------------------
// App Auto-Updater
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn check_app_update() -> Result<AppUpdateInfo, String> {
    updater::check_app_update(env!("CARGO_PKG_VERSION")).await
}

#[tauri::command]
pub async fn install_app_update(app: AppHandle, download_url: String) -> Result<(), String> {
    updater::download_and_launch_update(&download_url).await?;
    let flush_app = app.clone();
    let _ = tokio::task::spawn_blocking(move || {
        emit_flush_and_wait(&flush_app);
    })
    .await;
    request_shutdown_cleanup(&app);
    app.exit(0);
    Ok(())
}
