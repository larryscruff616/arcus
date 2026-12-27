//! Tauri v2 IPC Command Handlers for Arcus v0.4.0.

use crate::artwork;
use crate::credentials;
use crate::db;
use crate::launchers;
use crate::metadata;
use crate::models::{
    compute_game_generation, default_source_metadata_routes, normalize_controller_support,
    AppSettings, AppUpdateInfo, ArtworkCandidates, ArtworkPaths, BackupResult, BannerManifest,
    BannerUpdateStatus, BlacklistGameEntry, BlacklistedItem, BulkUpdateGamesRequest, Category,
    CreateManualGameRequest, DetectedEmulator, Emulator, EmulatorUpdateInfo, FetchedMetadata, Game,
    GameSource, GenerationRule, LibraryPayload, MetadataSearchResult, Series, SmartMatchResult,
    SourceMetadataRoute, StoreConnectionSettings, StoreSyncStatus, SyncStatus,
};
use crate::smart_match::{self, MatchCandidate};
use crate::updater;
use chrono::Utc;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager};

const PLAYNITE_EMULATORS_RAW_BASE: &str =
    "https://raw.githubusercontent.com/JosefNemec/Playnite/master/source/Playnite/Emulation/Emulators";

static SYNC_CANCEL: AtomicBool = AtomicBool::new(false);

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
        })
}

fn db_path() -> PathBuf {
    db::default_db_path()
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

fn run_smart_match_internal(conn: &rusqlite::Connection) -> Result<Vec<SmartMatchResult>, String> {
    let games = db::list_games(conn, true)?;
    let candidates: Vec<MatchCandidate> = games
        .into_iter()
        .map(|g| {
            let (franchise_name, external_franchise_id, is_non_numbered, source_kind) =
                if let Some(meta_str) = &g.metadata_json {
                    if let Ok(meta) = serde_json::from_str::<FetchedMetadata>(meta_str) {
                        (
                            meta.franchise_name,
                            meta.external_franchise_id,
                            meta.is_non_numbered_mainline,
                            meta.source,
                        )
                    } else {
                        (None, None, false, "none".to_string())
                    }
                } else {
                    (None, None, false, "none".to_string())
                };
            MatchCandidate {
                game_id: g.id,
                title: g.title,
                release_date: g.release_date,
                franchise_name,
                external_franchise_id,
                is_non_numbered_mainline: is_non_numbered,
                is_manual_override: g.is_series_manual_override,
                existing_series_id: g.series_id,
                source_kind,
            }
        })
        .collect();

    let results = smart_match::resolve_series_batch(&candidates);
    db::apply_smart_match_results(conn, &results)
}

#[tauri::command]
pub fn health_check() -> &'static str {
    "ok"
}

// ---------------------------------------------------------------------------
// Native File & Folder Dialogs (rfd)
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn pick_file(title: String, extensions: Vec<String>) -> Result<Option<String>, String> {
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
    Ok(dialog.pick_file().map(|p| p.to_string_lossy().to_string()))
}

#[tauri::command]
pub fn pick_folder(title: String) -> Result<Option<String>, String> {
    Ok(rfd::FileDialog::new()
        .set_title(&title)
        .pick_folder()
        .map(|p| p.to_string_lossy().to_string()))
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
    db::update_game(&conn, &game)
}

#[tauri::command]
pub fn bulk_update_games(request: BulkUpdateGamesRequest) -> Result<(), String> {
    let conn = open_default_db()?;
    db::bulk_update_games(&conn, &request)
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

    let pid = launchers::launch_source(&source, emulator.as_ref())?;

    let _ = db::record_game_launched(&conn, &game_id);
    let _ = crate::jump_list::update_jump_list(&conn);
    crate::rebuild_tray_menu(&app);

    if let Ok(settings) = db::get_app_settings(&conn) {
        if let Some(win) = app.get_webview_window("main") {
            match settings.on_game_launch.as_str() {
                "minimize" | "minimize_to_tray" => {
                    let _ = win.minimize();
                }
                _ => {}
            }
        }
    }

    Ok(pid)
}

#[tauri::command]
pub fn install_game(game_id: String, source_id: Option<String>) -> Result<(), String> {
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

    launchers::install_source(&source)
}

#[tauri::command]
pub fn uninstall_game(game_id: String, source_id: Option<String>) -> Result<(), String> {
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

    launchers::uninstall_source(&source)
}

#[tauri::command]
pub fn open_install_folder(path: String) -> Result<(), String> {
    let target = Path::new(&path);
    if !target.exists() {
        return Err(format!("Install folder does not exist: {}", path));
    }

    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(target)
            .spawn()
            .map_err(|e| format!("Failed to open Explorer: {}", e))?;
        return Ok(());
    }

    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(target)
            .spawn()
            .map_err(|e| format!("Failed to open Finder: {}", e))?;
        return Ok(());
    }

    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(target)
            .spawn()
            .map_err(|e| format!("Failed to open folder: {}", e))?;
        Ok(())
    }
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
    let _ = std::fs::remove_dir_all(&profile_dir);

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
            credentials::save_secret(&format!("{}_token", key), t.trim())?;
        }
    }
    if let Some(ref acct) = account_id {
        if !acct.trim().is_empty() {
            credentials::save_secret(&format!("{}_account_id", key), acct.trim())?;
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
pub fn detect_emulators(
    app: AppHandle,
    search_dirs: Vec<String>,
) -> Result<Vec<DetectedEmulator>, String> {
    let defs_json = read_emulator_definitions_json(&app)?;
    launchers::detect_emulators(search_dirs, &defs_json)
}

#[tauri::command]
pub fn scan_emulator_roms(app: AppHandle, emulator_id: String) -> Result<i32, String> {
    let conn = open_default_db()?;
    let emu = db::get_emulator(&conn, &emulator_id)?
        .ok_or_else(|| "Emulator not found".to_string())?;
    let settings = db::get_app_settings(&conn)?;
    let discovered = launchers::scan_emulator_roms(&emu)?;
    let (imported, _created) =
        db::upsert_discovered_games_batch(&conn, &discovered, &settings.generations)?;
    emit_library_updated(&app);
    Ok(imported)
}

#[tauri::command]
pub async fn check_emulator_update(
    update_repo: String,
    installed_version: Option<String>,
) -> Result<EmulatorUpdateInfo, String> {
    launchers::check_emulator_update(&update_repo, installed_version.as_deref()).await
}

// ---------------------------------------------------------------------------
// Store Sync & Smart Match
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
                let icon_fut = async {
                    if let Some(ref url) = meta.icon_url {
                        artwork::import_artwork_from_url(url, "icon", &game_id)
                            .await
                            .ok()
                            .map(|p| p.full_path)
                    } else {
                        None
                    }
                };

                let (poster_path, hero_path, logo_path, icon_path) =
                    tokio::join!(poster_fut, hero_fut, logo_fut, icon_fut);

                if let Ok(conn) = open_default_db() {
                    if let Ok(Some(mut g)) = db::get_game(&conn, &game_id) {
                        if g.description.is_none() {
                            if let Some(ref d) = meta.description {
                                g.description = Some(d.clone());
                            }
                        }
                        if g.release_date.is_none() {
                            if let Some(ref rd) = meta.release_date {
                                g.release_date = Some(rd.clone());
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
                        if g.icon_path.is_none() {
                            g.icon_path = icon_path;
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
                        let _ = db::update_game(&conn, &g);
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

    let discovered_result = if store_key == "emulator" {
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
        if let Ok(conn) = open_default_db() {
            let _ = db::save_store_sync_status(&conn, &cancelled);
        }
        emit_sync_progress(&app, &cancelled);
        return Ok(cancelled);
    }

    match discovered_result {
        Ok(discovered) => {
            let (count, new_game_ids, routes, generations) = {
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
                (count, new_ids, routes, settings.generations)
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
                if let Ok(conn) = open_default_db() {
                    let _ = db::save_store_sync_status(&conn, &fetching_status);
                }
                emit_sync_progress(&app, &fetching_status);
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
            let conn = open_default_db()?;
            if !was_cancelled {
                let _ = run_smart_match_internal(&conn);
            }

            let now = Utc::now().to_rfc3339();
            let mut settings = db::get_app_settings(&conn)?;
            let entry = settings
                .stores
                .entry(store_key.clone())
                .or_insert_with(StoreConnectionSettings::default);
            if !was_cancelled {
                entry.last_synced_at = Some(now.clone());
            }
            entry.last_game_count = count;
            let _ = db::save_app_settings(&conn, &settings);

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
            db::save_store_sync_status(&conn, &done)?;
            emit_sync_progress(&app, &done);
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
            if let Ok(conn) = open_default_db() {
                let _ = db::save_store_sync_status(&conn, &failed);
            }
            emit_sync_progress(&app, &failed);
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
    sync_store_inner(app, store, include_owned, true).await
}

#[tauri::command]
pub async fn sync_all_stores(
    app: AppHandle,
    include_owned: bool,
) -> Result<Vec<StoreSyncStatus>, String> {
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
            Err(e) => results.push(StoreSyncStatus {
                store: s,
                phase: "error".to_string(),
                is_running: false,
                progress_current: 0,
                progress_total: 0,
                last_synced_at: None,
                game_count: 0,
                error_message: Some(e),
                detail_message: None,
            }),
        }
    }
    Ok(results)
}

#[tauri::command]
pub fn run_smart_match() -> Result<Vec<SmartMatchResult>, String> {
    let conn = open_default_db()?;
    run_smart_match_internal(&conn)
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
    let posters = db::get_series_member_posters(&conn, &series_id, 4)?;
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
    let posters = db::get_category_member_posters(&conn, &category_id, 4)?;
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

    let mut updated = game;
    if let Some(ref d) = meta.description {
        updated.description = Some(d.clone());
    }
    if let Some(ref rd) = meta.release_date {
        updated.release_date = Some(rd.clone());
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
            is_rom,
            &platform_label,
            updated.release_date.as_deref(),
            &generations,
        );
    }
    updated.metadata_json = serde_json::to_string(&meta).ok();

    let conn = open_default_db()?;
    db::update_game(&conn, &updated)?;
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

    let _ = enrich_new_games_with_metadata(&app, "gog", &ids, &routes, &settings.generations).await;
    emit_library_updated(&app);
}

#[tauri::command]
pub async fn search_metadata_by_source(
    query: String,
    source: String,
) -> Result<Vec<MetadataSearchResult>, String> {
    metadata::search_metadata_by_source(&query, &source).await
}

#[tauri::command]
pub async fn apply_metadata_search_result(
    app: AppHandle,
    game_id: String,
    result: MetadataSearchResult,
    apply_fields: bool,
    apply_media: bool,
) -> Result<Game, String> {
    let enriched = metadata::enrich_search_result_details(&result).await;

    let (poster_path, hero_path, logo_path, icon_path) = if apply_media {
        let poster_fut = async {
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
        };
        let hero_fut = async {
            if let Some(ref url) = enriched.hero_url {
                artwork::import_artwork_from_url(url, "hero", &game_id)
                    .await
                    .ok()
                    .map(|p| p.full_path)
            } else {
                None
            }
        };
        let logo_fut = async {
            if let Some(ref url) = enriched.logo_url {
                artwork::import_artwork_from_url(url, "logo", &game_id)
                    .await
                    .ok()
                    .map(|p| p.full_path)
            } else {
                None
            }
        };
        let icon_fut = async {
            if let Some(ref url) = enriched.icon_url {
                artwork::import_artwork_from_url(url, "icon", &game_id)
                    .await
                    .ok()
                    .map(|p| p.full_path)
            } else {
                None
            }
        };
        tokio::join!(poster_fut, hero_fut, logo_fut, icon_fut)
    } else {
        (None, None, None, None)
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

    if apply_fields {
        let title_trimmed = enriched.title.trim();
        if !title_trimmed.is_empty() {
            game.title = title_trimmed.to_string();
            game.sort_title = db::make_sort_title(title_trimmed);
        }
        if let Some(ref rd) = enriched.release_date {
            if !rd.trim().is_empty() {
                game.release_date = Some(rd.trim().to_string());
            }
        }
        if let Some(ref dev) = enriched.developer {
            if !dev.trim().is_empty() {
                game.developer = Some(dev.trim().to_string());
            }
        }
        if let Some(ref pub_name) = enriched.publisher {
            if !pub_name.trim().is_empty() {
                game.publisher = Some(pub_name.trim().to_string());
            }
        }
        if let Some(ref desc) = enriched.description {
            if !desc.trim().is_empty() {
                game.description = Some(desc.trim().to_string());
            }
        }
        if let Some(ref cs) = enriched.controller_support {
            game.controller_support = normalize_controller_support(Some(cs));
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

    if apply_media {
        if let Some(p) = poster_path {
            game.poster_path = Some(p);
        }
        if let Some(h) = hero_path {
            game.hero_path = Some(h);
        }
        if let Some(l) = logo_path {
            game.logo_path = Some(l);
        }
        if let Some(i) = icon_path {
            game.icon_path = Some(i);
        }
    }

    db::update_game(&conn, &game)?;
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
    let item = db::add_blacklisted_item(&conn, &source_type, &identifier, &title)?;
    db::delete_game_from_db(&conn, &game_id)?;
    Ok(item)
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

#[tauri::command]
pub fn save_app_settings(settings: AppSettings) -> Result<(), String> {
    let conn = open_default_db()?;
    let generations_changed = db::get_app_settings(&conn)
        .map(|prev| prev.generations != settings.generations)
        .unwrap_or(false);
    db::save_app_settings(&conn, &settings)?;
    if generations_changed {
        let _ = db::recompute_all_generations(&conn, &settings.generations);
    }
    Ok(())
}

#[tauri::command]
pub fn recompute_generations() -> Result<usize, String> {
    let conn = open_default_db()?;
    let settings = db::get_app_settings(&conn)?;
    db::recompute_all_generations(&conn, &settings.generations)
}

#[tauri::command]
pub fn backup_library(dest_path: String, include_artwork: bool) -> Result<BackupResult, String> {
    let src = db_path();
    if !src.exists() {
        let _ = open_default_db()?;
    }
    let dest = PathBuf::from(&dest_path);
    let size_bytes = db::backup_database(&src, &dest)?;
    Ok(BackupResult {
        backup_path: dest_path,
        included_artwork: include_artwork,
        size_bytes,
    })
}

#[tauri::command]
pub fn restore_library(src_path: String) -> Result<u64, String> {
    db::restore_database(Path::new(&src_path), &db_path())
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
