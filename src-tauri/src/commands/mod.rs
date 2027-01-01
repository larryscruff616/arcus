//! Tauri v2 IPC Command Handlers for Arcus v0.4.0.

use crate::artwork;
use crate::credentials;
use crate::db;
use crate::launchers;
use crate::models::{
    default_source_metadata_routes, AppSettings, EmulatorPresetDatabase, Game, SourceMetadataRoute,
    StoreSyncStatus,
};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use tauri::{AppHandle, Emitter, Manager};

pub(super) const PLAYNITE_EMULATORS_RAW_BASE: &str =
    "https://raw.githubusercontent.com/JosefNemec/Playnite/master/source/Playnite/Emulation/Emulators";

pub(super) static SYNC_CANCEL: AtomicBool = AtomicBool::new(false);
static JOB_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
pub(super) static ACTIVE_JOB_ID: AtomicU64 = AtomicU64::new(0);
pub(super) static CANCELLED_JOB_ID: AtomicU64 = AtomicU64::new(0);
static NEXT_JOB_ID: AtomicU64 = AtomicU64::new(1);
pub(super) static DB_EPOCH: AtomicU64 = AtomicU64::new(0);
pub(super) static ACTIVE_LAUNCHED_GAMES: AtomicUsize = AtomicUsize::new(0);
static ACTIVE_INSTALL_WATCHERS: OnceLock<Mutex<HashMap<String, u64>>> = OnceLock::new();
static NEXT_WATCHER_TOKEN: AtomicU64 = AtomicU64::new(1);
static ACTIVE_SYNC_STORE: OnceLock<Mutex<Option<String>>> = OnceLock::new();
static ACTIVE_GAME_METADATA_OPS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
static LAST_SYNC_DB_WRITE: OnceLock<Mutex<HashMap<String, (String, std::time::Instant)>>> =
    OnceLock::new();
static SHUTDOWN_FLUSH_NOTIFY: OnceLock<(Mutex<bool>, Condvar)> = OnceLock::new();

pub(super) fn populate_credential_flags(settings: &mut AppSettings) {
    settings.has_igdb_credentials =
        credentials::has_secret("igdb_client_id") && credentials::has_secret("igdb_client_secret");
    settings.has_steamgriddb_key = credentials::has_secret("steamgriddb_api_key");
}

pub(super) fn update_app_settings_json<F>(conn: &rusqlite::Connection, mutate: F) -> Result<(), String>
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

pub(super) fn update_settings_map_entry<F>(
    conn: &rusqlite::Connection,
    map_key: &str,
    entry_key: String,
    default_entry: impl FnOnce() -> serde_json::Value,
    mutate: F,
) -> Result<(), String>
where
    F: FnOnce(&mut serde_json::Map<String, serde_json::Value>),
{
    update_app_settings_json(conn, |base| {
        let base_obj = base
            .as_object_mut()
            .ok_or_else(|| "Stored app_settings is not a JSON object".to_string())?;
        let map_obj = base_obj
            .entry(map_key.to_string())
            .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()))
            .as_object_mut()
            .ok_or_else(|| format!("Stored app_settings.{map_key} is not a JSON object"))?;
        let entry = map_obj.entry(entry_key).or_insert_with(default_entry);
        if let Some(entry_obj) = entry.as_object_mut() {
            mutate(entry_obj);
        }
        Ok(())
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn make_sync_status(
    store: String,
    phase: &str,
    is_running: bool,
    progress_current: i32,
    progress_total: i32,
    game_count: i32,
    last_synced_at: Option<String>,
    error_message: Option<String>,
    detail_message: Option<String>,
) -> StoreSyncStatus {
    StoreSyncStatus {
        store,
        phase: phase.to_string(),
        is_running,
        progress_current,
        progress_total,
        last_synced_at,
        game_count,
        error_message,
        detail_message,
    }
}

pub fn is_job_in_flight() -> bool {
    JOB_IN_FLIGHT.load(Ordering::SeqCst)
}

pub(super) fn current_db_epoch() -> u64 {
    DB_EPOCH.load(Ordering::SeqCst)
}

pub(super) fn is_job_cancelled(job_id: u64) -> bool {
    SYNC_CANCEL.load(Ordering::SeqCst)
        || (job_id > 0 && CANCELLED_JOB_ID.load(Ordering::SeqCst) == job_id)
}

pub(super) fn is_sync_cancelled() -> bool {
    is_job_cancelled(ACTIVE_JOB_ID.load(Ordering::SeqCst))
}

pub(super) fn set_active_sync_store(store: Option<String>) {
    let lock = ACTIVE_SYNC_STORE.get_or_init(|| Mutex::new(None));
    if let Ok(mut g) = lock.lock() {
        *g = store;
    }
}

pub(super) fn get_active_sync_store() -> Option<String> {
    ACTIVE_SYNC_STORE
        .get()
        .and_then(|m| m.lock().ok().and_then(|g| g.clone()))
}

pub(crate) struct JobGuard {
    job_id: u64,
    pub(super) emit_target: Option<(AppHandle, String)>,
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

    pub(super) fn set_emit_target(&mut self, app: AppHandle, store: String) {
        set_active_sync_store(Some(store.clone()));
        self.emit_target = Some((app, store));
    }

    pub(super) fn id(&self) -> u64 {
        self.job_id
    }
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        let was_cancelled = is_job_cancelled(self.job_id);
        if was_cancelled {
            if let Some((ref app, ref store)) = self.emit_target {
                let cancelled = make_sync_status(
                    store.clone(),
                    "cancelled",
                    false,
                    0,
                    0,
                    0,
                    None,
                    None,
                    Some("Sync cancelled".to_string()),
                );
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

pub(super) struct GameMetadataGuard(String);

impl GameMetadataGuard {
    pub(super) fn try_acquire(game_id: &str) -> Result<Self, String> {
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

pub(super) fn register_watcher(key: String) -> u64 {
    let map = ACTIVE_INSTALL_WATCHERS.get_or_init(|| Mutex::new(HashMap::new()));
    let token = NEXT_WATCHER_TOKEN.fetch_add(1, Ordering::SeqCst);
    let mut g = map.lock().unwrap_or_else(|e| e.into_inner());
    g.insert(key, token);
    token
}

pub(super) fn try_register_watcher(key: String) -> Option<u64> {
    let map = ACTIVE_INSTALL_WATCHERS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut g = map.lock().unwrap_or_else(|e| e.into_inner());
    if g.contains_key(&key) {
        return None;
    }
    let token = NEXT_WATCHER_TOKEN.fetch_add(1, Ordering::SeqCst);
    g.insert(key, token);
    Some(token)
}

pub(super) fn is_watcher_current(key: &str, token: u64) -> bool {
    let Some(map) = ACTIVE_INSTALL_WATCHERS.get() else {
        return false;
    };
    let g = map.lock().unwrap_or_else(|e| e.into_inner());
    g.get(key) == Some(&token)
}

pub(super) fn remove_watcher(key: &str, token: u64) {
    if let Some(map) = ACTIVE_INSTALL_WATCHERS.get() {
        let mut g = map.lock().unwrap_or_else(|e| e.into_inner());
        if g.get(key) == Some(&token) {
            g.remove(key);
        }
    }
}

pub(super) fn has_active_source_watcher(source_id: &str) -> bool {
    let Some(map) = ACTIVE_INSTALL_WATCHERS.get() else {
        return false;
    };
    let g = map.lock().unwrap_or_else(|e| e.into_inner());
    g.contains_key(&format!("install_state:{source_id}"))
}

pub(super) fn is_blank(opt: &Option<String>) -> bool {
    opt.as_deref().map(|s| s.trim().is_empty()).unwrap_or(true)
}

pub(super) fn emit_sync_progress(app: &AppHandle, status: &StoreSyncStatus) {
    let _ = app.emit("sync-progress", status);
}

pub(super) fn emit_library_updated(app: &AppHandle) {
    let _ = app.emit("library-updated", ());
}

pub(super) fn schedule_shell_refresh(app: AppHandle) {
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

pub(super) fn resolve_route_for_launcher(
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

pub(super) fn db_path() -> PathBuf {
    db::default_db_path()
}

pub fn auto_backups_dir() -> PathBuf {
    db::default_db_path()
        .parent()
        .map(|p| p.join("auto-backups"))
        .unwrap_or_else(|| db::app_data_dir().join("auto-backups"))
}

pub(super) fn open_default_db() -> Result<rusqlite::Connection, String> {
    db::open_db(&db_path())
}

pub(super) fn cached_emulators_path() -> PathBuf {
    db::app_data_dir().join("emulators.json")
}

pub(super) fn resolve_resource_path(app: &AppHandle, rel: &str) -> PathBuf {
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

pub(super) fn read_emulator_definitions_json(app: &AppHandle) -> Result<String, String> {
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

pub(super) fn apply_franchise_and_collection(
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

pub(super) fn persist_and_emit_sync_status(app: &AppHandle, status: &StoreSyncStatus) {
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


mod emulators;
mod launch;
mod library;
mod metadata;
mod settings;
mod stores;

pub use emulators::*;
pub use launch::*;
pub use library::*;
pub use metadata::*;
pub use settings::*;
pub use stores::*;
