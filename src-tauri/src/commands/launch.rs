//! Game launching, install/uninstall watchers, store reconciliation, and folder scanning commands.

use super::{
    current_db_epoch, emit_library_updated, has_active_source_watcher, is_job_in_flight,
    is_watcher_current, open_default_db, register_watcher, remove_watcher, schedule_shell_refresh,
    try_register_watcher, ACTIVE_LAUNCHED_GAMES,
};
use crate::artwork;
use crate::db;
use crate::launchers;
use crate::metadata;
use crate::models::{DiscoveredGame, GameSource, MissingFileEntry};
use crate::smart_match;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Manager};

pub fn launch_game_from_ipc(app: &AppHandle, game_id: &str) {
    let _ = launch_game(app.clone(), game_id.to_string(), None);
}

#[tauri::command]
pub fn launch_game(
    app: AppHandle,
    game_id: String,
    source_id: Option<String>,
) -> Result<Option<u32>, String> {
    let conn = open_default_db()?;
    let source = if let Some(sid) = source_id {
        let src = db::get_game_source(&conn, &sid)?
            .ok_or_else(|| "Selected game source not found".to_string())?;
        if src.game_id != game_id {
            return Err("Selected source does not belong to this game".to_string());
        }
        src
    } else {
        db::list_sources_for_game(&conn, &game_id)?
            .into_iter()
            .next()
            .ok_or_else(|| "No launch source found for this game".to_string())?
    };

    let emulator = if let Some(ref emu_id) = source.emulator_id {
        db::get_emulator(&conn, emu_id)?
    } else {
        None
    };

    let settings = db::get_app_settings(&conn).ok().unwrap_or_default();
    let launch_opts = launchers::LaunchOptions {
        gog_launch_via_galaxy: settings.gog_launch_via_galaxy,
        skip_game_launchers: settings.skip_game_launchers,
    };

    let pid = launchers::launch_source(&source, emulator.as_ref(), &launch_opts)?;

    let _ = db::record_game_launched(&conn, &game_id);
    emit_library_updated(&app);
    schedule_shell_refresh(app.clone());

    let was_maximized = app
        .get_webview_window("main")
        .and_then(|w| w.is_maximized().ok())
        .unwrap_or(true);

    if let Some(win) = app.get_webview_window("main") {
        match settings.on_game_launch.as_str() {
            "minimize" => {
                let _ = win.minimize();
            }
            "minimize_to_tray" => {
                let _ = win.hide();
            }
            _ => {}
        }
    }

    if settings.restore_after_game_exit && settings.on_game_launch != "stay_open" {
        let watcher_key = format!("exit:{}", source.id);
        if let Some(token) = try_register_watcher(watcher_key.clone()) {
            let app_handle = app.clone();
            let launcher_type = source.launcher_type.clone();
            let ext_app_id = source.external_app_id.clone();
            let install_dir = source.install_dir.clone();
            let start_epoch = current_db_epoch();
            ACTIVE_LAUNCHED_GAMES.fetch_add(1, Ordering::SeqCst);
            std::thread::spawn(move || {
                struct WatcherGuard {
                    key: String,
                    token: u64,
                    decrement_active: bool,
                }
                impl Drop for WatcherGuard {
                    fn drop(&mut self) {
                        remove_watcher(&self.key, self.token);
                        if self.decrement_active {
                            ACTIVE_LAUNCHED_GAMES.fetch_sub(1, Ordering::SeqCst);
                        }
                    }
                }
                let mut guard = WatcherGuard {
                    key: watcher_key,
                    token,
                    decrement_active: true,
                };

                let exited = launchers::process_monitor::wait_for_game_exit(
                    &launcher_type,
                    pid,
                    ext_app_id.as_deref(),
                    install_dir.as_deref(),
                );
                let prev_active = ACTIVE_LAUNCHED_GAMES.fetch_sub(1, Ordering::SeqCst);
                guard.decrement_active = false;
                if !exited
                    || prev_active != 1
                    || current_db_epoch() != start_epoch
                    || launchers::process_monitor::is_shutdown_requested()
                {
                    return;
                }

                let still_enabled = open_default_db()
                    .and_then(|c| db::get_app_settings(&c))
                    .map(|s| s.restore_after_game_exit)
                    .unwrap_or(false);
                if !still_enabled {
                    return;
                }

                if let Some(win) = app_handle.get_webview_window("main") {
                    let is_min = win.is_minimized().unwrap_or(false);
                    let is_vis = win.is_visible().unwrap_or(true);
                    if is_min || !is_vis {
                        let _ = win.unminimize();
                        let _ = win.show();
                        if was_maximized {
                            let _ = win.maximize();
                        }
                        let _ = win.set_focus();
                    }
                }
            });
        }
    }

    Ok(pid)
}

fn is_watchable_store(launcher_type: &str) -> bool {
    matches!(
        launcher_type,
        "gog" | "steam" | "epic" | "xbox" | "ea" | "ubisoft"
    )
}

fn check_store_installed_game(launcher_type: &str, ext_id: &str) -> Option<DiscoveredGame> {
    match launcher_type {
        "gog" => launchers::gog::check_installed_game(ext_id),
        "steam" => launchers::steam::check_installed_game(ext_id),
        "epic" => launchers::epic::check_installed_game(ext_id),
        "xbox" => launchers::xbox::check_installed_game(ext_id),
        "ea" => launchers::ea::check_installed_game(ext_id),
        "ubisoft" => launchers::ubisoft::check_installed_game(ext_id),
        _ => None,
    }
}

fn reconcile_lookup_key(launcher_type: &str, ext_id: &str) -> (String, String) {
    let key_id = if launcher_type == "xbox" {
        ext_id.to_ascii_lowercase()
    } else {
        ext_id.to_string()
    };
    (launcher_type.to_string(), key_id)
}

struct InstallStateWatcherGuard {
    key: String,
    token: u64,
}

impl Drop for InstallStateWatcherGuard {
    fn drop(&mut self) {
        remove_watcher(&self.key, self.token);
    }
}

fn source_still_exists(source_id: &str) -> bool {
    open_default_db()
        .and_then(|conn| db::get_game_source(&conn, source_id))
        .map(|opt| opt.is_some())
        .unwrap_or(true)
}

#[tauri::command]
pub fn install_game(
    app: AppHandle,
    game_id: String,
    source_id: Option<String>,
) -> Result<(), String> {
    let conn = open_default_db()?;
    let source = if let Some(sid) = source_id {
        let src = db::get_game_source(&conn, &sid)?
            .ok_or_else(|| "Selected game source not found".to_string())?;
        if src.game_id != game_id {
            return Err("Selected source does not belong to this game".to_string());
        }
        src
    } else {
        let sources = db::list_sources_for_game(&conn, &game_id)?;
        sources
            .iter()
            .find(|s| !s.is_installed && is_watchable_store(&s.launcher_type))
            .or_else(|| sources.iter().find(|s| !s.is_installed))
            .or_else(|| sources.iter().find(|s| s.is_default))
            .or_else(|| sources.first())
            .cloned()
            .ok_or_else(|| "No source found for this game".to_string())?
    };

    launchers::install_source(&source)?;

    if is_watchable_store(&source.launcher_type) {
        if let Some(ext_id) = source
            .external_app_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let key = format!("install_state:{}", source.id);
            let token = register_watcher(key.clone());
            let src_id = source.id.clone();
            let launcher_type = source.launcher_type.clone();
            let ext_id = ext_id.to_string();
            let app_handle = app.clone();
            let start_epoch = current_db_epoch();
            let (poll_secs, max_iters) = if launcher_type == "xbox" {
                (8u64, 900usize)
            } else {
                (3u64, 2400usize)
            };
            tauri::async_runtime::spawn(async move {
                let _guard = InstallStateWatcherGuard {
                    key: key.clone(),
                    token,
                };
                for _ in 0..max_iters {
                    tokio::time::sleep(std::time::Duration::from_secs(poll_secs)).await;
                    if !is_watcher_current(&key, token)
                        || current_db_epoch() != start_epoch
                        || launchers::process_monitor::is_shutdown_requested()
                    {
                        break;
                    }
                    if !source_still_exists(&src_id) {
                        break;
                    }
                    let lt = launcher_type.clone();
                    let eid = ext_id.clone();
                    let found = tokio::task::spawn_blocking(move || {
                        check_store_installed_game(&lt, &eid)
                    })
                    .await
                    .ok()
                    .flatten();

                    if !is_watcher_current(&key, token)
                        || current_db_epoch() != start_epoch
                        || launchers::process_monitor::is_shutdown_requested()
                    {
                        break;
                    }

                    if let Some(found) = found {
                        if let Ok(conn) = open_default_db() {
                            if let Ok(true) = db::update_source_install_state(
                                &conn,
                                &src_id,
                                true,
                                found.install_dir.as_deref(),
                                found.executable_path.as_deref(),
                                found.launch_args.as_deref(),
                            ) {
                                emit_library_updated(&app_handle);
                            }
                        }
                        break;
                    }
                }
            });
        }
    }

    Ok(())
}

#[tauri::command]
pub fn uninstall_game(
    app: AppHandle,
    game_id: String,
    source_id: Option<String>,
) -> Result<(), String> {
    let conn = open_default_db()?;
    let source = if let Some(sid) = source_id {
        let src = db::get_game_source(&conn, &sid)?
            .ok_or_else(|| "Selected game source not found".to_string())?;
        if src.game_id != game_id {
            return Err("Selected source does not belong to this game".to_string());
        }
        src
    } else {
        let sources = db::list_sources_for_game(&conn, &game_id)?;
        let is_store = |s: &GameSource| {
            s.is_installed && s.launcher_type != "emulator" && s.launcher_type != "custom"
        };
        sources
            .iter()
            .find(|s| s.is_default && is_store(s))
            .or_else(|| sources.iter().find(|s| is_store(s)))
            .or_else(|| sources.iter().find(|s| s.is_default))
            .or_else(|| sources.first())
            .cloned()
            .ok_or_else(|| "No source found for this game".to_string())?
    };

    launchers::uninstall_source(&source)?;

    if is_watchable_store(&source.launcher_type) {
        if let Some(ext_id) = source
            .external_app_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let key = format!("install_state:{}", source.id);
            let token = register_watcher(key.clone());
            let src_id = source.id.clone();
            let launcher_type = source.launcher_type.clone();
            let ext_id = ext_id.to_string();
            let app_handle = app.clone();
            let start_epoch = current_db_epoch();
            let (poll_secs, max_iters) = if launcher_type == "xbox" {
                (8u64, 112usize)
            } else {
                (3u64, 300usize)
            };
            tauri::async_runtime::spawn(async move {
                let _guard = InstallStateWatcherGuard {
                    key: key.clone(),
                    token,
                };
                let mut consecutive_missing = 0u8;
                for _ in 0..max_iters {
                    tokio::time::sleep(std::time::Duration::from_secs(poll_secs)).await;
                    if !is_watcher_current(&key, token)
                        || current_db_epoch() != start_epoch
                        || launchers::process_monitor::is_shutdown_requested()
                    {
                        break;
                    }
                    if !source_still_exists(&src_id) {
                        break;
                    }
                    let lt = launcher_type.clone();
                    let eid = ext_id.clone();
                    let checked = tokio::task::spawn_blocking(move || {
                        if lt == "xbox" {
                            launchers::xbox::check_installed_game_checked(&eid)
                        } else if is_watchable_store(&lt) {
                            Ok(check_store_installed_game(&lt, &eid))
                        } else {
                            Err("Unwatchable store".to_string())
                        }
                    })
                    .await;

                    if !is_watcher_current(&key, token)
                        || current_db_epoch() != start_epoch
                        || launchers::process_monitor::is_shutdown_requested()
                    {
                        break;
                    }

                    match checked {
                        Ok(Ok(None)) => {
                            consecutive_missing = consecutive_missing.saturating_add(1);
                            if consecutive_missing >= 2 {
                                if let Ok(conn) = open_default_db() {
                                    if let Ok(true) = db::update_source_install_state(
                                        &conn, &src_id, false, None, None, None,
                                    ) {
                                        emit_library_updated(&app_handle);
                                    }
                                }
                                break;
                            }
                        }
                        _ => {
                            consecutive_missing = 0;
                        }
                    }
                }
            });
        }
    }

    Ok(())
}

#[tauri::command]
pub async fn reconcile_store_installs(app: AppHandle) -> Result<usize, String> {
    if is_job_in_flight() {
        return Ok(0);
    }

    let changed = tokio::task::spawn_blocking(|| -> Result<usize, String> {
        if is_job_in_flight() {
            return Ok(0);
        }
        let conn = open_default_db()?;
        let sources = db::list_all_sources(&conn)?;

        let present_stores: HashSet<String> = sources
            .iter()
            .filter(|s| is_watchable_store(&s.launcher_type) && !has_active_source_watcher(&s.id))
            .map(|s| s.launcher_type.clone())
            .collect();

        let mut installed_map = HashMap::new();
        let mut xbox_scan_failed = false;
        for store in &present_stores {
            let scanned = match store.as_str() {
                "gog" => launchers::gog::scan_installed_local(),
                "steam" => launchers::steam::scan_installed_local(),
                "epic" => launchers::epic::scan_installed_local(),
                "xbox" => match launchers::xbox::scan_installed_local_checked() {
                    Ok(items) => items,
                    Err(e) => {
                        eprintln!("[arcus] Skipping Xbox install reconciliation: {e}");
                        xbox_scan_failed = true;
                        Vec::new()
                    }
                },
                "ea" => launchers::ea::scan_installed_local(),
                "ubisoft" => launchers::ubisoft::scan_installed_local(),
                _ => Vec::new(),
            };
            for item in scanned {
                if let Some(ext_id) = item
                    .external_app_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    installed_map.insert(reconcile_lookup_key(&item.launcher_type, ext_id), item);
                }
            }
        }

        let mut changed = 0usize;

        for src in sources {
            if !is_watchable_store(&src.launcher_type) || has_active_source_watcher(&src.id) {
                continue;
            }
            let Some(ext_id) = src
                .external_app_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };

            if let Some(found) = installed_map.get(&reconcile_lookup_key(&src.launcher_type, ext_id))
            {
                if !src.is_installed
                    || found.install_dir != src.install_dir
                    || found.executable_path != src.executable_path
                {
                    if db::update_source_install_state(
                        &conn,
                        &src.id,
                        true,
                        found.install_dir.as_deref(),
                        found.executable_path.as_deref(),
                        found.launch_args.as_deref(),
                    )
                    .unwrap_or(false)
                    {
                        changed += 1;
                    }
                }
            } else if src.is_installed && !(src.launcher_type == "xbox" && xbox_scan_failed) {
                if db::update_source_install_state(&conn, &src.id, false, None, None, None)
                    .unwrap_or(false)
                {
                    changed += 1;
                }
            }
        }

        Ok(changed)
    })
    .await
    .map_err(|e| format!("Failed to join reconcile task: {e}"))??;

    if changed > 0 {
        emit_library_updated(&app);
    }

    Ok(changed)
}

#[tauri::command]
pub fn open_install_folder(path: String) -> Result<(), String> {
    let target = Path::new(&path);
    if !target.exists() {
        return Err(format!("Install folder does not exist: {}", path));
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let clean_path = artwork::normalize_windows_shell_path(&target.to_string_lossy());
        if clean_path.contains('"') || clean_path.chars().any(|c| c.is_control()) {
            return Err("Invalid characters in install path".to_string());
        }
        let clean_target = Path::new(&clean_path);
        if target.is_file() {
            std::process::Command::new("explorer.exe")
                .raw_arg(format!("/select,\"{}\"", clean_path))
                .spawn()
                .map_err(|e| format!("Failed to open Explorer: {}", e))?;
        } else {
            std::process::Command::new("explorer.exe")
                .arg(clean_target)
                .spawn()
                .map_err(|e| format!("Failed to open Explorer: {}", e))?;
        }
        return Ok(());
    }

    #[cfg(target_os = "macos")]
    {
        let open_target = if target.is_file() {
            target.parent().unwrap_or(target)
        } else {
            target
        };
        std::process::Command::new("open")
            .arg(open_target)
            .spawn()
            .map_err(|e| format!("Failed to open Finder: {}", e))?;
        return Ok(());
    }

    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        let open_target = if target.is_file() {
            target.parent().unwrap_or(target)
        } else {
            target
        };
        std::process::Command::new("xdg-open")
            .arg(open_target)
            .spawn()
            .map_err(|e| format!("Failed to open folder: {}", e))?;
        Ok(())
    }
}

fn open_external_url(url: &str) -> Result<(), String> {
    crate::launchers::open_uri(url)
}

#[tauri::command]
pub async fn open_pcgamingwiki(
    title: String,
    release_year: Option<i32>,
    steam_app_id: Option<String>,
    gog_product_id: Option<String>,
) -> Result<Option<String>, String> {
    let resolved_year = release_year.or_else(|| smart_match::extract_paren_year(&title));
    let resolved = metadata::resolve_pcgamingwiki_url_with_year(
        &title,
        resolved_year,
        steam_app_id.as_deref(),
        gog_product_id.as_deref(),
        false,
    )
    .await?;

    if let Some(url) = resolved {
        if !url.starts_with("https://www.pcgamingwiki.com/wiki/") {
            return Err("Refusing to open unexpected non-PCGamingWiki URL".to_string());
        }
        open_external_url(&url)?;
        Ok(Some(url))
    } else {
        Ok(None)
    }
}

#[tauri::command]
pub async fn parse_shortcuts(
    paths: Vec<String>,
) -> Result<Vec<launchers::ParsedShortcutItem>, String> {
    tokio::task::spawn_blocking(move || launchers::parse_shortcut_files(&paths))
        .await
        .map_err(|e| format!("Failed to join shortcut parse task: {e}"))
}

#[tauri::command]
pub async fn scan_custom_games_folder(
    folder_path: String,
) -> Result<Vec<launchers::ParsedShortcutItem>, String> {
    tokio::task::spawn_blocking(move || -> Result<Vec<launchers::ParsedShortcutItem>, String> {
        let conn = open_default_db()?;
        let mut stmt = conn
            .prepare("SELECT rom_path, executable_path FROM game_sources")
            .map_err(|e| format!("Failed to query existing game sources: {e}"))?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, Option<String>>(1)?,
                ))
            })
            .map_err(|e| format!("Failed to read existing game source paths: {e}"))?;

        let mut existing = Vec::new();
        for row in rows {
            let (rom_path, exe_path) =
                row.map_err(|e| format!("Failed to decode game source path row: {e}"))?;
            if let Some(p) = rom_path.filter(|s| !s.trim().is_empty()) {
                existing.push(p);
            }
            if let Some(p) = exe_path.filter(|s| !s.trim().is_empty()) {
                existing.push(p);
            }
        }

        launchers::scan_custom_games_folder(Path::new(&folder_path), &existing)
    })
    .await
    .map_err(|e| format!("Failed to join custom folder scan task: {e}"))?
}

#[tauri::command]
pub async fn check_missing_files() -> Result<Vec<MissingFileEntry>, String> {
    tokio::task::spawn_blocking(|| -> Result<Vec<MissingFileEntry>, String> {
        let conn = open_default_db()?;
        db::list_missing_file_sources(&conn)
    })
    .await
    .map_err(|e| format!("Failed to join missing files check task: {e}"))?
}

