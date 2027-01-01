//! Arcus SQLite Database Layer
//!
//! Configured for instant startup and low memory footprint:
//! - WAL journaling
//! - Foreign keys ON
//! - `synchronous = NORMAL`
//! - `temp_store = MEMORY`
//! - `is_series_manual_override`, `is_franchise_locked`, and `is_manual_override` flags protect user edits from metadata updates.

use crate::models::{normalize_controller_support, Game, GameSource, Series};
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

mod schema;
mod migrations;
mod library;
mod games;
mod sources;
mod series;
mod emulators;
mod settings;
mod backup;

#[cfg(test)]
mod tests;

pub use schema::init_schema;
pub use migrations::list_store_game_ids_missing_poster;
pub use library::{load_library_payload, get_sync_status};
pub use games::{list_games, get_game, create_manual_game, update_game, bulk_update_games, delete_games_batch, blacklist_games_batch, move_games_to_series_batch, reorder_games_in_series, reorder_sub_series, set_games_hidden, set_games_completion_status, upsert_discovered_game, upsert_discovered_games_batch, record_game_launched, list_recently_played_games, recompute_all_generations, reconcile_store_installed_state, merge_games, assign_game_to_franchise_collection};
pub use sources::{list_all_sources, list_sources_for_game, get_game_source, unlink_game_source, patch_game_source, split_game_source, update_source_install_state, list_missing_file_sources};
pub use series::{list_series, create_series, update_series, set_series_poster, unmerge_sub_series, delete_series, delete_unused_series, get_series_member_posters};
pub use emulators::{list_emulators, get_emulator, list_emulator_platforms, save_emulator, delete_emulator};
pub use settings::{list_blacklisted_items, remove_blacklisted_item, clear_blacklist, count_games_per_launcher, load_generation_rules, get_app_settings, patch_app_settings, save_store_sync_status, reset_stale_sync_states};
pub use backup::{backup_database, restore_database, list_auto_backups, run_daily_auto_backup};

use migrations::{has_column, has_table, migrate_emulator_platform_columns, migrate_game_columns, migrate_game_source_columns, migrate_series_columns, migrate_v0_13_emulator_args, migrate_v0_13_repair_multi_platform_rom_labels, migrate_v0_14_1_updates, migrate_v0_14_4_updates, migrate_v0_14_updates, normalize_completion_status};
use games::is_primary_or_sole_source;
use sources::{promote_default_source, MARK_SOURCE_UNINSTALLED_SQL};
#[cfg(test)]
use games::normalize_external_app_id_for_lookup;
#[cfg(test)]
use backup::{append_path_suffix, is_auto_backup_filename};

pub(super) fn with_tx<T>(
    conn: &Connection,
    begin_sql: &str,
    label: &str,
    f: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    conn.execute_batch(begin_sql)
        .map_err(|e| format!("Failed to begin {label} transaction: {e}"))?;
    match f() {
        Ok(val) => {
            if let Err(e) = conn.execute_batch("COMMIT") {
                let _ = conn.execute_batch("ROLLBACK");
                return Err(format!("Failed to commit {label} transaction: {e}"));
            }
            Ok(val)
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

pub(super) fn with_immediate_tx<T>(
    conn: &Connection,
    label: &str,
    f: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    with_tx(conn, "BEGIN IMMEDIATE", label, f)
}

pub(super) fn exec_sql(conn: &Connection, sql: &str, p: impl rusqlite::Params) -> Result<usize, String> {
    conn.execute(sql, p).map_err(|e| e.to_string())
}

pub(super) fn query_opt<T, P: rusqlite::Params, F: FnOnce(&rusqlite::Row<'_>) -> rusqlite::Result<T>>(
    conn: &Connection, sql: &str, p: P, f: F,
) -> Result<Option<T>, String> {
    conn.query_row(sql, p, f).optional().map_err(|e| e.to_string())
}

pub(super) fn exists_row(conn: &Connection, sql: &str, p: impl rusqlite::Params) -> Result<bool, String> {
    conn.query_row(sql, p, |r| r.get(0)).map_err(|e| e.to_string())
}

pub(super) fn query_all<T, P: rusqlite::Params, F: FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>>(
    conn: &Connection, sql: &str, p: P, f: F,
) -> Result<Vec<T>, String> {
    let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
    let rows = stmt.query_map(p, f).map_err(|e| e.to_string())?;
    rows.collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())
}

pub(super) fn group_sources_by_game(conn: &Connection) -> Result<HashMap<String, Vec<GameSource>>, String> {
    let mut by_game: HashMap<String, Vec<GameSource>> = HashMap::new();
    for s in list_all_sources(conn)? {
        by_game.entry(s.game_id.clone()).or_default().push(s);
    }
    Ok(by_game)
}

pub(super) fn list_series_descendants(conn: &Connection, series_id: &str) -> Result<Vec<String>, String> {
    query_all(
        conn,
        "WITH RECURSIVE desc_tree(id, depth) AS (
             SELECT id, 0 FROM series WHERE id = ?1
             UNION
             SELECT s.id, d.depth + 1 FROM series s INNER JOIN desc_tree d ON s.parent_series_id = d.id
         )
         SELECT id FROM desc_tree ORDER BY depth DESC",
        params![series_id],
        |r| r.get::<_, String>(0),
    )
}

pub(super) fn normalize_path_key(raw: &str) -> String {
    raw.trim().replace('/', "\\").to_ascii_lowercase()
}

pub(super) fn get_setting_json(conn: &Connection, key: &str) -> Result<Option<String>, String> {
    query_opt(conn, "SELECT value_json FROM app_settings WHERE key = ?1", params![key], |r| r.get(0))
}

pub(super) fn set_setting_json(conn: &Connection, key: &str, value_json: &str) -> Result<(), String> {
    exec_sql(conn, "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES (?1, ?2)", params![key, value_json])?;
    Ok(())
}

pub(super) fn next_series_position(conn: &Connection, series_id: &str) -> i32 {
    conn.query_row(
        "SELECT COALESCE(MAX(series_position), -1) + 1 FROM games WHERE series_id = ?1",
        params![series_id],
        |r| r.get(0),
    )
    .unwrap_or(0)
}

pub(super) const GAME_COLS: &str = "id, series_id, series_position, title, sort_title, description, \
    release_date, developer, publisher, controller_support, completion_status, is_favorite, is_hidden, \
    poster_path, hero_path, logo_path, metadata_json, added_at, is_series_manual_override, \
    last_played_at, generation_id, is_generation_manual_override, icon_path, franchise, \
    is_franchise_locked, extra_generation_ids, edition_tag";

pub(super) const SOURCE_COLS: &str = "id, game_id, launcher_type, external_app_id, edition_label, \
    platform_label, emulator_id, rom_path, install_dir, executable_path, launch_uri, install_uri, \
    launch_args, is_installed, is_default, install_size_bytes, skip_launcher_override, \
    emulator_profile_id";

pub(super) fn initialized_db_paths() -> &'static Mutex<HashSet<PathBuf>> {
    static INIT_SET: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
    INIT_SET.get_or_init(|| Mutex::new(HashSet::new()))
}

pub(super) fn db_init_mutex(key: &Path) -> Arc<Mutex<()>> {
    static INIT_LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    let map = INIT_LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = map.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .entry(key.to_path_buf())
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

pub(super) fn canonical_db_key(path: &Path) -> Option<PathBuf> {
    if path.as_os_str().is_empty() || path == Path::new(":memory:") {
        return None;
    }
    Some(std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()))
}

pub(super) fn clear_initialized_db_path(path: &Path) {
    if let Ok(mut guard) = initialized_db_paths().lock() {
        guard.remove(path);
        if let Ok(canon) = std::fs::canonicalize(path) {
            guard.remove(&canon);
        }
    }
}

pub fn app_data_dir() -> PathBuf {
    let base = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("Arcus")
}

pub fn default_db_path() -> PathBuf {
    app_data_dir().join("arcus.db")
}

pub fn open_db(path: &Path) -> Result<Connection, String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create database directory: {}", e))?;
    }
    let conn =
        Connection::open(path).map_err(|e| format!("Failed to open SQLite database: {}", e))?;
    configure_connection(&conn)?;
    if let Some(k) = canonical_db_key(path) {
        let init_lock = db_init_mutex(&k);
        let _init_guard = init_lock
            .lock()
            .map_err(|_| "Database initialization lock poisoned".to_string())?;
        let already_init = initialized_db_paths()
            .lock()
            .map(|s| s.contains(&k))
            .unwrap_or(false);
        if !already_init {
            init_schema(&conn)?;
            if let Ok(mut guard) = initialized_db_paths().lock() {
                guard.insert(k);
            }
        }
    } else {
        init_schema(&conn)?;
    }
    Ok(conn)
}

#[cfg(test)]
pub fn open_in_memory() -> Result<Connection, String> {
    let conn = Connection::open_in_memory()
        .map_err(|e| format!("Failed to open in-memory SQLite DB: {}", e))?;
    configure_connection(&conn)?;
    init_schema(&conn)?;
    Ok(conn)
}

fn configure_connection(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "
        PRAGMA busy_timeout = 5000;
        PRAGMA journal_mode = WAL;
        PRAGMA foreign_keys = ON;
        PRAGMA synchronous = NORMAL;
        PRAGMA temp_store = MEMORY;
        ",
    )
    .map_err(|e| format!("Failed to configure SQLite PRAGMAs: {}", e))
}

pub(super) fn now_iso() -> String {
    Utc::now().to_rfc3339()
}

/// Strips trademark symbols (`™`, `®`, `©`, `℠`) and tidies stray spaces before colons
/// (e.g. `"BioShock® : Infinite"` -> `"BioShock: Infinite"`).
pub fn sanitize_title(raw: &str) -> String {
    let stripped = crate::metadata::strip_trademark_symbols(raw);
    let tidied = stripped.replace(" :", ":").trim().to_string();
    if tidied.is_empty() {
        raw.trim().to_string()
    } else {
        tidied
    }
}

pub fn make_sort_title(title: &str) -> String {
    sanitize_title(title)
}

pub fn ensure_collection_suffix(name: &str) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let lower = trimmed.to_ascii_lowercase();
    let already_suffixed = lower
        .strip_suffix("collection")
        .map(|prefix| match prefix.chars().next_back() {
            None => true,
            Some(ch) => !ch.is_alphanumeric() && ch != '_',
        })
        .unwrap_or(false);
    if already_suffixed {
        trimmed.to_string()
    } else {
        format!("{trimmed} Collection")
    }
}

pub(super) fn map_series_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Series> {
    Ok(Series {
        id: row.get(0)?,
        parent_series_id: row.get(1)?,
        name: row.get(2)?,
        sort_title: row.get(3)?,
        overview: row.get(4)?,
        display_mode: row.get(5)?,
        sort_mode: row.get(6)?,
        sort_position: row.get(7)?,
        poster_path: row.get(8)?,
        hero_path: row.get(9)?,
        logo_path: row.get(10)?,
        external_franchise_id: row.get(11)?,
        is_manual_override: row.get::<_, i32>(12)? != 0,
        collapse_in_library: row.get::<_, i32>(13)? != 0,
        custom_sub_order: row.get::<_, i32>(14)? != 0,
    })
}

fn parse_extra_generation_ids(raw: Option<String>) -> Vec<String> {
    raw.as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|s| serde_json::from_str::<Vec<String>>(s).ok())
        .map(|parsed| dedup_trimmed_vec(&parsed))
        .unwrap_or_default()
}

fn dedup_trimmed_vec(ids: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for id in ids {
        let t = id.trim();
        if !t.is_empty() && seen.insert(t.to_string()) {
            out.push(t.to_string());
        }
    }
    out
}

pub(super) fn serialize_extra_generation_ids(ids: &[String]) -> Option<String> {
    let cleaned = dedup_trimmed_vec(ids);
    (!cleaned.is_empty()).then(|| serde_json::to_string(&cleaned).ok()).flatten()
}

pub(super) fn normalize_optional_trimmed(val: Option<&str>) -> Option<String> {
    val.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

pub(super) fn normalize_edition_tag(val: Option<&str>) -> Option<String> {
    normalize_optional_trimmed(val).map(|s| s.to_ascii_lowercase())
}

pub(super) fn map_game_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Game> {
    let raw_controller: Option<String> = row.get(9)?;
    let raw_extra_gens: Option<String> = row.get(25)?;
    Ok(Game {
        id: row.get(0)?,
        series_id: row.get(1)?,
        series_position: row.get(2)?,
        title: row.get(3)?,
        sort_title: row.get(4)?,
        description: row.get(5)?,
        release_date: row.get(6)?,
        developer: row.get(7)?,
        publisher: row.get(8)?,
        controller_support: normalize_controller_support(raw_controller.as_deref()),
        completion_status: normalize_completion_status(&row.get::<_, String>(10)?),
        is_favorite: row.get::<_, i32>(11)? != 0,
        is_hidden: row.get::<_, i32>(12)? != 0,
        poster_path: row.get(13)?,
        hero_path: row.get(14)?,
        logo_path: row.get(15)?,
        icon_path: row.get(22)?,
        metadata_json: row.get(16)?,
        added_at: row.get(17)?,
        is_series_manual_override: row.get::<_, i32>(18)? != 0,
        last_played_at: row.get(19)?,
        generation_id: row.get(20)?,
        is_generation_manual_override: row.get::<_, i32>(21)? != 0,
        franchise: row.get(23)?,
        is_franchise_locked: row.get::<_, i32>(24)? != 0,
        extra_generation_ids: parse_extra_generation_ids(raw_extra_gens),
        edition_tag: row.get(26)?,
        sources: None,
    })
}

/// Inserts multiple blacklist entries and deletes the corresponding game rows
/// in a single transaction. Never deletes any files on disk.
pub(super) fn normalize_blacklist_key(source_type: &str, identifier: &str) -> (String, String) {
    let norm_source = source_type.trim().to_ascii_lowercase();
    let trimmed_ident = identifier.trim();
    let norm_ident = if norm_source == "rom" {
        normalize_path_key(trimmed_ident)
    } else if norm_source == "xbox" {
        trimmed_ident.to_ascii_lowercase()
    } else {
        trimmed_ident.to_string()
    };
    (norm_source, norm_ident)
}

pub(super) fn map_source_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<GameSource> {
    Ok(GameSource {
        id: row.get(0)?,
        game_id: row.get(1)?,
        launcher_type: row.get(2)?,
        external_app_id: row.get(3)?,
        edition_label: row.get(4)?,
        platform_label: row.get(5)?,
        emulator_id: row.get(6)?,
        emulator_profile_id: row.get(17)?,
        rom_path: row.get(7)?,
        install_dir: row.get(8)?,
        executable_path: row.get(9)?,
        launch_uri: row.get(10)?,
        install_uri: row.get(11)?,
        launch_args: row.get(12)?,
        is_installed: row.get::<_, i32>(13)? != 0,
        is_default: row.get::<_, i32>(14)? != 0,
        install_size_bytes: row.get(15)?,
        skip_launcher_override: row.get::<_, Option<i32>>(16)?.map(|v| v != 0),
    })
}
