//! Tauri v2 IPC Command Handlers for Arcus v0.4.0.

use crate::artwork;
use crate::credentials;
use crate::db;
use crate::launchers;
use crate::metadata;
use crate::models::{
    compute_game_generation, default_source_metadata_routes, normalize_controller_support,
    AppSettings, AppUpdateInfo, ArtworkCandidates, ArtworkPaths, AutoBackupEntry, BackupResult,
    BannerManifest, BannerUpdateStatus, BlacklistGameEntry, BlacklistedItem,
    BulkSelectedMetadataRequest, BulkUpdateGamesRequest, Category, CreateManualGameRequest,
    DetectedEmulator, DiscoveredGame, Emulator, EmulatorUpdateInfo, FetchedMetadata, Game,
    GameSource, GenerationRule, LibraryPayload, MetadataSearchResult, MissingFileEntry,
    RetroArchCoreInfo, Series, SourceMetadataRoute, StoreConnectionSettings, StoreSyncStatus,
    SyncStatus,
};
use crate::smart_match;
use crate::updater;
use chrono::Utc;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, OnceLock};
use tauri::{AppHandle, Emitter, Manager};

const PLAYNITE_EMULATORS_RAW_BASE: &str =
    "https://raw.githubusercontent.com/JosefNemec/Playnite/master/source/Playnite/Emulation/Emulators";

static SYNC_CANCEL: AtomicBool = AtomicBool::new(false);
static JOB_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static ACTIVE_INSTALL_WATCHERS: OnceLock<std::sync::Mutex<HashSet<String>>> = OnceLock::new();

struct JobGuard;

impl JobGuard {
    fn try_acquire() -> Result<Self, String> {
        if JOB_IN_FLIGHT
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            Ok(Self)
        } else {
            Err("Another sync or metadata job is already running".to_string())
        }
    }
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        JOB_IN_FLIGHT.store(false, Ordering::SeqCst);
    }
}

fn try_register_watcher(key: String) -> bool {
    let set = ACTIVE_INSTALL_WATCHERS.get_or_init(|| std::sync::Mutex::new(HashSet::new()));
    set.lock().map(|mut g| g.insert(key)).unwrap_or(false)
}

fn remove_watcher(key: &str) {
    if let Some(set) = ACTIVE_INSTALL_WATCHERS.get() {
        if let Ok(mut g) = set.lock() {
            g.remove(key);
        }
    }
}

fn emit_sync_progress(app: &AppHandle, status: &StoreSyncStatus) {
    let _ = app.emit("sync-progress", status);
}

fn emit_library_updated(app: &AppHandle) {
    let _ = app.emit("library-updated", ());
}

pub fn request_shutdown_cleanup(app: &AppHandle) {
    SYNC_CANCEL.store(true, Ordering::SeqCst);
    for (label, win) in app.webview_windows() {
        if label.starts_with("store-login-") {
            let _ = win.close();
        }
    }
    if let Ok(conn) = open_default_db() {
        let _ = db::reset_stale_sync_states(&conn);
    }
}

fn resolve_route_for_launcher(
    routes: &HashMap<String, SourceMetadataRoute>,
    launcher_type: &str,
) -> SourceMetadataRoute {
    let key = launcher_type.trim().to_ascii_lowercase();
    if let Some(route) = routes.get(&key) {
        return route.clone();
    }
    let defaults = default_source_metadata_routes();
    defaults
        .get(&key)
        .or_else(|| defaults.get("custom"))
        .cloned()
        .unwrap_or(SourceMetadataRoute {
            primary: "steam".to_string(),
            fallback: Some("launchbox".to_string()),
            artwork: "same".to_string(),
            cover_artwork: None,
            hero_artwork: None,
            logo_artwork: Some("steamgriddb".to_string()),
        })
}

fn db_path() -> PathBuf {
    db::default_db_path()
}

pub fn auto_backups_dir() -> PathBuf {
    db::default_db_path()
        .parent()
        .map(|p| p.join("auto-backups"))
        .unwrap_or_else(|| db::app_data_dir().join("auto-backups"))
}

fn open_default_db() -> Result<rusqlite::Connection, String> {
    db::open_db(&db_path())
}

fn cached_emulators_path() -> PathBuf {
    db::app_data_dir().join("emulators.json")
}

fn resolve_resource_path(app: &AppHandle, rel: &str) -> PathBuf {
    if let Ok(dir) = app.path().resource_dir() {
        let candidate = dir.join(rel);
        if candidate.exists() {
            let cleaned = artwork::normalize_asset_path(&candidate.to_string_lossy());
            return PathBuf::from(cleaned);
        }
    }
    // Dev fallback relative to CARGO_MANIFEST_DIR
    PathBuf::from(artwork::normalize_asset_path(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(rel)
            .to_string_lossy(),
    ))
}

fn read_emulator_definitions_json(app: &AppHandle) -> Result<String, String> {
    let cached = cached_emulators_path();
    if cached.exists() {
        if let Ok(raw) = std::fs::read_to_string(&cached) {
            if !raw.trim().is_empty() {
                return Ok(raw);
            }
        }
    }
    let bundled = resolve_resource_path(app, "resources/emulators.json");
    std::fs::read_to_string(&bundled)
        .map_err(|e| format!("Failed to read emulators.json ({}): {}", bundled.display(), e))
}

fn apply_franchise_and_collection(
    conn: &rusqlite::Connection,
    game: &mut Game,
    franchise_name: Option<&str>,
) -> Result<(), String> {
    if !game.is_franchise_locked {
        if let Some(trimmed) = franchise_name.map(str::trim).filter(|s| !s.is_empty()) {
            game.franchise = Some(trimmed.to_string());
        }
    }
    db::update_game(conn, game)?;
    if !game.is_series_manual_override {
        if let Some(f) = game
            .franchise
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if let Ok(Some(sid)) = db::assign_game_to_franchise_collection(conn, &game.id, f) {
                game.series_id = Some(sid);
            }
        }
    }
    Ok(())
}

fn persist_and_emit_sync_status(app: &AppHandle, status: &StoreSyncStatus) {
    if let Ok(conn) = open_default_db() {
        let _ = db::save_store_sync_status(&conn, status);
    }
    emit_sync_progress(app, status);
}

#[tauri::command]
pub fn health_check() -> &'static str {
    "ok"
}

// ---------------------------------------------------------------------------
// Native File & Folder Dialogs (rfd)
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn pick_file(title: String, extensions: Vec<String>) -> Result<Option<String>, String> {
    tokio::task::spawn_blocking(move || {
        let mut dialog = rfd::FileDialog::new().set_title(&title);
        if !extensions.is_empty() {
            let ext_refs: Vec<&str> = extensions
                .iter()
                .map(|e| e.trim_start_matches('.'))
                .filter(|e| !e.is_empty())
                .collect();
            if !ext_refs.is_empty() {
                dialog = dialog.add_filter("Supported Files", &ext_refs);
            }
        }
        dialog.pick_file().map(|p| p.to_string_lossy().to_string())
    })
    .await
    .map_err(|e| format!("Failed to join file dialog task: {e}"))
}

#[tauri::command]
pub async fn pick_files(title: String, extensions: Vec<String>) -> Result<Vec<String>, String> {
    tokio::task::spawn_blocking(move || {
        let mut dialog = rfd::FileDialog::new().set_title(&title);
        if !extensions.is_empty() {
            let ext_refs: Vec<&str> = extensions
                .iter()
                .map(|e| e.trim_start_matches('.'))
                .filter(|e| !e.is_empty())
                .collect();
            if !ext_refs.is_empty() {
                dialog = dialog.add_filter("Supported Files", &ext_refs);
            }
        }
        dialog
            .pick_files()
            .unwrap_or_default()
            .into_iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect()
    })
    .await
    .map_err(|e| format!("Failed to join files dialog task: {e}"))
}

#[tauri::command]
pub async fn pick_folder(title: String) -> Result<Option<String>, String> {
    tokio::task::spawn_blocking(move || {
        rfd::FileDialog::new()
            .set_title(&title)
            .pick_folder()
            .map(|p| p.to_string_lossy().to_string())
    })
    .await
    .map_err(|e| format!("Failed to join folder dialog task: {e}"))
}

// ---------------------------------------------------------------------------
// Library & Search (Single-IPC instant startup load)
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn load_library(app: AppHandle) -> Result<LibraryPayload, String> {
    let conn = open_default_db()?;
    let mut payload = db::load_library_payload(&conn)?;
    payload.settings.has_igdb_credentials =
        credentials::has_secret("igdb_client_id") && credentials::has_secret("igdb_client_secret");
    payload.settings.has_steamgriddb_key = credentials::has_secret("steamgriddb_api_key");

    let manifest_path = resolve_resource_path(&app, "resources/banners/manifest.json");
    payload.banner_summary = artwork::load_banner_summary(&manifest_path);
    Ok(payload)
}

#[tauri::command]
pub fn search_games(query: String) -> Result<Vec<Game>, String> {
    let conn = open_default_db()?;
    db::search_games_fts(&conn, &query)
}

// ---------------------------------------------------------------------------
// Games CRUD, Free Movement & Bulk Edit
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn get_game(game_id: String) -> Result<Option<Game>, String> {
    let conn = open_default_db()?;
    db::get_game(&conn, &game_id)
}

#[tauri::command]
pub fn create_manual_game(request: CreateManualGameRequest) -> Result<Game, String> {
    let conn = open_default_db()?;
    db::create_manual_game(&conn, &request)
}

#[tauri::command]
pub fn update_game(game: Game) -> Result<(), String> {
    let conn = open_default_db()?;
    db::update_game(&conn, &game)?;
    if !game.is_series_manual_override {
        if let Some(f) = game
            .franchise
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let _ = db::assign_game_to_franchise_collection(&conn, &game.id, f);
        }
    }
    Ok(())
}

#[tauri::command]
pub fn bulk_update_games(request: BulkUpdateGamesRequest) -> Result<(), String> {
    let conn = open_default_db()?;
    db::bulk_update_games(&conn, &request)?;
    if request.series_id.is_none() {
        if let Some(Some(ref f)) = request.franchise {
            let trimmed = f.trim();
            if !trimmed.is_empty() {
                for gid in &request.game_ids {
                    if let Ok(Some(g)) = db::get_game(&conn, gid) {
                        if !g.is_series_manual_override {
                            let _ = db::assign_game_to_franchise_collection(&conn, gid, trimmed);
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

/// Safe removal: deletes the DB entry ONLY and never touches files on disk.
#[tauri::command]
pub fn remove_game(game_id: String) -> Result<(), String> {
    let conn = open_default_db()?;
    db::delete_game_from_db(&conn, &game_id)
}

/// Safe batch removal: deletes multiple DB entries in a single transaction.
#[tauri::command]
pub fn remove_games_batch(game_ids: Vec<String>) -> Result<(), String> {
    let conn = open_default_db()?;
    db::delete_games_batch(&conn, &game_ids)
}

#[tauri::command]
pub fn move_game_to_series(
    game_id: String,
    series_id: Option<String>,
    position: Option<i32>,
    lock_manual_override: Option<bool>,
) -> Result<(), String> {
    let conn = open_default_db()?;
    db::move_game_to_series(
        &conn,
        &game_id,
        series_id.as_deref(),
        position,
        lock_manual_override.unwrap_or(true),
    )
}

#[tauri::command]
pub fn move_games_to_series_batch(
    game_ids: Vec<String>,
    series_id: Option<String>,
    lock_manual_override: Option<bool>,
) -> Result<(), String> {
    let conn = open_default_db()?;
    db::move_games_to_series_batch(
        &conn,
        &game_ids,
        series_id.as_deref(),
        lock_manual_override.unwrap_or(true),
    )
}

#[tauri::command]
pub fn reorder_games_in_series(ordered_game_ids: Vec<String>) -> Result<(), String> {
    let conn = open_default_db()?;
    db::reorder_games_in_series(&conn, &ordered_game_ids)
}

#[tauri::command]
pub fn reorder_sub_series(ordered_series_ids: Vec<String>) -> Result<(), String> {
    let conn = open_default_db()?;
    db::reorder_sub_series(&conn, &ordered_series_ids)
}

#[tauri::command]
pub fn set_games_hidden(game_ids: Vec<String>, is_hidden: bool) -> Result<(), String> {
    let conn = open_default_db()?;
    db::set_games_hidden(&conn, &game_ids, is_hidden)
}

#[tauri::command]
pub fn set_games_completion_status(game_ids: Vec<String>, status: String) -> Result<(), String> {
    let conn = open_default_db()?;
    db::set_games_completion_status(&conn, &game_ids, &status)
}

// ---------------------------------------------------------------------------
// Game Sources & Launching (No background playtime tracking)
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn set_default_game_source(game_id: String, source_id: String) -> Result<(), String> {
    let conn = open_default_db()?;
    db::set_default_game_source(&conn, &game_id, &source_id)
}

#[tauri::command]
pub fn unlink_game_source(source_id: String) -> Result<(), String> {
    let conn = open_default_db()?;
    db::unlink_game_source(&conn, &source_id)
}

#[tauri::command]
pub fn update_game_source(source: GameSource) -> Result<(), String> {
    let conn = open_default_db()?;
    db::update_game_source(&conn, &source)
}

#[tauri::command]
pub fn merge_games(
    app: AppHandle,
    primary_game_id: String,
    secondary_game_ids: Vec<String>,
    source_labels: Option<HashMap<String, String>>,
) -> Result<(), String> {
    let conn = open_default_db()?;
    db::merge_games(
        &conn,
        &primary_game_id,
        &secondary_game_ids,
        source_labels.as_ref(),
    )?;
    emit_library_updated(&app);
    Ok(())
}

#[tauri::command]
pub fn split_game_source(app: AppHandle, source_id: String) -> Result<String, String> {
    let conn = open_default_db()?;
    let new_game_id = db::split_game_source(&conn, &source_id)?;
    emit_library_updated(&app);
    Ok(new_game_id)
}

#[tauri::command]
pub fn launch_game(
    app: AppHandle,
    game_id: String,
    source_id: Option<String>,
) -> Result<Option<u32>, String> {
    let conn = open_default_db()?;
    let source = if let Some(sid) = source_id {
        db::get_game_source(&conn, &sid)?
            .ok_or_else(|| "Selected game source not found".to_string())?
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
    let _ = crate::jump_list::update_jump_list(&conn);
    crate::rebuild_tray_menu(&app);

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

    if settings.restore_after_game_exit {
        let watcher_key = format!("exit:{}", source.id);
        if try_register_watcher(watcher_key.clone()) {
            let app_handle = app.clone();
            let launcher_type = source.launcher_type.clone();
            let ext_app_id = source.external_app_id.clone();
            let install_dir = source.install_dir.clone();
            std::thread::spawn(move || {
                struct WatcherGuard(String);
                impl Drop for WatcherGuard {
                    fn drop(&mut self) {
                        remove_watcher(&self.0);
                    }
                }
                let _guard = WatcherGuard(watcher_key);

                let exited = launchers::process_monitor::wait_for_game_exit(
                    &launcher_type,
                    pid,
                    ext_app_id.as_deref(),
                    install_dir.as_deref(),
                );
                if !exited {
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
                    let _ = win.unminimize();
                    let _ = win.show();
                    if was_maximized {
                        let _ = win.maximize();
                    }
                    let _ = win.set_focus();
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

#[tauri::command]
pub fn install_game(
    app: AppHandle,
    game_id: String,
    source_id: Option<String>,
) -> Result<(), String> {
    let conn = open_default_db()?;
    let source = if let Some(sid) = source_id {
        db::get_game_source(&conn, &sid)?
            .ok_or_else(|| "Selected game source not found".to_string())?
    } else {
        db::list_sources_for_game(&conn, &game_id)?
            .into_iter()
            .next()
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
            let key = format!("install:{}", source.id);
            if try_register_watcher(key.clone()) {
                let src_id = source.id.clone();
                let launcher_type = source.launcher_type.clone();
                let ext_id = ext_id.to_string();
                let app_handle = app.clone();
                let (poll_secs, max_iters) = if launcher_type == "xbox" {
                    (8u64, 900usize)
                } else {
                    (3u64, 2400usize)
                };
                tauri::async_runtime::spawn(async move {
                    for _ in 0..max_iters {
                        tokio::time::sleep(std::time::Duration::from_secs(poll_secs)).await;
                        let lt = launcher_type.clone();
                        let eid = ext_id.clone();
                        let found = tokio::task::spawn_blocking(move || {
                            check_store_installed_game(&lt, &eid)
                        })
                        .await
                        .ok()
                        .flatten();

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
                    remove_watcher(&key);
                });
            }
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
        db::get_game_source(&conn, &sid)?
            .ok_or_else(|| "Selected game source not found".to_string())?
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
            let key = format!("uninstall:{}", source.id);
            if try_register_watcher(key.clone()) {
                let src_id = source.id.clone();
                let launcher_type = source.launcher_type.clone();
                let ext_id = ext_id.to_string();
                let app_handle = app.clone();
                let (poll_secs, max_iters) = if launcher_type == "xbox" {
                    (8u64, 112usize)
                } else {
                    (3u64, 300usize)
                };
                tauri::async_runtime::spawn(async move {
                    for _ in 0..max_iters {
                        tokio::time::sleep(std::time::Duration::from_secs(poll_secs)).await;
                        let lt = launcher_type.clone();
                        let eid = ext_id.clone();
                        let checked = tokio::task::spawn_blocking(move || {
                            if is_watchable_store(&lt) {
                                Ok(check_store_installed_game(&lt, &eid))
                            } else {
                                Err(())
                            }
                        })
                        .await;

                        if let Ok(Ok(None)) = checked {
                            if let Ok(conn) = open_default_db() {
                                if let Ok(true) = db::update_source_install_state(
                                    &conn,
                                    &src_id,
                                    false,
                                    None,
                                    None,
                                    None,
                                ) {
                                    emit_library_updated(&app_handle);
                                }
                            }
                            break;
                        }
                    }
                    remove_watcher(&key);
                });
            }
        }
    }

    Ok(())
}

#[tauri::command]
pub async fn reconcile_store_installs(app: AppHandle) -> Result<usize, String> {
    let changed = tokio::task::spawn_blocking(|| -> Result<usize, String> {
        let conn = open_default_db()?;
        let sources = db::list_all_sources(&conn)?;

        let present_stores: HashSet<String> = sources
            .iter()
            .filter(|s| is_watchable_store(&s.launcher_type))
            .map(|s| s.launcher_type.clone())
            .collect();

        let mut installed_map = HashMap::new();
        for store in &present_stores {
            let scanned = match store.as_str() {
                "gog" => launchers::gog::scan_installed_local(),
                "steam" => launchers::steam::scan_installed_local(),
                "epic" => launchers::epic::scan_installed_local(),
                "xbox" => launchers::xbox::scan_installed_local(),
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
                    installed_map.insert((item.launcher_type.clone(), ext_id.to_string()), item);
                }
            }
        }

        let mut changed = 0usize;

        for src in sources {
            if !is_watchable_store(&src.launcher_type) {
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

            if let Some(found) = installed_map.get(&(src.launcher_type.clone(), ext_id.to_string()))
            {
                if !src.is_installed
                    || (found.install_dir.is_some() && src.install_dir.is_none())
                    || (found.executable_path.is_some() && src.executable_path.is_none())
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
            } else if src.is_installed {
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
        if target.is_file() {
            std::process::Command::new("explorer.exe")
                .arg(format!("/select,{}", target.to_string_lossy()))
                .spawn()
                .map_err(|e| format!("Failed to open Explorer: {}", e))?;
        } else {
            std::process::Command::new("explorer.exe")
                .arg(target)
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
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(url)
            .spawn()
            .map_err(|e| format!("Failed to open URL: {e}"))?;
        return Ok(());
    }

    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(url)
            .spawn()
            .map_err(|e| format!("Failed to open URL: {e}"))?;
        return Ok(());
    }

    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .map_err(|e| format!("Failed to open URL: {e}"))?;
        Ok(())
    }
}

#[tauri::command]
pub async fn open_pcgamingwiki(
    title: String,
    release_year: Option<i32>,
    steam_app_id: Option<String>,
    gog_product_id: Option<String>,
) -> Result<Option<String>, String> {
    let resolved = metadata::resolve_pcgamingwiki_url(
        &title,
        release_year,
        steam_app_id.as_deref(),
        gog_product_id.as_deref(),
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
pub fn parse_shortcuts(paths: Vec<String>) -> Result<Vec<launchers::ParsedShortcutItem>, String> {
    Ok(launchers::parse_shortcut_files(&paths))
}

#[tauri::command]
pub fn scan_custom_games_folder(
    folder_path: String,
) -> Result<Vec<launchers::ParsedShortcutItem>, String> {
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
}

#[tauri::command]
pub fn check_missing_files() -> Result<Vec<MissingFileEntry>, String> {
    let conn = open_default_db()?;
    db::list_missing_file_sources(&conn)
}

// ---------------------------------------------------------------------------
// Series & Sub-Series CRUD
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn create_series(
    name: String,
    parent_series_id: Option<String>,
    display_mode: Option<String>,
    sort_mode: Option<String>,
) -> Result<Series, String> {
    let conn = open_default_db()?;
    db::create_series(
        &conn,
        &name,
        parent_series_id.as_deref(),
        display_mode.as_deref(),
        sort_mode.as_deref(),
        true,
    )
}

#[tauri::command]
pub fn update_series(series: Series) -> Result<(), String> {
    let conn = open_default_db()?;
    db::update_series(&conn, &series)
}

#[tauri::command]
pub fn unmerge_sub_series(series_id: String) -> Result<(), String> {
    let conn = open_default_db()?;
    db::unmerge_sub_series(&conn, &series_id)
}

#[tauri::command]
pub fn delete_series(series_id: String) -> Result<(), String> {
    let conn = open_default_db()?;
    db::delete_series(&conn, &series_id)
}

#[tauri::command]
pub fn delete_unused_series(app: AppHandle) -> Result<usize, String> {
    let conn = open_default_db()?;
    let deleted = db::delete_unused_series(&conn)?;
    emit_library_updated(&app);
    Ok(deleted)
}

// ---------------------------------------------------------------------------
// Categories CRUD
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn list_categories() -> Result<Vec<Category>, String> {
    let conn = open_default_db()?;
    db::list_categories(&conn)
}

#[tauri::command]
pub fn create_category(
    name: String,
    is_smart_filter: bool,
    filter_rules_json: Option<String>,
    pin_to_home: bool,
) -> Result<Category, String> {
    let conn = open_default_db()?;
    db::create_category(
        &conn,
        &name,
        is_smart_filter,
        filter_rules_json.as_deref(),
        pin_to_home,
    )
}

#[tauri::command]
pub fn update_category(category: Category) -> Result<(), String> {
    let conn = open_default_db()?;
    db::update_category(&conn, &category)
}

#[tauri::command]
pub fn delete_category(category_id: String) -> Result<(), String> {
    let conn = open_default_db()?;
    db::delete_category(&conn, &category_id)
}

#[tauri::command]
pub fn add_games_to_category(category_id: String, game_ids: Vec<String>) -> Result<(), String> {
    let conn = open_default_db()?;
    db::add_games_to_category(&conn, &category_id, &game_ids)
}

#[tauri::command]
pub fn remove_game_from_category(category_id: String, game_id: String) -> Result<(), String> {
    let conn = open_default_db()?;
    db::remove_game_from_category(&conn, &category_id, &game_id)
}

#[tauri::command]
pub fn set_game_categories(game_id: String, category_ids: Vec<String>) -> Result<(), String> {
    let conn = open_default_db()?;
    db::set_game_categories(&conn, &game_id, &category_ids)
}

// ---------------------------------------------------------------------------
// Store Auth WebView2 Popup & Connection State
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn open_store_login(app: AppHandle, store: String) -> Result<(), String> {
    crate::store_auth::open_store_login(app, store).await
}

#[tauri::command]
pub async fn disconnect_store(app: AppHandle, store: String) -> Result<(), String> {
    let key = store.trim().to_ascii_lowercase();
    let label = crate::store_auth::login_window_label(&key);
    if let Some(win) = app.get_webview_window(&label) {
        let _ = win.close();
    }

    credentials::clear_store_credentials(&key);

    let profile_dir = db::app_data_dir().join("auth_profiles").join(&key);
    std::thread::spawn(move || {
        for _ in 0..5 {
            if !profile_dir.exists() || std::fs::remove_dir_all(&profile_dir).is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    });

    let conn = open_default_db()?;
    let mut settings = db::get_app_settings(&conn)?;
    let entry = settings
        .stores
        .entry(key.clone())
        .or_insert_with(StoreConnectionSettings::default);
    entry.connected = false;
    entry.enabled = false;
    db::save_app_settings(&conn, &settings)?;

    let _ = app.emit(
        "store-auth-changed",
        serde_json::json!({ "store": key, "connected": false }),
    );
    Ok(())
}

#[tauri::command]
pub fn save_store_connection(
    store: String,
    connected: bool,
    token: Option<String>,
    account_id: Option<String>,
) -> Result<(), String> {
    let key = store.trim().to_ascii_lowercase();
    if let Some(ref t) = token {
        if !t.trim().is_empty() {
            let token_key = match key.as_str() {
                "steam" => "steam_web_token".to_string(),
                "gog" => "gog_access_token".to_string(),
                "ea" => "ea_access_token".to_string(),
                "epic" => "epic_access_token".to_string(),
                "xbox" => "xbox_xsts_token".to_string(),
                "ubisoft" => "ubisoft_access_token".to_string(),
                other => format!("{other}_token"),
            };
            credentials::save_secret(&token_key, t.trim())?;
        }
    }
    if let Some(ref acct) = account_id {
        if !acct.trim().is_empty() {
            let acct_key = match key.as_str() {
                "gog" => "gog_user_id".to_string(),
                "xbox" => "xbox_xuid".to_string(),
                other => format!("{other}_account_id"),
            };
            credentials::save_secret(&acct_key, acct.trim())?;
        }
    }
    if !connected {
        credentials::clear_store_credentials(&key);
    }

    let conn = open_default_db()?;
    let mut settings = db::get_app_settings(&conn)?;
    let entry = settings
        .stores
        .entry(key)
        .or_insert_with(StoreConnectionSettings::default);
    entry.connected = connected;
    if connected {
        entry.enabled = true;
    }
    db::save_app_settings(&conn, &settings)
}

// ---------------------------------------------------------------------------
// Emulators CRUD, Playnite Presets, Auto-Detect & ROM Scanning
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn list_emulators() -> Result<Vec<Emulator>, String> {
    let conn = open_default_db()?;
    db::list_emulators(&conn)
}

#[tauri::command]
pub fn save_emulator(emulator: Emulator) -> Result<Emulator, String> {
    let conn = open_default_db()?;
    db::save_emulator(&conn, &emulator)
}

#[tauri::command]
pub fn delete_emulator(emulator_id: String) -> Result<(), String> {
    let conn = open_default_db()?;
    db::delete_emulator(&conn, &emulator_id)
}

#[tauri::command]
pub fn list_emulator_presets(app: AppHandle) -> Result<serde_json::Value, String> {
    let raw = read_emulator_definitions_json(&app)?;
    serde_json::from_str(&raw).map_err(|e| format!("Failed to parse emulators.json: {}", e))
}

#[tauri::command]
pub async fn refresh_emulator_definitions(app: AppHandle) -> Result<usize, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .user_agent("Arcus-Launcher/0.3")
        .build()
        .map_err(|e| e.to_string())?;

    // Preserve known GitHub update_repo mappings from bundled resources/emulators.json
    let bundled_path = resolve_resource_path(&app, "resources/emulators.json");
    let known_update_repos = std::fs::read_to_string(&bundled_path)
        .map(|s| crate::playnite_yaml::extract_update_repos(&s))
        .unwrap_or_default();

    // Load Playnite Platforms.yaml to map platform IDs -> display names
    let platforms_url =
        "https://raw.githubusercontent.com/JosefNemec/Playnite/master/source/Playnite/Emulation/Platforms.yaml";
    let platform_names = match client.get(platforms_url).send().await {
        Ok(resp) if resp.status().is_success() => resp
            .text()
            .await
            .map(|t| crate::playnite_yaml::parse_platforms_yaml(&t))
            .unwrap_or_default(),
        _ => std::collections::HashMap::new(),
    };

    let api_url =
        "https://api.github.com/repos/JosefNemec/Playnite/contents/source/Playnite/Emulation/Emulators";
    let resp = client
        .get(api_url)
        .send()
        .await
        .map_err(|e| format!("Failed to query Playnite GitHub API: {}", e))?;
    if !resp.status().is_success() {
        return Err(format!("GitHub API returned HTTP {}", resp.status()));
    }
    let dirs: Vec<serde_json::Value> = resp
        .json()
        .await
        .map_err(|e| format!("Failed to parse GitHub directory listing: {}", e))?;

    let mut emulators_out: Vec<serde_json::Value> = Vec::new();
    for entry in dirs {
        if entry.get("type").and_then(|t| t.as_str()) != Some("dir") {
            continue;
        }
        let Some(id) = entry.get("name").and_then(|n| n.as_str()) else {
            continue;
        };
        let yaml_url = format!("{}/{}/emulator.yaml", PLAYNITE_EMULATORS_RAW_BASE, id);
        if let Ok(yaml_resp) = client.get(&yaml_url).send().await {
            if yaml_resp.status().is_success() {
                if let Ok(text) = yaml_resp.text().await {
                    if let Some(parsed) = crate::playnite_yaml::parse_emulator_yaml(
                        id,
                        &text,
                        &platform_names,
                        &known_update_repos,
                    ) {
                        emulators_out.push(parsed);
                    }
                }
            }
        }
    }

    if emulators_out.is_empty() {
        return Err("No emulator definitions could be downloaded from GitHub".to_string());
    }

    let count = emulators_out.len();
    let payload = serde_json::json!({
        "source": "https://github.com/JosefNemec/Playnite/tree/master/source/Playnite/Emulation/Emulators",
        "emulator_count": count,
        "emulators": emulators_out,
    });
    let cache_path = cached_emulators_path();
    if let Some(parent) = cache_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(
        &cache_path,
        serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("Failed to cache emulators.json: {}", e))?;
    Ok(count)
}

#[tauri::command]
pub async fn detect_emulators(
    app: AppHandle,
    search_dirs: Vec<String>,
) -> Result<Vec<DetectedEmulator>, String> {
    tokio::task::spawn_blocking(move || {
        let defs_json = read_emulator_definitions_json(&app)?;
        launchers::detect_emulators(search_dirs, &defs_json)
    })
    .await
    .map_err(|e| format!("Failed to join emulator detection task: {}", e))?
}

#[tauri::command]
pub async fn scan_emulator_roms(app: AppHandle, emulator_id: String) -> Result<i32, String> {
    let (imported, ids_to_enrich, routes, generations) =
        tokio::task::spawn_blocking(move || -> Result<_, String> {
            let conn = open_default_db()?;
            let emu = db::get_emulator(&conn, &emulator_id)?
                .ok_or_else(|| "Emulator not found".to_string())?;
            let settings = db::get_app_settings(&conn)?;
            let discovered = launchers::scan_emulator_roms(&emu)?;
            let (imported, created_ids) =
                db::upsert_discovered_games_batch(&conn, &discovered, &settings.generations)?;

            let mut seen: HashSet<String> = HashSet::new();
            let mut ids_to_enrich: Vec<String> = Vec::new();
            for id in created_ids {
                if seen.insert(id.clone()) {
                    ids_to_enrich.push(id);
                }
            }

            {
                let mut stmt = conn
                    .prepare(
                        "SELECT DISTINCT gs.game_id
                         FROM game_sources gs
                         INNER JOIN games g ON g.id = gs.game_id
                         WHERE gs.emulator_id = ?1
                           AND (g.poster_path IS NULL OR g.poster_path = '' OR g.description IS NULL OR g.description = '')",
                    )
                    .map_err(|e| e.to_string())?;
                let rows = stmt
                    .query_map(rusqlite::params![emulator_id], |r| r.get::<_, String>(0))
                    .map_err(|e| e.to_string())?;
                for row in rows.flatten() {
                    if seen.insert(row.clone()) {
                        ids_to_enrich.push(row);
                    }
                }
            }

            let routes = if settings.source_metadata_routes.is_empty() {
                default_source_metadata_routes()
            } else {
                settings.source_metadata_routes.clone()
            };

            Ok((imported, ids_to_enrich, routes, settings.generations))
        })
        .await
        .map_err(|e| format!("Failed to join ROM scan task: {}", e))??;

    emit_library_updated(&app);

    if !ids_to_enrich.is_empty() {
        if let Ok(job_guard) = JobGuard::try_acquire() {
            SYNC_CANCEL.store(false, Ordering::SeqCst);
            let total = ids_to_enrich.len() as i32;
            let fetching_status = StoreSyncStatus {
                store: "emulator".to_string(),
                phase: "fetching_metadata".to_string(),
                is_running: true,
                progress_current: 0,
                progress_total: total,
                last_synced_at: None,
                game_count: imported,
                error_message: None,
                detail_message: None,
            };
            persist_and_emit_sync_status(&app, &fetching_status);

            let app_handle = app.clone();
            tauri::async_runtime::spawn(async move {
                let _guard = job_guard;
                let _ = enrich_new_games_with_metadata(
                    &app_handle,
                    "emulator",
                    &ids_to_enrich,
                    &routes,
                    &generations,
                )
                .await;
                let done = StoreSyncStatus {
                    store: "emulator".to_string(),
                    phase: "complete".to_string(),
                    is_running: false,
                    progress_current: total,
                    progress_total: total,
                    last_synced_at: Some(Utc::now().to_rfc3339()),
                    game_count: imported,
                    error_message: None,
                    detail_message: None,
                };
                persist_and_emit_sync_status(&app_handle, &done);
                emit_library_updated(&app_handle);
            });
        }
    }

    Ok(imported)
}

#[tauri::command]
pub async fn check_emulator_update(
    update_repo: String,
    installed_version: Option<String>,
) -> Result<EmulatorUpdateInfo, String> {
    launchers::check_emulator_update(&update_repo, installed_version.as_deref()).await
}

#[tauri::command]
pub fn list_retroarch_cores(executable_path: Option<String>) -> Vec<RetroArchCoreInfo> {
    launchers::list_retroarch_cores(executable_path.as_deref())
}

// ---------------------------------------------------------------------------
// Store Sync & Metadata Enrichment
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn get_sync_status() -> Result<SyncStatus, String> {
    let conn = open_default_db()?;
    db::get_sync_status(&conn)
}

#[tauri::command]
pub fn cancel_sync(app: AppHandle) -> Result<(), String> {
    SYNC_CANCEL.store(true, Ordering::SeqCst);
    let conn = open_default_db()?;
    let _ = db::reset_stale_sync_states(&conn);
    let cancelled = StoreSyncStatus {
        store: "all".to_string(),
        phase: "cancelled".to_string(),
        is_running: false,
        progress_current: 0,
        progress_total: 0,
        last_synced_at: None,
        game_count: 0,
        error_message: None,
        detail_message: Some("Sync cancelled".to_string()),
    };
    emit_sync_progress(&app, &cancelled);
    emit_library_updated(&app);
    Ok(())
}

async fn enrich_new_games_with_metadata(
    app: &AppHandle,
    store_key: &str,
    new_game_ids: &[String],
    routes: &HashMap<String, SourceMetadataRoute>,
    generations: &[GenerationRule],
) -> Result<(), String> {
    let total = new_game_ids.len() as i32;
    if total == 0 {
        return Ok(());
    }

    let semaphore = Arc::new(tokio::sync::Semaphore::new(6));
    let completed = Arc::new(AtomicI32::new(0));
    let last_library_emit = Arc::new(std::sync::Mutex::new(std::time::Instant::now()));
    let mut join_set = tokio::task::JoinSet::new();

    for gid in new_game_ids {
        if SYNC_CANCEL.load(Ordering::SeqCst) {
            break;
        }

        let sem = Arc::clone(&semaphore);
        let done_counter = Arc::clone(&completed);
        let last_emit = Arc::clone(&last_library_emit);
        let app_handle = app.clone();
        let store = store_key.to_string();
        let game_id = gid.clone();
        let routes_map = routes.clone();
        let gen_rules = generations.to_vec();

        join_set.spawn(async move {
            let Ok(_permit) = sem.acquire_owned().await else {
                return;
            };
            if SYNC_CANCEL.load(Ordering::SeqCst) {
                return;
            }

            let loaded = (|| -> Option<(
                String,
                Option<i32>,
                Option<String>,
                Option<String>,
                bool,
                String,
                String,
            )> {
                let conn = open_default_db().ok()?;
                let g = db::get_game(&conn, &game_id).ok()??;
                if g.description.is_some() && g.poster_path.is_some() {
                    return None;
                }
                let year = smart_match::extract_release_year(g.release_date.as_deref());
                let steam_id = g.sources.as_ref().and_then(|srcs| {
                    srcs.iter()
                        .find(|s| s.launcher_type == "steam")
                        .and_then(|s| s.external_app_id.clone())
                });
                let gog_id = g.sources.as_ref().and_then(|srcs| {
                    srcs.iter()
                        .find(|s| s.launcher_type == "gog")
                        .and_then(|s| s.external_app_id.clone())
                });
                let primary_src = g.sources.as_ref().and_then(|srcs| {
                    srcs.iter()
                        .find(|s| s.is_default)
                        .or_else(|| srcs.first())
                });
                let primary_launcher = primary_src
                    .map(|s| s.launcher_type.clone())
                    .unwrap_or_else(|| store.clone());
                let platform_label = primary_src
                    .map(|s| s.platform_label.clone())
                    .unwrap_or_default();
                let is_rom = g
                    .sources
                    .as_ref()
                    .map(|srcs| srcs.iter().any(|s| s.launcher_type == "emulator"))
                    .unwrap_or(false);
                Some((
                    g.title,
                    year,
                    steam_id,
                    gog_id,
                    is_rom,
                    primary_launcher,
                    platform_label,
                ))
            })();

            let Some((title, release_year, steam_app_id, gog_product_id, is_rom, primary_launcher, platform_label)) = loaded else {
                let done = done_counter.fetch_add(1, Ordering::SeqCst) + 1;
                emit_sync_progress(
                    &app_handle,
                    &StoreSyncStatus {
                        store,
                        phase: "fetching_metadata".to_string(),
                        is_running: true,
                        progress_current: done,
                        progress_total: total,
                        last_synced_at: None,
                        game_count: total,
                        error_message: None,
                        detail_message: None,
                    },
                );
                return;
            };

            let route = resolve_route_for_launcher(&routes_map, &primary_launcher);
            let meta_res = metadata::fetch_game_metadata_with_route(
                &title,
                release_year,
                steam_app_id.as_deref(),
                gog_product_id.as_deref(),
                is_rom,
                &route,
            )
            .await;

            if SYNC_CANCEL.load(Ordering::SeqCst) {
                return;
            }

            if let Ok(meta) = meta_res {
                let poster_fut = async {
                    if let Some(ref url) = meta.steam_poster_url {
                        match artwork::import_auto_poster_from_url(url, &game_id).await {
                            Ok(p) => Some(p.full_path),
                            Err(_) if url.ends_with("library_600x900_2x.jpg") => {
                                let fallback_url =
                                    url.replace("library_600x900_2x.jpg", "library_600x900.jpg");
                                artwork::import_auto_poster_from_url(&fallback_url, &game_id)
                                    .await
                                    .ok()
                                    .map(|p| p.full_path)
                            }
                            Err(_) => None,
                        }
                    } else {
                        None
                    }
                };
                let hero_fut = async {
                    if let Some(ref url) = meta.steam_hero_url {
                        artwork::import_artwork_from_url(url, "hero", &game_id)
                            .await
                            .ok()
                            .map(|p| p.full_path)
                    } else {
                        None
                    }
                };
                let logo_fut = async {
                    if let Some(ref url) = meta.steam_logo_url {
                        artwork::import_artwork_from_url(url, "logo", &game_id)
                            .await
                            .ok()
                            .map(|p| p.full_path)
                    } else {
                        None
                    }
                };
                let (poster_path, hero_path, logo_path) =
                    tokio::join!(poster_fut, hero_fut, logo_fut);

                if let Ok(conn) = open_default_db() {
                    if let Ok(Some(mut g)) = db::get_game(&conn, &game_id) {
                        if g.description.is_none() {
                            if let Some(ref d) = meta.description {
                                g.description = Some(d.clone());
                            }
                        }
                        if g.release_date.is_none() {
                            if let Some(ref rd) = meta.release_date {
                                g.release_date = metadata::normalize_release_date_iso(rd)
                                    .or_else(|| {
                                        let t = rd.trim();
                                        if t.is_empty() {
                                            None
                                        } else {
                                            Some(t.to_string())
                                        }
                                    });
                            }
                        }
                        if g.developer.is_none() {
                            if let Some(ref dev) = meta.developer {
                                g.developer = Some(dev.clone());
                            }
                        }
                        if g.publisher.is_none() {
                            if let Some(ref pub_name) = meta.publisher {
                                g.publisher = Some(pub_name.clone());
                            }
                        }
                        if let Some(ref cs) = meta.controller_support {
                            g.controller_support = normalize_controller_support(Some(cs));
                        }
                        if g.poster_path.is_none() {
                            g.poster_path = poster_path;
                        }
                        if g.hero_path.is_none() {
                            g.hero_path = hero_path;
                        }
                        if g.logo_path.is_none() {
                            g.logo_path = logo_path;
                        }
                        if !g.is_generation_manual_override {
                            g.generation_id = compute_game_generation(
                                is_rom,
                                &platform_label,
                                g.release_date.as_deref(),
                                &gen_rules,
                            );
                        }
                        g.metadata_json = serde_json::to_string(&meta).ok();
                        let _ = apply_franchise_and_collection(
                            &conn,
                            &mut g,
                            meta.franchise_name.as_deref(),
                        );
                    }
                }
            }

            let done = done_counter.fetch_add(1, Ordering::SeqCst) + 1;
            let progress = StoreSyncStatus {
                store,
                phase: "fetching_metadata".to_string(),
                is_running: true,
                progress_current: done,
                progress_total: total,
                last_synced_at: None,
                game_count: total,
                error_message: None,
                detail_message: Some(title),
            };
            if let Ok(conn) = open_default_db() {
                let _ = db::save_store_sync_status(&conn, &progress);
            }
            emit_sync_progress(&app_handle, &progress);
            let should_emit = if let Ok(mut guard) = last_emit.lock() {
                if done % 15 == 0 || guard.elapsed() >= std::time::Duration::from_secs(2) {
                    *guard = std::time::Instant::now();
                    true
                } else {
                    false
                }
            } else {
                done % 15 == 0
            };
            if should_emit {
                emit_library_updated(&app_handle);
            }
        });
    }

    while let Some(_res) = join_set.join_next().await {}
    Ok(())
}

async fn sync_store_inner(
    app: AppHandle,
    store: String,
    include_owned: bool,
    reset_cancel: bool,
) -> Result<StoreSyncStatus, String> {
    if reset_cancel {
        SYNC_CANCEL.store(false, Ordering::SeqCst);
    }

    let store_key = store.trim().to_ascii_lowercase();
    let initial_phase = if include_owned && store_key != "emulator" {
        "syncing_owned"
    } else {
        "scanning_installed"
    };
    let started = StoreSyncStatus {
        store: store_key.clone(),
        phase: initial_phase.to_string(),
        is_running: true,
        progress_current: 0,
        progress_total: 0,
        last_synced_at: None,
        game_count: 0,
        error_message: None,
        detail_message: None,
    };
    if let Ok(conn) = open_default_db() {
        let _ = db::save_store_sync_status(&conn, &started);
    }
    emit_sync_progress(&app, &started);

    let discovered_result: Result<Vec<_>, String> = if store_key == "emulator" {
        tokio::task::spawn_blocking(move || -> Result<Vec<_>, String> {
            let conn = open_default_db()?;
            let emulators = db::list_emulators(&conn)?;
            let mut all_roms = Vec::new();
            for emu in &emulators {
                if SYNC_CANCEL.load(Ordering::SeqCst) {
                    break;
                }
                match launchers::scan_emulator_roms(emu) {
                    Ok(mut roms) => all_roms.append(&mut roms),
                    Err(e) => {
                        eprintln!("[arcus] ROM scan error for {}: {}", emu.name, e);
                    }
                }
            }
            Ok(all_roms)
        })
        .await
        .map_err(|e| format!("Failed to join ROM scan task: {}", e))?
    } else {
        launchers::scan_store(&store_key, include_owned).await
    };

    if SYNC_CANCEL.load(Ordering::SeqCst) {
        let cancelled = StoreSyncStatus {
            store: store_key,
            phase: "cancelled".to_string(),
            is_running: false,
            progress_current: 0,
            progress_total: 0,
            last_synced_at: None,
            game_count: 0,
            error_message: None,
            detail_message: Some("Sync cancelled".to_string()),
        };
        persist_and_emit_sync_status(&app, &cancelled);
        return Ok(cancelled);
    }

    match discovered_result {
        Ok(discovered) => {
            let prep_res = (|| -> Result<_, String> {
                let conn = open_default_db()?;
                let settings = db::get_app_settings(&conn)?;
                let (count, mut new_ids) =
                    db::upsert_discovered_games_batch(&conn, &discovered, &settings.generations)?;

                if store_key != "emulator" {
                    let seen_installed: Vec<String> = discovered
                        .iter()
                        .filter(|d| d.is_installed)
                        .filter_map(|d| d.external_app_id.clone())
                        .collect();

                    // Reconcile previously installed sources that are no longer installed
                    let _ =
                        db::reconcile_store_installed_state(&conn, &store_key, &seen_installed);
                }

                // Also re-enrich games in this store that are still missing a poster
                if let Ok(missing_ids) = db::list_store_game_ids_missing_poster(&conn, &store_key) {
                    let mut seen: std::collections::HashSet<String> =
                        new_ids.iter().cloned().collect();
                    for mid in missing_ids {
                        if seen.insert(mid.clone()) {
                            new_ids.push(mid);
                        }
                    }
                }

                let routes = if settings.source_metadata_routes.is_empty() {
                    default_source_metadata_routes()
                } else {
                    settings.source_metadata_routes.clone()
                };
                Ok((count, new_ids, routes, settings.generations))
            })();

            let (count, new_game_ids, routes, generations) = match prep_res {
                Ok(v) => v,
                Err(err) => {
                    let failed = StoreSyncStatus {
                        store: store_key,
                        phase: "error".to_string(),
                        is_running: false,
                        progress_current: 0,
                        progress_total: 0,
                        last_synced_at: None,
                        game_count: 0,
                        error_message: Some(err.clone()),
                        detail_message: None,
                    };
                    persist_and_emit_sync_status(&app, &failed);
                    return Err(err);
                }
            };

            // Emit immediately so all discovered games appear in UI BEFORE metadata enrichment runs
            emit_library_updated(&app);

            if !new_game_ids.is_empty() && !SYNC_CANCEL.load(Ordering::SeqCst) {
                let fetching_status = StoreSyncStatus {
                    store: store_key.clone(),
                    phase: "fetching_metadata".to_string(),
                    is_running: true,
                    progress_current: 0,
                    progress_total: new_game_ids.len() as i32,
                    last_synced_at: None,
                    game_count: count,
                    error_message: None,
                    detail_message: None,
                };
                persist_and_emit_sync_status(&app, &fetching_status);
                let _ = enrich_new_games_with_metadata(
                    &app,
                    &store_key,
                    &new_game_ids,
                    &routes,
                    &generations,
                )
                .await;
            }

            let was_cancelled = SYNC_CANCEL.load(Ordering::SeqCst);
            let now = Utc::now().to_rfc3339();
            if let Ok(conn) = open_default_db() {
                if let Ok(mut settings) = db::get_app_settings(&conn) {
                    let entry = settings
                        .stores
                        .entry(store_key.clone())
                        .or_insert_with(StoreConnectionSettings::default);
                    if !was_cancelled {
                        entry.last_synced_at = Some(now.clone());
                    }
                    entry.last_game_count = count;
                    let _ = db::save_app_settings(&conn, &settings);
                }
            }

            let done = StoreSyncStatus {
                store: store_key,
                phase: if was_cancelled {
                    "cancelled".to_string()
                } else {
                    "complete".to_string()
                },
                is_running: false,
                progress_current: count,
                progress_total: count,
                last_synced_at: if was_cancelled { None } else { Some(now) },
                game_count: count,
                error_message: None,
                detail_message: if was_cancelled {
                    Some("Sync cancelled".to_string())
                } else {
                    None
                },
            };
            persist_and_emit_sync_status(&app, &done);
            emit_library_updated(&app);
            Ok(done)
        }
        Err(err) => {
            let failed = StoreSyncStatus {
                store: store_key,
                phase: "error".to_string(),
                is_running: false,
                progress_current: 0,
                progress_total: 0,
                last_synced_at: None,
                game_count: 0,
                error_message: Some(err.clone()),
                detail_message: None,
            };
            persist_and_emit_sync_status(&app, &failed);
            Err(err)
        }
    }
}

#[tauri::command]
pub async fn sync_store(
    app: AppHandle,
    store: String,
    include_owned: bool,
) -> Result<StoreSyncStatus, String> {
    let _job_guard = JobGuard::try_acquire()?;
    sync_store_inner(app, store, include_owned, true).await
}

#[tauri::command]
pub async fn sync_all_stores(
    app: AppHandle,
    include_owned: bool,
) -> Result<Vec<StoreSyncStatus>, String> {
    let _job_guard = JobGuard::try_acquire()?;
    SYNC_CANCEL.store(false, Ordering::SeqCst);

    let (enabled_stores, has_emulators) = {
        let conn = open_default_db()?;
        let settings = db::get_app_settings(&conn)?;
        let enabled: Vec<String> = settings
            .stores
            .iter()
            .filter(|(_, cfg)| cfg.enabled)
            .map(|(k, _)| k.clone())
            .collect();
        let has_emu = !db::list_emulators(&conn)?.is_empty();
        (enabled, has_emu)
    };

    const STORE_ORDER: &[&str] = &["gog", "steam", "epic", "ea", "xbox", "ubisoft"];
    let mut targets: Vec<String> = Vec::new();
    for preferred in STORE_ORDER {
        if enabled_stores.iter().any(|s| s == preferred) {
            targets.push((*preferred).to_string());
        }
    }
    for s in enabled_stores {
        if !targets.contains(&s) && s != "emulator" {
            targets.push(s);
        }
    }
    if has_emulators && !targets.contains(&"emulator".to_string()) {
        targets.push("emulator".to_string());
    }

    let mut results = Vec::new();
    for s in targets {
        if SYNC_CANCEL.load(Ordering::SeqCst) {
            break;
        }
        match sync_store_inner(app.clone(), s.clone(), include_owned, false).await {
            Ok(status) => {
                let cancelled = status.phase == "cancelled";
                results.push(status);
                if cancelled {
                    break;
                }
            }
            Err(e) => {
                let failed = StoreSyncStatus {
                    store: s,
                    phase: "error".to_string(),
                    is_running: false,
                    progress_current: 0,
                    progress_total: 0,
                    last_synced_at: None,
                    game_count: 0,
                    error_message: Some(e),
                    detail_message: None,
                };
                persist_and_emit_sync_status(&app, &failed);
                results.push(failed);
            }
        }
    }
    Ok(results)
}

// ---------------------------------------------------------------------------
// Artwork & Banner Depot
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn import_artwork_local(
    source_path: String,
    kind: String,
    entity_id: String,
) -> Result<ArtworkPaths, String> {
    artwork::import_artwork_from_local_file(Path::new(&source_path), &kind, &entity_id)
}

#[tauri::command]
pub async fn import_artwork_url(
    url: String,
    kind: String,
    entity_id: String,
) -> Result<ArtworkPaths, String> {
    artwork::import_artwork_from_url(&url, &kind, &entity_id).await
}

#[tauri::command]
pub fn generate_series_collage(series_id: String) -> Result<ArtworkPaths, String> {
    let conn = open_default_db()?;
    let posters = db::get_series_member_posters(&conn, &series_id, 12)?;
    let paths = artwork::composite_collage_poster(&posters, &series_id)?;
    let mut all_series = db::list_series(&conn)?;
    if let Some(s) = all_series.iter_mut().find(|s| s.id == series_id) {
        s.poster_path = Some(paths.full_path.clone());
        db::update_series(&conn, s)?;
    }
    Ok(paths)
}

#[tauri::command]
pub fn generate_category_collage(category_id: String) -> Result<ArtworkPaths, String> {
    let conn = open_default_db()?;
    let posters = db::get_category_member_posters(&conn, &category_id, 12)?;
    let paths = artwork::composite_collage_poster(&posters, &category_id)?;
    let mut cats = db::list_categories(&conn)?;
    if let Some(c) = cats.iter_mut().find(|c| c.id == category_id) {
        c.poster_path = Some(paths.full_path.clone());
        db::update_category(&conn, c)?;
    }
    Ok(paths)
}

#[tauri::command]
pub async fn fetch_artwork_candidates(
    title: String,
    steam_app_id: Option<String>,
) -> Result<ArtworkCandidates, String> {
    metadata::fetch_artwork_by_source(&title, "steamgriddb", steam_app_id.as_deref()).await
}

#[tauri::command]
pub async fn fetch_artwork_by_source(
    title: String,
    source: String,
    steam_app_id: Option<String>,
) -> Result<ArtworkCandidates, String> {
    metadata::fetch_artwork_by_source(&title, &source, steam_app_id.as_deref()).await
}

#[tauri::command]
pub fn load_banner_manifest(app: AppHandle) -> Result<BannerManifest, String> {
    let path = resolve_resource_path(&app, "resources/banners/manifest.json");
    artwork::load_banner_manifest(&path)
}

#[tauri::command]
pub async fn check_banner_updates(app: AppHandle) -> BannerUpdateStatus {
    let path = resolve_resource_path(&app, "resources/banners/manifest.json");
    artwork::check_banner_depot_updates(&path).await
}

#[tauri::command]
pub fn upload_custom_banner(platform_id: String, source_path: String) -> Result<ArtworkPaths, String> {
    let paths = artwork::import_artwork_from_local_file(Path::new(&source_path), "banner", &platform_id)?;
    let conn = open_default_db()?;
    let mut settings = db::get_app_settings(&conn)?;
    settings
        .custom_platform_banners
        .insert(platform_id, paths.full_path.clone());
    db::save_app_settings(&conn, &settings)?;
    Ok(paths)
}

// ---------------------------------------------------------------------------
// Metadata & Credentials
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn refetch_game_metadata(
    app: AppHandle,
    game_id: String,
) -> Result<FetchedMetadata, String> {
    let (game, route, generations) = {
        let conn = open_default_db()?;
        let game = db::get_game(&conn, &game_id)?.ok_or_else(|| "Game not found".to_string())?;
        let settings = db::get_app_settings(&conn)?;
        let primary_launcher = game
            .sources
            .as_ref()
            .and_then(|srcs| {
                srcs.iter()
                    .find(|s| s.is_default)
                    .or_else(|| srcs.first())
            })
            .map(|s| s.launcher_type.as_str())
            .unwrap_or("custom");
        let route = resolve_route_for_launcher(&settings.source_metadata_routes, primary_launcher);
        (game, route, settings.generations)
    };

    let release_year = smart_match::extract_release_year(game.release_date.as_deref());
    let steam_app_id = game.sources.as_ref().and_then(|srcs| {
        srcs.iter()
            .find(|s| s.launcher_type == "steam")
            .and_then(|s| s.external_app_id.clone())
    });
    let gog_product_id = game.sources.as_ref().and_then(|srcs| {
        srcs.iter()
            .find(|s| s.launcher_type == "gog")
            .and_then(|s| s.external_app_id.clone())
    });
    let platform_label = game
        .sources
        .as_ref()
        .and_then(|srcs| {
            srcs.iter()
                .find(|s| s.is_default)
                .or_else(|| srcs.first())
        })
        .map(|s| s.platform_label.clone())
        .unwrap_or_default();
    let is_rom = game
        .sources
        .as_ref()
        .map(|srcs| srcs.iter().any(|s| s.launcher_type == "emulator"))
        .unwrap_or(false);

    let meta = metadata::fetch_game_metadata_with_route(
        &game.title,
        release_year,
        steam_app_id.as_deref(),
        gog_product_id.as_deref(),
        is_rom,
        &route,
    )
    .await?;

    let fresh_poster = if let Some(ref url) = meta.steam_poster_url {
        artwork::import_auto_poster_from_url(url, &game_id)
            .await
            .ok()
            .map(|p| p.full_path)
    } else {
        None
    };

    let conn = open_default_db()?;
    let mut updated =
        db::get_game(&conn, &game_id)?.ok_or_else(|| "Game not found".to_string())?;
    let fresh_primary_src = updated.sources.as_ref().and_then(|srcs| {
        srcs.iter()
            .find(|s| s.is_default)
            .or_else(|| srcs.first())
    });
    let fresh_platform_label = fresh_primary_src
        .map(|s| s.platform_label.as_str())
        .unwrap_or(&platform_label);
    let fresh_is_rom = updated
        .sources
        .as_ref()
        .map(|srcs| srcs.iter().any(|s| s.launcher_type == "emulator"))
        .unwrap_or(is_rom);

    if let Some(ref d) = meta.description {
        updated.description = Some(d.clone());
    }
    if let Some(ref rd) = meta.release_date {
        updated.release_date = metadata::normalize_release_date_iso(rd).or_else(|| {
            let t = rd.trim();
            if t.is_empty() {
                None
            } else {
                Some(t.to_string())
            }
        });
    }
    if let Some(ref dev) = meta.developer {
        updated.developer = Some(dev.clone());
    }
    if let Some(ref pub_name) = meta.publisher {
        updated.publisher = Some(pub_name.clone());
    }
    if let Some(ref cs) = meta.controller_support {
        updated.controller_support = normalize_controller_support(Some(cs));
    }
    if let Some(poster_path) = fresh_poster {
        updated.poster_path = Some(poster_path);
    }
    if !updated.is_generation_manual_override {
        updated.generation_id = compute_game_generation(
            fresh_is_rom,
            fresh_platform_label,
            updated.release_date.as_deref(),
            &generations,
        );
    }
    updated.metadata_json = serde_json::to_string(&meta).ok();

    apply_franchise_and_collection(&conn, &mut updated, meta.franchise_name.as_deref())?;
    emit_library_updated(&app);
    Ok(meta)
}

/// Runs one-time background repair for GOG games whose stale circular icon posters were cleared on migration.
pub async fn run_pending_gog_poster_repair(app: AppHandle) {
    let Ok(conn) = open_default_db() else {
        return;
    };
    let Ok(ids) = db::take_pending_gog_poster_repair(&conn) else {
        return;
    };
    if ids.is_empty() {
        return;
    }
    let settings = match db::get_app_settings(&conn) {
        Ok(s) => s,
        Err(_) => return,
    };
    let routes = if settings.source_metadata_routes.is_empty() {
        default_source_metadata_routes()
    } else {
        settings.source_metadata_routes.clone()
    };
    drop(conn);

    let total = ids.len() as i32;
    let _ = enrich_new_games_with_metadata(&app, "gog", &ids, &routes, &settings.generations).await;

    let was_cancelled = SYNC_CANCEL.load(Ordering::SeqCst);
    let finished = StoreSyncStatus {
        store: "gog".to_string(),
        phase: if was_cancelled {
            "cancelled".to_string()
        } else {
            "complete".to_string()
        },
        is_running: false,
        progress_current: total,
        progress_total: total,
        last_synced_at: if was_cancelled {
            None
        } else {
            Some(Utc::now().to_rfc3339())
        },
        game_count: total,
        error_message: None,
        detail_message: if was_cancelled {
            Some("Sync cancelled".to_string())
        } else {
            None
        },
    };
    persist_and_emit_sync_status(&app, &finished);
    emit_library_updated(&app);
}

#[tauri::command]
pub async fn bulk_update_metadata(
    app: AppHandle,
    target_kind: String,
    target_value: String,
    overwrite_artwork: bool,
) -> Result<StoreSyncStatus, String> {
    let _job_guard = JobGuard::try_acquire()?;
    SYNC_CANCEL.store(false, Ordering::SeqCst);

    let kind_norm = target_kind.trim().to_ascii_lowercase();
    let value_norm = target_value.trim().to_string();
    let status_key = format!("{target_kind}:{target_value}");

    let prep_res = (|| -> Result<_, String> {
        let conn = open_default_db()?;
        let settings = db::get_app_settings(&conn)?;
        let games = db::list_games(&conn, true)?;
        let matching_ids: Vec<String> = games
            .into_iter()
            .filter(|g| match kind_norm.as_str() {
                "store" => {
                    let is_custom = value_norm.eq_ignore_ascii_case("custom");
                    match g.sources.as_deref() {
                        None | Some([]) => is_custom,
                        Some(srcs) => srcs
                            .iter()
                            .any(|s| s.launcher_type.eq_ignore_ascii_case(&value_norm)),
                    }
                }
                "platform" => g
                    .sources
                    .as_deref()
                    .map(|srcs| {
                        srcs.iter()
                            .any(|s| s.platform_label.eq_ignore_ascii_case(&value_norm))
                    })
                    .unwrap_or(false),
                _ => false,
            })
            .map(|g| g.id)
            .collect();

        let routes = if settings.source_metadata_routes.is_empty() {
            default_source_metadata_routes()
        } else {
            settings.source_metadata_routes.clone()
        };
        Ok((matching_ids, routes, settings.generations))
    })();

    let (matching_ids, routes, generations) = match prep_res {
        Ok(v) => v,
        Err(err) => {
            let failed = StoreSyncStatus {
                store: status_key,
                phase: "error".to_string(),
                is_running: false,
                progress_current: 0,
                progress_total: 0,
                last_synced_at: None,
                game_count: 0,
                error_message: Some(err.clone()),
                detail_message: None,
            };
            persist_and_emit_sync_status(&app, &failed);
            return Err(err);
        }
    };

    let total = matching_ids.len() as i32;
    if total == 0 {
        let done = StoreSyncStatus {
            store: status_key,
            phase: "complete".to_string(),
            is_running: false,
            progress_current: 0,
            progress_total: 0,
            last_synced_at: Some(Utc::now().to_rfc3339()),
            game_count: 0,
            error_message: None,
            detail_message: Some("No matching games found".to_string()),
        };
        persist_and_emit_sync_status(&app, &done);
        return Ok(done);
    }

    let started = StoreSyncStatus {
        store: status_key.clone(),
        phase: "fetching_metadata".to_string(),
        is_running: true,
        progress_current: 0,
        progress_total: total,
        last_synced_at: None,
        game_count: total,
        error_message: None,
        detail_message: None,
    };
    persist_and_emit_sync_status(&app, &started);

    let semaphore = Arc::new(tokio::sync::Semaphore::new(6));
    let completed = Arc::new(AtomicI32::new(0));
    let last_library_emit = Arc::new(std::sync::Mutex::new(std::time::Instant::now()));
    let mut join_set = tokio::task::JoinSet::new();

    for gid in matching_ids {
        if SYNC_CANCEL.load(Ordering::SeqCst) {
            break;
        }

        let sem = Arc::clone(&semaphore);
        let done_counter = Arc::clone(&completed);
        let last_emit = Arc::clone(&last_library_emit);
        let app_handle = app.clone();
        let store = status_key.clone();
        let game_id = gid;
        let routes_map = routes.clone();
        let gen_rules = generations.clone();

        join_set.spawn(async move {
            let Ok(_permit) = sem.acquire_owned().await else {
                return;
            };
            if SYNC_CANCEL.load(Ordering::SeqCst) {
                return;
            }

            let loaded = (|| -> Option<(
                String,
                Option<i32>,
                Option<String>,
                Option<String>,
                bool,
                String,
                String,
                bool,
                bool,
                bool,
            )> {
                let conn = open_default_db().ok()?;
                let g = db::get_game(&conn, &game_id).ok()??;
                let year = smart_match::extract_release_year(g.release_date.as_deref());
                let steam_id = g.sources.as_ref().and_then(|srcs| {
                    srcs.iter()
                        .find(|s| s.launcher_type == "steam")
                        .and_then(|s| s.external_app_id.clone())
                });
                let gog_id = g.sources.as_ref().and_then(|srcs| {
                    srcs.iter()
                        .find(|s| s.launcher_type == "gog")
                        .and_then(|s| s.external_app_id.clone())
                });
                let primary_src = g.sources.as_ref().and_then(|srcs| {
                    srcs.iter()
                        .find(|s| s.is_default)
                        .or_else(|| srcs.first())
                });
                let is_rom = g
                    .sources
                    .as_ref()
                    .map(|srcs| srcs.iter().any(|s| s.launcher_type == "emulator"))
                    .unwrap_or(false);
                let primary_launcher = if is_rom {
                    "emulator".to_string()
                } else {
                    primary_src
                        .map(|s| s.launcher_type.clone())
                        .unwrap_or_else(|| "custom".to_string())
                };
                let platform_label = primary_src
                    .map(|s| s.platform_label.clone())
                    .unwrap_or_default();
                Some((
                    g.title,
                    year,
                    steam_id,
                    gog_id,
                    is_rom,
                    primary_launcher,
                    platform_label,
                    g.poster_path.is_none(),
                    g.hero_path.is_none(),
                    g.logo_path.is_none(),
                ))
            })();

            let Some((
                title,
                release_year,
                steam_app_id,
                gog_product_id,
                is_rom,
                primary_launcher,
                platform_label,
                missing_poster,
                missing_hero,
                missing_logo,
            )) = loaded
            else {
                let done = done_counter.fetch_add(1, Ordering::SeqCst) + 1;
                let progress = StoreSyncStatus {
                    store,
                    phase: "fetching_metadata".to_string(),
                    is_running: true,
                    progress_current: done,
                    progress_total: total,
                    last_synced_at: None,
                    game_count: total,
                    error_message: None,
                    detail_message: None,
                };
                persist_and_emit_sync_status(&app_handle, &progress);
                return;
            };

            let route = resolve_route_for_launcher(&routes_map, &primary_launcher);
            let meta_res = metadata::fetch_game_metadata_with_route(
                &title,
                release_year,
                steam_app_id.as_deref(),
                gog_product_id.as_deref(),
                is_rom,
                &route,
            )
            .await;

            if SYNC_CANCEL.load(Ordering::SeqCst) {
                return;
            }

            if let Ok(meta) = meta_res {
                let want_poster = overwrite_artwork || missing_poster;
                let want_hero = overwrite_artwork || missing_hero;
                let want_logo = overwrite_artwork || missing_logo;

                let poster_fut = async {
                    if want_poster {
                        if let Some(ref url) = meta.steam_poster_url {
                            match artwork::import_auto_poster_from_url(url, &game_id).await {
                                Ok(p) => Some(p.full_path),
                                Err(_) if url.ends_with("library_600x900_2x.jpg") => {
                                    let fallback_url =
                                        url.replace("library_600x900_2x.jpg", "library_600x900.jpg");
                                    artwork::import_auto_poster_from_url(&fallback_url, &game_id)
                                        .await
                                        .ok()
                                        .map(|p| p.full_path)
                                }
                                Err(_) => None,
                            }
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                };
                let hero_fut = async {
                    if want_hero {
                        if let Some(ref url) = meta.steam_hero_url {
                            artwork::import_artwork_from_url(url, "hero", &game_id)
                                .await
                                .ok()
                                .map(|p| p.full_path)
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                };
                let logo_fut = async {
                    if want_logo {
                        if let Some(ref url) = meta.steam_logo_url {
                            artwork::import_artwork_from_url(url, "logo", &game_id)
                                .await
                                .ok()
                                .map(|p| p.full_path)
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                };
                let (poster_path, hero_path, logo_path) =
                    tokio::join!(poster_fut, hero_fut, logo_fut);

                if let Ok(conn) = open_default_db() {
                    if let Ok(Some(mut g)) = db::get_game(&conn, &game_id) {
                        if let Some(ref d) = meta.description {
                            if !d.trim().is_empty() {
                                g.description = Some(d.clone());
                            }
                        }
                        if let Some(ref rd) = meta.release_date {
                            if let Some(normalized) = metadata::normalize_release_date_iso(rd)
                                .or_else(|| {
                                    let t = rd.trim();
                                    if t.is_empty() {
                                        None
                                    } else {
                                        Some(t.to_string())
                                    }
                                })
                            {
                                g.release_date = Some(normalized);
                            }
                        }
                        if let Some(ref dev) = meta.developer {
                            if !dev.trim().is_empty() {
                                g.developer = Some(dev.clone());
                            }
                        }
                        if let Some(ref pub_name) = meta.publisher {
                            if !pub_name.trim().is_empty() {
                                g.publisher = Some(pub_name.clone());
                            }
                        }
                        if let Some(ref cs) = meta.controller_support {
                            g.controller_support = normalize_controller_support(Some(cs));
                        }
                        if (overwrite_artwork || g.poster_path.is_none()) && poster_path.is_some() {
                            g.poster_path = poster_path;
                        }
                        if (overwrite_artwork || g.hero_path.is_none()) && hero_path.is_some() {
                            g.hero_path = hero_path;
                        }
                        if (overwrite_artwork || g.logo_path.is_none()) && logo_path.is_some() {
                            g.logo_path = logo_path;
                        }
                        if !g.is_generation_manual_override {
                            g.generation_id = compute_game_generation(
                                is_rom,
                                &platform_label,
                                g.release_date.as_deref(),
                                &gen_rules,
                            );
                        }
                        g.metadata_json = serde_json::to_string(&meta).ok();
                        let _ = apply_franchise_and_collection(
                            &conn,
                            &mut g,
                            meta.franchise_name.as_deref(),
                        );
                    }
                }
            }

            let done = done_counter.fetch_add(1, Ordering::SeqCst) + 1;
            let progress = StoreSyncStatus {
                store,
                phase: "fetching_metadata".to_string(),
                is_running: true,
                progress_current: done,
                progress_total: total,
                last_synced_at: None,
                game_count: total,
                error_message: None,
                detail_message: Some(title),
            };
            persist_and_emit_sync_status(&app_handle, &progress);
            let should_emit = if let Ok(mut guard) = last_emit.lock() {
                if done % 15 == 0 || guard.elapsed() >= std::time::Duration::from_secs(2) {
                    *guard = std::time::Instant::now();
                    true
                } else {
                    false
                }
            } else {
                done % 15 == 0
            };
            if should_emit {
                emit_library_updated(&app_handle);
            }
        });
    }

    while let Some(_res) = join_set.join_next().await {}

    let was_cancelled = SYNC_CANCEL.load(Ordering::SeqCst);
    let final_done = if was_cancelled {
        completed.load(Ordering::SeqCst)
    } else {
        total
    };
    let finished = StoreSyncStatus {
        store: status_key,
        phase: if was_cancelled {
            "cancelled".to_string()
        } else {
            "complete".to_string()
        },
        is_running: false,
        progress_current: final_done,
        progress_total: total,
        last_synced_at: if was_cancelled {
            None
        } else {
            Some(Utc::now().to_rfc3339())
        },
        game_count: total,
        error_message: None,
        detail_message: if was_cancelled {
            Some("Metadata update cancelled".to_string())
        } else {
            None
        },
    };
    persist_and_emit_sync_status(&app, &finished);
    emit_library_updated(&app);
    Ok(finished)
}

// Safeguard: bulk_update_selected_metadata only updates `games` rows matching valid game IDs;
// it never modifies `series` (collection) metadata, poster, hero, logo, or overview fields.
#[tauri::command]
pub async fn bulk_update_selected_metadata(
    app: AppHandle,
    request: BulkSelectedMetadataRequest,
) -> Result<StoreSyncStatus, String> {
    let _job_guard = JobGuard::try_acquire()?;
    SYNC_CANCEL.store(false, Ordering::SeqCst);

    let status_key = "bulk_selected".to_string();
    let source_norm = request.source.trim().to_ascii_lowercase();
    let is_artwork_only = source_norm == "steamgriddb";
    let overwrite_existing = request.overwrite_existing;

    let mut seen_ids = HashSet::new();
    let mut game_ids = Vec::new();
    for raw in &request.game_ids {
        let trimmed = raw.trim();
        if !trimmed.is_empty() && seen_ids.insert(trimmed.to_string()) {
            game_ids.push(trimmed.to_string());
        }
    }

    let fields: HashSet<String> = request
        .fields
        .iter()
        .map(|f| f.trim().to_ascii_lowercase())
        .filter(|f| !f.is_empty())
        .collect();

    if game_ids.is_empty() || fields.is_empty() {
        let done = StoreSyncStatus {
            store: status_key,
            phase: "complete".to_string(),
            is_running: false,
            progress_current: 0,
            progress_total: 0,
            last_synced_at: Some(Utc::now().to_rfc3339()),
            game_count: 0,
            error_message: None,
            detail_message: Some("No matching games or fields selected".to_string()),
        };
        persist_and_emit_sync_status(&app, &done);
        return Ok(done);
    }

    let want_release_date = !is_artwork_only && fields.contains("release_date");
    let want_developer = !is_artwork_only && fields.contains("developer");
    let want_publisher = !is_artwork_only && fields.contains("publisher");
    let want_franchise = !is_artwork_only && fields.contains("franchise");
    let want_controller = !is_artwork_only && fields.contains("controller_support");
    let want_description = !is_artwork_only && fields.contains("description");
    let want_poster = fields.contains("poster");
    let want_hero = fields.contains("hero");
    let want_logo = fields.contains("logo");
    let need_artwork = want_poster || want_hero || want_logo;

    let prep_res = (|| -> Result<_, String> {
        let conn = open_default_db()?;
        let settings = db::get_app_settings(&conn)?;
        let routes = if settings.source_metadata_routes.is_empty() {
            default_source_metadata_routes()
        } else {
            settings.source_metadata_routes.clone()
        };
        Ok((routes, settings.generations))
    })();

    let (routes, generations) = match prep_res {
        Ok(v) => v,
        Err(err) => {
            let failed = StoreSyncStatus {
                store: status_key,
                phase: "error".to_string(),
                is_running: false,
                progress_current: 0,
                progress_total: 0,
                last_synced_at: None,
                game_count: 0,
                error_message: Some(err.clone()),
                detail_message: None,
            };
            persist_and_emit_sync_status(&app, &failed);
            return Err(err);
        }
    };

    let total = game_ids.len() as i32;
    let started = StoreSyncStatus {
        store: status_key.clone(),
        phase: "fetching_metadata".to_string(),
        is_running: true,
        progress_current: 0,
        progress_total: total,
        last_synced_at: None,
        game_count: total,
        error_message: None,
        detail_message: None,
    };
    persist_and_emit_sync_status(&app, &started);

    let semaphore = Arc::new(tokio::sync::Semaphore::new(6));
    let completed = Arc::new(AtomicI32::new(0));
    let last_library_emit = Arc::new(std::sync::Mutex::new(std::time::Instant::now()));
    let mut join_set = tokio::task::JoinSet::new();

    for gid in game_ids {
        if SYNC_CANCEL.load(Ordering::SeqCst) {
            break;
        }

        let sem = Arc::clone(&semaphore);
        let done_counter = Arc::clone(&completed);
        let last_emit = Arc::clone(&last_library_emit);
        let app_handle = app.clone();
        let store = status_key.clone();
        let game_id = gid;
        let routes_map = routes.clone();
        let gen_rules = generations.clone();
        let src = source_norm.clone();

        join_set.spawn(async move {
            let Ok(_permit) = sem.acquire_owned().await else {
                return;
            };
            if SYNC_CANCEL.load(Ordering::SeqCst) {
                return;
            }

            let loaded = (|| -> Option<(
                String,
                Option<i32>,
                Option<String>,
                Option<String>,
                bool,
                String,
                String,
                bool,
                bool,
                bool,
            )> {
                let conn = open_default_db().ok()?;
                let g = db::get_game(&conn, &game_id).ok()??;
                let year = smart_match::extract_release_year(g.release_date.as_deref());
                let steam_id = g.sources.as_ref().and_then(|srcs| {
                    srcs.iter()
                        .find(|s| s.launcher_type == "steam")
                        .and_then(|s| s.external_app_id.clone())
                });
                let gog_id = g.sources.as_ref().and_then(|srcs| {
                    srcs.iter()
                        .find(|s| s.launcher_type == "gog")
                        .and_then(|s| s.external_app_id.clone())
                });
                let primary_src = g.sources.as_ref().and_then(|srcs| {
                    srcs.iter()
                        .find(|s| s.is_default)
                        .or_else(|| srcs.first())
                });
                let is_rom = g
                    .sources
                    .as_ref()
                    .map(|srcs| srcs.iter().any(|s| s.launcher_type == "emulator"))
                    .unwrap_or(false);
                let primary_launcher = if is_rom {
                    "emulator".to_string()
                } else {
                    primary_src
                        .map(|s| s.launcher_type.clone())
                        .unwrap_or_else(|| "custom".to_string())
                };
                let platform_label = primary_src
                    .map(|s| s.platform_label.clone())
                    .unwrap_or_default();
                Some((
                    g.title,
                    year,
                    steam_id,
                    gog_id,
                    is_rom,
                    primary_launcher,
                    platform_label,
                    g.poster_path.is_none(),
                    g.hero_path.is_none(),
                    g.logo_path.is_none(),
                ))
            })();

            let Some((
                title,
                release_year,
                steam_app_id,
                gog_product_id,
                is_rom,
                primary_launcher,
                platform_label,
                missing_poster,
                missing_hero,
                missing_logo,
            )) = loaded
            else {
                let done = done_counter.fetch_add(1, Ordering::SeqCst) + 1;
                let progress = StoreSyncStatus {
                    store,
                    phase: "fetching_metadata".to_string(),
                    is_running: true,
                    progress_current: done,
                    progress_total: total,
                    last_synced_at: None,
                    game_count: total,
                    error_message: None,
                    detail_message: None,
                };
                persist_and_emit_sync_status(&app_handle, &progress);
                return;
            };

            let route = resolve_route_for_launcher(&routes_map, &primary_launcher);
            let meta_res = metadata::fetch_selected_source_metadata(
                &src,
                &title,
                release_year,
                steam_app_id.as_deref(),
                gog_product_id.as_deref(),
                is_rom,
                &route,
                want_controller,
                want_franchise,
                need_artwork,
            )
            .await;

            if SYNC_CANCEL.load(Ordering::SeqCst) {
                return;
            }

            if let Ok((meta, art)) = meta_res {
                let dl_poster = want_poster && (overwrite_existing || missing_poster);
                let dl_hero = want_hero && (overwrite_existing || missing_hero);
                let dl_logo = want_logo && (overwrite_existing || missing_logo);

                let poster_url = if src == "steamgriddb" {
                    art.posters
                        .first()
                        .map(|c| c.url.as_str())
                        .or(meta.steam_poster_url.as_deref())
                } else {
                    meta.steam_poster_url
                        .as_deref()
                        .or_else(|| art.posters.first().map(|c| c.url.as_str()))
                };
                let hero_url = if src == "steamgriddb" {
                    art.heroes
                        .first()
                        .map(|c| c.url.as_str())
                        .or(meta.steam_hero_url.as_deref())
                } else {
                    meta.steam_hero_url
                        .as_deref()
                        .or_else(|| art.heroes.first().map(|c| c.url.as_str()))
                };
                let logo_url = if src == "steamgriddb" {
                    art.logos
                        .first()
                        .map(|c| c.url.as_str())
                        .or(meta.steam_logo_url.as_deref())
                } else {
                    meta.steam_logo_url
                        .as_deref()
                        .or_else(|| art.logos.first().map(|c| c.url.as_str()))
                };

                let poster_fut = async {
                    if dl_poster {
                        if let Some(url) = poster_url {
                            match artwork::import_auto_poster_from_url(url, &game_id).await {
                                Ok(p) => Some(p.full_path),
                                Err(_) if url.ends_with("library_600x900_2x.jpg") => {
                                    let fallback_url =
                                        url.replace("library_600x900_2x.jpg", "library_600x900.jpg");
                                    artwork::import_auto_poster_from_url(&fallback_url, &game_id)
                                        .await
                                        .ok()
                                        .map(|p| p.full_path)
                                }
                                Err(_) => None,
                            }
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                };
                let hero_fut = async {
                    if dl_hero {
                        if let Some(url) = hero_url {
                            artwork::import_artwork_from_url(url, "hero", &game_id)
                                .await
                                .ok()
                                .map(|p| p.full_path)
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                };
                let logo_fut = async {
                    if dl_logo {
                        if let Some(url) = logo_url {
                            artwork::import_artwork_from_url(url, "logo", &game_id)
                                .await
                                .ok()
                                .map(|p| p.full_path)
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                };
                let (poster_path, hero_path, logo_path) =
                    tokio::join!(poster_fut, hero_fut, logo_fut);

                if let Ok(conn) = open_default_db() {
                    if let Ok(Some(mut game)) = db::get_game(&conn, &game_id) {
                        if want_release_date {
                            if let Some(ref rd) = meta.release_date {
                                if let Some(normalized) = metadata::normalize_release_date_iso(rd)
                                    .or_else(|| {
                                        let t = rd.trim();
                                        if t.is_empty() {
                                            None
                                        } else {
                                            Some(t.to_string())
                                        }
                                    })
                                {
                                    if overwrite_existing || game.release_date.is_none() {
                                        game.release_date = Some(normalized);
                                        if !game.is_generation_manual_override {
                                            game.generation_id = compute_game_generation(
                                                is_rom,
                                                &platform_label,
                                                game.release_date.as_deref(),
                                                &gen_rules,
                                            );
                                        }
                                    }
                                }
                            }
                        }

                        if want_developer {
                            if let Some(ref dev) = meta.developer {
                                let trimmed = dev.trim();
                                let existing_blank = game
                                    .developer
                                    .as_deref()
                                    .map(|s| s.trim().is_empty())
                                    .unwrap_or(true);
                                if !trimmed.is_empty() && (overwrite_existing || existing_blank) {
                                    game.developer = Some(trimmed.to_string());
                                }
                            }
                        }

                        if want_publisher {
                            if let Some(ref pub_name) = meta.publisher {
                                let trimmed = pub_name.trim();
                                let existing_blank = game
                                    .publisher
                                    .as_deref()
                                    .map(|s| s.trim().is_empty())
                                    .unwrap_or(true);
                                if !trimmed.is_empty() && (overwrite_existing || existing_blank) {
                                    game.publisher = Some(trimmed.to_string());
                                }
                            }
                        }

                        if want_description {
                            if let Some(ref desc) = meta.description {
                                let trimmed = desc.trim();
                                let existing_blank = game
                                    .description
                                    .as_deref()
                                    .map(|s| s.trim().is_empty())
                                    .unwrap_or(true);
                                if !trimmed.is_empty() && (overwrite_existing || existing_blank) {
                                    game.description = Some(trimmed.to_string());
                                }
                            }
                        }

                        if want_controller {
                            if let Some(ref cs) = meta.controller_support {
                                let norm = normalize_controller_support(Some(cs));
                                if overwrite_existing
                                    || (game.controller_support != "controller"
                                        && norm == "controller")
                                {
                                    game.controller_support = norm;
                                }
                            }
                        }

                        if want_poster
                            && (overwrite_existing || game.poster_path.is_none())
                            && poster_path.is_some()
                        {
                            game.poster_path = poster_path;
                        }
                        if want_hero
                            && (overwrite_existing || game.hero_path.is_none())
                            && hero_path.is_some()
                        {
                            game.hero_path = hero_path;
                        }
                        if want_logo
                            && (overwrite_existing || game.logo_path.is_none())
                            && logo_path.is_some()
                        {
                            game.logo_path = logo_path;
                        }

                        let existing_franchise_blank = game
                            .franchise
                            .as_deref()
                            .map(|s| s.trim().is_empty())
                            .unwrap_or(true);
                        if want_franchise
                            && !game.is_franchise_locked
                            && (overwrite_existing || existing_franchise_blank)
                        {
                            let _ = apply_franchise_and_collection(
                                &conn,
                                &mut game,
                                meta.franchise_name.as_deref(),
                            );
                        } else {
                            let _ = db::update_game(&conn, &game);
                        }
                    }
                }
            }

            let done = done_counter.fetch_add(1, Ordering::SeqCst) + 1;
            let progress = StoreSyncStatus {
                store,
                phase: "fetching_metadata".to_string(),
                is_running: true,
                progress_current: done,
                progress_total: total,
                last_synced_at: None,
                game_count: total,
                error_message: None,
                detail_message: Some(title),
            };
            persist_and_emit_sync_status(&app_handle, &progress);
            let should_emit = if let Ok(mut guard) = last_emit.lock() {
                if done % 15 == 0 || guard.elapsed() >= std::time::Duration::from_millis(1500) {
                    *guard = std::time::Instant::now();
                    true
                } else {
                    false
                }
            } else {
                done % 15 == 0
            };
            if should_emit {
                emit_library_updated(&app_handle);
            }
        });
    }

    while let Some(_res) = join_set.join_next().await {}

    let was_cancelled = SYNC_CANCEL.load(Ordering::SeqCst);
    let final_done = if was_cancelled {
        completed.load(Ordering::SeqCst)
    } else {
        total
    };
    let finished = StoreSyncStatus {
        store: status_key,
        phase: if was_cancelled {
            "cancelled".to_string()
        } else {
            "complete".to_string()
        },
        is_running: false,
        progress_current: final_done,
        progress_total: total,
        last_synced_at: if was_cancelled {
            None
        } else {
            Some(Utc::now().to_rfc3339())
        },
        game_count: total,
        error_message: None,
        detail_message: if was_cancelled {
            Some("Metadata update cancelled".to_string())
        } else {
            None
        },
    };
    persist_and_emit_sync_status(&app, &finished);
    emit_library_updated(&app);
    Ok(finished)
}

#[tauri::command]
pub async fn search_metadata_by_source(
    query: String,
    source: String,
) -> Result<Vec<MetadataSearchResult>, String> {
    metadata::search_metadata_by_source(&query, &source).await
}

#[tauri::command]
pub async fn fetch_steamgriddb_game_artwork(
    steamgriddb_game_id: String,
) -> Result<ArtworkCandidates, String> {
    metadata::fetch_steamgriddb_artwork_by_game_id(&steamgriddb_game_id).await
}

#[tauri::command]
pub async fn enrich_metadata_search_result(
    result: MetadataSearchResult,
) -> Result<MetadataSearchResult, String> {
    let mut enriched = metadata::enrich_search_result_details(&result).await;
    if let Some(ref rd) = enriched.release_date {
        if let Some(normalized) = metadata::normalize_release_date_iso(rd) {
            enriched.release_date = Some(normalized);
        }
    }
    Ok(enriched)
}

#[tauri::command]
pub async fn apply_metadata_search_result(
    app: AppHandle,
    game_id: String,
    result: MetadataSearchResult,
    apply_fields: bool,
    apply_media: bool,
    selected_fields: Option<Vec<String>>,
) -> Result<Game, String> {
    let wants = |key: &str, fallback: bool| -> bool {
        match selected_fields.as_deref() {
            Some(list) => list.iter().any(|k| k == key),
            None => fallback,
        }
    };

    let enriched = metadata::enrich_search_result_details(&result).await;

    let want_poster = wants("poster", apply_media);
    let want_hero = wants("hero", apply_media);
    let want_logo = wants("logo", apply_media);

    let (poster_path, hero_path, logo_path) = if want_poster || want_hero || want_logo {
        let poster_fut = async {
            if want_poster {
                if let Some(ref url) = enriched.cover_url {
                    match artwork::import_artwork_from_url(url, "poster", &game_id).await {
                        Ok(p) => Some(p.full_path),
                        Err(_) if url.ends_with("library_600x900_2x.jpg") => {
                            let fallback_url =
                                url.replace("library_600x900_2x.jpg", "library_600x900.jpg");
                            artwork::import_artwork_from_url(&fallback_url, "poster", &game_id)
                                .await
                                .ok()
                                .map(|p| p.full_path)
                        }
                        Err(_) => None,
                    }
                } else {
                    None
                }
            } else {
                None
            }
        };
        let hero_fut = async {
            if want_hero {
                if let Some(ref url) = enriched.hero_url {
                    artwork::import_artwork_from_url(url, "hero", &game_id)
                        .await
                        .ok()
                        .map(|p| p.full_path)
                } else {
                    None
                }
            } else {
                None
            }
        };
        let logo_fut = async {
            if want_logo {
                if let Some(ref url) = enriched.logo_url {
                    artwork::import_artwork_from_url(url, "logo", &game_id)
                        .await
                        .ok()
                        .map(|p| p.full_path)
                } else {
                    None
                }
            } else {
                None
            }
        };
        tokio::join!(poster_fut, hero_fut, logo_fut)
    } else {
        (None, None, None)
    };

    let conn = open_default_db()?;
    let mut game = db::get_game(&conn, &game_id)?.ok_or_else(|| "Game not found".to_string())?;
    let settings = db::get_app_settings(&conn)?;

    let primary_src = game.sources.as_ref().and_then(|srcs| {
        srcs.iter()
            .find(|s| s.is_default)
            .or_else(|| srcs.first())
    });
    let platform_label = primary_src
        .map(|s| s.platform_label.clone())
        .unwrap_or_default();
    let is_rom = game
        .sources
        .as_ref()
        .map(|srcs| srcs.iter().any(|s| s.launcher_type == "emulator"))
        .unwrap_or(false);

    if wants("release_date", apply_fields) {
        if let Some(ref rd) = enriched.release_date {
            if let Some(normalized) = metadata::normalize_release_date_iso(rd).or_else(|| {
                let t = rd.trim();
                if t.is_empty() {
                    None
                } else {
                    Some(t.to_string())
                }
            }) {
                game.release_date = Some(normalized);
            }
        }
        if !game.is_generation_manual_override {
            game.generation_id = compute_game_generation(
                is_rom,
                &platform_label,
                game.release_date.as_deref(),
                &settings.generations,
            );
        }
    }
    if wants("developer", apply_fields) {
        if let Some(ref dev) = enriched.developer {
            if !dev.trim().is_empty() {
                game.developer = Some(dev.trim().to_string());
            }
        }
    }
    if wants("publisher", apply_fields) {
        if let Some(ref pub_name) = enriched.publisher {
            if !pub_name.trim().is_empty() {
                game.publisher = Some(pub_name.trim().to_string());
            }
        }
    }
    if wants("description", apply_fields) {
        if let Some(ref desc) = enriched.description {
            if !desc.trim().is_empty() {
                game.description = Some(desc.trim().to_string());
            }
        }
    }
    if wants("controller_support", apply_fields) {
        if let Some(ref cs) = enriched.controller_support {
            game.controller_support = normalize_controller_support(Some(cs));
        }
    }

    if want_poster {
        if let Some(p) = poster_path {
            game.poster_path = Some(p);
        }
    }
    if want_hero {
        if let Some(h) = hero_path {
            game.hero_path = Some(h);
        }
    }
    if want_logo {
        if let Some(l) = logo_path {
            game.logo_path = Some(l);
        }
    }

    if selected_fields.is_some() {
        if wants("franchise", false) {
            game.franchise = enriched
                .franchise_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from);
            db::update_game(&conn, &game)?;
            if !game.is_series_manual_override {
                if let Some(ref f) = game.franchise {
                    let _ = db::assign_game_to_franchise_collection(&conn, &game.id, f);
                }
            }
        } else {
            db::update_game(&conn, &game)?;
        }
    } else if apply_fields {
        apply_franchise_and_collection(&conn, &mut game, enriched.franchise_name.as_deref())?;
    } else {
        db::update_game(&conn, &game)?;
    }

    let reloaded = db::get_game(&conn, &game_id)?.ok_or_else(|| "Game not found".to_string())?;
    emit_library_updated(&app);
    Ok(reloaded)
}

#[tauri::command]
pub fn save_credential(key: String, value: String) -> Result<(), String> {
    credentials::save_secret(&key, &value)
}

#[tauri::command]
pub fn delete_credential(key: String) -> Result<(), String> {
    credentials::delete_secret(&key)
}

#[tauri::command]
pub fn has_credential(key: String) -> bool {
    credentials::has_secret(&key)
}

#[tauri::command]
pub async fn test_igdb_connection() -> Result<bool, String> {
    metadata::test_igdb_connection().await
}

#[tauri::command]
pub async fn test_steamgriddb_connection() -> Result<bool, String> {
    metadata::test_steamgriddb_connection().await
}

// ---------------------------------------------------------------------------
// Blacklist (NEVER deletes files on disk!)
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn list_blacklisted_items() -> Result<Vec<BlacklistedItem>, String> {
    let conn = open_default_db()?;
    db::list_blacklisted_items(&conn)
}

#[tauri::command]
pub fn blacklist_game(
    game_id: String,
    source_type: String,
    identifier: String,
    title: String,
) -> Result<BlacklistedItem, String> {
    let conn = open_default_db()?;
    let entry = BlacklistGameEntry {
        game_id,
        source_type,
        identifier,
        title,
    };
    let mut created = db::blacklist_games_batch(&conn, &[entry])?;
    created
        .pop()
        .ok_or_else(|| "Failed to create blacklist entry".to_string())
}

#[tauri::command]
pub fn blacklist_games_batch(items: Vec<BlacklistGameEntry>) -> Result<Vec<BlacklistedItem>, String> {
    let conn = open_default_db()?;
    db::blacklist_games_batch(&conn, &items)
}

#[tauri::command]
pub fn remove_blacklisted_item(id: String) -> Result<(), String> {
    let conn = open_default_db()?;
    db::remove_blacklisted_item(&conn, &id)
}

#[tauri::command]
pub fn clear_blacklist() -> Result<usize, String> {
    let conn = open_default_db()?;
    db::clear_blacklist(&conn)
}

// ---------------------------------------------------------------------------
// Settings, Generations & Backup / Restore
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn get_app_settings() -> Result<AppSettings, String> {
    let conn = open_default_db()?;
    let mut settings = db::get_app_settings(&conn)?;
    settings.has_igdb_credentials =
        credentials::has_secret("igdb_client_id") && credentials::has_secret("igdb_client_secret");
    settings.has_steamgriddb_key = credentials::has_secret("steamgriddb_api_key");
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
    let generations_changed = db::get_app_settings(&conn)
        .map(|prev| prev.generations != settings.generations)
        .unwrap_or(false);
    db::save_app_settings(&conn, &settings)?;
    if generations_changed {
        if let Ok(updated) = db::recompute_all_generations(&conn, &settings.generations) {
            if updated > 0 {
                emit_library_updated(&app);
            }
        }
    }
    apply_windows_autostart(settings.start_with_windows, settings.start_minimized)?;
    Ok(())
}

#[tauri::command]
pub fn recompute_generations() -> Result<usize, String> {
    let conn = open_default_db()?;
    let settings = db::get_app_settings(&conn)?;
    db::recompute_all_generations(&conn, &settings.generations)
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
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
            copy_dir_recursive(&from, &to)?;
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
pub fn backup_library(dest_path: String, include_artwork: bool) -> Result<BackupResult, String> {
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
        backup_path: dest_path,
        included_artwork,
        size_bytes,
    })
}

#[tauri::command]
pub fn restore_library(src_path: String) -> Result<u64, String> {
    SYNC_CANCEL.store(true, Ordering::SeqCst);
    let _job = JobGuard::try_acquire()?;
    let src = Path::new(&src_path);
    let size_bytes = db::restore_database(src, &db_path())?;
    if let Some(art_src) = sibling_artwork_dir(src) {
        if art_src.exists() && art_src.is_dir() {
            let art_dest = artwork::artwork_cache_dir();
            copy_dir_recursive(&art_src, &art_dest)?;
        }
    }
    Ok(size_bytes)
}

#[tauri::command]
pub fn list_auto_backups() -> Result<Vec<AutoBackupEntry>, String> {
    db::list_auto_backups(&auto_backups_dir())
}

#[tauri::command]
pub fn run_auto_backup_now() -> Result<Option<AutoBackupEntry>, String> {
    let src = db_path();
    if !src.exists() {
        let _ = open_default_db()?;
    }
    db::run_daily_auto_backup(&src, &auto_backups_dir(), 5, true)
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
    request_shutdown_cleanup(&app);
    app.exit(0);
    Ok(())
}
