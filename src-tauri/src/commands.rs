//! Tauri v2 IPC Command Handlers for Arcus v0.4.0.

use crate::artwork;
use crate::credentials;
use crate::db;
use crate::launchers;
use crate::metadata;
use crate::models::{
    compute_game_generation, default_source_metadata_routes, normalize_controller_support,
    AppSettings, AppUpdateInfo, ApplyMetadataResult, ArtworkCandidates, ArtworkPaths,
    AutoBackupEntry, BackupResult, BannerManifest, BannerUpdateStatus, BlacklistGameEntry,
    BlacklistedItem, BulkSelectedMetadataRequest, BulkUpdateGamesRequest, Category,
    CreateManualGameRequest, DetectedEmulator, DiscoveredGame, Emulator,
    EmulatorPresetDatabase, EmulatorUpdateInfo, FetchedMetadata, Game, GameSource,
    GameSourcePatch, GenerationRule, LibraryPayload, MetadataSearchResult, MissingFileEntry,
    RetroArchCoreInfo, Series, SourceMetadataRoute, StoreConnectionSettings, StoreSyncStatus,
    SyncStatus,
};
use crate::smart_match;
use crate::updater;
use chrono::Utc;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use tauri::{AppHandle, Emitter, Manager};

const PLAYNITE_EMULATORS_RAW_BASE: &str =
    "https://raw.githubusercontent.com/JosefNemec/Playnite/master/source/Playnite/Emulation/Emulators";

static SYNC_CANCEL: AtomicBool = AtomicBool::new(false);
static JOB_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static ACTIVE_JOB_ID: AtomicU64 = AtomicU64::new(0);
static CANCELLED_JOB_ID: AtomicU64 = AtomicU64::new(0);
static NEXT_JOB_ID: AtomicU64 = AtomicU64::new(1);
static DB_EPOCH: AtomicU64 = AtomicU64::new(0);
static ACTIVE_LAUNCHED_GAMES: AtomicUsize = AtomicUsize::new(0);
static ACTIVE_INSTALL_WATCHERS: OnceLock<Mutex<HashMap<String, u64>>> = OnceLock::new();
static NEXT_WATCHER_TOKEN: AtomicU64 = AtomicU64::new(1);
static ACTIVE_SYNC_STORE: OnceLock<Mutex<Option<String>>> = OnceLock::new();
static ACTIVE_GAME_METADATA_OPS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
static LAST_SYNC_DB_WRITE: OnceLock<Mutex<HashMap<String, (String, std::time::Instant)>>> =
    OnceLock::new();
static SHUTDOWN_FLUSH_NOTIFY: OnceLock<(Mutex<bool>, Condvar)> = OnceLock::new();

fn populate_credential_flags(settings: &mut AppSettings) {
    settings.has_igdb_credentials =
        credentials::has_secret("igdb_client_id") && credentials::has_secret("igdb_client_secret");
    settings.has_steamgriddb_key = credentials::has_secret("steamgriddb_api_key");
}

fn update_app_settings_json<F>(conn: &rusqlite::Connection, mutate: F) -> Result<(), String>
where
    F: FnOnce(&mut serde_json::Value) -> Result<(), String>,
{
    use rusqlite::OptionalExtension;

    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin app_settings update transaction: {e}"))?;

    let result = (|| -> Result<(), String> {
        let raw: Option<String> = conn
            .query_row(
                "SELECT value_json FROM app_settings WHERE key = 'app_settings'",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;

        let mut base_val: serde_json::Value = match raw {
            Some(ref json) => serde_json::from_str(json)
                .unwrap_or_else(|_| serde_json::to_value(AppSettings::default()).unwrap_or_default()),
            None => serde_json::to_value(AppSettings::default()).unwrap_or_default(),
        };

        mutate(&mut base_val)?;

        serde_json::from_value::<AppSettings>(base_val.clone())
            .map_err(|e| format!("Invalid app_settings update: {e}"))?;

        let serialized = serde_json::to_string(&base_val)
            .map_err(|e| format!("Failed to serialize app_settings: {e}"))?;
        conn.execute(
            "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
            rusqlite::params![serialized],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })();

    match result {
        Ok(()) => conn
            .execute_batch("COMMIT")
            .map_err(|e| format!("Failed to commit app_settings update transaction: {e}")),
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

pub fn is_job_in_flight() -> bool {
    JOB_IN_FLIGHT.load(Ordering::SeqCst)
}

fn current_db_epoch() -> u64 {
    DB_EPOCH.load(Ordering::SeqCst)
}

fn is_job_cancelled(job_id: u64) -> bool {
    SYNC_CANCEL.load(Ordering::SeqCst)
        || (job_id > 0 && CANCELLED_JOB_ID.load(Ordering::SeqCst) == job_id)
}

fn is_sync_cancelled() -> bool {
    is_job_cancelled(ACTIVE_JOB_ID.load(Ordering::SeqCst))
}

fn set_active_sync_store(store: Option<String>) {
    let lock = ACTIVE_SYNC_STORE.get_or_init(|| Mutex::new(None));
    if let Ok(mut g) = lock.lock() {
        *g = store;
    }
}

fn get_active_sync_store() -> Option<String> {
    ACTIVE_SYNC_STORE
        .get()
        .and_then(|m| m.lock().ok().and_then(|g| g.clone()))
}

pub(crate) struct JobGuard {
    job_id: u64,
    emit_target: Option<(AppHandle, String)>,
}

impl JobGuard {
    pub(crate) fn try_acquire() -> Result<Self, String> {
        if JOB_IN_FLIGHT
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            let job_id = NEXT_JOB_ID.fetch_add(1, Ordering::SeqCst);
            ACTIVE_JOB_ID.store(job_id, Ordering::SeqCst);
            Ok(Self {
                job_id,
                emit_target: None,
            })
        } else {
            Err("Another sync or metadata job is already running".to_string())
        }
    }

    fn set_emit_target(&mut self, app: AppHandle, store: String) {
        set_active_sync_store(Some(store.clone()));
        self.emit_target = Some((app, store));
    }

    fn id(&self) -> u64 {
        self.job_id
    }
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        let was_cancelled = is_job_cancelled(self.job_id);
        if was_cancelled {
            if let Some((ref app, ref store)) = self.emit_target {
                let cancelled = StoreSyncStatus {
                    store: store.clone(),
                    phase: "cancelled".to_string(),
                    is_running: false,
                    progress_current: 0,
                    progress_total: 0,
                    last_synced_at: None,
                    game_count: 0,
                    error_message: None,
                    detail_message: Some("Sync cancelled".to_string()),
                };
                persist_and_emit_sync_status(app, &cancelled);
                emit_library_updated(app);
            }
        }
        if ACTIVE_JOB_ID.load(Ordering::SeqCst) == self.job_id {
            ACTIVE_JOB_ID.store(0, Ordering::SeqCst);
            set_active_sync_store(None);
        }
        JOB_IN_FLIGHT.store(false, Ordering::SeqCst);
    }
}

struct GameMetadataGuard(String);

impl GameMetadataGuard {
    fn try_acquire(game_id: &str) -> Result<Self, String> {
        let set = ACTIVE_GAME_METADATA_OPS.get_or_init(|| Mutex::new(HashSet::new()));
        let mut g = set.lock().unwrap_or_else(|e| e.into_inner());
        if g.insert(game_id.to_string()) {
            Ok(Self(game_id.to_string()))
        } else {
            Err("Metadata update already in progress for this game".to_string())
        }
    }
}

impl Drop for GameMetadataGuard {
    fn drop(&mut self) {
        if let Some(set) = ACTIVE_GAME_METADATA_OPS.get() {
            let mut g = set.lock().unwrap_or_else(|e| e.into_inner());
            g.remove(&self.0);
        }
    }
}

fn register_watcher(key: String) -> u64 {
    let map = ACTIVE_INSTALL_WATCHERS.get_or_init(|| Mutex::new(HashMap::new()));
    let token = NEXT_WATCHER_TOKEN.fetch_add(1, Ordering::SeqCst);
    let mut g = map.lock().unwrap_or_else(|e| e.into_inner());
    g.insert(key, token);
    token
}

fn try_register_watcher(key: String) -> Option<u64> {
    let map = ACTIVE_INSTALL_WATCHERS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut g = map.lock().unwrap_or_else(|e| e.into_inner());
    if g.contains_key(&key) {
        return None;
    }
    let token = NEXT_WATCHER_TOKEN.fetch_add(1, Ordering::SeqCst);
    g.insert(key, token);
    Some(token)
}

fn is_watcher_current(key: &str, token: u64) -> bool {
    let Some(map) = ACTIVE_INSTALL_WATCHERS.get() else {
        return false;
    };
    let g = map.lock().unwrap_or_else(|e| e.into_inner());
    g.get(key) == Some(&token)
}

fn remove_watcher(key: &str, token: u64) {
    if let Some(map) = ACTIVE_INSTALL_WATCHERS.get() {
        let mut g = map.lock().unwrap_or_else(|e| e.into_inner());
        if g.get(key) == Some(&token) {
            g.remove(key);
        }
    }
}

fn has_active_source_watcher(source_id: &str) -> bool {
    let Some(map) = ACTIVE_INSTALL_WATCHERS.get() else {
        return false;
    };
    let g = map.lock().unwrap_or_else(|e| e.into_inner());
    g.contains_key(&format!("install_state:{source_id}"))
}

fn is_blank(opt: &Option<String>) -> bool {
    opt.as_deref().map(|s| s.trim().is_empty()).unwrap_or(true)
}

fn emit_sync_progress(app: &AppHandle, status: &StoreSyncStatus) {
    let _ = app.emit("sync-progress", status);
}

fn emit_library_updated(app: &AppHandle) {
    let _ = app.emit("library-updated", ());
}

fn schedule_shell_refresh(app: AppHandle) {
    std::thread::spawn(move || {
        if let Ok(conn) = open_default_db() {
            let _ = crate::jump_list::update_jump_list(&conn);
        }
        crate::rebuild_tray_menu(&app);
    });
}

fn shutdown_flush_pair() -> &'static (Mutex<bool>, Condvar) {
    SHUTDOWN_FLUSH_NOTIFY.get_or_init(|| (Mutex::new(false), Condvar::new()))
}

#[tauri::command]
pub fn ack_shutdown_flush() -> Result<(), String> {
    let (lock, cvar) = shutdown_flush_pair();
    if let Ok(mut acked) = lock.lock() {
        *acked = true;
        cvar.notify_all();
    }
    Ok(())
}

/// Emits `arcus-flush-before-exit` and waits up to 1500ms for frontend acknowledgement (CONF-11).
/// Must be called from a background thread (not the main/UI thread).
pub fn emit_flush_and_wait(app: &AppHandle) {
    let (lock, cvar) = shutdown_flush_pair();
    if let Ok(mut acked) = lock.lock() {
        *acked = false;
    }
    let _ = app.emit("arcus-flush-before-exit", ());
    if let Ok(acked) = lock.lock() {
        let _ = cvar.wait_timeout_while(
            acked,
            std::time::Duration::from_millis(1500),
            |done| !*done,
        );
    }
}

pub fn request_shutdown_cleanup(app: &AppHandle) {
    SYNC_CANCEL.store(true, Ordering::SeqCst);
    CANCELLED_JOB_ID.store(ACTIVE_JOB_ID.load(Ordering::SeqCst), Ordering::SeqCst);
    launchers::process_monitor::request_shutdown();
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
            if !raw.trim().is_empty() && serde_json::from_str::<EmulatorPresetDatabase>(&raw).is_ok()
            {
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
    let should_persist = if !status.is_running {
        true
    } else {
        let map = LAST_SYNC_DB_WRITE.get_or_init(|| Mutex::new(HashMap::new()));
        if let Ok(mut guard) = map.lock() {
            let now = std::time::Instant::now();
            match guard.get(&status.store) {
                Some((last_phase, last_at))
                    if *last_phase == status.phase
                        && now.duration_since(*last_at) < std::time::Duration::from_secs(2) =>
                {
                    false
                }
                _ => {
                    guard.insert(status.store.clone(), (status.phase.clone(), now));
                    true
                }
            }
        } else {
            true
        }
    };
    if should_persist {
        if let Ok(conn) = open_default_db() {
            let _ = db::save_store_sync_status(&conn, status);
        }
        if !status.is_running {
            if let Some(map) = LAST_SYNC_DB_WRITE.get() {
                if let Ok(mut guard) = map.lock() {
                    guard.remove(&status.store);
                }
            }
        }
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
    populate_credential_flags(&mut payload.settings);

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
pub fn update_game(app: AppHandle, game: Game) -> Result<(), String> {
    let conn = open_default_db()?;
    let prev = db::get_game(&conn, &game.id).ok().flatten();
    db::update_game(&conn, &game)?;
    if !game.is_series_manual_override {
        if let Some(f) = game
            .franchise
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if let Err(e) = db::assign_game_to_franchise_collection(&conn, &game.id, f) {
                eprintln!("[arcus] Failed to assign franchise collection for {}: {e}", game.id);
            }
        }
    }
    let shell_changed = prev
        .as_ref()
        .map(|p| p.title != game.title || p.is_hidden != game.is_hidden)
        .unwrap_or(true);
    if shell_changed {
        schedule_shell_refresh(app);
    }
    Ok(())
}

#[tauri::command]
pub fn bulk_update_games(request: BulkUpdateGamesRequest) -> Result<(), String> {
    let conn = open_default_db()?;
    db::bulk_update_games(&conn, &request)?;
    if matches!(request.generation_id, Some(None)) {
        if let Ok(settings) = db::get_app_settings(&conn) {
            for gid in &request.game_ids {
                if let Ok(Some(g)) = db::get_game(&conn, gid) {
                    let primary_src = g.sources.as_ref().and_then(|srcs| {
                        srcs.iter()
                            .find(|s| s.is_default)
                            .or_else(|| srcs.first())
                    });
                    let is_rom = primary_src
                        .map(|s| s.launcher_type == "emulator")
                        .unwrap_or(false);
                    let platform_label = primary_src
                        .map(|s| s.platform_label.as_str())
                        .unwrap_or("");
                    let recomputed = compute_game_generation(
                        is_rom,
                        platform_label,
                        g.release_date.as_deref(),
                        &settings.generations,
                    );
                    if let Err(e) = conn.execute(
                        "UPDATE games SET generation_id = ?2, is_generation_manual_override = 0 WHERE id = ?1",
                        rusqlite::params![gid, recomputed],
                    ) {
                        eprintln!("[arcus] Failed to recompute generation_id for {gid}: {e}");
                    }
                }
            }
        }
    }
    if request.series_id.is_none() {
        if let Some(Some(ref f)) = request.franchise {
            let trimmed = f.trim();
            if !trimmed.is_empty() {
                for gid in &request.game_ids {
                    if let Ok(Some(g)) = db::get_game(&conn, gid) {
                        if !g.is_series_manual_override {
                            if let Err(e) =
                                db::assign_game_to_franchise_collection(&conn, gid, trimmed)
                            {
                                eprintln!(
                                    "[arcus] Failed to assign franchise collection for {gid}: {e}"
                                );
                            }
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
pub fn remove_game(app: AppHandle, game_id: String) -> Result<(), String> {
    let conn = open_default_db()?;
    db::delete_game_from_db(&conn, &game_id)?;
    schedule_shell_refresh(app);
    Ok(())
}

/// Safe batch removal: deletes multiple DB entries in a single transaction.
#[tauri::command]
pub fn remove_games_batch(app: AppHandle, game_ids: Vec<String>) -> Result<(), String> {
    let conn = open_default_db()?;
    db::delete_games_batch(&conn, &game_ids)?;
    schedule_shell_refresh(app);
    Ok(())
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
pub fn set_games_hidden(
    app: AppHandle,
    game_ids: Vec<String>,
    is_hidden: bool,
) -> Result<(), String> {
    let conn = open_default_db()?;
    db::set_games_hidden(&conn, &game_ids, is_hidden)?;
    schedule_shell_refresh(app);
    Ok(())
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
pub fn patch_game_source(
    source_id: String,
    patch: GameSourcePatch,
) -> Result<GameSource, String> {
    let conn = open_default_db()?;
    db::patch_game_source(&conn, &source_id, &patch)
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
    schedule_shell_refresh(app);
    Ok(())
}

#[tauri::command]
pub fn split_game_source(app: AppHandle, source_id: String) -> Result<String, String> {
    let conn = open_default_db()?;
    let new_game_id = db::split_game_source(&conn, &source_id)?;
    emit_library_updated(&app);
    Ok(new_game_id)
}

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
    crate::store_auth::store_login_url(&key)?;
    let expected_gen = credentials::bump_auth_generation(&key);

    if let Some(active_store) = get_active_sync_store() {
        if active_store == key || active_store == "all" {
            let active_id = ACTIVE_JOB_ID.load(Ordering::SeqCst);
            SYNC_CANCEL.store(true, Ordering::SeqCst);
            if active_id > 0 {
                CANCELLED_JOB_ID.store(active_id, Ordering::SeqCst);
            }
        }
    }

    let label = crate::store_auth::login_window_label(&key);
    if let Some(win) = app.get_webview_window(&label) {
        let _ = win.close();
    }

    credentials::clear_store_credentials(&key);

    let profile_dir = db::app_data_dir().join("auth_profiles").join(&key);
    let key_for_thread = key.clone();
    std::thread::spawn(move || {
        for _ in 0..5 {
            if credentials::auth_generation(&key_for_thread) != expected_gen {
                break;
            }
            if !profile_dir.exists() || std::fs::remove_dir_all(&profile_dir).is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    });

    let key_for_db = key.clone();
    tokio::task::spawn_blocking(move || -> Result<(), String> {
        let conn = open_default_db()?;
        update_app_settings_json(&conn, |base| {
            let base_obj = base
                .as_object_mut()
                .ok_or_else(|| "Stored app_settings is not a JSON object".to_string())?;
            let stores_obj = base_obj
                .entry("stores".to_string())
                .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()))
                .as_object_mut()
                .ok_or_else(|| "Stored app_settings.stores is not a JSON object".to_string())?;
            let entry = stores_obj
                .entry(key_for_db)
                .or_insert_with(|| serde_json::to_value(StoreConnectionSettings::default()).unwrap_or_default());
            if let Some(entry_obj) = entry.as_object_mut() {
                entry_obj.insert("connected".to_string(), serde_json::Value::Bool(false));
                entry_obj.insert("enabled".to_string(), serde_json::Value::Bool(false));
            }
            Ok(())
        })
    })
    .await
    .map_err(|e| format!("Failed to join disconnect task: {e}"))??;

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
    const ALLOWED_STORES: &[&str] = &["steam", "gog", "epic", "ea", "xbox", "ubisoft"];
    if !ALLOWED_STORES.contains(&key.as_str()) {
        return Err(format!("Unsupported store: {key}"));
    }

    if let Some(ref t) = token {
        if !t.trim().is_empty() {
            let token_key = match key.as_str() {
                "steam" => "steam_web_token".to_string(),
                "gog" => "gog_access_token".to_string(),
                "ea" => "ea_access_token".to_string(),
                "epic" => "epic_access_token".to_string(),
                "xbox" => "xbox_xsts_token".to_string(),
                "ubisoft" => "ubisoft_access_token".to_string(),
                _ => return Err(format!("Unsupported store: {key}")),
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
        credentials::bump_auth_generation(&key);
        credentials::clear_store_credentials(&key);
    }

    let conn = open_default_db()?;
    update_app_settings_json(&conn, |base| {
        let base_obj = base
            .as_object_mut()
            .ok_or_else(|| "Stored app_settings is not a JSON object".to_string())?;
        let stores_obj = base_obj
            .entry("stores".to_string())
            .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()))
            .as_object_mut()
            .ok_or_else(|| "Stored app_settings.stores is not a JSON object".to_string())?;
        let entry = stores_obj
            .entry(key)
            .or_insert_with(|| serde_json::to_value(StoreConnectionSettings::default()).unwrap_or_default());
        if let Some(entry_obj) = entry.as_object_mut() {
            entry_obj.insert("connected".to_string(), serde_json::Value::Bool(connected));
            if connected {
                entry_obj.insert("enabled".to_string(), serde_json::Value::Bool(true));
            }
        }
        Ok(())
    })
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
pub fn list_emulator_presets(app: AppHandle) -> Result<EmulatorPresetDatabase, String> {
    let raw = read_emulator_definitions_json(&app)?;
    serde_json::from_str(&raw).map_err(|e| format!("Failed to parse emulators.json: {}", e))
}

#[tauri::command]
pub async fn refresh_emulator_definitions(app: AppHandle) -> Result<usize, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .user_agent(concat!("Arcus-Launcher/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| e.to_string())?;

    // Preserve known GitHub update_repo mappings from bundled resources/emulators.json
    let bundled_path = resolve_resource_path(&app, "resources/emulators.json");
    let known_update_repos = Arc::new(
        std::fs::read_to_string(&bundled_path)
            .map(|s| crate::playnite_yaml::extract_update_repos(&s))
            .unwrap_or_default(),
    );

    const MAX_REMOTE_TEXT_BYTES: usize = 16 * 1024 * 1024;

    // Load Playnite Platforms.yaml to map platform IDs -> display names
    let platforms_url =
        "https://raw.githubusercontent.com/JosefNemec/Playnite/master/source/Playnite/Emulation/Platforms.yaml";
    let platform_names = Arc::new(match client.get(platforms_url).send().await {
        Ok(resp) if resp.status().is_success() => artwork::read_response_text_limited(resp, MAX_REMOTE_TEXT_BYTES)
            .await
            .map(|t| crate::playnite_yaml::parse_platforms_yaml(&t))
            .unwrap_or_default(),
        _ => std::collections::HashMap::new(),
    });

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
    let dirs: Vec<serde_json::Value> = artwork::read_response_json_limited(resp, MAX_REMOTE_TEXT_BYTES)
        .await
        .map_err(|e| format!("Failed to parse GitHub directory listing: {}", e))?;

    let ids: Vec<String> = dirs
        .into_iter()
        .filter(|entry| entry.get("type").and_then(|t| t.as_str()) == Some("dir"))
        .filter_map(|entry| entry.get("name").and_then(|n| n.as_str()).map(String::from))
        .collect();

    let semaphore = Arc::new(tokio::sync::Semaphore::new(8));
    let mut join_set = tokio::task::JoinSet::new();
    for id in ids {
        let sem = Arc::clone(&semaphore);
        let client_clone = client.clone();
        let plat_names = Arc::clone(&platform_names);
        let repos = Arc::clone(&known_update_repos);
        join_set.spawn(async move {
            let Ok(_permit) = sem.acquire_owned().await else {
                return None;
            };
            let yaml_url = format!("{}/{}/emulator.yaml", PLAYNITE_EMULATORS_RAW_BASE, id);
            let yaml_resp = client_clone.get(&yaml_url).send().await.ok()?;
            if !yaml_resp.status().is_success() {
                return None;
            }
            let text = artwork::read_response_text_limited(yaml_resp, MAX_REMOTE_TEXT_BYTES)
                .await
                .ok()?;
            crate::playnite_yaml::parse_emulator_yaml(&id, &text, &plat_names, &repos)
        });
    }

    let mut emulators_out: Vec<serde_json::Value> = Vec::new();
    while let Some(res) = join_set.join_next().await {
        if let Ok(Some(parsed)) = res {
            emulators_out.push(parsed);
        }
    }
    emulators_out.sort_by(|a, b| {
        let ka = a.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let kb = b.get("id").and_then(|v| v.as_str()).unwrap_or("");
        ka.cmp(kb)
    });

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
    let serialized = serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?;
    let tmp_path = cache_path.with_extension(format!("json.tmp.{}", uuid::Uuid::new_v4()));
    if let Err(e) = std::fs::write(&tmp_path, serialized) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("Failed to write temporary emulators.json: {}", e));
    }
    if let Err(e) = std::fs::rename(&tmp_path, &cache_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("Failed to cache emulators.json: {}", e));
    }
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
    let mut job_guard = JobGuard::try_acquire()?;
    SYNC_CANCEL.store(false, Ordering::SeqCst);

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
                for row in rows {
                    let gid = row.map_err(|e| format!("Failed to decode ROM game ID row: {e}"))?;
                    if seen.insert(gid.clone()) {
                        ids_to_enrich.push(gid);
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
        let job_id = job_guard.id();
        job_guard.set_emit_target(app.clone(), "emulator".to_string());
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
            let mut _guard = job_guard;
            let _ = enrich_new_games_with_metadata(
                &app_handle,
                "emulator",
                &ids_to_enrich,
                &routes,
                &generations,
            )
            .await;
            let was_cancelled = is_job_cancelled(job_id) || SYNC_CANCEL.load(Ordering::SeqCst);
            let done = StoreSyncStatus {
                store: "emulator".to_string(),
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
                game_count: imported,
                error_message: None,
                detail_message: if was_cancelled {
                    Some("Sync cancelled".to_string())
                } else {
                    None
                },
            };
            persist_and_emit_sync_status(&app_handle, &done);
            emit_library_updated(&app_handle);
            _guard.emit_target = None;
        });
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
    let active_id = ACTIVE_JOB_ID.load(Ordering::SeqCst);
    SYNC_CANCEL.store(true, Ordering::SeqCst);
    if active_id > 0 {
        CANCELLED_JOB_ID.store(active_id, Ordering::SeqCst);
        let store = get_active_sync_store().unwrap_or_else(|| "all".to_string());
        let cancelling = StoreSyncStatus {
            store,
            phase: "cancelling".to_string(),
            is_running: true,
            progress_current: 0,
            progress_total: 0,
            last_synced_at: None,
            game_count: 0,
            error_message: None,
            detail_message: Some("Cancelling sync...".to_string()),
        };
        persist_and_emit_sync_status(&app, &cancelling);
    } else if !is_job_in_flight() {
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
    }
    Ok(())
}

async fn enrich_new_games_with_metadata(
    app: &AppHandle,
    store_key: &str,
    new_game_ids: &[String],
    routes: &HashMap<String, SourceMetadataRoute>,
    generations: &[GenerationRule],
) -> Result<i32, String> {
    let total = new_game_ids.len() as i32;
    if total == 0 {
        return Ok(0);
    }

    let job_id = ACTIVE_JOB_ID.load(Ordering::SeqCst);
    let semaphore = Arc::new(tokio::sync::Semaphore::new(6));
    let completed = Arc::new(AtomicI32::new(0));
    let failed_writes = Arc::new(AtomicI32::new(0));
    let last_library_emit = Arc::new(std::sync::Mutex::new(std::time::Instant::now()));
    let mut join_set = tokio::task::JoinSet::new();

    for gid in new_game_ids {
        if is_job_cancelled(job_id) {
            break;
        }

        let sem = Arc::clone(&semaphore);
        let done_counter = Arc::clone(&completed);
        let fail_counter = Arc::clone(&failed_writes);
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
            if is_job_cancelled(job_id) {
                return;
            }

            let load_game_id = game_id.clone();
            let load_store = store.clone();
            let loaded = tokio::task::spawn_blocking(move || -> Option<(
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
                let g = db::get_game(&conn, &load_game_id).ok()??;
                if !is_blank(&g.description) && !is_blank(&g.poster_path) {
                    return None;
                }
                let missing_poster = is_blank(&g.poster_path);
                let missing_hero = is_blank(&g.hero_path);
                let missing_logo = is_blank(&g.logo_path);
                let year = smart_match::extract_release_year(g.release_date.as_deref())
                    .or_else(|| smart_match::extract_paren_year(&g.title));
                let steam_id = g.sources.as_ref().and_then(|srcs| {
                    srcs.iter()
                        .find(|s| s.launcher_type == "steam")
                        .and_then(|s| s.external_app_id.clone())
                        .filter(|s| !s.trim().is_empty())
                });
                let gog_id = g.sources.as_ref().and_then(|srcs| {
                    srcs.iter()
                        .find(|s| s.launcher_type == "gog")
                        .and_then(|s| s.external_app_id.clone())
                        .filter(|s| !s.trim().is_empty())
                });
                let primary_src = g.sources.as_ref().and_then(|srcs| {
                    srcs.iter()
                        .find(|s| s.is_default)
                        .or_else(|| srcs.first())
                });
                let primary_launcher = primary_src
                    .map(|s| s.launcher_type.clone())
                    .unwrap_or(load_store);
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
                    missing_poster,
                    missing_hero,
                    missing_logo,
                ))
            })
            .await
            .ok()
            .flatten();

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

            if is_job_cancelled(job_id) || SYNC_CANCEL.load(Ordering::SeqCst) {
                return;
            }

            if let Ok(meta) = meta_res {
                let poster_fut = async {
                    if !missing_poster {
                        return None;
                    }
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
                    if !missing_hero {
                        return None;
                    }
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
                    if !missing_logo {
                        return None;
                    }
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

                if is_job_cancelled(job_id) || SYNC_CANCEL.load(Ordering::SeqCst) {
                    return;
                }

                let save_game_id = game_id.clone();
                let save_platform = platform_label.clone();
                let save_res = tokio::task::spawn_blocking(move || -> Result<(), String> {
                    let _meta_guard = GameMetadataGuard::try_acquire(&save_game_id)?;
                    let conn = open_default_db()?;
                    let Some(mut g) = db::get_game(&conn, &save_game_id)? else {
                        return Ok(());
                    };
                    if is_blank(&g.description) {
                        if let Some(ref d) = meta.description {
                            if !d.trim().is_empty() {
                                g.description = Some(d.clone());
                            }
                        }
                    }
                    if is_blank(&g.release_date) {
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
                    if is_blank(&g.developer) {
                        if let Some(ref dev) = meta.developer {
                            if !dev.trim().is_empty() {
                                g.developer = Some(dev.clone());
                            }
                        }
                    }
                    if is_blank(&g.publisher) {
                        if let Some(ref pub_name) = meta.publisher {
                            if !pub_name.trim().is_empty() {
                                g.publisher = Some(pub_name.clone());
                            }
                        }
                    }
                    if let Some(ref cs) = meta.controller_support {
                        let norm = normalize_controller_support(Some(cs));
                        if g.controller_support != "controller" && norm == "controller" {
                            g.controller_support = norm;
                        }
                    }
                    if is_blank(&g.poster_path) {
                        if let Some(ref p) = poster_path {
                            if !p.trim().is_empty() {
                                g.poster_path = Some(p.clone());
                            }
                        }
                    }
                    if is_blank(&g.hero_path) {
                        if let Some(ref p) = hero_path {
                            if !p.trim().is_empty() {
                                g.hero_path = Some(p.clone());
                            }
                        }
                    }
                    if is_blank(&g.logo_path) {
                        if let Some(ref p) = logo_path {
                            if !p.trim().is_empty() {
                                g.logo_path = Some(p.clone());
                            }
                        }
                    }
                    if !g.is_generation_manual_override {
                        g.generation_id = compute_game_generation(
                            is_rom,
                            &save_platform,
                            g.release_date.as_deref(),
                            &gen_rules,
                        );
                    }
                    if meta.source != "none" {
                        g.metadata_json = serde_json::to_string(&meta).ok();
                    }
                    apply_franchise_and_collection(
                        &conn,
                        &mut g,
                        meta.franchise_name.as_deref(),
                    )
                })
                .await
                .map_err(|e| format!("Failed to join metadata save task: {e}"))
                .and_then(|r| r);

                if let Err(e) = save_res {
                    eprintln!("[arcus] Failed to persist metadata for {game_id}: {e}");
                    fail_counter.fetch_add(1, Ordering::SeqCst);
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
    Ok(failed_writes.load(Ordering::SeqCst))
}

async fn sync_store_inner(
    app: AppHandle,
    store: String,
    include_owned: bool,
    reset_cancel: bool,
    job_id: u64,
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
    persist_and_emit_sync_status(&app, &started);

    let discovered_result: Result<Vec<_>, String> = if store_key == "emulator" {
        tokio::task::spawn_blocking(move || -> Result<Vec<_>, String> {
            let conn = open_default_db()?;
            let emulators = db::list_emulators(&conn)?;
            let mut all_roms = Vec::new();
            for emu in &emulators {
                if is_job_cancelled(job_id) {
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

    if is_job_cancelled(job_id) {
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
            let prep_store_key = store_key.clone();
            let prep_res = tokio::task::spawn_blocking(move || -> Result<_, String> {
                let conn = open_default_db()?;
                let settings = db::get_app_settings(&conn)?;
                let (count, mut new_ids) =
                    db::upsert_discovered_games_batch(&conn, &discovered, &settings.generations)?;

                if prep_store_key != "emulator" {
                    let seen_installed: Vec<String> = discovered
                        .iter()
                        .filter(|d| d.is_installed)
                        .filter_map(|d| d.external_app_id.clone())
                        .collect();

                    // Reconcile previously installed sources that are no longer installed
                    let _ =
                        db::reconcile_store_installed_state(&conn, &prep_store_key, &seen_installed);
                }

                // Also re-enrich games in this store that are still missing a poster
                if let Ok(missing_ids) =
                    db::list_store_game_ids_missing_poster(&conn, &prep_store_key)
                {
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
            })
            .await
            .map_err(|e| format!("Failed to join sync DB task: {e}"))
            .and_then(|r| r);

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

            let mut enrich_failed = 0i32;
            if !new_game_ids.is_empty() && !is_job_cancelled(job_id) {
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
                if let Ok(failed) = enrich_new_games_with_metadata(
                    &app,
                    &store_key,
                    &new_game_ids,
                    &routes,
                    &generations,
                )
                .await
                {
                    enrich_failed = failed;
                }
            }

            let was_cancelled = is_job_cancelled(job_id);
            let now = Utc::now().to_rfc3339();
            let store_for_update = store_key.clone();
            let now_for_update = now.clone();
            let persisted_count = tokio::task::spawn_blocking(move || -> i32 {
                let mut out_count = count;
                if let Ok(conn) = open_default_db() {
                    if !was_cancelled {
                        let sk = store_for_update.clone();
                        let ts = now_for_update.clone();
                        if let Err(e) = update_app_settings_json(&conn, |base| {
                            let base_obj = base.as_object_mut().ok_or_else(|| {
                                "Stored app_settings is not a JSON object".to_string()
                            })?;
                            let stores_obj = base_obj
                                .entry("stores".to_string())
                                .or_insert_with(|| {
                                    serde_json::Value::Object(serde_json::Map::new())
                                })
                                .as_object_mut()
                                .ok_or_else(|| {
                                    "Stored app_settings.stores is not a JSON object".to_string()
                                })?;
                            let entry = stores_obj.entry(sk).or_insert_with(|| {
                                serde_json::to_value(StoreConnectionSettings::default())
                                    .unwrap_or_default()
                            });
                            if let Some(entry_obj) = entry.as_object_mut() {
                                entry_obj.insert(
                                    "last_synced_at".to_string(),
                                    serde_json::Value::String(ts),
                                );
                            }
                            Ok(())
                        }) {
                            eprintln!(
                                "[arcus] Failed to persist last_synced_at for {store_for_update}: {e}"
                            );
                        }
                    }
                    if store_for_update == "emulator" {
                        out_count = count;
                    } else if let Ok(settings) = db::get_app_settings(&conn) {
                        if let Some(entry) = settings.stores.get(&store_for_update) {
                            out_count = entry.last_game_count;
                        }
                    }
                }
                out_count
            })
            .await
            .unwrap_or(count);

            let done = StoreSyncStatus {
                store: store_key,
                phase: if was_cancelled {
                    "cancelled".to_string()
                } else {
                    "complete".to_string()
                },
                is_running: false,
                progress_current: persisted_count,
                progress_total: persisted_count,
                last_synced_at: if was_cancelled { None } else { Some(now) },
                game_count: persisted_count,
                error_message: None,
                detail_message: if was_cancelled {
                    Some("Sync cancelled".to_string())
                } else if enrich_failed > 0 {
                    Some(format!(
                        "Completed with {enrich_failed} metadata write failure(s)"
                    ))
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
    let mut job_guard = JobGuard::try_acquire()?;
    let job_id = job_guard.id();
    let store_key = store.trim().to_ascii_lowercase();
    job_guard.set_emit_target(app.clone(), store_key);
    let res = sync_store_inner(app, store, include_owned, true, job_id).await;
    job_guard.emit_target = None;
    res
}

#[tauri::command]
pub async fn sync_all_stores(
    app: AppHandle,
    include_owned: bool,
) -> Result<Vec<StoreSyncStatus>, String> {
    let mut job_guard = JobGuard::try_acquire()?;
    let job_id = job_guard.id();
    job_guard.set_emit_target(app.clone(), "all".to_string());
    SYNC_CANCEL.store(false, Ordering::SeqCst);

    let (enabled_stores, has_emulators) =
        tokio::task::spawn_blocking(|| -> Result<(Vec<String>, bool), String> {
            let conn = open_default_db()?;
            let settings = db::get_app_settings(&conn)?;
            let enabled: Vec<String> = settings
                .stores
                .iter()
                .filter(|(_, cfg)| cfg.enabled)
                .map(|(k, _)| k.clone())
                .collect();
            let has_emu = !db::list_emulators(&conn)?.is_empty();
            Ok((enabled, has_emu))
        })
        .await
        .map_err(|e| format!("Failed to join sync setup task: {e}"))??;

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
    let mut was_cancelled = false;
    for s in targets {
        if is_job_cancelled(job_id) {
            was_cancelled = true;
            break;
        }
        set_active_sync_store(Some(s.clone()));
        match sync_store_inner(app.clone(), s.clone(), include_owned, false, job_id).await {
            Ok(status) => {
                let cancelled = status.phase == "cancelled";
                results.push(status);
                if cancelled {
                    was_cancelled = true;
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
    if !was_cancelled {
        job_guard.emit_target = None;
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
pub fn set_series_poster(
    series_id: String,
    poster_path: Option<String>,
    manual_override: Option<bool>,
) -> Result<(), String> {
    let conn = open_default_db()?;
    db::set_series_poster(
        &conn,
        &series_id,
        poster_path.as_deref(),
        manual_override.unwrap_or(true),
    )
}

#[tauri::command]
pub fn generate_series_collage(
    series_id: String,
    preview_only: Option<bool>,
) -> Result<String, String> {
    let conn = open_default_db()?;
    let exists = db::list_series(&conn)?.iter().any(|s| s.id == series_id);
    if !exists {
        return Err(format!("Series not found: {series_id}"));
    }
    let posters = db::get_series_member_posters(&conn, &series_id, 12)?;
    let paths = artwork::composite_collage_poster(&posters, &series_id)?;
    if preview_only != Some(true) {
        if let Err(e) = db::set_series_poster(&conn, &series_id, Some(&paths.full_path), false) {
            let _ = std::fs::remove_file(&paths.full_path);
            let _ = std::fs::remove_file(&paths.thumb_path);
            return Err(e);
        }
    }
    Ok(paths.full_path)
}

#[tauri::command]
pub fn generate_category_collage(category_id: String) -> Result<ArtworkPaths, String> {
    let conn = open_default_db()?;
    let exists = db::list_categories(&conn)?
        .iter()
        .any(|c| c.id == category_id);
    if !exists {
        return Err(format!("Category not found: {category_id}"));
    }
    let posters = db::get_category_member_posters(&conn, &category_id, 12)?;
    let paths = artwork::composite_collage_poster(&posters, &category_id)?;
    if let Err(e) = db::set_category_poster(&conn, &category_id, Some(&paths.full_path)) {
        let _ = std::fs::remove_file(&paths.full_path);
        let _ = std::fs::remove_file(&paths.thumb_path);
        return Err(e);
    }
    Ok(paths)
}

#[tauri::command]
pub async fn fetch_artwork_candidates(
    title: String,
    steam_app_id: Option<String>,
    release_year: Option<i32>,
    is_rom: Option<bool>,
) -> Result<ArtworkCandidates, String> {
    let year = release_year.or_else(|| smart_match::extract_paren_year(&title));
    metadata::fetch_artwork_by_source_with_year(
        &title,
        "steamgriddb",
        steam_app_id.as_deref(),
        year,
        is_rom.unwrap_or(false),
    )
    .await
}

#[tauri::command]
pub async fn fetch_artwork_by_source(
    title: String,
    source: String,
    steam_app_id: Option<String>,
    release_year: Option<i32>,
    is_rom: Option<bool>,
) -> Result<ArtworkCandidates, String> {
    let year = release_year.or_else(|| smart_match::extract_paren_year(&title));
    metadata::fetch_artwork_by_source_with_year(
        &title,
        &source,
        steam_app_id.as_deref(),
        year,
        is_rom.unwrap_or(false),
    )
    .await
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
    let save_res = (|| -> Result<(), String> {
        let conn = open_default_db()?;
        let banner_path = paths.full_path.clone();
        update_app_settings_json(&conn, |base| {
            let base_obj = base
                .as_object_mut()
                .ok_or_else(|| "Stored app_settings is not a JSON object".to_string())?;
            let banners_obj = base_obj
                .entry("custom_platform_banners".to_string())
                .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()))
                .as_object_mut()
                .ok_or_else(|| {
                    "Stored app_settings.custom_platform_banners is not a JSON object".to_string()
                })?;
            banners_obj.insert(platform_id, serde_json::Value::String(banner_path));
            Ok(())
        })
    })();
    if let Err(e) = save_res {
        let _ = std::fs::remove_file(&paths.full_path);
        let _ = std::fs::remove_file(&paths.thumb_path);
        return Err(e);
    }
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
    let _meta_guard = GameMetadataGuard::try_acquire(&game_id)?;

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

    let release_year = smart_match::extract_release_year(game.release_date.as_deref())
        .or_else(|| smart_match::extract_paren_year(&game.title));
    let steam_app_id = game.sources.as_ref().and_then(|srcs| {
        srcs.iter()
            .find(|s| s.launcher_type == "steam")
            .and_then(|s| s.external_app_id.clone())
            .filter(|s| !s.trim().is_empty())
    });
    let gog_product_id = game.sources.as_ref().and_then(|srcs| {
        srcs.iter()
            .find(|s| s.launcher_type == "gog")
            .and_then(|s| s.external_app_id.clone())
            .filter(|s| !s.trim().is_empty())
    });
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

    let meta = metadata::fetch_game_metadata_with_route(
        &game.title,
        release_year,
        steam_app_id.as_deref(),
        gog_product_id.as_deref(),
        is_rom,
        &route,
    )
    .await?;

    // Re-check game still exists before downloading/writing artwork (CONF-05).
    {
        let conn = open_default_db()?;
        if db::get_game(&conn, &game_id)?.is_none() {
            return Err("Game not found".to_string());
        }
    }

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
    let (fresh_poster, fresh_hero, fresh_logo) = tokio::join!(poster_fut, hero_fut, logo_fut);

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
        if !d.trim().is_empty() {
            updated.description = Some(d.clone());
        }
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
        if !dev.trim().is_empty() {
            updated.developer = Some(dev.clone());
        }
    }
    if let Some(ref pub_name) = meta.publisher {
        if !pub_name.trim().is_empty() {
            updated.publisher = Some(pub_name.clone());
        }
    }
    if let Some(ref cs) = meta.controller_support {
        updated.controller_support = normalize_controller_support(Some(cs));
    }
    if let Some(poster_path) = fresh_poster {
        if !poster_path.trim().is_empty() {
            updated.poster_path = Some(poster_path);
        }
    }
    if let Some(hero_path) = fresh_hero {
        if !hero_path.trim().is_empty() {
            updated.hero_path = Some(hero_path);
        }
    }
    if let Some(logo_path) = fresh_logo {
        if !logo_path.trim().is_empty() {
            updated.logo_path = Some(logo_path);
        }
    }
    if !updated.is_generation_manual_override {
        updated.generation_id = compute_game_generation(
            fresh_is_rom,
            fresh_platform_label,
            updated.release_date.as_deref(),
            &generations,
        );
    }
    if meta.source != "none" {
        updated.metadata_json = serde_json::to_string(&meta).ok();
    }

    apply_franchise_and_collection(&conn, &mut updated, meta.franchise_name.as_deref())?;
    emit_library_updated(&app);
    Ok(meta)
}

/// Runs one-time background repair for GOG games whose stale circular icon posters were cleared on migration.
pub async fn run_pending_gog_poster_repair(app: AppHandle) {
    let Ok(mut job_guard) = JobGuard::try_acquire() else {
        return;
    };
    let job_id = job_guard.id();
    let Ok(conn) = open_default_db() else {
        return;
    };
    let Ok(ids) = db::peek_pending_gog_poster_repair(&conn) else {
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

    SYNC_CANCEL.store(false, Ordering::SeqCst);
    job_guard.set_emit_target(app.clone(), "gog".to_string());

    let total = ids.len() as i32;
    let _ = enrich_new_games_with_metadata(&app, "gog", &ids, &routes, &settings.generations).await;

    let was_cancelled = is_job_cancelled(job_id) || SYNC_CANCEL.load(Ordering::SeqCst);
    if !was_cancelled {
        if let Ok(conn) = open_default_db() {
            let _ = db::clear_pending_gog_poster_repair(&conn);
        }
    }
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
    job_guard.emit_target = None;
    emit_library_updated(&app);
}

#[tauri::command]
pub async fn bulk_update_metadata(
    app: AppHandle,
    target_kind: String,
    target_value: String,
    overwrite_artwork: bool,
) -> Result<StoreSyncStatus, String> {
    let mut job_guard = JobGuard::try_acquire()?;
    let job_id = job_guard.id();
    SYNC_CANCEL.store(false, Ordering::SeqCst);

    let kind_norm = target_kind.trim().to_ascii_lowercase();
    let value_norm = target_value.trim().to_string();
    let status_key = format!("{target_kind}:{target_value}");
    job_guard.set_emit_target(app.clone(), status_key.clone());

    let prep_res = (|| -> Result<_, String> {
        let conn = open_default_db()?;
        let settings = db::get_app_settings(&conn)?;
        let mut games = db::list_games(&conn, true)?;
        let mut sources_by_game: HashMap<String, Vec<GameSource>> = HashMap::new();
        for src in db::list_all_sources(&conn)? {
            sources_by_game
                .entry(src.game_id.clone())
                .or_default()
                .push(src);
        }
        for g in &mut games {
            if let Some(srcs) = sources_by_game.remove(&g.id) {
                g.sources = Some(srcs);
            }
        }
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
    let failed_writes = Arc::new(AtomicI32::new(0));
    let last_library_emit = Arc::new(std::sync::Mutex::new(std::time::Instant::now()));
    let mut join_set = tokio::task::JoinSet::new();

    for gid in matching_ids {
        if is_job_cancelled(job_id) {
            break;
        }

        let sem = Arc::clone(&semaphore);
        let done_counter = Arc::clone(&completed);
        let fail_counter = Arc::clone(&failed_writes);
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
            if is_job_cancelled(job_id) {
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
                let year = smart_match::extract_release_year(g.release_date.as_deref())
                    .or_else(|| smart_match::extract_paren_year(&g.title));
                let steam_id = g.sources.as_ref().and_then(|srcs| {
                    srcs.iter()
                        .find(|s| s.launcher_type == "steam")
                        .and_then(|s| s.external_app_id.clone())
                        .filter(|s| !s.trim().is_empty())
                });
                let gog_id = g.sources.as_ref().and_then(|srcs| {
                    srcs.iter()
                        .find(|s| s.launcher_type == "gog")
                        .and_then(|s| s.external_app_id.clone())
                        .filter(|s| !s.trim().is_empty())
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
                    is_blank(&g.poster_path),
                    is_blank(&g.hero_path),
                    is_blank(&g.logo_path),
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

            if is_job_cancelled(job_id) {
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

                if is_job_cancelled(job_id) || SYNC_CANCEL.load(Ordering::SeqCst) {
                    return;
                }

                let save_game_id = game_id.clone();
                let save_platform = platform_label.clone();
                let save_res = tokio::task::spawn_blocking(move || -> Result<(), String> {
                    let _meta_guard = GameMetadataGuard::try_acquire(&save_game_id)?;
                    let conn = open_default_db()?;
                    let Some(mut g) = db::get_game(&conn, &save_game_id)? else {
                        return Ok(());
                    };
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
                    if (overwrite_artwork || is_blank(&g.poster_path)) && poster_path.is_some() {
                        g.poster_path = poster_path;
                    }
                    if (overwrite_artwork || is_blank(&g.hero_path)) && hero_path.is_some() {
                        g.hero_path = hero_path;
                    }
                    if (overwrite_artwork || is_blank(&g.logo_path)) && logo_path.is_some() {
                        g.logo_path = logo_path;
                    }
                    if !g.is_generation_manual_override {
                        g.generation_id = compute_game_generation(
                            is_rom,
                            &save_platform,
                            g.release_date.as_deref(),
                            &gen_rules,
                        );
                    }
                    if meta.source != "none" {
                        g.metadata_json = serde_json::to_string(&meta).ok();
                    }
                    apply_franchise_and_collection(
                        &conn,
                        &mut g,
                        meta.franchise_name.as_deref(),
                    )
                })
                .await
                .map_err(|e| format!("Failed to join bulk metadata save task: {e}"))
                .and_then(|r| r);

                if let Err(e) = save_res {
                    eprintln!("[arcus] Failed to persist bulk metadata for {game_id}: {e}");
                    fail_counter.fetch_add(1, Ordering::SeqCst);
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

    let was_cancelled = is_job_cancelled(job_id);
    let fail_count = failed_writes.load(Ordering::SeqCst);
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
        } else if fail_count > 0 {
            Some(format!("Completed with {fail_count} failed game write(s)"))
        } else {
            None
        },
    };
    persist_and_emit_sync_status(&app, &finished);
    emit_library_updated(&app);
    job_guard.emit_target = None;
    Ok(finished)
}

// Safeguard: bulk_update_selected_metadata only updates `games` rows matching valid game IDs;
// it never modifies `series` (collection) metadata, poster, hero, logo, or overview fields.
#[tauri::command]
pub async fn bulk_update_selected_metadata(
    app: AppHandle,
    request: BulkSelectedMetadataRequest,
) -> Result<StoreSyncStatus, String> {
    let mut job_guard = JobGuard::try_acquire()?;
    let job_id = job_guard.id();
    SYNC_CANCEL.store(false, Ordering::SeqCst);

    let status_key = "bulk_selected".to_string();
    job_guard.set_emit_target(app.clone(), status_key.clone());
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

    let want_title = !is_artwork_only && fields.contains("title");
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
    let any_field_wanted = want_title
        || want_release_date
        || want_developer
        || want_publisher
        || want_franchise
        || want_controller
        || want_description
        || need_artwork;

    if !any_field_wanted {
        let done = StoreSyncStatus {
            store: status_key,
            phase: "complete".to_string(),
            is_running: false,
            progress_current: 0,
            progress_total: 0,
            last_synced_at: Some(Utc::now().to_rfc3339()),
            game_count: 0,
            error_message: None,
            detail_message: Some("No compatible fields selected for the chosen source".to_string()),
        };
        persist_and_emit_sync_status(&app, &done);
        job_guard.emit_target = None;
        return Ok(done);
    }

    let prep_res = tokio::task::spawn_blocking(|| -> Result<_, String> {
        let conn = open_default_db()?;
        let settings = db::get_app_settings(&conn)?;
        let routes = if settings.source_metadata_routes.is_empty() {
            default_source_metadata_routes()
        } else {
            settings.source_metadata_routes.clone()
        };
        Ok((routes, settings.generations))
    })
    .await
    .map_err(|e| format!("Failed to join metadata setup task: {e}"))
    .and_then(|r| r);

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
    let failed_writes = Arc::new(AtomicI32::new(0));
    let last_library_emit = Arc::new(std::sync::Mutex::new(std::time::Instant::now()));
    let mut join_set = tokio::task::JoinSet::new();

    for gid in game_ids {
        if is_job_cancelled(job_id) {
            break;
        }

        let sem = Arc::clone(&semaphore);
        let done_counter = Arc::clone(&completed);
        let fail_counter = Arc::clone(&failed_writes);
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
            if is_job_cancelled(job_id) {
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
                let year = smart_match::extract_release_year(g.release_date.as_deref())
                    .or_else(|| smart_match::extract_paren_year(&g.title));
                let steam_id = g.sources.as_ref().and_then(|srcs| {
                    srcs.iter()
                        .find(|s| s.launcher_type == "steam")
                        .and_then(|s| s.external_app_id.clone())
                        .filter(|s| !s.trim().is_empty())
                });
                let gog_id = g.sources.as_ref().and_then(|srcs| {
                    srcs.iter()
                        .find(|s| s.launcher_type == "gog")
                        .and_then(|s| s.external_app_id.clone())
                        .filter(|s| !s.trim().is_empty())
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
                    is_blank(&g.poster_path),
                    is_blank(&g.hero_path),
                    is_blank(&g.logo_path),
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

            if is_job_cancelled(job_id) {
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

                if is_job_cancelled(job_id) || SYNC_CANCEL.load(Ordering::SeqCst) {
                    return;
                }

                let save_game_id = game_id.clone();
                let save_platform = platform_label.clone();
                let save_res = tokio::task::spawn_blocking(move || -> Result<(), String> {
                    let _meta_guard = GameMetadataGuard::try_acquire(&save_game_id)?;
                    let conn = open_default_db()?;
                    let Some(mut game) = db::get_game(&conn, &save_game_id)? else {
                        return Ok(());
                    };
                    if want_title {
                        if let Some(ref t) = meta.title {
                            let trimmed = t.trim();
                            if !trimmed.is_empty()
                                && (overwrite_existing || game.title.trim().is_empty())
                            {
                                game.title = trimmed.to_string();
                                game.sort_title = db::make_sort_title(trimmed);
                            }
                        }
                    }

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
                                if overwrite_existing || is_blank(&game.release_date) {
                                    game.release_date = Some(normalized);
                                    if !game.is_generation_manual_override {
                                        game.generation_id = compute_game_generation(
                                            is_rom,
                                            &save_platform,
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
                            let existing_blank = is_blank(&game.developer);
                            if !trimmed.is_empty() && (overwrite_existing || existing_blank) {
                                game.developer = Some(trimmed.to_string());
                            }
                        }
                    }

                    if want_publisher {
                        if let Some(ref pub_name) = meta.publisher {
                            let trimmed = pub_name.trim();
                            let existing_blank = is_blank(&game.publisher);
                            if !trimmed.is_empty() && (overwrite_existing || existing_blank) {
                                game.publisher = Some(trimmed.to_string());
                            }
                        }
                    }

                    if want_description {
                        if let Some(ref desc) = meta.description {
                            let trimmed = desc.trim();
                            let existing_blank = is_blank(&game.description);
                            if !trimmed.is_empty() && (overwrite_existing || existing_blank) {
                                game.description = Some(trimmed.to_string());
                            }
                        }
                    }

                    if want_controller {
                        if let Some(ref cs) = meta.controller_support {
                            let norm = normalize_controller_support(Some(cs));
                            if overwrite_existing
                                || (game.controller_support != "controller" && norm == "controller")
                            {
                                game.controller_support = norm;
                            }
                        }
                    }

                    if want_poster
                        && (overwrite_existing || is_blank(&game.poster_path))
                        && poster_path.is_some()
                    {
                        game.poster_path = poster_path;
                    }
                    if want_hero
                        && (overwrite_existing || is_blank(&game.hero_path))
                        && hero_path.is_some()
                    {
                        game.hero_path = hero_path;
                    }
                    if want_logo
                        && (overwrite_existing || is_blank(&game.logo_path))
                        && logo_path.is_some()
                    {
                        game.logo_path = logo_path;
                    }

                    let existing_franchise_blank = is_blank(&game.franchise);
                    if want_franchise
                        && !game.is_franchise_locked
                        && (overwrite_existing || existing_franchise_blank)
                    {
                        apply_franchise_and_collection(
                            &conn,
                            &mut game,
                            meta.franchise_name.as_deref(),
                        )
                    } else {
                        db::update_game(&conn, &game)
                    }
                })
                .await
                .map_err(|e| format!("Failed to join selected metadata save task: {e}"))
                .and_then(|r| r);

                if let Err(e) = save_res {
                    eprintln!("[arcus] Failed to persist selected metadata for {game_id}: {e}");
                    fail_counter.fetch_add(1, Ordering::SeqCst);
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

    let was_cancelled = is_job_cancelled(job_id);
    let fail_count = failed_writes.load(Ordering::SeqCst);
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
        } else if fail_count > 0 {
            Some(format!("Completed with {fail_count} failed game write(s)"))
        } else {
            None
        },
    };
    persist_and_emit_sync_status(&app, &finished);
    emit_library_updated(&app);
    job_guard.emit_target = None;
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
    skip_enrich: Option<bool>,
) -> Result<ApplyMetadataResult, String> {
    let _meta_guard = GameMetadataGuard::try_acquire(&game_id)?;

    // Verify game exists before downloading any artwork (CONF-05).
    {
        let conn = open_default_db()?;
        if db::get_game(&conn, &game_id)?.is_none() {
            return Err("Game not found".to_string());
        }
    }

    let wants = |key: &str, fallback: bool| -> bool {
        match selected_fields.as_deref() {
            Some(list) => list.iter().any(|k| k == key),
            None => fallback,
        }
    };

    let want_title = wants("title", false);
    let want_release_date = wants("release_date", apply_fields);
    let want_developer = wants("developer", apply_fields);
    let want_publisher = wants("publisher", apply_fields);
    let want_description = wants("description", apply_fields);
    let want_controller = wants("controller_support", apply_fields);
    let want_franchise = match selected_fields.as_deref() {
        Some(list) => list.iter().any(|k| k == "franchise"),
        None => apply_fields,
    };
    let want_poster = wants("poster", apply_media);
    let want_hero = wants("hero", apply_media);
    let want_logo = wants("logo", apply_media);

    let all_requested_present = selected_fields.is_some()
        && (!want_title || !result.title.trim().is_empty())
        && (!want_release_date || !is_blank(&result.release_date))
        && (!want_developer || !is_blank(&result.developer))
        && (!want_publisher || !is_blank(&result.publisher))
        && (!want_description || !is_blank(&result.description))
        && (!want_controller || !is_blank(&result.controller_support))
        && (!want_franchise || !is_blank(&result.franchise_name))
        && (!want_poster || !is_blank(&result.cover_url))
        && (!want_hero || !is_blank(&result.hero_url))
        && (!want_logo || !is_blank(&result.logo_url));

    let enriched = if skip_enrich == Some(true) || all_requested_present {
        result
    } else {
        metadata::enrich_search_result_details(&result).await
    };

    let mut applied_fields: Vec<String> = Vec::new();
    let mut failed_fields: Vec<String> = Vec::new();

    let (poster_path, hero_path, logo_path) = if want_poster || want_hero || want_logo {
        let poster_fut = async {
            if want_poster {
                if let Some(ref url) = enriched.cover_url.as_ref().filter(|u| !u.trim().is_empty()) {
                    match artwork::import_artwork_from_url(url, "poster", &game_id).await {
                        Ok(p) => (Some(p.full_path), false),
                        Err(_) if url.ends_with("library_600x900_2x.jpg") => {
                            let fallback_url =
                                url.replace("library_600x900_2x.jpg", "library_600x900.jpg");
                            match artwork::import_artwork_from_url(&fallback_url, "poster", &game_id)
                                .await
                            {
                                Ok(p) => (Some(p.full_path), false),
                                Err(_) => (None, true),
                            }
                        }
                        Err(_) => (None, true),
                    }
                } else {
                    (None, false)
                }
            } else {
                (None, false)
            }
        };
        let hero_fut = async {
            if want_hero {
                if let Some(ref url) = enriched.hero_url.as_ref().filter(|u| !u.trim().is_empty()) {
                    match artwork::import_artwork_from_url(url, "hero", &game_id).await {
                        Ok(p) => (Some(p.full_path), false),
                        Err(_) => (None, true),
                    }
                } else {
                    (None, false)
                }
            } else {
                (None, false)
            }
        };
        let logo_fut = async {
            if want_logo {
                if let Some(ref url) = enriched.logo_url.as_ref().filter(|u| !u.trim().is_empty()) {
                    match artwork::import_artwork_from_url(url, "logo", &game_id).await {
                        Ok(p) => (Some(p.full_path), false),
                        Err(_) => (None, true),
                    }
                } else {
                    (None, false)
                }
            } else {
                (None, false)
            }
        };
        tokio::join!(poster_fut, hero_fut, logo_fut)
    } else {
        ((None, false), (None, false), (None, false))
    };

    let (poster_path, poster_failed) = poster_path;
    let (hero_path, hero_failed) = hero_path;
    let (logo_path, logo_failed) = logo_path;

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

    let prev_series_id = game.series_id.clone();

    if want_title {
        let trimmed = enriched.title.trim();
        if !trimmed.is_empty() {
            game.title = trimmed.to_string();
            game.sort_title = db::make_sort_title(trimmed);
            applied_fields.push("title".to_string());
            applied_fields.push("sort_title".to_string());
        }
    }

    if want_release_date {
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
                applied_fields.push("release_date".to_string());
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
    if want_developer {
        if let Some(ref dev) = enriched.developer {
            if !dev.trim().is_empty() {
                game.developer = Some(dev.trim().to_string());
                applied_fields.push("developer".to_string());
            }
        }
    }
    if want_publisher {
        if let Some(ref pub_name) = enriched.publisher {
            if !pub_name.trim().is_empty() {
                game.publisher = Some(pub_name.trim().to_string());
                applied_fields.push("publisher".to_string());
            }
        }
    }
    if want_description {
        if let Some(ref desc) = enriched.description {
            if !desc.trim().is_empty() {
                game.description = Some(desc.trim().to_string());
                applied_fields.push("description".to_string());
            }
        }
    }
    if want_controller {
        if let Some(ref cs) = enriched.controller_support {
            game.controller_support = normalize_controller_support(Some(cs));
            applied_fields.push("controller_support".to_string());
        }
    }

    if want_poster {
        if let Some(p) = poster_path {
            game.poster_path = Some(p);
            applied_fields.push("poster".to_string());
        } else if poster_failed {
            failed_fields.push("poster".to_string());
        }
    }
    if want_hero {
        if let Some(h) = hero_path {
            game.hero_path = Some(h);
            applied_fields.push("hero".to_string());
        } else if hero_failed {
            failed_fields.push("hero".to_string());
        }
    }
    if want_logo {
        if let Some(l) = logo_path {
            game.logo_path = Some(l);
            applied_fields.push("logo".to_string());
        } else if logo_failed {
            failed_fields.push("logo".to_string());
        }
    }

    if selected_fields.is_some() {
        if want_franchise && !game.is_franchise_locked {
            if let Some(trimmed_fr) = enriched
                .franchise_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
            {
                game.franchise = Some(trimmed_fr);
                applied_fields.push("franchise".to_string());
            }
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
        if !game.is_franchise_locked && !is_blank(&enriched.franchise_name) {
            applied_fields.push("franchise".to_string());
        }
        apply_franchise_and_collection(&conn, &mut game, enriched.franchise_name.as_deref())?;
    } else {
        db::update_game(&conn, &game)?;
    }

    let reloaded = db::get_game(&conn, &game_id)?.ok_or_else(|| "Game not found".to_string())?;
    if reloaded.series_id != prev_series_id {
        applied_fields.push("series_id".to_string());
    }
    emit_library_updated(&app);
    Ok(ApplyMetadataResult {
        game: reloaded,
        applied_fields,
        failed_fields,
    })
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
    app: AppHandle,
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
    let item = created
        .pop()
        .ok_or_else(|| "Failed to create blacklist entry".to_string())?;
    schedule_shell_refresh(app);
    Ok(item)
}

#[tauri::command]
pub fn blacklist_games_batch(
    app: AppHandle,
    items: Vec<BlacklistGameEntry>,
) -> Result<Vec<BlacklistedItem>, String> {
    let conn = open_default_db()?;
    let created = db::blacklist_games_batch(&conn, &items)?;
    schedule_shell_refresh(app);
    Ok(created)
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
