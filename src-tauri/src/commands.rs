//! Tauri v2 IPC Command Handlers for Arcus.

use crate::artwork;
use crate::credentials;
use crate::db;
use crate::launchers;
use crate::metadata;
use crate::models::{
    AppSettings, ArtworkCandidates, ArtworkPaths, BackupResult, BannerManifest,
    BannerUpdateStatus, BlacklistedItem, Category, CreateManualGameRequest, DetectedEmulator,
    Emulator, EmulatorUpdateInfo, FetchedMetadata, Game, GameSource, LibraryPayload, PlaySession,
    Series, SmartMatchResult, StoreSyncStatus, SyncStatus,
};
use crate::process_tracker;
use crate::smart_match::{self, MatchCandidate};
use chrono::Utc;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

fn db_path() -> PathBuf {
    db::default_db_path()
}

fn open_default_db() -> Result<rusqlite::Connection, String> {
    db::open_db(&db_path())
}

fn resolve_resource_path(app: &AppHandle, rel: &str) -> PathBuf {
    if let Ok(dir) = app.path().resource_dir() {
        let candidate = dir.join(rel);
        if candidate.exists() {
            return candidate;
        }
    }
    // Dev fallback relative to CARGO_MANIFEST_DIR
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel)
}

#[tauri::command]
pub fn health_check() -> &'static str {
    "ok"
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
// Games CRUD & Free Movement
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

/// Safe removal: deletes the DB entry ONLY and never touches files on disk.
#[tauri::command]
pub fn remove_game(game_id: String) -> Result<(), String> {
    let conn = open_default_db()?;
    db::delete_game_from_db(&conn, &game_id)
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

#[tauri::command]
pub fn list_play_sessions(game_id: String) -> Result<Vec<PlaySession>, String> {
    let conn = open_default_db()?;
    db::list_play_sessions(&conn, &game_id)
}

// ---------------------------------------------------------------------------
// Game Sources & Launching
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
pub fn launch_game(game_id: String, source_id: Option<String>) -> Result<Option<u32>, String> {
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
    let install_dir = source.install_dir.clone();
    let tracker_game_id = game_id.clone();
    let tracker_source_id = source.id.clone();
    let tracker_db_path = db_path();

    std::thread::spawn(move || {
        process_tracker::track_game_session(
            tracker_game_id,
            tracker_source_id,
            pid,
            install_dir,
            tracker_db_path,
        );
    });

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

    let install_uri = source
        .install_uri
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "No install URI available for this source".to_string())?;

    launchers::open_uri(install_uri)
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

// ---------------------------------------------------------------------------
// Emulators CRUD, Auto-Detect & ROM Scanning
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
pub fn detect_emulators(
    app: AppHandle,
    search_dirs: Vec<String>,
) -> Result<Vec<DetectedEmulator>, String> {
    let defs_path = resolve_resource_path(&app, "resources/emulators.json");
    let defs_json = std::fs::read_to_string(&defs_path)
        .map_err(|e| format!("Failed to read emulators.json: {}", e))?;
    launchers::detect_emulators(search_dirs, &defs_json)
}

#[tauri::command]
pub fn scan_emulator_roms(emulator_id: String) -> Result<i32, String> {
    let conn = open_default_db()?;
    let emu = db::get_emulator(&conn, &emulator_id)?
        .ok_or_else(|| "Emulator not found".to_string())?;
    let discovered = launchers::scan_emulator_roms(&emu)?;
    let mut imported = 0i32;
    for d in &discovered {
        if db::upsert_discovered_game(&conn, d)?.is_some() {
            imported += 1;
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

// ---------------------------------------------------------------------------
// Store Sync & Smart Match
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn get_sync_status() -> Result<SyncStatus, String> {
    let conn = open_default_db()?;
    db::get_sync_status(&conn)
}

#[tauri::command]
pub async fn sync_store(store: String, include_owned: bool) -> Result<StoreSyncStatus, String> {
    let started = StoreSyncStatus {
        store: store.clone(),
        phase: "scanning_installed".to_string(),
        is_running: true,
        progress_current: 0,
        progress_total: 0,
        last_synced_at: None,
        game_count: 0,
        error_message: None,
    };
    if let Ok(conn) = open_default_db() {
        let _ = db::save_store_sync_status(&conn, &started);
    }

    match launchers::scan_store(&store, include_owned).await {
        Ok(discovered) => {
            let conn = open_default_db()?;
            let mut count = 0i32;
            for d in &discovered {
                if db::upsert_discovered_game(&conn, d)?.is_some() {
                    count += 1;
                }
            }
            let done = StoreSyncStatus {
                store: store.clone(),
                phase: "complete".to_string(),
                is_running: false,
                progress_current: count,
                progress_total: count,
                last_synced_at: Some(Utc::now().to_rfc3339()),
                game_count: count,
                error_message: None,
            };
            db::save_store_sync_status(&conn, &done)?;
            Ok(done)
        }
        Err(err) => {
            let failed = StoreSyncStatus {
                store: store.clone(),
                phase: "error".to_string(),
                is_running: false,
                progress_current: 0,
                progress_total: 0,
                last_synced_at: None,
                game_count: 0,
                error_message: Some(err.clone()),
            };
            if let Ok(conn) = open_default_db() {
                let _ = db::save_store_sync_status(&conn, &failed);
            }
            Err(err)
        }
    }
}

#[tauri::command]
pub async fn sync_all_stores(include_owned: bool) -> Result<Vec<StoreSyncStatus>, String> {
    let stores = ["steam", "epic", "gog", "ea", "xbox", "ubisoft"];
    let mut results = Vec::new();
    for s in stores {
        match sync_store(s.to_string(), include_owned).await {
            Ok(status) => results.push(status),
            Err(e) => results.push(StoreSyncStatus {
                store: s.to_string(),
                phase: "error".to_string(),
                is_running: false,
                progress_current: 0,
                progress_total: 0,
                last_synced_at: None,
                game_count: 0,
                error_message: Some(e),
            }),
        }
    }
    Ok(results)
}

#[tauri::command]
pub fn run_smart_match() -> Result<Vec<SmartMatchResult>, String> {
    let conn = open_default_db()?;
    let games = db::list_games(&conn, true)?;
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
    db::apply_smart_match_results(&conn, &results)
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
    metadata::fetch_steamgriddb_artwork(&title, steam_app_id.as_deref()).await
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
    artwork::import_artwork_from_local_file(Path::new(&source_path), "banner", &platform_id)
}

// ---------------------------------------------------------------------------
// Metadata & Credentials
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn refetch_game_metadata(game_id: String) -> Result<FetchedMetadata, String> {
    let conn = open_default_db()?;
    let game = db::get_game(&conn, &game_id)?.ok_or_else(|| "Game not found".to_string())?;
    let release_year = smart_match::extract_release_year(game.release_date.as_deref());
    let steam_app_id = game.sources.as_ref().and_then(|srcs| {
        srcs.iter()
            .find(|s| s.launcher_type == "steam")
            .and_then(|s| s.external_app_id.clone())
    });
    let is_rom = game
        .sources
        .as_ref()
        .map(|srcs| srcs.iter().any(|s| s.launcher_type == "emulator"))
        .unwrap_or(false);

    let meta =
        metadata::fetch_game_metadata(&game.title, release_year, steam_app_id.as_deref(), is_rom)
            .await?;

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
        updated.controller_support = cs.clone();
    }
    updated.metadata_json = serde_json::to_string(&meta).ok();
    db::update_game(&conn, &updated)?;
    Ok(meta)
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
pub fn remove_blacklisted_item(id: String) -> Result<(), String> {
    let conn = open_default_db()?;
    db::remove_blacklisted_item(&conn, &id)
}

// ---------------------------------------------------------------------------
// Settings & Backup / Restore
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
    db::save_app_settings(&conn, &settings)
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
