//! Arcus SQLite Database Layer
//!
//! Configured for instant startup and low memory footprint:
//! - WAL journaling
//! - Foreign keys ON
//! - `synchronous = NORMAL`
//! - `temp_store = MEMORY`
//! - FTS5 full-text search index kept in sync via triggers
//! - `is_series_manual_override`, `is_franchise_locked`, and `is_manual_override` flags protect user edits from metadata updates.

use crate::models::{
    compute_game_generation, normalize_controller_support, AppSettings, AutoBackupEntry,
    BlacklistedItem, BulkUpdateGamesRequest, Category, CategoryItem, CreateManualGameRequest,
    DiscoveredGame, Emulator, EmulatorPlatform, Game, GameSource, GenerationRule, LibraryPayload,
    MissingFileEntry, Series, StoreSyncStatus, SyncStatus,
};
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use uuid::Uuid;

fn initialized_db_paths() -> &'static Mutex<HashSet<PathBuf>> {
    static INIT_SET: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
    INIT_SET.get_or_init(|| Mutex::new(HashSet::new()))
}

fn db_init_mutex(key: &Path) -> Arc<Mutex<()>> {
    static INIT_LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    let map = INIT_LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = map.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .entry(key.to_path_buf())
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

fn canonical_db_key(path: &Path) -> Option<PathBuf> {
    if path.as_os_str().is_empty() || path == Path::new(":memory:") {
        return None;
    }
    Some(std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()))
}

fn clear_initialized_db_path(path: &Path) {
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

pub fn init_schema(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS series (
            id TEXT PRIMARY KEY,
            parent_series_id TEXT NULL REFERENCES series(id) ON DELETE SET NULL,
            name TEXT NOT NULL,
            sort_title TEXT NOT NULL,
            overview TEXT NULL,
            display_mode TEXT NOT NULL DEFAULT 'cards',
            sort_mode TEXT NOT NULL DEFAULT 'release_date',
            sort_position INTEGER NOT NULL DEFAULT 0,
            poster_path TEXT NULL,
            hero_path TEXT NULL,
            logo_path TEXT NULL,
            external_franchise_id TEXT NULL,
            is_manual_override INTEGER NOT NULL DEFAULT 0,
            collapse_in_library INTEGER NOT NULL DEFAULT 1,
            custom_sub_order INTEGER NOT NULL DEFAULT 0
        );

        CREATE TABLE IF NOT EXISTS games (
            id TEXT PRIMARY KEY,
            series_id TEXT NULL REFERENCES series(id) ON DELETE SET NULL,
            series_position INTEGER NOT NULL DEFAULT 0,
            title TEXT NOT NULL,
            sort_title TEXT NOT NULL,
            description TEXT NULL,
            release_date TEXT NULL,
            developer TEXT NULL,
            publisher TEXT NULL,
            controller_support TEXT NOT NULL DEFAULT 'km_only',
            completion_status TEXT NOT NULL DEFAULT 'unplayed',
            is_favorite INTEGER NOT NULL DEFAULT 0,
            is_hidden INTEGER NOT NULL DEFAULT 0,
            poster_path TEXT NULL,
            hero_path TEXT NULL,
            logo_path TEXT NULL,
            icon_path TEXT NULL,
            metadata_json TEXT NULL,
            added_at TEXT NOT NULL,
            is_series_manual_override INTEGER NOT NULL DEFAULT 0,
            last_played_at TEXT NULL,
            generation_id TEXT NULL,
            is_generation_manual_override INTEGER NOT NULL DEFAULT 0,
            franchise TEXT NULL,
            is_franchise_locked INTEGER NOT NULL DEFAULT 0,
            extra_generation_ids TEXT NULL,
            edition_tag TEXT NULL
        );

        CREATE TABLE IF NOT EXISTS emulators (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            executable_path TEXT NOT NULL,
            working_dir TEXT NULL,
            launch_args_template TEXT NOT NULL DEFAULT '\"{rom_path}\"',
            file_extensions_json TEXT NOT NULL DEFAULT '[]',
            preset_id TEXT NULL,
            auto_update_enabled INTEGER NOT NULL DEFAULT 1,
            installed_version TEXT NULL
        );

        CREATE TABLE IF NOT EXISTS emulator_platforms (
            id TEXT PRIMARY KEY,
            emulator_id TEXT NOT NULL REFERENCES emulators(id) ON DELETE CASCADE,
            platform_name TEXT NOT NULL,
            rom_folders_json TEXT NOT NULL DEFAULT '[]',
            scan_subfolders INTEGER NOT NULL DEFAULT 0,
            group_multi_disc INTEGER NOT NULL DEFAULT 1,
            exclude_patterns_json TEXT NOT NULL DEFAULT '[]',
            profile_name TEXT NULL,
            launch_args_template TEXT NULL,
            file_extensions_json TEXT NULL
        );

        CREATE TABLE IF NOT EXISTS game_sources (
            id TEXT PRIMARY KEY,
            game_id TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE,
            launcher_type TEXT NOT NULL,
            external_app_id TEXT NULL,
            edition_label TEXT NULL,
            platform_label TEXT NOT NULL DEFAULT 'PC',
            emulator_id TEXT NULL REFERENCES emulators(id) ON DELETE SET NULL,
            emulator_profile_id TEXT NULL,
            rom_path TEXT NULL,
            install_dir TEXT NULL,
            executable_path TEXT NULL,
            launch_uri TEXT NULL,
            install_uri TEXT NULL,
            launch_args TEXT NULL,
            is_installed INTEGER NOT NULL DEFAULT 0,
            is_default INTEGER NOT NULL DEFAULT 0,
            install_size_bytes INTEGER NULL,
            skip_launcher_override INTEGER NULL
        );

        CREATE TABLE IF NOT EXISTS categories (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            is_smart_filter INTEGER NOT NULL DEFAULT 0,
            filter_rules_json TEXT NULL,
            pin_to_home INTEGER NOT NULL DEFAULT 0,
            poster_path TEXT NULL
        );

        CREATE TABLE IF NOT EXISTS category_items (
            category_id TEXT NOT NULL REFERENCES categories(id) ON DELETE CASCADE,
            game_id TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE,
            position INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (category_id, game_id)
        );

        CREATE TABLE IF NOT EXISTS blacklisted_items (
            id TEXT PRIMARY KEY,
            source_type TEXT NOT NULL,
            identifier TEXT NOT NULL,
            title TEXT NOT NULL,
            added_at TEXT NOT NULL,
            UNIQUE(source_type, identifier)
        );

        CREATE TABLE IF NOT EXISTS app_settings (
            key TEXT PRIMARY KEY,
            value_json TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS sync_state (
            store TEXT PRIMARY KEY,
            status_json TEXT NOT NULL
        );

        -- Indexes for sub-10ms library loads and filtering
        CREATE INDEX IF NOT EXISTS idx_series_parent ON series(parent_series_id);
        CREATE INDEX IF NOT EXISTS idx_games_series ON games(series_id);
        CREATE INDEX IF NOT EXISTS idx_games_sort_title ON games(sort_title);
        CREATE INDEX IF NOT EXISTS idx_games_release_date ON games(release_date);
        CREATE INDEX IF NOT EXISTS idx_games_hidden ON games(is_hidden);
        CREATE INDEX IF NOT EXISTS idx_sources_game ON game_sources(game_id);
        CREATE INDEX IF NOT EXISTS idx_sources_launcher_ext ON game_sources(launcher_type, external_app_id);
        CREATE INDEX IF NOT EXISTS idx_sources_rom_path ON game_sources(rom_path);
        CREATE INDEX IF NOT EXISTS idx_emu_platforms_emu ON emulator_platforms(emulator_id);
        CREATE INDEX IF NOT EXISTS idx_category_items_game ON category_items(game_id);

        -- FTS5 full-text search index for instant global search
        CREATE VIRTUAL TABLE IF NOT EXISTS games_fts USING fts5(
            id UNINDEXED,
            title,
            description,
            developer,
            publisher,
            content='games',
            content_rowid='rowid'
        );

        CREATE TRIGGER IF NOT EXISTS games_fts_ai AFTER INSERT ON games BEGIN
            INSERT INTO games_fts(rowid, id, title, description, developer, publisher)
            VALUES (new.rowid, new.id, new.title, COALESCE(new.description, ''), COALESCE(new.developer, ''), COALESCE(new.publisher, ''));
        END;

        CREATE TRIGGER IF NOT EXISTS games_fts_ad AFTER DELETE ON games BEGIN
            INSERT INTO games_fts(games_fts, rowid, id, title, description, developer, publisher)
            VALUES ('delete', old.rowid, old.id, old.title, COALESCE(old.description, ''), COALESCE(old.developer, ''), COALESCE(old.publisher, ''));
        END;

        CREATE TRIGGER IF NOT EXISTS games_fts_au AFTER UPDATE OF title, description, developer, publisher ON games BEGIN
            INSERT INTO games_fts(games_fts, rowid, id, title, description, developer, publisher)
            VALUES ('delete', old.rowid, old.id, old.title, COALESCE(old.description, ''), COALESCE(old.developer, ''), COALESCE(old.publisher, ''));
            INSERT INTO games_fts(rowid, id, title, description, developer, publisher)
            VALUES (new.rowid, new.id, new.title, COALESCE(new.description, ''), COALESCE(new.developer, ''), COALESCE(new.publisher, ''));
        END;
        ",
    )
    .map_err(|e| format!("Failed to initialize SQLite schema: {}", e))?;

    // DB-04: Rebuild FTS5 index for pre-existing `games` rows in pre-FTS5 databases.
    let games_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM games", [], |r| r.get(0))
        .unwrap_or(0);
    if games_count > 0 {
        let fts_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM games_fts_docsize", [], |r| r.get(0))
            .unwrap_or(0);
        if fts_count == 0 {
            conn.execute("INSERT INTO games_fts(games_fts) VALUES('rebuild')", [])
                .map_err(|e| format!("Failed to rebuild games_fts index: {}", e))?;
        }
    }

    migrate_game_columns(conn)?;
    migrate_game_source_columns(conn)?;
    migrate_emulator_platform_columns(conn)?;
    migrate_series_columns(conn)?;
    conn.execute_batch(
        "
        CREATE INDEX IF NOT EXISTS idx_games_last_played ON games(last_played_at);
        CREATE INDEX IF NOT EXISTS idx_games_generation ON games(generation_id);
        ",
    )
    .map_err(|e| format!("Failed to create v0.4.0 indexes: {}", e))?;
    if has_column(conn, "game_sources", "emulator_id") {
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_sources_emulator ON game_sources(emulator_id)",
            [],
        )
        .map_err(|e| format!("Failed to create idx_sources_emulator: {}", e))?;
    }
    if has_column(conn, "games", "franchise") {
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_games_franchise_norm ON games(lower(trim(COALESCE(franchise, ''))))",
            [],
        )
        .map_err(|e| format!("Failed to create idx_games_franchise_norm: {}", e))?;
    }

    migrate_v0_3_store_reset(conn)?;
    migrate_v0_4_cleanup(conn)?;
    migrate_v0_5_updates(conn)?;
    migrate_v0_6_updates(conn)?;
    migrate_v0_7_updates(conn)?;
    migrate_v0_8_updates(conn)?;
    migrate_split_cross_source_games_v1(conn)?;
    migrate_v0_11_emulator_igdb_default(conn)?;
    migrate_v0_11_repair_corrupted_rom_titles(conn)?;
    migrate_v0_12_cover_defaults(conn)?;
    migrate_v0_12_strip_trademarks(conn)?;
    migrate_v0_13_emulator_args(conn)?;
    migrate_v0_13_repair_multi_platform_rom_labels(conn)?;
    migrate_v0_14_updates(conn)?;
    migrate_v0_14_1_updates(conn)?;
    migrate_v0_14_4_updates(conn)?;
    Ok(())
}

/// Idempotently adds v0.4.0+ columns to `games` for existing databases.
fn migrate_game_columns(conn: &Connection) -> Result<(), String> {
    let mut stmt = conn
        .prepare("PRAGMA table_info(games)")
        .map_err(|e| format!("Failed to inspect games columns: {}", e))?;
    let cols: Vec<String> = stmt
        .query_map([], |r| r.get::<_, String>(1))
        .map_err(|e| e.to_string())?
        .filter_map(|r| r.ok())
        .collect();
    drop(stmt);

    // Only attempt ALTER TABLE when the games table exists (older test fixtures may omit it)
    if cols.is_empty() {
        return Ok(());
    }

    let required = [
        ("last_played_at", "ALTER TABLE games ADD COLUMN last_played_at TEXT NULL"),
        ("generation_id", "ALTER TABLE games ADD COLUMN generation_id TEXT NULL"),
        (
            "is_generation_manual_override",
            "ALTER TABLE games ADD COLUMN is_generation_manual_override INTEGER NOT NULL DEFAULT 0",
        ),
        ("icon_path", "ALTER TABLE games ADD COLUMN icon_path TEXT NULL"),
        ("franchise", "ALTER TABLE games ADD COLUMN franchise TEXT NULL"),
        (
            "is_franchise_locked",
            "ALTER TABLE games ADD COLUMN is_franchise_locked INTEGER NOT NULL DEFAULT 0",
        ),
        (
            "extra_generation_ids",
            "ALTER TABLE games ADD COLUMN extra_generation_ids TEXT NULL",
        ),
        ("edition_tag", "ALTER TABLE games ADD COLUMN edition_tag TEXT NULL"),
    ];

    for (name, sql) in required {
        if !cols.iter().any(|c| c.eq_ignore_ascii_case(name)) {
            conn.execute_batch(sql)
                .map_err(|e| format!("Failed to add column {name}: {e}"))?;
        }
    }
    Ok(())
}

/// Idempotently adds new columns to `game_sources` for existing databases.
fn migrate_game_source_columns(conn: &Connection) -> Result<(), String> {
    let mut stmt = conn
        .prepare("PRAGMA table_info(game_sources)")
        .map_err(|e| format!("Failed to inspect game_sources columns: {}", e))?;
    let cols: Vec<String> = stmt
        .query_map([], |r| r.get::<_, String>(1))
        .map_err(|e| e.to_string())?
        .filter_map(|r| r.ok())
        .collect();
    drop(stmt);

    if cols.is_empty() {
        return Ok(());
    }

    if !cols
        .iter()
        .any(|c| c.eq_ignore_ascii_case("skip_launcher_override"))
    {
        conn.execute_batch("ALTER TABLE game_sources ADD COLUMN skip_launcher_override INTEGER NULL")
            .map_err(|e| format!("Failed to add column skip_launcher_override: {e}"))?;
    }
    if !cols
        .iter()
        .any(|c| c.eq_ignore_ascii_case("emulator_profile_id"))
    {
        conn.execute_batch("ALTER TABLE game_sources ADD COLUMN emulator_profile_id TEXT NULL")
            .map_err(|e| format!("Failed to add column emulator_profile_id: {e}"))?;
    }
    Ok(())
}

/// Idempotently adds profile columns to `emulator_platforms` for existing databases.
fn migrate_emulator_platform_columns(conn: &Connection) -> Result<(), String> {
    let mut stmt = conn
        .prepare("PRAGMA table_info(emulator_platforms)")
        .map_err(|e| format!("Failed to inspect emulator_platforms columns: {}", e))?;
    let cols: Vec<String> = stmt
        .query_map([], |r| r.get::<_, String>(1))
        .map_err(|e| e.to_string())?
        .filter_map(|r| r.ok())
        .collect();
    drop(stmt);

    if cols.is_empty() {
        return Ok(());
    }

    let required = [
        ("profile_name", "ALTER TABLE emulator_platforms ADD COLUMN profile_name TEXT NULL"),
        (
            "launch_args_template",
            "ALTER TABLE emulator_platforms ADD COLUMN launch_args_template TEXT NULL",
        ),
        (
            "file_extensions_json",
            "ALTER TABLE emulator_platforms ADD COLUMN file_extensions_json TEXT NULL",
        ),
    ];

    for (name, sql) in required {
        if !cols.iter().any(|c| c.eq_ignore_ascii_case(name)) {
            conn.execute_batch(sql)
                .map_err(|e| format!("Failed to add column {name} to emulator_platforms: {e}"))?;
        }
    }
    Ok(())
}

/// One-time v0.12 migration updating legacy default cover settings:
/// - `cover_aspect_ratio`: `"3:4"` -> `"igdb"`
/// - `cover_fit_mode`: `"cover"` -> `"auto"`
/// Explicit custom values (`"2:3"`, `"1:1"`, `"contain"`, `"fill"`) are preserved.
fn migrate_v0_12_cover_defaults(conn: &Connection) -> Result<(), String> {
    let already_migrated: Option<String> = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'migrated_v0_12_cover_defaults'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if already_migrated.is_some() {
        return Ok(());
    }

    let raw: Option<String> = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'app_settings'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;

    if let Some(json_str) = raw {
        if let Ok(mut value) = serde_json::from_str::<serde_json::Value>(&json_str) {
            if let Some(obj) = value.as_object_mut() {
                let mut changed = false;
                if obj.get("cover_aspect_ratio").and_then(|v| v.as_str()) == Some("3:4") {
                    obj.insert(
                        "cover_aspect_ratio".to_string(),
                        serde_json::Value::String("igdb".to_string()),
                    );
                    changed = true;
                }
                if obj.get("cover_fit_mode").and_then(|v| v.as_str()) == Some("cover") {
                    obj.insert(
                        "cover_fit_mode".to_string(),
                        serde_json::Value::String("auto".to_string()),
                    );
                    changed = true;
                }
                if changed {
                    if let Ok(updated_json) = serde_json::to_string(&value) {
                        conn.execute(
                            "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
                            params![updated_json],
                        )
                        .map_err(|e| e.to_string())?;
                    }
                }
            }
        }
    }

    conn.execute(
        "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('migrated_v0_12_cover_defaults', 'true')",
        [],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// One-time v0.12 migration stripping trademark symbols (™, ®, ©, ℠) from
/// stored `games` and `series` titles/sort_titles.
fn migrate_v0_12_strip_trademarks(conn: &Connection) -> Result<(), String> {
    let already_migrated: Option<String> = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'migrated_v0_12_strip_trademarks'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if already_migrated.is_some() {
        return Ok(());
    }

    let game_rows: Vec<(String, String, String)> = {
        let mut stmt = conn
            .prepare("SELECT id, title, sort_title FROM games")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(|e| e.to_string())?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| e.to_string())?
    };

    for (id, title, sort_title) in game_rows {
        let clean_title = sanitize_title(&title);
        let raw_clean_sort = sanitize_title(&sort_title);
        let clean_sort = if raw_clean_sort.is_empty() {
            make_sort_title(&clean_title)
        } else {
            raw_clean_sort
        };
        if title != clean_title || sort_title != clean_sort {
            conn.execute(
                "UPDATE games SET title = ?2, sort_title = ?3 WHERE id = ?1",
                params![id, clean_title, clean_sort],
            )
            .map_err(|e| e.to_string())?;
        }
    }

    let series_rows: Vec<(String, String, String)> = {
        let mut stmt = conn
            .prepare("SELECT id, name, sort_title FROM series")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(|e| e.to_string())?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| e.to_string())?
    };

    for (id, name, sort_title) in series_rows {
        let clean_name = sanitize_title(&name);
        let raw_clean_sort = sanitize_title(&sort_title);
        let clean_sort = if raw_clean_sort.is_empty() {
            make_sort_title(&clean_name)
        } else {
            raw_clean_sort
        };
        if name != clean_name || sort_title != clean_sort {
            conn.execute(
                "UPDATE series SET name = ?2, sort_title = ?3 WHERE id = ?1",
                params![id, clean_name, clean_sort],
            )
            .map_err(|e| e.to_string())?;
        }
    }

    conn.execute(
        "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('migrated_v0_12_strip_trademarks', 'true')",
        [],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Idempotently adds new columns to `series` for existing databases.
fn migrate_series_columns(conn: &Connection) -> Result<(), String> {
    let mut stmt = conn
        .prepare("PRAGMA table_info(series)")
        .map_err(|e| format!("Failed to inspect series columns: {}", e))?;
    let cols: Vec<String> = stmt
        .query_map([], |r| r.get::<_, String>(1))
        .map_err(|e| e.to_string())?
        .filter_map(|r| r.ok())
        .collect();
    drop(stmt);

    if cols.is_empty() {
        return Ok(());
    }

    if !cols
        .iter()
        .any(|c| c.eq_ignore_ascii_case("custom_sub_order"))
    {
        conn.execute_batch(
            "ALTER TABLE series ADD COLUMN custom_sub_order INTEGER NOT NULL DEFAULT 0",
        )
        .map_err(|e| format!("Failed to add column custom_sub_order: {e}"))?;
    }
    Ok(())
}

/// One-time migration splitting any previously merged multi-source `games` rows
/// into standalone entries so each store/source owns its own metadata and artwork.
fn migrate_split_cross_source_games_v1(conn: &Connection) -> Result<(), String> {
    let already_migrated: Option<String> = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'migrated_split_cross_source_games_v1'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if already_migrated.is_some() {
        return Ok(());
    }

    // Guard minimal legacy test schemas that may omit columns
    let gs_cols: Vec<String> = {
        let mut stmt = conn
            .prepare("PRAGMA table_info(game_sources)")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(1))
            .map_err(|e| e.to_string())?;
        rows.filter_map(|r| r.ok()).collect()
    };
    let has_gs_cols = [
        "id",
        "game_id",
        "launcher_type",
        "platform_label",
        "is_installed",
        "is_default",
    ]
    .iter()
    .all(|req| gs_cols.iter().any(|c| c.eq_ignore_ascii_case(req)));

    let game_cols: Vec<String> = {
        let mut stmt = conn
            .prepare("PRAGMA table_info(games)")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(1))
            .map_err(|e| e.to_string())?;
        rows.filter_map(|r| r.ok()).collect()
    };
    let has_game_cols = [
        "id",
        "title",
        "sort_title",
        "is_hidden",
        "series_id",
        "franchise",
        "generation_id",
        "is_generation_manual_override",
        "is_series_manual_override",
        "is_franchise_locked",
        "controller_support",
        "completion_status",
        "is_favorite",
        "added_at",
    ]
    .iter()
    .all(|req| game_cols.iter().any(|c| c.eq_ignore_ascii_case(req)));

    if !has_gs_cols || !has_game_cols {
        conn.execute(
            "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('migrated_split_cross_source_games_v1', '1')",
            [],
        )
        .map_err(|e| e.to_string())?;
        return Ok(());
    }

    let generation_rules = load_generation_rules(conn);

    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin split cross-source migration: {e}"))?;

    let result: Result<(), String> = (|| {
        let merged_game_ids: Vec<String> = {
            let mut stmt = conn
                .prepare("SELECT game_id FROM game_sources GROUP BY game_id HAVING COUNT(DISTINCT launcher_type) > 1")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |r| r.get::<_, String>(0))
                .map_err(|e| e.to_string())?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
                .map_err(|e| e.to_string())?
        };

        let now = now_iso();
        for game_id in merged_game_ids {
            let parent: Option<(
                String,
                String,
                i32,
                Option<String>,
                Option<String>,
                i32,
                Option<String>,
                Option<String>,
                String,
                i32,
                Option<String>,
                i32,
                i32,
                Option<String>,
                i32,
            )> = conn
                .query_row(
                    "SELECT title, sort_title, is_hidden, series_id, franchise,
                            series_position, developer, publisher, completion_status,
                            is_favorite, last_played_at, is_series_manual_override,
                            is_franchise_locked, generation_id, is_generation_manual_override
                     FROM games WHERE id = ?1",
                    params![game_id],
                    |r| {
                        Ok((
                            r.get(0)?,
                            r.get(1)?,
                            r.get(2)?,
                            r.get(3)?,
                            r.get(4)?,
                            r.get(5)?,
                            r.get(6)?,
                            r.get(7)?,
                            r.get(8)?,
                            r.get(9)?,
                            r.get(10)?,
                            r.get(11)?,
                            r.get(12)?,
                            r.get(13)?,
                            r.get(14)?,
                        ))
                    },
                )
                .optional()
                .map_err(|e| e.to_string())?;

            let Some((
                title,
                sort_title,
                is_hidden,
                series_id,
                franchise,
                series_position,
                developer,
                publisher,
                completion_status,
                is_favorite,
                last_played_at,
                is_series_manual_override,
                is_franchise_locked,
                parent_generation_id,
                is_generation_manual_override,
            )) = parent
            else {
                continue;
            };

            let sources: Vec<(String, String, String)> = {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, launcher_type, platform_label
                         FROM game_sources
                         WHERE game_id = ?1
                         ORDER BY is_default DESC, is_installed DESC, id ASC",
                    )
                    .map_err(|e| e.to_string())?;
                let rows = stmt
                    .query_map(params![game_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                    .map_err(|e| e.to_string())?;
                rows.collect::<rusqlite::Result<Vec<_>>>()
                    .map_err(|e| e.to_string())?
            };

            if sources.len() <= 1 {
                continue;
            }

            // Keep the first source attached to the original game_id and ensure is_default = 1.
            conn.execute(
                "UPDATE game_sources SET is_default = 1 WHERE id = ?1",
                params![sources[0].0],
            )
            .map_err(|e| e.to_string())?;

            for (source_id, launcher_type, platform_label) in &sources[1..] {
                let new_game_id = Uuid::new_v4().to_string();
                let is_rom = launcher_type == "emulator";
                let controller = if is_rom { "controller" } else { "km_only" };
                let gen_id = if is_rom {
                    compute_game_generation(true, platform_label, None, &generation_rules)
                } else {
                    parent_generation_id.clone()
                };
                let gen_override = if is_rom {
                    0
                } else {
                    is_generation_manual_override
                };

                conn.execute(
                    "INSERT INTO games (
                        id, title, sort_title, description, release_date,
                        developer, publisher,
                        controller_support, completion_status, is_favorite, is_hidden,
                        poster_path, hero_path, logo_path, icon_path,
                        added_at, last_played_at, series_id, series_position, is_series_manual_override,
                        franchise, is_franchise_locked,
                        generation_id, is_generation_manual_override
                     ) VALUES (
                        ?1, ?2, ?3, NULL, NULL,
                        ?4, ?5,
                        ?6, ?7, ?8, ?9,
                        NULL, NULL, NULL, NULL,
                        ?10, ?11, ?12, ?13, ?14,
                        ?15, ?16,
                        ?17, ?18
                     )",
                    params![
                        new_game_id,
                        title,
                        sort_title,
                        developer,
                        publisher,
                        controller,
                        completion_status,
                        is_favorite,
                        is_hidden,
                        now,
                        last_played_at,
                        series_id,
                        series_position,
                        is_series_manual_override,
                        franchise,
                        is_franchise_locked,
                        gen_id,
                        gen_override,
                    ],
                )
                .map_err(|e| format!("Failed to insert split game row: {e}"))?;

                if has_table(conn, "category_items") {
                    conn.execute(
                        "INSERT OR IGNORE INTO category_items (category_id, game_id, position)
                         SELECT category_id, ?1, position FROM category_items WHERE game_id = ?2",
                        params![new_game_id, game_id],
                    )
                    .map_err(|e| format!("Failed to copy category_items for split game: {e}"))?;
                }

                conn.execute(
                    "UPDATE game_sources SET game_id = ?1, is_default = 1 WHERE id = ?2",
                    params![new_game_id, source_id],
                )
                .map_err(|e| format!("Failed to reassign split game source: {e}"))?;
            }
        }

        conn.execute(
            "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('migrated_split_cross_source_games_v1', '1')",
            [],
        )
        .map_err(|e| e.to_string())?;

        Ok(())
    })();

    match result {
        Ok(()) => {
            conn.execute_batch("COMMIT")
                .map_err(|e| format!("Failed to commit split cross-source migration: {e}"))?;
            Ok(())
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

/// One-time v0.11 migration updating saved `source_metadata_routes.emulator`
/// from `primary: "launchbox"` to `primary: "igdb"`, `fallback: "launchbox"`.
fn migrate_v0_11_emulator_igdb_default(conn: &Connection) -> Result<(), String> {
    let already_migrated: Option<String> = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'migrated_v0_11_emulator_igdb_default'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if already_migrated.is_some() {
        return Ok(());
    }

    let raw: Option<String> = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'app_settings'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;

    if let Some(json_str) = raw {
        if let Ok(mut value) = serde_json::from_str::<serde_json::Value>(&json_str) {
            let should_update = value
                .get("source_metadata_routes")
                .and_then(|r| r.get("emulator"))
                .and_then(|e| e.get("primary"))
                .and_then(|p| p.as_str())
                == Some("launchbox");
            if should_update {
                if let Some(emu_route) = value
                    .get_mut("source_metadata_routes")
                    .and_then(|r| r.get_mut("emulator"))
                    .and_then(|e| e.as_object_mut())
                {
                    emu_route.insert(
                        "primary".to_string(),
                        serde_json::Value::String("igdb".to_string()),
                    );
                    emu_route.insert(
                        "fallback".to_string(),
                        serde_json::Value::String("launchbox".to_string()),
                    );
                }
                if let Ok(updated_json) = serde_json::to_string(&value) {
                    conn.execute(
                        "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
                        params![updated_json],
                    )
                    .map_err(|e| e.to_string())?;
                }
            }
        }
    }

    conn.execute(
        "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('migrated_v0_11_emulator_igdb_default', '1')",
        [],
    )
    .map_err(|e| e.to_string())?;

    Ok(())
}

/// Replicates the pre-v0.11 buggy ROM title cleaner (unanchored `disc`/`disk`/`cd`/`side` regex)
/// strictly so `migrate_v0_11_repair_corrupted_rom_titles` only repairs titles that were
/// actually corrupted by that bug while leaving manual user renames untouched.
fn clean_rom_title_legacy(stem: &str) -> String {
    use regex::Regex;
    use std::sync::OnceLock;

    static BRACKET_TAG_RE: OnceLock<Regex> = OnceLock::new();
    static DISC_RE: OnceLock<Regex> = OnceLock::new();
    static PAREN_META_RE: OnceLock<Regex> = OnceLock::new();
    static MULTI_SPACE_RE: OnceLock<Regex> = OnceLock::new();

    let bracket_re = BRACKET_TAG_RE.get_or_init(|| Regex::new(r"\[[^\]]*\]").unwrap());
    let disc_re = DISC_RE.get_or_init(|| {
        Regex::new(r"(?i)\s*(?:\(|\[|-)?\s*(?:disc|disk|cd|side)\s*(?:\d+|[a-z])\s*(?:\)|\])?")
            .unwrap()
    });
    let paren_meta_re = PAREN_META_RE.get_or_init(|| {
        Regex::new(concat!(
            r"(?i)\s*\(",
            r"(?:usa|europe|japan|world|pal|ntsc(?:-[ju])?|en|fr|de|es|it|pt|nl|sv|ja|",
            r"en,[a-z,]+|rev\s*[\da-z.]+|v\d+[\d.]*|beta|proto|demo|sample|unl|",
            r"alt|track\s*\d+|greatest\s*hits|platinum|player's\s*choice)",
            r"[^)]*\)"
        ))
        .unwrap()
    });
    let multi_space_re = MULTI_SPACE_RE.get_or_init(|| Regex::new(r"\s{2,}").unwrap());

    let mut s = stem.replace('_', " ");
    s = bracket_re.replace_all(&s, " ").to_string();
    s = paren_meta_re.replace_all(&s, " ").to_string();
    s = disc_re.replace_all(&s, " ").to_string();
    s = multi_space_re.replace_all(&s, " ").to_string();
    s.trim()
        .trim_end_matches(|c: char| c == '-' || c == ':' || c == ',')
        .trim()
        .to_string()
}

/// One-time v0.11 migration repairing already-imported emulator ROM titles that were
/// mangled by the old unanchored `disc`/`side` regex (e.g. `"Re t Evil - Code Veronica X"`
/// -> `"Resident Evil - Code Veronica X"`). Manual user renames are left untouched.
fn migrate_v0_11_repair_corrupted_rom_titles(conn: &Connection) -> Result<(), String> {
    let already_migrated: Option<String> = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'migrated_v0_11_repair_corrupted_rom_titles'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if already_migrated.is_some() {
        return Ok(());
    }

    let rows: Vec<(String, String, String)> = {
        let mut stmt = conn
            .prepare(
                "SELECT DISTINCT g.id, g.title, gs.rom_path
                 FROM games g
                 JOIN game_sources gs ON gs.game_id = g.id
                 WHERE gs.launcher_type = 'emulator'
                   AND gs.rom_path IS NOT NULL
                   AND gs.rom_path != ''",
            )
            .map_err(|e| e.to_string())?;
        let mapped = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(|e| e.to_string())?;
        mapped
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| e.to_string())?
    };

    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin v0.11 ROM title migration: {e}"))?;
    let tx_res: Result<(), String> = (|| {
        let mut updated_games = std::collections::HashSet::new();
        for (game_id, current_title, rom_path) in rows {
            if updated_games.contains(&game_id) {
                continue;
            }
            let Some(raw_stem) = Path::new(&rom_path)
                .file_stem()
                .and_then(|s| s.to_str())
            else {
                continue;
            };
            let legacy = clean_rom_title_legacy(raw_stem);
            let repaired = crate::launchers::emulators::clean_rom_title(raw_stem);
            if !repaired.is_empty()
                && legacy != repaired
                && current_title.trim().eq_ignore_ascii_case(legacy.trim())
            {
                let sort_title = make_sort_title(&repaired);
                conn.execute(
                    "UPDATE games SET title = ?2, sort_title = ?3 WHERE id = ?1",
                    params![game_id, repaired, sort_title],
                )
                .map_err(|e| format!("Failed to repair ROM title for {game_id}: {e}"))?;
                updated_games.insert(game_id);
            }
        }

        conn.execute(
            "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('migrated_v0_11_repair_corrupted_rom_titles', 'true')",
            [],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })();
    match tx_res {
        Ok(()) => {
            conn.execute_batch("COMMIT")
                .map_err(|e| format!("Failed to commit v0.11 ROM title migration: {e}"))?;
        }
        Err(e) => {
            let _ = conn.execute_batch("ROLLBACK");
            return Err(e);
        }
    }

    Ok(())
}

fn has_table(conn: &Connection, table: &str) -> bool {
    conn.query_row(
        "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1 LIMIT 1",
        params![table],
        |_| Ok(()),
    )
    .optional()
    .ok()
    .flatten()
    .is_some()
}

/// One-time v0.13.0 migration upgrading unmodified legacy emulator launch args to
/// fullscreen defaults (plus xbased `.chd`/`.cci` extensions) and prepending `-f `
/// to RetroArch core profile args that start with `-L `. Custom user-edited args
/// are preserved untouched.
fn migrate_v0_13_emulator_args(conn: &Connection) -> Result<(), String> {
    if !has_table(conn, "app_settings") {
        return Ok(());
    }
    let already_migrated: Option<String> = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'migrated_v0_13_emulator_args'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if already_migrated.is_some() {
        return Ok(());
    }

    if has_table(conn, "emulators") {
        let emulators: Vec<(String, String, Option<String>, String, String)> = {
            let mut stmt = conn
                .prepare(
                    "SELECT id, name, preset_id, launch_args_template, file_extensions_json FROM emulators",
                )
                .map_err(|e| e.to_string())?;
            let mapped = stmt
                .query_map([], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
                })
                .map_err(|e| e.to_string())?;
            mapped.filter_map(|r| r.ok()).collect()
        };

        let mut retroarch_ids: std::collections::HashSet<String> =
            std::collections::HashSet::new();

        for (id, name, preset_id, raw_args, raw_exts) in emulators {
            let id_lower = id.trim().to_ascii_lowercase();
            let preset_lower = preset_id
                .as_deref()
                .map(|s| s.trim().to_ascii_lowercase())
                .unwrap_or_default();
            let name_lower = name.trim().to_ascii_lowercase();
            let key = if !preset_lower.is_empty() {
                preset_lower.as_str()
            } else {
                id_lower.as_str()
            };

            if key == "retroarch"
                || id_lower == "retroarch"
                || name_lower.contains("retroarch")
            {
                retroarch_ids.insert(id.clone());
            }

            let trimmed = raw_args.trim();
            let new_args: Option<&str> = match key {
                "pcsx2" => match trimmed {
                    r#""{rom_path}" --nogui --fullboot --fullscreen"#
                    | r#"--nogui --fullscreen "{rom_path}""#
                    | r#""{rom_path}""# => Some(r#"-batch -fullscreen -- "{rom_path}""#),
                    _ => None,
                },
                "xbased" => match trimmed {
                    r#""{rom_path}""# => Some(r#""{rom_path}" fullscreen=1"#),
                    _ => None,
                },
                "dolphin" => match trimmed {
                    r#"--exec="{rom_path}" --batch"# | r#"-b -e "{rom_path}""# => {
                        Some(r#"--exec="{rom_path}" --batch -C Dolphin.Display.Fullscreen=True"#)
                    }
                    _ => None,
                },
                "flycast" => match trimmed {
                    r#""{rom_path}""# => Some(r#"-config window:fullscreen=yes "{rom_path}""#),
                    _ => None,
                },
                "rpcs3" => match trimmed {
                    r#"--no-gui "{rom_path}""# => Some(r#"--no-gui --fullscreen "{rom_path}""#),
                    _ => None,
                },
                "xenia" | "xenia_edge" => match trimmed {
                    r#""{rom_path}""# => Some(r#"--fullscreen=true "{rom_path}""#),
                    _ => None,
                },
                "yuzu" | "suyu" | "sudachi" | "citron" | "eden" => match trimmed {
                    r#"-g "{rom_path}""# | r#""{rom_path}""# => Some(r#"-f -g "{rom_path}""#),
                    _ => None,
                },
                "mgba" => match trimmed {
                    r#""{rom_path}""# => Some(r#"-f "{rom_path}""#),
                    _ => None,
                },
                "dosbox" | "dosbox_x" => match trimmed {
                    r#"-conf "{rom_path}" -noconsole"# => {
                        Some(r#"-conf "{rom_path}" -noconsole -fullscreen"#)
                    }
                    _ => None,
                },
                "dosbox_staging" => match trimmed {
                    r#"--conf "{rom_path}""# => Some(r#"--conf "{rom_path}" -fullscreen"#),
                    _ => None,
                },
                "fs-uae" => match trimmed {
                    r#""{rom_path}""# => Some(r#"--fullscreen "{rom_path}""#),
                    _ => None,
                },
                "mednafen" => match trimmed {
                    r#""{rom_path}""# => Some(r#"-video.fs 1 "{rom_path}""#),
                    _ => None,
                },
                "mesen-s" => match trimmed {
                    r#""{rom_path}""# => Some(r#"/fullscreen "{rom_path}""#),
                    _ => None,
                },
                "altirra" => match trimmed {
                    r#""{rom_path}""# => Some(r#"/f "{rom_path}""#),
                    _ => None,
                },
                "atari800" => match trimmed {
                    r#""{rom_path}""# => Some(r#"-fullscreen "{rom_path}""#),
                    _ => None,
                },
                "redream" => match trimmed {
                    r#""{rom_path}""# => Some(r#"--fullscreen "{rom_path}""#),
                    _ => None,
                },
                "azahar" | "lime3ds" | "borked3ds" => match trimmed {
                    r#""{rom_path}""# => Some(r#"-f "{rom_path}""#),
                    _ => None,
                },
                "shadps4" => match trimmed {
                    r#""{rom_path}""# | r#"-g "{rom_path}""# => {
                        Some(r#"-d -g "{rom_path}" --fullscreen true"#)
                    }
                    _ => None,
                },
                "vita3k" | "ruffle" | "sameboy" => match trimmed {
                    r#""{rom_path}""# => Some(r#"--fullscreen "{rom_path}""#),
                    _ => None,
                },
                "desmume" => match trimmed {
                    r#""{rom_path}""# => Some(r#"--windowed-fullscreen "{rom_path}""#),
                    _ => None,
                },
                "visualboyadvance-m" => match trimmed {
                    r#""{rom_path}""# => Some(r#"-f "{rom_path}""#),
                    _ => None,
                },
                _ => None,
            };

            let has_fullscreen_flag = trimmed.split_whitespace().any(|tok| {
                tok == "-f" || tok.eq_ignore_ascii_case("--fullscreen")
            });
            let owned_4do_args: Option<String> = if key == "retroarch"
                && trimmed.to_ascii_lowercase().contains("4do_libretro.dll")
                && !has_fullscreen_flag
            {
                Some(format!("-f {trimmed}"))
            } else {
                None
            };

            if let Some(updated_args) = new_args.map(str::to_string).or(owned_4do_args) {
                conn.execute(
                    "UPDATE emulators SET launch_args_template = ?2 WHERE id = ?1",
                    params![id, updated_args],
                )
                .map_err(|e| format!("Failed to update emulator args for {id}: {e}"))?;
            }

            if key == "xbased" {
                if let Ok(exts) = serde_json::from_str::<Vec<String>>(&raw_exts) {
                    let norm: Vec<String> = exts
                        .into_iter()
                        .map(|e| e.trim().to_ascii_lowercase())
                        .collect();
                    if norm == vec![".iso".to_string(), ".xiso".to_string()] {
                        conn.execute(
                            "UPDATE emulators SET file_extensions_json = ?2 WHERE id = ?1",
                            params![id, r#"[".iso",".xiso",".chd",".cci"]"#],
                        )
                        .map_err(|e| format!("Failed to update xbased extensions for {id}: {e}"))?;
                    }
                }
            }
        }

        if has_table(conn, "emulator_platforms") && !retroarch_ids.is_empty() {
            let platforms: Vec<(String, String, Option<String>)> = {
                let mut stmt = conn
                    .prepare("SELECT id, emulator_id, launch_args_template FROM emulator_platforms")
                    .map_err(|e| e.to_string())?;
                let mapped = stmt
                    .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                    .map_err(|e| e.to_string())?;
                mapped
                    .collect::<rusqlite::Result<Vec<_>>>()
                    .map_err(|e| e.to_string())?
            };

            for (plat_id, emu_id, tmpl_opt) in platforms {
                if !retroarch_ids.contains(&emu_id) {
                    continue;
                }
                let Some(tmpl) = tmpl_opt else {
                    continue;
                };
                let trimmed = tmpl.trim();
                let lower = trimmed.to_ascii_lowercase();
                let plat_has_fullscreen = trimmed.split_whitespace().any(|tok| {
                    tok == "-f" || tok.eq_ignore_ascii_case("--fullscreen")
                });
                if lower.starts_with("-l ") && !plat_has_fullscreen {
                    let updated = format!("-f {trimmed}");
                    conn.execute(
                        "UPDATE emulator_platforms SET launch_args_template = ?2 WHERE id = ?1",
                        params![plat_id, updated],
                    )
                    .map_err(|e| format!("Failed to update RetroArch platform args for {plat_id}: {e}"))?;
                }
            }
        }
    }

    conn.execute(
        "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('migrated_v0_13_emulator_args', 'true')",
        [],
    )
    .map_err(|e| e.to_string())?;

    Ok(())
}

fn has_column(conn: &Connection, table: &str, column: &str) -> bool {
    let Ok(mut stmt) = conn.prepare(&format!("PRAGMA table_info({table})")) else {
        return false;
    };
    let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(1)) else {
        return false;
    };
    let found = rows
        .filter_map(|r| r.ok())
        .any(|c| c.eq_ignore_ascii_case(column));
    found
}

/// One-time v0.13.0 migration repairing `platform_label` (and recomputing
/// `generation_id` when not manually overridden) for emulator ROMs whose
/// extension (or ZIP inner entry extension) uniquely identifies their platform.
fn migrate_v0_13_repair_multi_platform_rom_labels(conn: &Connection) -> Result<(), String> {
    if !has_table(conn, "app_settings") {
        return Ok(());
    }
    let already_migrated: Option<String> = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'migrated_v0_13_repair_multi_platform_rom_labels'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if already_migrated.is_some() {
        return Ok(());
    }

    if has_table(conn, "game_sources")
        && has_table(conn, "games")
        && has_column(conn, "game_sources", "platform_label")
        && has_column(conn, "game_sources", "rom_path")
        && has_column(conn, "games", "generation_id")
        && has_column(conn, "games", "is_generation_manual_override")
    {
        let generation_rules = load_generation_rules(conn);

        let rows: Vec<(String, String, String, String, i32)> = {
            let mut stmt = conn
                .prepare(
                    "SELECT id, game_id, platform_label, rom_path, is_default
                     FROM game_sources
                     WHERE launcher_type = 'emulator'
                       AND rom_path IS NOT NULL
                       AND rom_path != ''",
                )
                .map_err(|e| e.to_string())?;
            let mapped = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
                .map_err(|e| e.to_string())?;
            mapped
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(|e| e.to_string())?
        };

        conn.execute_batch("BEGIN IMMEDIATE")
            .map_err(|e| format!("Failed to begin v0.13 ROM label migration: {e}"))?;
        let tx_res: Result<(), String> = (|| {
            for (source_id, game_id, current_platform, rom_path, is_default) in rows {
                let path = Path::new(&rom_path);
                // Avoid synchronous ZIP archive disk I/O during schema initialization.
                if path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
                {
                    continue;
                }
                let inferred = crate::launchers::emulators::infer_platform_from_rom_path(
                    path,
                    &current_platform,
                );
                if inferred != current_platform {
                    conn.execute(
                        "UPDATE game_sources SET platform_label = ?2 WHERE id = ?1",
                        params![source_id, inferred],
                    )
                    .map_err(|e| format!("Failed to update platform_label for {source_id}: {e}"))?;

                    let is_sole_source: bool = conn
                        .query_row(
                            "SELECT COUNT(*) = 1 FROM game_sources WHERE game_id = ?1",
                            params![game_id],
                            |r| r.get(0),
                        )
                        .unwrap_or(false);
                    if is_default != 0 || is_sole_source {
                        let gen_id =
                            compute_game_generation(true, &inferred, None, &generation_rules);
                        conn.execute(
                            "UPDATE games SET generation_id = ?2 WHERE id = ?1 AND is_generation_manual_override = 0",
                            params![game_id, gen_id],
                        )
                        .map_err(|e| format!("Failed to update generation_id for {game_id}: {e}"))?;
                    }
                }
            }
            conn.execute(
                "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('migrated_v0_13_repair_multi_platform_rom_labels', 'true')",
                [],
            )
            .map_err(|e| e.to_string())?;
            Ok(())
        })();
        match tx_res {
            Ok(()) => {
                conn.execute_batch("COMMIT")
                    .map_err(|e| format!("Failed to commit v0.13 ROM label migration: {e}"))?;
            }
            Err(e) => {
                let _ = conn.execute_batch("ROLLBACK");
                return Err(e);
            }
        }
        return Ok(());
    }

    conn.execute(
        "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('migrated_v0_13_repair_multi_platform_rom_labels', 'true')",
        [],
    )
    .map_err(|e| e.to_string())?;

    Ok(())
}

fn normalize_completion_status(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "playing" => "playing".to_string(),
        "completed" => "completed".to_string(),
        _ => "unplayed".to_string(),
    }
}

/// Idempotent v0.14.0 migration:
/// 1. Converts legacy `completion_status = 'dropped'` rows to `'unplayed'`.
/// 2. Forces `cover_aspect_ratio = "igdb"` in saved `app_settings` JSON.
/// 3. Populates `logo_artwork = "steamgriddb"` in `source_metadata_routes` where missing or empty.
fn migrate_v0_14_updates(conn: &Connection) -> Result<(), String> {
    if !has_table(conn, "app_settings") {
        return Ok(());
    }
    let already_migrated: Option<String> = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'migrated_v0_14_updates'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if already_migrated.is_some() {
        return Ok(());
    }

    if has_table(conn, "games") && has_column(conn, "games", "completion_status") {
        conn.execute(
            "UPDATE games SET completion_status = 'unplayed' WHERE LOWER(completion_status) = 'dropped'",
            [],
        )
        .map_err(|e| format!("Failed to migrate dropped completion_status: {e}"))?;
    }

    let raw: Option<String> = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'app_settings'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;

    if let Some(json_str) = raw {
        if let Ok(mut value) = serde_json::from_str::<serde_json::Value>(&json_str) {
            if let Some(obj) = value.as_object_mut() {
                let mut changed = false;

                if obj.get("cover_aspect_ratio").and_then(|v| v.as_str()) != Some("igdb") {
                    obj.insert(
                        "cover_aspect_ratio".to_string(),
                        serde_json::Value::String("igdb".to_string()),
                    );
                    changed = true;
                }

                if let Some(routes) = obj
                    .get_mut("source_metadata_routes")
                    .and_then(|v| v.as_object_mut())
                {
                    for (_key, route_val) in routes.iter_mut() {
                        if let Some(route_obj) = route_val.as_object_mut() {
                            let needs_logo = match route_obj.get("logo_artwork") {
                                None => true,
                                Some(serde_json::Value::Null) => true,
                                Some(serde_json::Value::String(s)) => s.trim().is_empty(),
                                _ => false,
                            };
                            if needs_logo {
                                route_obj.insert(
                                    "logo_artwork".to_string(),
                                    serde_json::Value::String("steamgriddb".to_string()),
                                );
                                changed = true;
                            }
                        }
                    }
                }

                if changed {
                    let serialized = serde_json::to_string(&value)
                        .map_err(|e| format!("Failed to serialize v0.14.0 app_settings: {e}"))?;
                    conn.execute(
                        "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
                        params![serialized],
                    )
                    .map_err(|e| e.to_string())?;
                }
            }
        }
    }

    conn.execute(
        "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('migrated_v0_14_updates', 'true')",
        [],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Idempotent v0.14.1 migration:
/// 1. Removes legacy smart category `"Dropped"` (or any smart category whose `filter_rules_json` references `"dropped"`).
/// 2. Updates untouched Vita3K `launch_args_template` from `--fullscreen "{rom_path}"` to `-r "{title_id}"`
///    on `emulators` and their `emulator_platforms`.
fn migrate_v0_14_1_updates(conn: &Connection) -> Result<(), String> {
    if !has_table(conn, "app_settings") {
        return Ok(());
    }
    let already_migrated: Option<String> = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'migrated_v0_14_1_updates'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if already_migrated.is_some() {
        return Ok(());
    }

    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin v0.14.1 migration transaction: {e}"))?;
    let result = (|| -> Result<(), String> {
        if has_table(conn, "categories") {
            let mut deleted_cat_ids: Vec<String> = Vec::new();
            let cats: Vec<(String, String, i32, Option<String>)> = {
                let mut stmt = conn
                    .prepare("SELECT id, name, is_smart_filter, filter_rules_json FROM categories")
                    .map_err(|e| format!("Failed to read categories: {e}"))?;
                let rows = stmt
                    .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                    .map_err(|e| format!("Failed to query categories: {e}"))?;
                rows.collect::<rusqlite::Result<Vec<_>>>()
                    .map_err(|e| e.to_string())?
            };

            for (cat_id, name, is_smart, rules_json) in cats {
                if is_smart == 0 {
                    continue;
                }
                let name_is_dropped = name.trim().eq_ignore_ascii_case("dropped");

                if let Some(raw_rules) = rules_json {
                    if let Ok(mut val) = serde_json::from_str::<serde_json::Value>(&raw_rules) {
                        let mut changed = false;
                        let mut is_empty = false;

                        // Support array of rules: ["unplayed", "dropped"]
                        if let Some(arr) = val.as_array_mut() {
                            let before = arr.len();
                            arr.retain(|item| {
                                item.as_str()
                                    .map(|s| !s.trim().eq_ignore_ascii_case("dropped"))
                                    .unwrap_or(true)
                            });
                            if arr.len() != before {
                                changed = true;
                            }
                            is_empty = arr.is_empty();
                        } else if let Some(obj) = val.as_object_mut() {
                            // Support object shape with status / completion_status / completion_statuses / statuses arrays or string
                            for key in ["completion_status", "completion_statuses", "status", "statuses"] {
                                match obj.get_mut(key) {
                                    Some(serde_json::Value::String(s))
                                        if s.trim().eq_ignore_ascii_case("dropped") =>
                                    {
                                        obj.remove(key);
                                        changed = true;
                                    }
                                    Some(serde_json::Value::Array(arr)) => {
                                        let before = arr.len();
                                        arr.retain(|item| {
                                            item.as_str()
                                                .map(|s| !s.trim().eq_ignore_ascii_case("dropped"))
                                                .unwrap_or(true)
                                        });
                                        if arr.len() != before {
                                            changed = true;
                                        }
                                        if arr.is_empty() {
                                            obj.remove(key);
                                        }
                                    }
                                    _ => {}
                                }
                            }
                            is_empty = obj.is_empty();
                        }

                        if changed {
                            if is_empty {
                                conn.execute("DELETE FROM categories WHERE id = ?1", params![cat_id])
                                    .map_err(|e| {
                                        format!("Failed to remove legacy Dropped smart category: {e}")
                                    })?;
                                deleted_cat_ids.push(cat_id);
                            } else {
                                let updated = serde_json::to_string(&val)
                                    .map_err(|e| format!("Failed to serialize smart category rules: {e}"))?;
                                conn.execute(
                                    "UPDATE categories SET filter_rules_json = ?2 WHERE id = ?1",
                                    params![cat_id, updated],
                                )
                                .map_err(|e| {
                                    format!("Failed to update smart category rules for {cat_id}: {e}")
                                })?;
                            }
                            continue;
                        }
                    }
                }

                if name_is_dropped {
                    conn.execute("DELETE FROM categories WHERE id = ?1", params![cat_id])
                        .map_err(|e| format!("Failed to remove legacy Dropped smart category: {e}"))?;
                    deleted_cat_ids.push(cat_id);
                }
            }

            if !deleted_cat_ids.is_empty() {
                let raw_settings: Option<String> = conn
                    .query_row(
                        "SELECT value_json FROM app_settings WHERE key = 'app_settings'",
                        [],
                        |r| r.get(0),
                    )
                    .optional()
                    .map_err(|e| e.to_string())?;
                if let Some(json_str) = raw_settings {
                    if let Ok(mut settings_val) = serde_json::from_str::<serde_json::Value>(&json_str) {
                        let mut pruned = false;
                        if let Some(layout) = settings_val
                            .get_mut("sidebar_layout")
                            .and_then(|v| v.as_object_mut())
                        {
                            for (_k, v) in layout.iter_mut() {
                                if let Some(arr) = v.as_array_mut() {
                                    let before = arr.len();
                                    arr.retain(|item| {
                                        item.as_str()
                                            .map(|s| !deleted_cat_ids.iter().any(|id| id == s))
                                            .unwrap_or(true)
                                    });
                                    if arr.len() != before {
                                        pruned = true;
                                    }
                                }
                            }
                        }
                        if pruned {
                            let updated = serde_json::to_string(&settings_val)
                                .map_err(|e| format!("Failed to serialize pruned app_settings: {e}"))?;
                            conn.execute(
                                "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
                                params![updated],
                            )
                            .map_err(|e| e.to_string())?;
                        }
                    }
                }
            }
        }

        if has_table(conn, "emulators") && has_column(conn, "emulators", "launch_args_template") {
            conn.execute(
                "UPDATE emulators
                 SET launch_args_template = '-r \"{title_id}\"'
                 WHERE (LOWER(id) = 'vita3k'
                        OR LOWER(COALESCE(preset_id, '')) = 'vita3k'
                        OR LOWER(name) LIKE '%vita3k%')
                   AND TRIM(launch_args_template) = '--fullscreen \"{rom_path}\"'",
                [],
            )
            .map_err(|e| format!("Failed to migrate Vita3K emulator args: {e}"))?;

            if has_table(conn, "emulator_platforms")
                && has_column(conn, "emulator_platforms", "launch_args_template")
            {
                conn.execute(
                    "UPDATE emulator_platforms
                     SET launch_args_template = '-r \"{title_id}\"'
                     WHERE emulator_id IN (
                         SELECT id FROM emulators
                         WHERE LOWER(id) = 'vita3k'
                            OR LOWER(COALESCE(preset_id, '')) = 'vita3k'
                            OR LOWER(name) LIKE '%vita3k%'
                     )
                     AND TRIM(COALESCE(launch_args_template, '')) = '--fullscreen \"{rom_path}\"'",
                    [],
                )
                .map_err(|e| format!("Failed to migrate Vita3K platform args: {e}"))?;
            }
        }

        conn.execute(
            "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('migrated_v0_14_1_updates', 'true')",
            [],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })();

    match result {
        Ok(()) => conn
            .execute_batch("COMMIT")
            .map_err(|e| format!("Failed to commit v0.14.1 migration transaction: {e}")),
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

/// Removes category IDs for which `keep(id)` returns `false` from category-ID arrays
/// inside `app_settings.sidebar_layout`, writing back only if modified.
fn prune_sidebar_layout_categories<F>(conn: &Connection, keep: F) -> Result<(), String>
where
    F: Fn(&str) -> bool,
{
    let raw_settings: Option<String> = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'app_settings'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let Some(json_str) = raw_settings else {
        return Ok(());
    };
    let Ok(mut settings_val) = serde_json::from_str::<serde_json::Value>(&json_str) else {
        return Ok(());
    };
    let mut pruned = false;
    if let Some(layout) = settings_val
        .get_mut("sidebar_layout")
        .and_then(|v| v.as_object_mut())
    {
        for key in [
            "categories_order",
            "hidden_categories",
            "pinned_categories",
            "category_order",
        ] {
            if let Some(arr) = layout.get_mut(key).and_then(|v| v.as_array_mut()) {
                let before = arr.len();
                arr.retain(|item| item.as_str().map(&keep).unwrap_or(true));
                if arr.len() != before {
                    pruned = true;
                }
            }
        }
    }
    if pruned {
        let updated = serde_json::to_string(&settings_val)
            .map_err(|e| format!("Failed to serialize pruned app_settings: {e}"))?;
        conn.execute(
            "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
            params![updated],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Idempotent v0.14.4 migration:
/// 1. Prunes orphan category UUIDs from `app_settings.sidebar_layout` category-ID arrays (DB2-21).
/// 2. Normalizes non-ISO `games.release_date` strings (e.g. `"3 Aug, 2020"`, `"2008.04.08"`) to `"YYYY-MM-DD"`
///    and backfills `generation_id` for affected non-emulator rows where it is `NULL` and not manually overridden.
fn migrate_v0_14_4_updates(conn: &Connection) -> Result<(), String> {
    if !has_table(conn, "app_settings") {
        return Ok(());
    }
    let already: Option<String> = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'migrated_v0_14_4_updates'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if already.is_some() {
        return Ok(());
    }

    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin v0.14.4 migration transaction: {e}"))?;
    let result = (|| -> Result<(), String> {
        if has_table(conn, "categories") {
            let mut stmt = conn
                .prepare("SELECT id FROM categories")
                .map_err(|e| format!("Failed to query categories for v0.14.4 migration: {e}"))?;
            let valid_ids: std::collections::HashSet<String> = stmt
                .query_map([], |r| r.get::<_, String>(0))
                .map_err(|e| e.to_string())?
                .filter_map(|r| r.ok())
                .collect();
            drop(stmt);
            prune_sidebar_layout_categories(conn, |id| valid_ids.contains(id))?;
        }

        if has_table(conn, "games") && has_column(conn, "games", "release_date") {
            let can_backfill_gen = has_column(conn, "games", "generation_id")
                && has_column(conn, "games", "is_generation_manual_override")
                && has_table(conn, "game_sources");
            let generation_rules = if can_backfill_gen {
                load_generation_rules(conn)
            } else {
                Vec::new()
            };
            let mut stmt = conn
                .prepare(
                    "SELECT id, release_date FROM games
                     WHERE release_date IS NOT NULL AND TRIM(release_date) != ''",
                )
                .map_err(|e| format!("Failed to query release_date for v0.14.4 migration: {e}"))?;
            let rows: Vec<(String, String)> = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(|e| e.to_string())?
                .filter_map(|r| r.ok())
                .collect();
            drop(stmt);
            for (id, rd) in rows {
                if let Some(norm) = crate::metadata::normalize_release_date_iso(&rd) {
                    if norm != rd {
                        conn.execute(
                            "UPDATE games SET release_date = ?1 WHERE id = ?2",
                            params![norm, id],
                        )
                        .map_err(|e| format!("Failed to normalize release_date for {id}: {e}"))?;

                        if can_backfill_gen {
                            let needs_gen: Option<(Option<String>, i32)> = conn
                                .query_row(
                                    "SELECT generation_id, is_generation_manual_override FROM games WHERE id = ?1",
                                    params![id],
                                    |r| Ok((r.get(0)?, r.get(1)?)),
                                )
                                .optional()
                                .map_err(|e| e.to_string())?;
                            if let Some((None, 0)) = needs_gen {
                                let primary_src: Option<(String, String)> = conn
                                    .query_row(
                                        "SELECT launcher_type, platform_label
                                         FROM game_sources
                                         WHERE game_id = ?1
                                         ORDER BY is_default DESC, id ASC
                                         LIMIT 1",
                                        params![id],
                                        |r| Ok((r.get(0)?, r.get(1)?)),
                                    )
                                    .optional()
                                    .map_err(|e| e.to_string())?;
                                if let Some((launcher, platform_label)) = primary_src {
                                    if launcher != "emulator" {
                                        if let Some(gen_id) = compute_game_generation(
                                            false,
                                            &platform_label,
                                            Some(&norm),
                                            &generation_rules,
                                        ) {
                                            conn.execute(
                                                "UPDATE games SET generation_id = ?1
                                                 WHERE id = ?2 AND generation_id IS NULL AND is_generation_manual_override = 0",
                                                params![gen_id, id],
                                            )
                                            .map_err(|e| {
                                                format!("Failed to backfill generation_id for {id}: {e}")
                                            })?;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        conn.execute(
            "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('migrated_v0_14_4_updates', 'true')",
            [],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })();

    match result {
        Ok(()) => conn
            .execute_batch("COMMIT")
            .map_err(|e| format!("Failed to commit v0.14.4 migration transaction: {e}")),
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

/// One-time v0.4.0 cleanup removing stray `Xbox360BackwardCompat` entries.
fn migrate_v0_4_cleanup(conn: &Connection) -> Result<(), String> {
    let already_migrated: Option<String> = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'migrated_v0_4_cleanup'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if already_migrated.is_some() {
        return Ok(());
    }

    // Delete games whose title starts with Xbox360BackwardCompat (case-insensitive)
    // or whose sole game_sources row has external_app_id containing Xbox360BackwardCompat.
    let has_matches: bool = conn
        .query_row(
            "SELECT EXISTS(
                SELECT 1 FROM games WHERE lower(title) LIKE 'xbox360backwardcompat%'
                UNION ALL
                SELECT 1 FROM games WHERE id IN (
                    SELECT game_id FROM game_sources
                    GROUP BY game_id
                    HAVING COUNT(*) = 1
                       AND MAX(CASE WHEN lower(COALESCE(external_app_id, '')) LIKE '%xbox360backwardcompat%' THEN 1 ELSE 0 END) = 1
                )
            )",
            [],
            |r| r.get::<_, i32>(0),
        )
        .unwrap_or(0)
        != 0;

    if has_matches {
        let del_title = "DELETE FROM games WHERE lower(title) LIKE 'xbox360backwardcompat%'";
        let del_source = "DELETE FROM games
             WHERE id IN (
                 SELECT game_id FROM game_sources
                 GROUP BY game_id
                 HAVING COUNT(*) = 1
                    AND MAX(CASE WHEN lower(COALESCE(external_app_id, '')) LIKE '%xbox360backwardcompat%' THEN 1 ELSE 0 END) = 1
             )";

        conn.execute_batch("BEGIN IMMEDIATE")
            .map_err(|e| format!("Failed to begin v0.4.0 cleanup transaction: {e}"))?;
        let tx_res: Result<(), String> = (|| {
            if conn.execute(del_title, []).is_err() {
                let _ = conn.execute("INSERT INTO games_fts(games_fts) VALUES('rebuild')", []);
                conn.execute(del_title, [])
                    .map_err(|e| format!("Failed v0.4.0 title cleanup: {}", e))?;
            }
            if conn.execute(del_source, []).is_err() {
                let _ = conn.execute("INSERT INTO games_fts(games_fts) VALUES('rebuild')", []);
                conn.execute(del_source, [])
                    .map_err(|e| format!("Failed v0.4.0 source cleanup: {}", e))?;
            }
            conn.execute(
                "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('migrated_v0_4_cleanup', 'true')",
                [],
            )
            .map_err(|e| e.to_string())?;
            Ok(())
        })();
        match tx_res {
            Ok(()) => {
                conn.execute_batch("COMMIT")
                    .map_err(|e| format!("Failed to commit v0.4.0 cleanup transaction: {e}"))?;
            }
            Err(e) => {
                let _ = conn.execute_batch("ROLLBACK");
                return Err(e);
            }
        }
        return Ok(());
    }

    conn.execute(
        "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('migrated_v0_4_cleanup', 'true')",
        [],
    )
    .map_err(|e| e.to_string())?;

    Ok(())
}

/// One-time v0.5.0 migration:
/// 1. Renames saved generation labels `"Gen 1"`..`"Gen 9"` (ids `"gen-1"`..`"gen-9"`) to `"Generation 1"`..`"Generation 9"`.
/// 2. Moves games out of auto-created `'Spin-offs & Subtitled Titles'` sub-collections (`is_manual_override = 0`)
///    back to their `parent_series_id`, then deletes those auto sub-collections.
fn migrate_v0_5_updates(conn: &Connection) -> Result<(), String> {
    let already_migrated: Option<String> = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'migrated_v0_5_updates'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if already_migrated.is_some() {
        return Ok(());
    }

    // 1. Rename saved generation rule names "Gen N" -> "Generation N"
    let raw_settings: Option<String> = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'app_settings'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if let Some(raw) = raw_settings {
        if let Ok(mut settings_val) = serde_json::from_str::<serde_json::Value>(&raw) {
            let mut changed = false;
            if let Some(gens) = settings_val
                .get_mut("generations")
                .and_then(|v| v.as_array_mut())
            {
                for g in gens.iter_mut() {
                    let id_num = g
                        .get("id")
                        .and_then(|v| v.as_str())
                        .and_then(|id| id.strip_prefix("gen-"))
                        .and_then(|s| s.parse::<u8>().ok())
                        .filter(|n| (1..=9).contains(n));
                    if let Some(n) = id_num {
                        let old_name = format!("Gen {n}");
                        if g.get("name").and_then(|v| v.as_str()) == Some(old_name.as_str()) {
                            g["name"] = serde_json::Value::String(format!("Generation {n}"));
                            changed = true;
                        }
                    }
                }
            }
            if changed {
                let updated_json = serde_json::to_string(&settings_val)
                    .map_err(|e| format!("Failed to serialize migrated app_settings: {e}"))?;
                conn.execute(
                    "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
                    params![updated_json],
                )
                .map_err(|e| e.to_string())?;
            }
        }
    }

    // 2. Flatten auto-created 'Spin-offs & Subtitled Titles' sub-collections back to their parent
    let mut stmt = conn
        .prepare(
            "SELECT id, parent_series_id
             FROM series
             WHERE parent_series_id IS NOT NULL
               AND name = 'Spin-offs & Subtitled Titles'
               AND is_manual_override = 0",
        )
        .map_err(|e| e.to_string())?;
    let sub_groups: Vec<(String, String)> = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?;
    drop(stmt);

    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin v0.5.0 updates transaction: {e}"))?;
    let tx_res: Result<(), String> = (|| {
        for (sub_id, parent_id) in sub_groups {
            conn.execute(
                "UPDATE series SET parent_series_id = ?1 WHERE parent_series_id = ?2",
                params![parent_id, sub_id],
            )
            .map_err(|e| format!("Failed to reparent sub-collections of {sub_id}: {e}"))?;
            conn.execute(
                "UPDATE games SET series_id = ?1 WHERE series_id = ?2",
                params![parent_id, sub_id],
            )
            .map_err(|e| format!("Failed to move games out of auto sub-collection {sub_id}: {e}"))?;
            conn.execute("DELETE FROM series WHERE id = ?1", params![sub_id])
                .map_err(|e| format!("Failed to delete auto sub-collection {sub_id}: {e}"))?;
        }

        conn.execute(
            "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('migrated_v0_5_updates', 'true')",
            [],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })();
    match tx_res {
        Ok(()) => {
            conn.execute_batch("COMMIT")
                .map_err(|e| format!("Failed to commit v0.5.0 updates transaction: {e}"))?;
        }
        Err(e) => {
            let _ = conn.execute_batch("ROLLBACK");
            return Err(e);
        }
    }

    Ok(())
}

/// One-time v0.6.0 migration:
/// 1. Marks all emulator ROM sources as installed (`is_installed = 1`).
/// 2. Detects GOG games whose cached `poster_path` is a stale circular icon
///    (from `metadata_json` or pixel inspection via `artwork::is_likely_circular_icon_file`),
///    clears `poster_path`, and records their IDs in `app_settings` under `'pending_gog_poster_repair'`.
fn migrate_v0_6_updates(conn: &Connection) -> Result<(), String> {
    let already_migrated: Option<String> = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'migrated_v0_6_updates'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if already_migrated.is_some() {
        return Ok(());
    }

    // 1. Default all emulator ROM sources to installed (guard minimal legacy schemas)
    let gs_cols: Vec<String> = {
        let mut stmt = conn
            .prepare("PRAGMA table_info(game_sources)")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(1))
            .map_err(|e| e.to_string())?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| e.to_string())?
    };

    // 2. Find GOG games with stale circular icon posters (guard minimal legacy schemas)
    let games_cols: Vec<String> = {
        let mut stmt = conn
            .prepare("PRAGMA table_info(games)")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(1))
            .map_err(|e| e.to_string())?;
        rows.filter_map(|r| r.ok()).collect()
    };
    let has_poster_repair_cols = games_cols
        .iter()
        .any(|c| c.eq_ignore_ascii_case("poster_path"))
        && games_cols
            .iter()
            .any(|c| c.eq_ignore_ascii_case("metadata_json"));

    let mut gog_rows: Vec<(String, String, Option<String>)> = Vec::new();
    if has_poster_repair_cols && !gs_cols.is_empty() {
        let mut stmt = conn
            .prepare(
                "SELECT g.id, g.poster_path, g.metadata_json
                 FROM games g
                 WHERE g.poster_path IS NOT NULL
                   AND g.poster_path != ''
                   AND EXISTS (
                       SELECT 1 FROM game_sources gs
                       WHERE gs.game_id = g.id AND gs.launcher_type = 'gog'
                   )",
            )
            .map_err(|e| format!("Failed to query GOG games for poster repair: {e}"))?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        for r in rows {
            gog_rows.push(r.map_err(|e| e.to_string())?);
        }
    }

    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin v0.6.0 updates transaction: {e}"))?;
    let tx_res: Result<(), String> = (|| {
        if gs_cols.iter().any(|c| c.eq_ignore_ascii_case("is_installed")) {
            conn.execute(
                "UPDATE game_sources SET is_installed = 1 WHERE launcher_type = 'emulator'",
                [],
            )
            .map_err(|e| format!("Failed to mark emulator sources installed: {e}"))?;
        }

        let mut repaired_ids: Vec<String> = Vec::new();
        for (game_id, _poster_path, metadata_json) in gog_rows {
            let stale_meta = metadata_json
                .as_deref()
                .and_then(|m| serde_json::from_str::<serde_json::Value>(m).ok())
                .and_then(|val| {
                    val.get("steam_poster_url")
                        .and_then(|v| v.as_str())
                        .map(|url| {
                            let lower = url.to_ascii_lowercase();
                            lower.contains("_sbicon")
                                || lower.contains("menu_notification_av")
                                || lower.contains("sidebaricon")
                                || lower.contains("_100.")
                                || lower.contains("_196.")
                                || lower.contains("_60.")
                        })
                })
                .unwrap_or(false);
            if stale_meta {
                conn.execute(
                    "UPDATE games SET poster_path = NULL WHERE id = ?1",
                    params![game_id],
                )
                .map_err(|e| format!("Failed to clear stale GOG poster for {game_id}: {e}"))?;
                repaired_ids.push(game_id);
            }
        }

        // 3. Queue repaired GOG game IDs for background metadata/cover repair
        if !repaired_ids.is_empty() {
            let json = serde_json::to_string(&repaired_ids)
                .map_err(|e| format!("Failed to serialize pending_gog_poster_repair: {e}"))?;
            conn.execute(
                "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('pending_gog_poster_repair', ?1)",
                params![json],
            )
            .map_err(|e| e.to_string())?;
        }

        // 4. Mark migration complete
        conn.execute(
            "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('migrated_v0_6_updates', 'true')",
            [],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })();
    match tx_res {
        Ok(()) => {
            conn.execute_batch("COMMIT")
                .map_err(|e| format!("Failed to commit v0.6.0 updates transaction: {e}"))?;
        }
        Err(e) => {
            let _ = conn.execute_batch("ROLLBACK");
            return Err(e);
        }
    }

    Ok(())
}

/// One-time v0.7.0 migration:
/// 1. Backfills `games.franchise` from `metadata_json`'s `"franchise_name"` when `franchise IS NULL`.
/// 2. Appends `"Neo Geo CD"` and `"SNK Neo Geo CD"` to saved `gen-4` generation rule if missing.
/// 3. Seeds 14 default Smart Categories (skipping any whose `lower(trim(name))` already exists).
fn migrate_v0_7_updates(conn: &Connection) -> Result<(), String> {
    let already_migrated: Option<String> = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'migrated_v0_7_updates'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if already_migrated.is_some() {
        return Ok(());
    }

    // 1. Backfill games.franchise from metadata_json.franchise_name
    let games_cols: Vec<String> = {
        let mut stmt = conn
            .prepare("PRAGMA table_info(games)")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(1))
            .map_err(|e| e.to_string())?;
        rows.filter_map(|r| r.ok()).collect()
    };
    if games_cols.iter().any(|c| c.eq_ignore_ascii_case("franchise"))
        && games_cols.iter().any(|c| c.eq_ignore_ascii_case("metadata_json"))
    {
        let mut stmt = conn
            .prepare(
                "SELECT id, metadata_json FROM games
                 WHERE franchise IS NULL AND metadata_json IS NOT NULL AND metadata_json != ''",
            )
            .map_err(|e| e.to_string())?;
        let rows: Vec<(String, String)> = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(|e| e.to_string())?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| e.to_string())?;
        drop(stmt);

        for (game_id, meta_json) in rows {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&meta_json) {
                if let Some(fr) = val
                    .get("franchise_name")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    conn.execute(
                        "UPDATE games SET franchise = ?2 WHERE id = ?1 AND franchise IS NULL",
                        params![game_id, fr],
                    )
                    .map_err(|e| format!("Failed to backfill franchise for {game_id}: {e}"))?;
                }
            }
        }
    }

    // 2. Append "Neo Geo CD" and "SNK Neo Geo CD" to saved gen-4 rule in app_settings
    let raw_settings: Option<String> = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'app_settings'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if let Some(raw) = raw_settings {
        if let Ok(mut settings_val) = serde_json::from_str::<serde_json::Value>(&raw) {
            let mut changed = false;
            if let Some(gens) = settings_val
                .get_mut("generations")
                .and_then(|v| v.as_array_mut())
            {
                for g in gens.iter_mut() {
                    if g.get("id").and_then(|v| v.as_str()) == Some("gen-4") {
                        if let Some(platforms) = g
                            .get_mut("platforms")
                            .and_then(|v| v.as_array_mut())
                        {
                            for needed in ["Neo Geo CD", "SNK Neo Geo CD"] {
                                let exists = platforms.iter().any(|p| {
                                    p.as_str()
                                        .map(|s| s.trim().eq_ignore_ascii_case(needed))
                                        .unwrap_or(false)
                                });
                                if !exists {
                                    platforms.push(serde_json::Value::String(needed.to_string()));
                                    changed = true;
                                }
                            }
                        }
                    }
                }
            }
            if changed {
                let updated_json = serde_json::to_string(&settings_val)
                    .map_err(|e| format!("Failed to serialize migrated app_settings: {e}"))?;
                conn.execute(
                    "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
                    params![updated_json],
                )
                .map_err(|e| e.to_string())?;
            }
        }
    }

    // 3. Seed 15 default Smart Categories (skip any whose lower(trim(name)) already exists)
    let cat_cols: Vec<String> = {
        let mut stmt = conn
            .prepare("PRAGMA table_info(categories)")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(1))
            .map_err(|e| e.to_string())?;
        rows.filter_map(|r| r.ok()).collect()
    };
    if !cat_cols.is_empty() {
        let mut stmt = conn
            .prepare("SELECT lower(trim(name)) FROM categories")
            .map_err(|e| e.to_string())?;
        let existing_names: std::collections::HashSet<String> = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?
            .filter_map(|r| r.ok())
            .collect();
        drop(stmt);

        let defaults: Vec<(&str, &str)> = vec![
            ("Generation 1", r#"{"generation_ids":["gen-1"]}"#),
            ("Generation 2", r#"{"generation_ids":["gen-2"]}"#),
            ("Generation 3", r#"{"generation_ids":["gen-3"]}"#),
            ("Generation 4", r#"{"generation_ids":["gen-4"]}"#),
            ("Generation 5", r#"{"generation_ids":["gen-5"]}"#),
            ("Generation 6", r#"{"generation_ids":["gen-6"]}"#),
            ("Generation 7", r#"{"generation_ids":["gen-7"]}"#),
            ("Generation 8", r#"{"generation_ids":["gen-8"]}"#),
            ("Generation 9", r#"{"generation_ids":["gen-9"]}"#),
            ("Remasters", r#"{"edition_tags":["remaster"]}"#),
            ("Remakes", r#"{"edition_tags":["remake"]}"#),
            ("Unplayed", r#"{"completion_statuses":["unplayed"]}"#),
            ("Playing", r#"{"completion_statuses":["playing"]}"#),
            ("Completed", r#"{"completion_statuses":["completed"]}"#),
        ];

        for (name, rules_json) in defaults {
            if !existing_names.contains(&name.trim().to_ascii_lowercase()) {
                create_category(conn, name, true, Some(rules_json), false)?;
            }
        }
    }

    conn.execute(
        "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('migrated_v0_7_updates', 'true')",
        [],
    )
    .map_err(|e| e.to_string())?;

    Ok(())
}

fn strip_leading_article(trimmed: &str) -> Option<&str> {
    let lower = trimmed.to_ascii_lowercase();
    for article in ["the ", "a ", "an "] {
        if lower.starts_with(article) && trimmed.len() > article.len() {
            return Some(&trimmed[article.len()..]);
        }
    }
    None
}

/// One-time v0.8.0 migration:
/// 1. Restores `sort_title` on `games` and `series` rows where leading `"The "` / `"A "` / `"An "`
///    had previously been stripped (leaving truly custom manual `sort_title` values untouched).
/// 2. Appends `" Collection"` to existing top-level `series` (`parent_series_id IS NULL`) whose
///    name does not already end with the word `"collection"` (case-insensitive), skipping any
///    rename that would conflict with another top-level series name.
fn migrate_v0_8_updates(conn: &Connection) -> Result<(), String> {
    let already_migrated: Option<String> = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'migrated_v0_8_updates'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if already_migrated.is_some() {
        return Ok(());
    }

    // 1. Restore sort_title for games where leading article was stripped
    let game_rows: Vec<(String, String, String)> = {
        let mut stmt = conn
            .prepare("SELECT id, title, sort_title FROM games")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        rows.filter_map(|r| r.ok()).collect()
    };
    for (id, title, sort_title) in game_rows {
        let trimmed = title.trim();
        if let Some(stripped) = strip_leading_article(trimmed) {
            if sort_title == stripped {
                conn.execute(
                    "UPDATE games SET sort_title = ?2 WHERE id = ?1",
                    params![id, trimmed],
                )
                .map_err(|e| format!("Failed to restore game sort_title for {id}: {e}"))?;
            }
        }
    }

    // 2. Restore sort_title for series where leading article was stripped
    let series_rows: Vec<(String, String, String)> = {
        let mut stmt = conn
            .prepare("SELECT id, name, sort_title FROM series")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        rows.filter_map(|r| r.ok()).collect()
    };
    for (id, name, sort_title) in series_rows {
        let trimmed = name.trim();
        if let Some(stripped) = strip_leading_article(trimmed) {
            if sort_title == stripped {
                conn.execute(
                    "UPDATE series SET sort_title = ?2 WHERE id = ?1",
                    params![id, trimmed],
                )
                .map_err(|e| format!("Failed to restore series sort_title for {id}: {e}"))?;
            }
        }
    }

    // 3. Append " Collection" to existing top-level series without duplicating or colliding
    let top_series: Vec<(String, String, String, i32)> = {
        let mut stmt = conn
            .prepare("SELECT id, name, sort_title, is_manual_override FROM series WHERE parent_series_id IS NULL")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i32>(3)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        rows.filter_map(|r| r.ok()).collect()
    };
    let mut existing_top_keys: std::collections::HashSet<String> = top_series
        .iter()
        .map(|(_, n, _, _)| n.trim().to_ascii_lowercase())
        .collect();

    for (id, name, current_sort_title, is_manual_override) in top_series {
        if is_manual_override != 0 {
            continue;
        }
        let trimmed = name.trim();
        let new_name = ensure_collection_suffix(trimmed);
        if new_name.is_empty() || new_name == trimmed {
            continue;
        }
        let new_key = new_name.trim().to_ascii_lowercase();
        if existing_top_keys.contains(&new_key) {
            continue;
        }
        let old_auto_sort = make_sort_title(trimmed);
        if current_sort_title == old_auto_sort {
            let new_sort = make_sort_title(&new_name);
            conn.execute(
                "UPDATE series SET name = ?1, sort_title = ?2 WHERE id = ?3",
                params![new_name, new_sort, id],
            )
            .map_err(|e| format!("Failed to append Collection suffix for {id}: {e}"))?;
        } else {
            conn.execute(
                "UPDATE series SET name = ?1 WHERE id = ?2",
                params![new_name, id],
            )
            .map_err(|e| format!("Failed to append Collection suffix for {id}: {e}"))?;
        }
        existing_top_keys.insert(new_key);
    }

    conn.execute(
        "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('migrated_v0_8_updates', 'true')",
        [],
    )
    .map_err(|e| e.to_string())?;

    Ok(())
}

/// Returns distinct game IDs linked to a source of `launcher_type` whose `poster_path` is missing or empty.
pub fn list_store_game_ids_missing_poster(
    conn: &Connection,
    launcher_type: &str,
) -> Result<Vec<String>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT DISTINCT g.id
             FROM games g
             INNER JOIN game_sources gs ON gs.game_id = g.id
             WHERE gs.launcher_type = ?1
               AND (g.poster_path IS NULL OR g.poster_path = '')",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![launcher_type], |r| r.get::<_, String>(0))
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

/// Reads the `pending_gog_poster_repair` game ID list from `app_settings` without deleting it.
pub fn peek_pending_gog_poster_repair(conn: &Connection) -> Result<Vec<String>, String> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'pending_gog_poster_repair'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let ids: Vec<String> = raw
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    Ok(ids)
}

/// Deletes the `pending_gog_poster_repair` key from `app_settings`.
pub fn clear_pending_gog_poster_repair(conn: &Connection) -> Result<(), String> {
    conn.execute(
        "DELETE FROM app_settings WHERE key = 'pending_gog_poster_repair'",
        [],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Reads and clears the `pending_gog_poster_repair` game ID list from `app_settings`.
pub fn take_pending_gog_poster_repair(conn: &Connection) -> Result<Vec<String>, String> {
    let ids = peek_pending_gog_poster_repair(conn)?;
    if !ids.is_empty() {
        clear_pending_gog_poster_repair(conn)?;
    } else {
        let _ = clear_pending_gog_poster_repair(conn);
    }
    Ok(ids)
}

fn migrate_v0_3_store_reset(conn: &Connection) -> Result<(), String> {
    let already_migrated: Option<String> = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'migrated_v0_3_store_reset'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if already_migrated.is_some() {
        return Ok(());
    }

    let counts = count_games_per_launcher(conn).unwrap_or_default();

    let raw_settings: Option<String> = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'app_settings'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;

    if let Some(json) = raw_settings {
        if let Ok(mut root) = serde_json::from_str::<serde_json::Value>(&json) {
            if let Some(obj) = root.as_object_mut() {
                let stores_val = obj
                    .entry("stores".to_string())
                    .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
                if let Some(stores_map) = stores_val.as_object_mut() {
                    for store in ["steam", "epic", "gog", "ea", "xbox", "ubisoft"] {
                        let entry = stores_map
                            .entry(store.to_string())
                            .or_insert_with(|| {
                                serde_json::json!({
                                    "enabled": false,
                                    "connected": false,
                                    "last_synced_at": null,
                                    "last_game_count": 0
                                })
                            });
                        if let Some(e_obj) = entry.as_object_mut() {
                            let game_count = *counts.get(store).unwrap_or(&0);
                            e_obj.insert("connected".to_string(), serde_json::Value::Bool(false));
                            e_obj.insert("last_synced_at".to_string(), serde_json::Value::Null);
                            e_obj.insert("last_game_count".to_string(), serde_json::json!(0));
                            if game_count == 0 && !crate::credentials::is_store_connected(store) {
                                e_obj.insert("enabled".to_string(), serde_json::Value::Bool(false));
                            }
                        }
                    }
                }
                if let Ok(updated) = serde_json::to_string(&root) {
                    conn.execute(
                        "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
                        params![updated],
                    )
                    .map_err(|e| e.to_string())?;
                }
            }
        }
    }

    // Remove stale sync_state rows for stores with 0 real games in game_sources.
    let existing_sync_stores: Vec<String> = {
        let mut stmt = conn
            .prepare("SELECT store FROM sync_state")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        let mut list = Vec::new();
        for r in rows {
            list.push(r.map_err(|e| e.to_string())?);
        }
        list
    };
    for store in existing_sync_stores {
        if *counts.get(&store).unwrap_or(&0) == 0 {
            let _ = conn.execute("DELETE FROM sync_state WHERE store = ?1", params![store]);
        }
    }

    conn.execute(
        "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('migrated_v0_3_store_reset', 'true')",
        [],
    )
    .map_err(|e| e.to_string())?;

    Ok(())
}

fn now_iso() -> String {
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

// ---------------------------------------------------------------------------
// Library Load & Search
// ---------------------------------------------------------------------------

pub fn load_library_payload(conn: &Connection) -> Result<LibraryPayload, String> {
    conn.execute_batch("BEGIN DEFERRED")
        .map_err(|e| format!("Failed to begin library snapshot transaction: {e}"))?;
    let result = (|| -> Result<LibraryPayload, String> {
        let series = list_series(conn)?;
        let mut games = list_games(conn, true)?;
        let sources = list_all_sources(conn)?;

        let mut sources_by_game: HashMap<String, Vec<GameSource>> = HashMap::new();
        for s in sources {
            sources_by_game.entry(s.game_id.clone()).or_default().push(s);
        }
        for g in &mut games {
            g.sources = Some(sources_by_game.remove(&g.id).unwrap_or_default());
        }

        let categories = list_categories(conn)?;
        let category_items = list_all_category_items(conn)?;
        let emulators = list_emulators(conn)?;
        let blacklist = list_blacklisted_items(conn)?;
        let settings = get_app_settings(conn)?;
        let sync_status = get_sync_status(conn)?;

        Ok(LibraryPayload {
            series,
            games,
            categories,
            category_items,
            emulators,
            blacklist,
            settings,
            sync_status,
            banner_summary: None, // Populated by command handler from artwork::load_banner_summary
        })
    })();
    match result {
        Ok(payload) => {
            if let Err(e) = conn.execute_batch("COMMIT") {
                let _ = conn.execute_batch("ROLLBACK");
                return Err(format!("Failed to commit library snapshot transaction: {e}"));
            }
            Ok(payload)
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

pub fn search_games_fts(conn: &Connection, query: &str) -> Result<Vec<Game>, String> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return list_games(conn, true);
    }

    // Build safe prefix FTS5 query by splitting on non-alphanumeric chars (e.g. "Half-Life" -> "Half"* AND "Life"*)
    let sanitized: Vec<String> = trimmed
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(|tok| format!("\"{}\"*", tok))
        .collect();

    if sanitized.is_empty() {
        return Ok(vec![]);
    }
    let fts_query = sanitized.join(" AND ");

    let mut stmt = conn
        .prepare(
            "SELECT g.id, g.series_id, g.series_position, g.title, g.sort_title, g.description,
                    g.release_date, g.developer, g.publisher, g.controller_support,
                    g.completion_status, g.is_favorite, g.is_hidden,
                    g.poster_path, g.hero_path, g.logo_path, g.metadata_json,
                    g.added_at, g.is_series_manual_override,
                    g.last_played_at, g.generation_id, g.is_generation_manual_override, g.icon_path,
                    g.franchise, g.is_franchise_locked, g.extra_generation_ids, g.edition_tag
             FROM games g
             INNER JOIN games_fts f ON f.id = g.id
             WHERE games_fts MATCH ?1
             ORDER BY bm25(games_fts), g.sort_title ASC
             LIMIT 100",
        )
        .map_err(|e| format!("FTS query prepare failed: {}", e))?;

    let rows = stmt
        .query_map(params![fts_query], map_game_row)
        .map_err(|e| format!("FTS query failed: {}", e))?;

    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Series CRUD
// ---------------------------------------------------------------------------

pub fn list_series(conn: &Connection) -> Result<Vec<Series>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, parent_series_id, name, sort_title, overview, display_mode, sort_mode,
                    sort_position, poster_path, hero_path, logo_path, external_franchise_id,
                    is_manual_override, collapse_in_library, custom_sub_order
             FROM series
             ORDER BY LOWER(name) ASC, name ASC",
        )
        .map_err(|e| e.to_string())?;

    let rows = stmt
        .query_map([], map_series_row)
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

fn map_series_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Series> {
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

pub fn create_series(
    conn: &Connection,
    name: &str,
    parent_series_id: Option<&str>,
    display_mode: Option<&str>,
    sort_mode: Option<&str>,
    is_manual_override: bool,
) -> Result<Series, String> {
    let clean_name = sanitize_title(name);
    if clean_name.is_empty() {
        return Err("Series name cannot be empty".to_string());
    }
    let parent_series_id = parent_series_id
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let id = Uuid::new_v4().to_string();
    let final_name = if parent_series_id.is_none() {
        ensure_collection_suffix(&clean_name)
    } else {
        clean_name
    };
    let sort_title = make_sort_title(&final_name);
    let display_mode = display_mode.unwrap_or("sections");
    let sort_mode = sort_mode.unwrap_or("release_date");
    let sort_position: i32 = conn
        .query_row("SELECT COALESCE(MAX(sort_position), -1) + 1 FROM series", [], |r| r.get(0))
        .unwrap_or(0);

    conn.execute(
        "INSERT INTO series (
            id, parent_series_id, name, sort_title, display_mode, sort_mode,
            sort_position, is_manual_override, collapse_in_library, custom_sub_order
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1, 0)",
        params![
            id,
            parent_series_id,
            final_name,
            sort_title,
            display_mode,
            sort_mode,
            sort_position,
            if is_manual_override { 1 } else { 0 }
        ],
    )
    .map_err(|e| format!("Failed to create series: {}", e))?;

    Ok(Series {
        id,
        parent_series_id: parent_series_id.map(|s| s.to_string()),
        name: final_name,
        sort_title,
        overview: None,
        display_mode: display_mode.to_string(),
        sort_mode: sort_mode.to_string(),
        sort_position,
        poster_path: None,
        hero_path: None,
        logo_path: None,
        external_franchise_id: None,
        is_manual_override,
        collapse_in_library: true,
        custom_sub_order: false,
    })
}

pub fn update_series(conn: &Connection, series: &Series) -> Result<(), String> {
    let clean_name = sanitize_title(&series.name);
    if clean_name.is_empty() {
        return Err("Series name cannot be empty".to_string());
    }
    let parent_series_id = series
        .parent_series_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if parent_series_id == Some(series.id.as_str()) {
        return Err("A series cannot be its own parent".to_string());
    }
    let clean_sort_raw = sanitize_title(&series.sort_title);
    let clean_sort = if clean_sort_raw.is_empty() {
        make_sort_title(&clean_name)
    } else {
        clean_sort_raw
    };

    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin update_series transaction: {e}"))?;
    let result = (|| -> Result<(), String> {
        if let Some(pid) = parent_series_id {
            let creates_cycle: bool = conn
                .query_row(
                    "WITH RECURSIVE ancestors(id) AS (
                         SELECT id FROM series WHERE id = ?1
                         UNION
                         SELECT s.parent_series_id FROM series s
                         INNER JOIN ancestors a ON s.id = a.id
                         WHERE s.parent_series_id IS NOT NULL
                     )
                     SELECT EXISTS(SELECT 1 FROM ancestors WHERE id = ?2)",
                    params![pid, series.id],
                    |r| r.get(0),
                )
                .map_err(|e| format!("Failed to validate series hierarchy: {e}"))?;
            if creates_cycle {
                return Err("Cannot set parent series: would create a cycle".to_string());
            }
        }

        let affected = conn
            .execute(
                "UPDATE series SET
                    parent_series_id = ?2,
                    name = ?3,
                    sort_title = ?4,
                    overview = ?5,
                    display_mode = ?6,
                    sort_mode = ?7,
                    sort_position = ?8,
                    poster_path = ?9,
                    hero_path = ?10,
                    logo_path = ?11,
                    external_franchise_id = ?12,
                    is_manual_override = ?13,
                    collapse_in_library = ?14,
                    custom_sub_order = ?15
                 WHERE id = ?1",
                params![
                    series.id,
                    parent_series_id,
                    clean_name,
                    clean_sort,
                    series.overview,
                    series.display_mode,
                    series.sort_mode,
                    series.sort_position,
                    series.poster_path,
                    series.hero_path,
                    series.logo_path,
                    series.external_franchise_id,
                    if series.is_manual_override { 1 } else { 0 },
                    if series.collapse_in_library { 1 } else { 0 },
                    if series.custom_sub_order { 1 } else { 0 },
                ],
            )
            .map_err(|e| format!("Failed to update series: {}", e))?;
        if affected == 0 {
            return Err(format!("Series not found: {}", series.id));
        }
        Ok(())
    })();
    match result {
        Ok(()) => conn
            .execute_batch("COMMIT")
            .map_err(|e| format!("Failed to commit update_series transaction: {e}")),
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

/// Updates only `poster_path` (and optionally `is_manual_override`) for a series (CONF-13).
pub fn set_series_poster(
    conn: &Connection,
    series_id: &str,
    poster_path: Option<&str>,
    manual_override: bool,
) -> Result<(), String> {
    let affected = conn
        .execute(
            "UPDATE series SET poster_path = ?2, is_manual_override = CASE WHEN ?3 THEN 1 ELSE is_manual_override END WHERE id = ?1",
            params![series_id, poster_path, manual_override],
        )
        .map_err(|e| format!("Failed to update series poster: {}", e))?;
    if affected == 0 {
        return Err(format!("Series not found: {}", series_id));
    }
    Ok(())
}

/// Promotes a Sub-Series out of its parent Main Series into an independent top-level Series card.
pub fn unmerge_sub_series(conn: &Connection, series_id: &str) -> Result<(), String> {
    let current_name: Option<String> = conn
        .query_row(
            "SELECT name FROM series WHERE id = ?1",
            params![series_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| format!("Failed to load sub-series: {}", e))?;
    let Some(name) = current_name else {
        return Err(format!("Series not found: {}", series_id));
    };
    let next_name = ensure_collection_suffix(&sanitize_title(&name));
    let next_sort = make_sort_title(&next_name);
    conn.execute(
        "UPDATE series SET parent_series_id = NULL, name = ?2, sort_title = ?3, is_manual_override = 1 WHERE id = ?1",
        params![series_id, next_name, next_sort],
    )
    .map_err(|e| format!("Failed to unmerge sub-series: {}", e))?;
    Ok(())
}

pub fn delete_series(conn: &Connection, series_id: &str) -> Result<(), String> {
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin delete_series transaction: {e}"))?;
    let result = (|| -> Result<(), String> {
        let parent_id: Option<String> = conn
            .query_row(
                "SELECT parent_series_id FROM series WHERE id = ?1",
                params![series_id],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()
            .map_err(|e| format!("Failed to read series parent: {e}"))?
            .ok_or_else(|| format!("Series not found: {}", series_id))?;
        conn.execute(
            "UPDATE series SET parent_series_id = ?2 WHERE parent_series_id = ?1",
            params![series_id, parent_id],
        )
        .map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE games SET series_id = NULL WHERE series_id = ?1",
            params![series_id],
        )
        .map_err(|e| e.to_string())?;
        let affected = conn
            .execute("DELETE FROM series WHERE id = ?1", params![series_id])
            .map_err(|e| format!("Failed to delete series: {}", e))?;
        if affected == 0 {
            return Err(format!("Series not found: {}", series_id));
        }
        Ok(())
    })();
    match result {
        Ok(()) => conn
            .execute_batch("COMMIT")
            .map_err(|e| format!("Failed to commit delete_series transaction: {e}")),
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

/// Deletes unused top-level collections whose total game count across the collection
/// and all descendant sub-collections is `<= 1`, plus any descendant sub-collections of
/// those deleted collections and any sub-collections whose entire subtree has `0` games.
/// Never touches `games.franchise` and never deletes any games.
pub fn delete_unused_series(conn: &Connection) -> Result<usize, String> {
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin delete_unused_series transaction: {e}"))?;

    let result = (|| -> Result<usize, String> {
        let unused_top_ids: Vec<String> = {
            let mut stmt = conn
                .prepare(
                    "WITH RECURSIVE tree(root_id, id) AS (
                         SELECT id, id FROM series WHERE parent_series_id IS NULL
                         UNION
                         SELECT t.root_id, s.id FROM series s
                         INNER JOIN tree t ON s.parent_series_id = t.id
                     )
                     SELECT s.id
                     FROM series s
                     WHERE s.parent_series_id IS NULL
                       AND (
                         SELECT COUNT(*)
                         FROM games g
                         WHERE g.series_id IN (SELECT t.id FROM tree t WHERE t.root_id = s.id)
                       ) <= 1",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |r| r.get::<_, String>(0))
                .map_err(|e| e.to_string())?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
                .map_err(|e| e.to_string())?
        };

        let mut deleted_count: usize = 0;

        for top_id in &unused_top_ids {
            let descendant_ids: Vec<String> = {
                let mut stmt = conn
                    .prepare(
                        "WITH RECURSIVE desc_tree(id, depth) AS (
                             SELECT id, 0 FROM series WHERE id = ?1
                             UNION
                             SELECT s.id, d.depth + 1 FROM series s
                             INNER JOIN desc_tree d ON s.parent_series_id = d.id
                         )
                         SELECT id FROM desc_tree ORDER BY depth DESC",
                    )
                    .map_err(|e| e.to_string())?;
                let rows = stmt
                    .query_map(params![top_id], |r| r.get::<_, String>(0))
                    .map_err(|e| e.to_string())?;
                rows.collect::<rusqlite::Result<Vec<_>>>()
                    .map_err(|e| e.to_string())?
            };

            for sid in descendant_ids {
                conn.execute(
                    "UPDATE games SET series_id = NULL WHERE series_id = ?1",
                    params![sid],
                )
                .map_err(|e| e.to_string())?;
                deleted_count += conn
                    .execute("DELETE FROM series WHERE id = ?1", params![sid])
                    .map_err(|e| e.to_string())?;
            }
        }

        // Delete sub-collections whose entire subtree has 0 games (deepest first).
        let empty_sub_ids: Vec<String> = {
            let mut stmt = conn
                .prepare(
                    "WITH RECURSIVE subtree(root_id, id) AS (
                         SELECT id, id FROM series WHERE parent_series_id IS NOT NULL
                         UNION
                         SELECT st.root_id, s.id FROM series s
                         INNER JOIN subtree st ON s.parent_series_id = st.id
                     ),
                     depths(id, depth) AS (
                         SELECT id, 0 FROM series WHERE parent_series_id IS NULL
                         UNION ALL
                         SELECT s.id, d.depth + 1 FROM series s
                         INNER JOIN depths d ON s.parent_series_id = d.id
                     )
                     SELECT c.id
                     FROM series c
                     LEFT JOIN depths d ON d.id = c.id
                     WHERE c.parent_series_id IS NOT NULL
                       AND NOT EXISTS (
                         SELECT 1 FROM games g
                         WHERE g.series_id IN (SELECT st.id FROM subtree st WHERE st.root_id = c.id)
                       )
                     ORDER BY COALESCE(d.depth, 0) DESC",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |r| r.get::<_, String>(0))
                .map_err(|e| e.to_string())?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
                .map_err(|e| e.to_string())?
        };

        for sub_id in empty_sub_ids {
            deleted_count += conn
                .execute("DELETE FROM series WHERE id = ?1", params![sub_id])
                .map_err(|e| e.to_string())?;
        }

        Ok(deleted_count)
    })();

    match result {
        Ok(count) => {
            conn.execute_batch("COMMIT")
                .map_err(|e| format!("Failed to commit delete_unused_series transaction: {e}"))?;
            Ok(count)
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

pub fn get_series_member_posters(
    conn: &Connection,
    series_id: &str,
    limit: usize,
) -> Result<Vec<String>, String> {
    let mut stmt = conn
        .prepare(
            "WITH RECURSIVE descendants(id) AS (
                 SELECT id FROM series WHERE id = ?1
                 UNION
                 SELECT s.id FROM series s JOIN descendants d ON s.parent_series_id = d.id
             )
             SELECT g.poster_path
             FROM games g
             WHERE g.series_id IN (SELECT id FROM descendants)
               AND g.is_hidden = 0
               AND g.poster_path IS NOT NULL
               AND g.poster_path != ''
             ORDER BY CASE WHEN g.release_date IS NULL OR TRIM(g.release_date) = '' THEN 1 ELSE 0 END ASC,
                      g.release_date ASC,
                      g.series_position ASC
             LIMIT ?2",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![series_id, limit as i64], |r| r.get::<_, String>(0))
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

pub fn get_category_member_posters(
    conn: &Connection,
    category_id: &str,
    limit: usize,
) -> Result<Vec<String>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT g.poster_path
             FROM category_items ci
             INNER JOIN games g ON g.id = ci.game_id
             WHERE ci.category_id = ?1
               AND g.is_hidden = 0
               AND g.poster_path IS NOT NULL
               AND g.poster_path != ''
             ORDER BY ci.position ASC, g.sort_title ASC
             LIMIT ?2",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![category_id, limit as i64], |r| r.get::<_, String>(0))
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Games CRUD & Free Movement
// ---------------------------------------------------------------------------

pub fn list_games(conn: &Connection, include_hidden: bool) -> Result<Vec<Game>, String> {
    let sql = if include_hidden {
        "SELECT id, series_id, series_position, title, sort_title, description,
                release_date, developer, publisher, controller_support,
                completion_status, is_favorite, is_hidden,
                poster_path, hero_path, logo_path, metadata_json,
                added_at, is_series_manual_override,
                last_played_at, generation_id, is_generation_manual_override, icon_path,
                franchise, is_franchise_locked, extra_generation_ids, edition_tag
         FROM games ORDER BY sort_title ASC"
    } else {
        "SELECT id, series_id, series_position, title, sort_title, description,
                release_date, developer, publisher, controller_support,
                completion_status, is_favorite, is_hidden,
                poster_path, hero_path, logo_path, metadata_json,
                added_at, is_series_manual_override,
                last_played_at, generation_id, is_generation_manual_override, icon_path,
                franchise, is_franchise_locked, extra_generation_ids, edition_tag
         FROM games WHERE is_hidden = 0 ORDER BY sort_title ASC"
    };
    let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], map_game_row)
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

pub fn get_game(conn: &Connection, game_id: &str) -> Result<Option<Game>, String> {
    let mut game = conn
        .query_row(
            "SELECT id, series_id, series_position, title, sort_title, description,
                    release_date, developer, publisher, controller_support,
                    completion_status, is_favorite, is_hidden,
                    poster_path, hero_path, logo_path, metadata_json,
                    added_at, is_series_manual_override,
                    last_played_at, generation_id, is_generation_manual_override, icon_path,
                    franchise, is_franchise_locked, extra_generation_ids, edition_tag
             FROM games WHERE id = ?1",
            params![game_id],
            map_game_row,
        )
        .optional()
        .map_err(|e| e.to_string())?;

    if let Some(ref mut g) = game {
        g.sources = Some(list_sources_for_game(conn, &g.id)?);
    }
    Ok(game)
}

fn parse_extra_generation_ids(raw: Option<String>) -> Vec<String> {
    let Some(s) = raw else {
        return Vec::new();
    };
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let parsed: Vec<String> = serde_json::from_str(trimmed).unwrap_or_default();
    dedup_trimmed_vec(&parsed)
}

fn dedup_trimmed_vec(ids: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for id in ids {
        let t = id.trim();
        if t.is_empty() {
            continue;
        }
        if seen.insert(t.to_string()) {
            out.push(t.to_string());
        }
    }
    out
}

fn serialize_extra_generation_ids(ids: &[String]) -> Option<String> {
    let cleaned = dedup_trimmed_vec(ids);
    if cleaned.is_empty() {
        None
    } else {
        serde_json::to_string(&cleaned).ok()
    }
}

fn normalize_optional_trimmed(val: Option<&str>) -> Option<String> {
    val.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

fn normalize_edition_tag(val: Option<&str>) -> Option<String> {
    val.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase())
}

fn map_game_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Game> {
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

pub fn create_manual_game(conn: &Connection, req: &CreateManualGameRequest) -> Result<Game, String> {
    let game_id = Uuid::new_v4().to_string();
    let source_id = Uuid::new_v4().to_string();
    let clean_title = sanitize_title(&req.title);
    let sort_title = make_sort_title(&clean_title);
    let added_at = now_iso();
    let platform = req
        .platform_label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("PC");
    let install_dir = req
        .working_dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .or_else(|| {
            Path::new(&req.executable_path)
                .parent()
                .map(|p| p.to_string_lossy().to_string())
                .filter(|s| !s.trim().is_empty())
        });

    let launcher_raw = req
        .launcher_type
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase());
    let launcher = match launcher_raw.as_deref() {
        Some(l @ ("steam" | "epic" | "gog" | "ea" | "xbox" | "ubisoft" | "emulator" | "custom")) => l,
        _ => "custom",
    };
    let is_emulator = launcher == "emulator";
    let controller_support = if is_emulator {
        "controller"
    } else {
        "km_only"
    };
    let generation_id = if is_emulator {
        let rules = load_generation_rules(conn);
        compute_game_generation(true, platform, None, &rules)
    } else {
        None
    };

    let clean_series_id = normalize_optional_trimmed(req.series_id.as_deref());
    let series_position: i32 = if let Some(ref sid) = clean_series_id {
        conn.query_row(
            "SELECT COALESCE(MAX(series_position), -1) + 1 FROM games WHERE series_id = ?1",
            params![sid],
            |r| r.get(0),
        )
        .unwrap_or(0)
    } else {
        0
    };

    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin create_manual_game transaction: {e}"))?;
    let insert_res = (|| -> Result<(), String> {
        conn.execute(
            "INSERT INTO games (
                id, series_id, series_position, title, sort_title, controller_support,
                completion_status, is_favorite, is_hidden, added_at,
                is_series_manual_override, last_played_at, generation_id, is_generation_manual_override
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'unplayed', 0, 0, ?7, ?8, NULL, ?9, 0)",
            params![
                game_id,
                clean_series_id,
                series_position,
                clean_title,
                sort_title,
                controller_support,
                added_at,
                if clean_series_id.is_some() { 1 } else { 0 },
                generation_id,
            ],
        )
        .map_err(|e| format!("Failed to create manual game: {}", e))?;

        let external_app_id = req
            .external_app_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        conn.execute(
            "INSERT INTO game_sources (
                id, game_id, launcher_type, external_app_id, platform_label, install_dir, executable_path,
                launch_args, is_installed, is_default
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1, 1)",
            params![
                source_id,
                game_id,
                launcher,
                external_app_id,
                platform,
                install_dir,
                req.executable_path,
                req.launch_args
            ],
        )
        .map_err(|e| format!("Failed to create manual game source: {}", e))?;
        Ok(())
    })();
    match insert_res {
        Ok(()) => {
            conn.execute_batch("COMMIT")
                .map_err(|e| format!("Failed to commit create_manual_game transaction: {e}"))?;
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            return Err(err);
        }
    }

    get_game(conn, &game_id)?.ok_or_else(|| "Created game not found".to_string())
}

pub fn update_game(conn: &Connection, game: &Game) -> Result<(), String> {
    let controller = normalize_controller_support(Some(&game.controller_support));
    let completion_status = normalize_completion_status(&game.completion_status);
    let franchise = normalize_optional_trimmed(game.franchise.as_deref());
    let extra_gens = serialize_extra_generation_ids(&game.extra_generation_ids);
    let edition_tag = normalize_edition_tag(game.edition_tag.as_deref());
    let clean_title = sanitize_title(&game.title);
    let clean_sort_raw = sanitize_title(&game.sort_title);
    let clean_sort = if clean_sort_raw.is_empty() {
        make_sort_title(&clean_title)
    } else {
        clean_sort_raw
    };
    conn.execute(
        "UPDATE games SET
            series_id = ?2,
            series_position = ?3,
            title = ?4,
            sort_title = ?5,
            description = ?6,
            release_date = ?7,
            developer = ?8,
            publisher = ?9,
            controller_support = ?10,
            completion_status = ?11,
            is_favorite = ?12,
            is_hidden = ?13,
            poster_path = ?14,
            hero_path = ?15,
            logo_path = ?16,
            metadata_json = ?17,
            is_series_manual_override = ?18,
            last_played_at = COALESCE(?19, last_played_at),
            generation_id = ?20,
            is_generation_manual_override = ?21,
            icon_path = ?22,
            franchise = ?23,
            is_franchise_locked = ?24,
            extra_generation_ids = ?25,
            edition_tag = ?26
         WHERE id = ?1",
        params![
            game.id,
            game.series_id,
            game.series_position,
            clean_title,
            clean_sort,
            game.description,
            game.release_date,
            game.developer,
            game.publisher,
            controller,
            completion_status,
            if game.is_favorite { 1 } else { 0 },
            if game.is_hidden { 1 } else { 0 },
            game.poster_path,
            game.hero_path,
            game.logo_path,
            game.metadata_json,
            if game.is_series_manual_override { 1 } else { 0 },
            game.last_played_at,
            game.generation_id,
            if game.is_generation_manual_override { 1 } else { 0 },
            game.icon_path,
            franchise,
            if game.is_franchise_locked { 1 } else { 0 },
            extra_gens,
            edition_tag,
        ],
    )
    .map_err(|e| format!("Failed to update game: {}", e))?;
    Ok(())
}

/// Bulk-updates shared metadata/organization fields for multiple games.
/// NEVER modifies `title`, `sort_title`, `release_date`, `description`,
/// `poster_path`, `hero_path`, `logo_path`, or `game_sources`.
pub fn bulk_update_games(conn: &Connection, req: &BulkUpdateGamesRequest) -> Result<(), String> {
    if req.game_ids.is_empty() {
        return Ok(());
    }

    let normalized_controller = req
        .controller_support
        .as_deref()
        .map(|c| normalize_controller_support(Some(c)));

    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin transaction: {}", e))?;

    let result: Result<(), String> = (|| {
        for gid in &req.game_ids {
            if let Some(ref series_opt) = req.series_id {
                let norm_sid = normalize_optional_trimmed(series_opt.as_deref());
                let sid = norm_sid.as_deref();
                let pos = if let Some(s) = sid {
                    conn.query_row(
                        "SELECT COALESCE(MAX(series_position), -1) + 1 FROM games WHERE series_id = ?1",
                        params![s],
                        |r| r.get(0),
                    )
                    .unwrap_or(0)
                } else {
                    0
                };
                if let Some(lock) = req.lock_series {
                    conn.execute(
                        "UPDATE games SET series_id = ?2, series_position = ?3, is_series_manual_override = ?4 WHERE id = ?1",
                        params![gid, sid, pos, if lock { 1 } else { 0 }],
                    )
                    .map_err(|e| e.to_string())?;
                } else {
                    conn.execute(
                        "UPDATE games SET series_id = ?2, series_position = ?3, is_series_manual_override = 1 WHERE id = ?1",
                        params![gid, sid, pos],
                    )
                    .map_err(|e| e.to_string())?;
                }
            } else if let Some(lock) = req.lock_series {
                conn.execute(
                    "UPDATE games SET is_series_manual_override = ?2 WHERE id = ?1",
                    params![gid, if lock { 1 } else { 0 }],
                )
                .map_err(|e| e.to_string())?;
            }

            if let Some(ref dev_opt) = req.developer {
                let dev = normalize_optional_trimmed(dev_opt.as_deref());
                conn.execute("UPDATE games SET developer = ?2 WHERE id = ?1", params![gid, dev])
                    .map_err(|e| e.to_string())?;
            }
            if let Some(ref pub_opt) = req.publisher {
                let pub_name = normalize_optional_trimmed(pub_opt.as_deref());
                conn.execute("UPDATE games SET publisher = ?2 WHERE id = ?1", params![gid, pub_name])
                    .map_err(|e| e.to_string())?;
            }
            if let Some(ref cs) = normalized_controller {
                conn.execute(
                    "UPDATE games SET controller_support = ?2 WHERE id = ?1",
                    params![gid, cs],
                )
                .map_err(|e| e.to_string())?;
            }
            if let Some(ref status) = req.completion_status {
                let normalized = normalize_completion_status(status);
                conn.execute(
                    "UPDATE games SET completion_status = ?2 WHERE id = ?1",
                    params![gid, normalized],
                )
                .map_err(|e| e.to_string())?;
            }
            if let Some(ref gen_opt) = req.generation_id {
                let gen_id = normalize_optional_trimmed(gen_opt.as_deref());
                let lock_flag = if req.lock_generation.unwrap_or(true) { 1 } else { 0 };
                conn.execute(
                    "UPDATE games SET generation_id = ?2, is_generation_manual_override = ?3 WHERE id = ?1",
                    params![gid, gen_id, lock_flag],
                )
                .map_err(|e| e.to_string())?;
            } else if let Some(lock) = req.lock_generation {
                conn.execute(
                    "UPDATE games SET is_generation_manual_override = ?2 WHERE id = ?1",
                    params![gid, if lock { 1 } else { 0 }],
                )
                .map_err(|e| e.to_string())?;
            }
            if let Some(ref fr_opt) = req.franchise {
                let fr = normalize_optional_trimmed(fr_opt.as_deref());
                let lock_flag = if req.lock_franchise.unwrap_or(true) { 1 } else { 0 };
                conn.execute(
                    "UPDATE games SET franchise = ?2, is_franchise_locked = ?3 WHERE id = ?1",
                    params![gid, fr, lock_flag],
                )
                .map_err(|e| e.to_string())?;
            } else if let Some(lock) = req.lock_franchise {
                conn.execute(
                    "UPDATE games SET is_franchise_locked = ?2 WHERE id = ?1",
                    params![gid, if lock { 1 } else { 0 }],
                )
                .map_err(|e| e.to_string())?;
            }
            if let Some(ref extra_list) = req.extra_generation_ids {
                let serialized = serialize_extra_generation_ids(extra_list);
                conn.execute(
                    "UPDATE games SET extra_generation_ids = ?2 WHERE id = ?1",
                    params![gid, serialized],
                )
                .map_err(|e| e.to_string())?;
            }
            if let Some(ref tag_opt) = req.edition_tag {
                let tag = normalize_edition_tag(tag_opt.as_deref());
                conn.execute(
                    "UPDATE games SET edition_tag = ?2 WHERE id = ?1",
                    params![gid, tag],
                )
                .map_err(|e| e.to_string())?;
            }
            if let Some(ref cat_ids) = req.category_ids_set {
                set_game_categories_inner(conn, gid, cat_ids)?;
            }
            if let Some(ref cat_ids) = req.category_ids_add {
                for cid in cat_ids {
                    let is_smart: Option<i32> = conn
                        .query_row(
                            "SELECT is_smart_filter FROM categories WHERE id = ?1",
                            params![cid],
                            |r| r.get(0),
                        )
                        .optional()
                        .map_err(|e| e.to_string())?;
                    if is_smart == Some(1) {
                        return Err(format!("Cannot manually assign games to smart filter category: {cid}"));
                    }
                    let pos: i32 = conn
                        .query_row(
                            "SELECT COALESCE(MAX(position), -1) + 1 FROM category_items WHERE category_id = ?1",
                            params![cid],
                            |r| r.get(0),
                        )
                        .unwrap_or(0);
                    conn.execute(
                        "INSERT OR IGNORE INTO category_items (category_id, game_id, position) VALUES (?1, ?2, ?3)",
                        params![cid, gid, pos],
                    )
                    .map_err(|e| e.to_string())?;
                }
            }
        }
        Ok(())
    })();

    if let Err(err) = result {
        let _ = conn.execute_batch("ROLLBACK");
        return Err(err);
    }
    conn.execute_batch("COMMIT")
        .map_err(|e| format!("Failed to commit transaction: {}", e))?;
    Ok(())
}

/// Removes a game entry from SQLite ONLY. Never deletes any files on disk.
pub fn delete_game_from_db(conn: &Connection, game_id: &str) -> Result<(), String> {
    conn.execute("DELETE FROM games WHERE id = ?1", params![game_id])
        .map_err(|e| format!("Failed to delete game from database: {}", e))?;
    Ok(())
}

/// Removes multiple game entries from SQLite in a single transaction.
/// Never deletes any files on disk.
pub fn delete_games_batch(conn: &Connection, game_ids: &[String]) -> Result<(), String> {
    if game_ids.is_empty() {
        return Ok(());
    }
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin transaction: {}", e))?;
    let result: Result<(), String> = (|| {
        let mut stmt = conn
            .prepare("DELETE FROM games WHERE id = ?1")
            .map_err(|e| format!("Failed to prepare batch delete: {}", e))?;
        for gid in game_ids {
            stmt.execute(params![gid])
                .map_err(|e| format!("Failed to delete game {} from database: {}", gid, e))?;
        }
        Ok(())
    })();
    if let Err(err) = result {
        let _ = conn.execute_batch("ROLLBACK");
        return Err(err);
    }
    conn.execute_batch("COMMIT")
        .map_err(|e| format!("Failed to commit transaction: {}", e))?;
    Ok(())
}

/// Inserts multiple blacklist entries and deletes the corresponding game rows
/// in a single transaction. Never deletes any files on disk.
fn normalize_blacklist_key(source_type: &str, identifier: &str) -> (String, String) {
    let norm_source = source_type.trim().to_ascii_lowercase();
    let trimmed_ident = identifier.trim();
    let norm_ident = if norm_source == "rom" {
        trimmed_ident.replace('/', "\\").to_ascii_lowercase()
    } else if norm_source == "xbox" {
        trimmed_ident.to_ascii_lowercase()
    } else {
        trimmed_ident.to_string()
    };
    (norm_source, norm_ident)
}

pub fn blacklist_games_batch(
    conn: &Connection,
    items: &[crate::models::BlacklistGameEntry],
) -> Result<Vec<BlacklistedItem>, String> {
    if items.is_empty() {
        return Ok(Vec::new());
    }
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin transaction: {}", e))?;
    let result: Result<Vec<BlacklistedItem>, String> = (|| {
        let added_at = now_iso();
        let mut seen_keys: HashSet<(String, String)> = HashSet::new();
        let mut created = Vec::with_capacity(items.len());
        let mut ins = conn
            .prepare(
                "INSERT INTO blacklisted_items (id, source_type, identifier, title, added_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(source_type, identifier) DO UPDATE SET
                     title = excluded.title,
                     added_at = excluded.added_at
                 RETURNING id",
            )
            .map_err(|e| e.to_string())?;
        let mut del = conn
            .prepare("DELETE FROM games WHERE id = ?1")
            .map_err(|e| e.to_string())?;
        for entry in items {
            let (norm_source, norm_ident) =
                normalize_blacklist_key(&entry.source_type, &entry.identifier);
            if norm_source.is_empty() || norm_ident.is_empty() {
                return Err(format!(
                    "Cannot blacklist game {} with blank source_type or identifier",
                    entry.game_id
                ));
            }
            del.execute(params![entry.game_id])
                .map_err(|e| format!("Failed to delete game {}: {}", entry.game_id, e))?;
            if !seen_keys.insert((norm_source.clone(), norm_ident.clone())) {
                continue;
            }
            let candidate_id = Uuid::new_v4().to_string();
            let actual_id: String = ins
                .query_row(
                    params![candidate_id, norm_source, norm_ident, entry.title, added_at],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            created.push(BlacklistedItem {
                id: actual_id,
                source_type: norm_source,
                identifier: norm_ident,
                title: entry.title.clone(),
                added_at: added_at.clone(),
            });
        }
        Ok(created)
    })();
    match result {
        Ok(created) => {
            conn.execute_batch("COMMIT")
                .map_err(|e| format!("Failed to commit transaction: {}", e))?;
            Ok(created)
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

/// Freely moves a game to a Series, Sub-Series, or Standalone (`series_id = None`).
pub fn move_game_to_series(
    conn: &Connection,
    game_id: &str,
    series_id: Option<&str>,
    position: Option<i32>,
    lock_manual_override: bool,
) -> Result<(), String> {
    let pos = position.unwrap_or_else(|| {
        if let Some(sid) = series_id {
            conn.query_row(
                "SELECT COALESCE(MAX(series_position), -1) + 1 FROM games WHERE series_id = ?1",
                params![sid],
                |r| r.get(0),
            )
            .unwrap_or(0)
        } else {
            0
        }
    });

    conn.execute(
        "UPDATE games SET series_id = ?2, series_position = ?3, is_series_manual_override = ?4 WHERE id = ?1",
        params![
            game_id,
            series_id,
            pos,
            if lock_manual_override { 1 } else { 0 }
        ],
    )
    .map_err(|e| format!("Failed to move game to series: {}", e))?;
    Ok(())
}

/// Moves multiple games to a Series, Sub-Series, or Standalone (`series_id = None`)
/// in a single transaction.
pub fn move_games_to_series_batch(
    conn: &Connection,
    game_ids: &[String],
    series_id: Option<&str>,
    lock_manual_override: bool,
) -> Result<(), String> {
    if game_ids.is_empty() {
        return Ok(());
    }
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin transaction: {}", e))?;
    let result: Result<(), String> = (|| {
        let mut next_pos: i32 = if let Some(sid) = series_id {
            conn.query_row(
                "SELECT COALESCE(MAX(series_position), -1) + 1 FROM games WHERE series_id = ?1",
                params![sid],
                |r| r.get(0),
            )
            .unwrap_or(0)
        } else {
            0
        };
        let lock_flag = if lock_manual_override { 1 } else { 0 };
        let mut stmt = conn
            .prepare(
                "UPDATE games SET series_id = ?2, series_position = ?3, is_series_manual_override = ?4 WHERE id = ?1",
            )
            .map_err(|e| format!("Failed to prepare batch move: {}", e))?;
        for gid in game_ids {
            let pos = if series_id.is_some() {
                let p = next_pos;
                next_pos += 1;
                p
            } else {
                0
            };
            stmt.execute(params![gid, series_id, pos, lock_flag])
                .map_err(|e| format!("Failed to move game {} to series: {}", gid, e))?;
        }
        Ok(())
    })();
    if let Err(err) = result {
        let _ = conn.execute_batch("ROLLBACK");
        return Err(err);
    }
    conn.execute_batch("COMMIT")
        .map_err(|e| format!("Failed to commit transaction: {}", e))?;
    Ok(())
}

pub fn reorder_games_in_series(conn: &Connection, ordered_game_ids: &[String]) -> Result<(), String> {
    if ordered_game_ids.is_empty() {
        return Ok(());
    }
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin reorder_games_in_series transaction: {e}"))?;
    let result = (|| -> Result<(), String> {
        for (idx, gid) in ordered_game_ids.iter().enumerate() {
            conn.execute(
                "UPDATE games SET series_position = ?2 WHERE id = ?1",
                params![gid, idx as i32],
            )
            .map_err(|e| format!("Failed to reorder game: {}", e))?;
        }
        Ok(())
    })();
    match result {
        Ok(()) => conn
            .execute_batch("COMMIT")
            .map_err(|e| format!("Failed to commit reorder_games_in_series transaction: {e}")),
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

pub fn reorder_sub_series(conn: &Connection, ordered_series_ids: &[String]) -> Result<(), String> {
    if ordered_series_ids.is_empty() {
        return Ok(());
    }
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin transaction: {}", e))?;
    let result: Result<(), String> = (|| {
        for (idx, sid) in ordered_series_ids.iter().enumerate() {
            conn.execute(
                "UPDATE series SET sort_position = ?1 WHERE id = ?2",
                params![idx as i32, sid],
            )
            .map_err(|e| format!("Failed to reorder sub-collections: {}", e))?;
            conn.execute(
                "UPDATE series SET custom_sub_order = 1
                 WHERE id IN (
                     SELECT DISTINCT parent_series_id
                     FROM series
                     WHERE id = ?1 AND parent_series_id IS NOT NULL
                 )",
                params![sid],
            )
            .map_err(|e| format!("Failed to mark parent custom_sub_order: {}", e))?;
        }
        Ok(())
    })();
    match result {
        Ok(()) => conn
            .execute_batch("COMMIT")
            .map_err(|e| format!("Failed to commit transaction: {}", e)),
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

pub fn set_games_hidden(conn: &Connection, game_ids: &[String], is_hidden: bool) -> Result<(), String> {
    if game_ids.is_empty() {
        return Ok(());
    }
    let flag = if is_hidden { 1 } else { 0 };
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin transaction: {}", e))?;
    let result: Result<(), String> = (|| {
        let mut stmt = conn
            .prepare("UPDATE games SET is_hidden = ?2 WHERE id = ?1")
            .map_err(|e| e.to_string())?;
        for gid in game_ids {
            stmt.execute(params![gid, flag])
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    })();
    if let Err(err) = result {
        let _ = conn.execute_batch("ROLLBACK");
        return Err(err);
    }
    conn.execute_batch("COMMIT")
        .map_err(|e| format!("Failed to commit transaction: {}", e))?;
    Ok(())
}

pub fn set_games_completion_status(
    conn: &Connection,
    game_ids: &[String],
    status: &str,
) -> Result<(), String> {
    if game_ids.is_empty() {
        return Ok(());
    }
    let normalized = normalize_completion_status(status);
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin set_games_completion_status transaction: {e}"))?;
    let result = (|| -> Result<(), String> {
        for gid in game_ids {
            conn.execute(
                "UPDATE games SET completion_status = ?2 WHERE id = ?1",
                params![gid, normalized],
            )
            .map_err(|e| e.to_string())?;
        }
        Ok(())
    })();
    match result {
        Ok(()) => conn
            .execute_batch("COMMIT")
            .map_err(|e| format!("Failed to commit set_games_completion_status transaction: {e}")),
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

fn normalize_external_app_id_for_lookup(launcher_type: &str, raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if matches!(launcher_type, "emulator" | "xbox") {
        Some(trimmed.replace('/', "\\").to_ascii_lowercase())
    } else {
        Some(trimmed.to_string())
    }
}

fn is_primary_or_sole_source(
    conn: &Connection,
    game_id: &str,
    source_id: &str,
) -> Result<bool, String> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM game_sources WHERE id = ?1 AND is_default = 1)
                OR (SELECT COUNT(*) FROM game_sources WHERE game_id = ?2) <= 1",
        params![source_id, game_id],
        |r| r.get(0),
    )
    .map_err(|e| e.to_string())
}

/// Looks up an existing emulator game in the same folder whose ROM stem cleans
/// to the same title as `discovered.title`, returning `Some(game_id)` if found
/// and backfilling `edition_label` on the existing source when empty.
fn find_existing_multi_disc_game(
    conn: &Connection,
    discovered: &DiscoveredGame,
    clean_title: &str,
) -> Result<Option<String>, String> {
    let Some(emu_id) = discovered.emulator_id.as_deref() else {
        return Ok(None);
    };
    let install_dir = discovered
        .install_dir
        .as_deref()
        .map(str::trim)
        .unwrap_or("");
    if install_dir.is_empty() {
        return Ok(None);
    }
    let target_lower = clean_title.to_lowercase();
    let group_key_lower = discovered
        .multi_disc_group_key
        .as_deref()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty());

    let rows: Vec<(String, String, Option<String>, Option<String>)> = {
        let mut stmt = conn
            .prepare(
                "SELECT gs.id, gs.game_id, gs.rom_path, gs.edition_label
                 FROM game_sources gs
                 INNER JOIN games g ON g.id = gs.game_id
                 WHERE gs.launcher_type = 'emulator'
                   AND gs.emulator_id = ?1
                   AND LOWER(COALESCE(gs.install_dir, '')) = LOWER(?2)
                   AND LOWER(gs.platform_label) = LOWER(?4)
                   AND (LOWER(g.title) = LOWER(?3) OR gs.rom_path LIKE '%(%' OR gs.rom_path LIKE '%Disc%' OR gs.rom_path LIKE '%Disk%')",
            )
            .map_err(|e| e.to_string())?;
        let mapped = stmt
            .query_map(
                params![emu_id, install_dir, clean_title, discovered.platform_label],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, Option<String>>(3)?,
                    ))
                },
            )
            .map_err(|e| e.to_string())?;
        mapped
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| e.to_string())?
    };

    for (src_id, game_id, rom_path, existing_label) in rows {
        let Some(ref rp) = rom_path else { continue };
        let file_name = rp.rsplit(['/', '\\']).next().unwrap_or(rp.as_str());
        let Some(stem) = Path::new(file_name).file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let existing_clean = crate::launchers::emulators::clean_rom_title(stem);
        let existing_title_sanitized = sanitize_title(&existing_clean);
        let existing_lower = existing_title_sanitized.to_lowercase();
        let key_matches = group_key_lower
            .as_deref()
            .is_some_and(|gk| existing_lower == gk || format!("{}|{}", emu_id.to_lowercase(), existing_lower) == gk);
        if (existing_lower == target_lower || key_matches)
            && crate::launchers::emulators::has_disc_marker(stem)
        {
            if existing_label
                .as_deref()
                .map(str::trim)
                .is_none_or(|s| s.is_empty())
            {
                if let Some(backfill) = crate::launchers::emulators::extract_disc_label(stem) {
                    conn.execute(
                        "UPDATE game_sources SET edition_label = ?2 WHERE id = ?1",
                        params![src_id, backfill],
                    )
                    .map_err(|e| e.to_string())?;
                }
            }
            return Ok(Some(game_id));
        }
    }
    Ok(None)
}

/// Inserts or merges a discovered game from a store or emulator scan.
/// Skips blacklisted items and matches exact `(launcher_type, external_app_id)` or `rom_path`,
/// plus multi-disc emulator ROM sets sharing `multi_disc_group_key`.
pub fn upsert_discovered_game(conn: &Connection, discovered: &DiscoveredGame) -> Result<Option<String>, String> {
    let blacklist_type = if discovered.launcher_type == "emulator" {
        "rom"
    } else {
        discovered.launcher_type.as_str()
    };
    let clean_ext_id = discovered
        .external_app_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let identifier = clean_ext_id
        .or(discovered.rom_path.as_deref())
        .unwrap_or(discovered.title.as_str());

    if is_blacklisted(conn, blacklist_type, identifier)? {
        return Ok(None);
    }

    // 1. Check exact existing source match
    let existing_source_game: Option<(String, String, String)> = if let Some(ext_id) = clean_ext_id {
        if matches!(discovered.launcher_type.as_str(), "emulator" | "xbox") {
            let norm = normalize_external_app_id_for_lookup(&discovered.launcher_type, ext_id)
                .unwrap_or_default();
            conn.query_row(
                "SELECT id, game_id, platform_label FROM game_sources
                 WHERE launcher_type = ?1
                   AND LOWER(REPLACE(COALESCE(external_app_id, ''), '/', '\\')) = ?2
                 LIMIT 1",
                params![discovered.launcher_type, norm],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?
        } else {
            conn.query_row(
                "SELECT id, game_id, platform_label FROM game_sources WHERE launcher_type = ?1 AND external_app_id = ?2 LIMIT 1",
                params![discovered.launcher_type, ext_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?
        }
    } else if let Some(rom) = &discovered.rom_path {
        conn.query_row(
            "SELECT id, game_id, platform_label FROM game_sources
             WHERE launcher_type = 'emulator' AND LOWER(REPLACE(COALESCE(rom_path, ''), '/', '\\')) = LOWER(REPLACE(?1, '/', '\\'))
             LIMIT 1",
            params![rom],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?
    } else {
        None
    };

    let effective_installed = discovered.is_installed || discovered.launcher_type == "emulator";

    if let Some((source_id, game_id, existing_platform)) = existing_source_game {
        let is_emulator = discovered.launcher_type == "emulator";
        let platform_changed = is_emulator && existing_platform != discovered.platform_label;
        let next_platform = if platform_changed {
            discovered.platform_label.as_str()
        } else {
            existing_platform.as_str()
        };
        conn.execute(
            "UPDATE game_sources SET
                is_installed = ?2,
                install_dir = COALESCE(?3, install_dir),
                executable_path = COALESCE(?4, executable_path),
                launch_uri = COALESCE(?5, launch_uri),
                install_uri = COALESCE(?6, install_uri),
                install_size_bytes = COALESCE(?7, install_size_bytes),
                emulator_id = COALESCE(?8, emulator_id),
                emulator_profile_id = COALESCE(?9, emulator_profile_id),
                launch_args = COALESCE(?10, launch_args),
                edition_label = COALESCE(edition_label, ?11),
                platform_label = ?12
             WHERE id = ?1",
            params![
                source_id,
                if effective_installed { 1 } else { 0 },
                discovered.install_dir,
                discovered.executable_path,
                discovered.launch_uri,
                discovered.install_uri,
                discovered.install_size_bytes,
                discovered.emulator_id,
                discovered.emulator_profile_id,
                discovered.launch_args,
                discovered.edition_label,
                next_platform,
            ],
        )
        .map_err(|e| e.to_string())?;

        if is_primary_or_sole_source(conn, &game_id, &source_id)? {
            let generation_rules = load_generation_rules(conn);
            let computed_gen = compute_game_generation(
                is_emulator,
                &discovered.platform_label,
                discovered.release_date.as_deref(),
                &generation_rules,
            );
            if platform_changed {
                conn.execute(
                    "UPDATE games SET generation_id = ?2 WHERE id = ?1 AND is_generation_manual_override = 0",
                    params![game_id, computed_gen],
                )
                .map_err(|e| e.to_string())?;
            } else if let Some(gen_id) = computed_gen {
                conn.execute(
                    "UPDATE games SET generation_id = ?2 WHERE id = ?1 AND generation_id IS NULL AND is_generation_manual_override = 0",
                    params![game_id, gen_id],
                )
                .map_err(|e| e.to_string())?;
            }
        }
        return Ok(Some(game_id));
    }

    let clean_title = sanitize_title(&discovered.title);

    // 2. For multi-disc emulator ROMs, attach to existing game if found.
    let existing_multi_game_id = if discovered.launcher_type == "emulator"
        && discovered.multi_disc_group_key.is_some()
    {
        find_existing_multi_disc_game(conn, discovered, &clean_title)?
    } else {
        None
    };

    let is_new_game = existing_multi_game_id.is_none();
    let game_id = existing_multi_game_id.unwrap_or_else(|| Uuid::new_v4().to_string());

    if is_new_game {
        let sort_title = make_sort_title(&clean_title);
        let controller = if discovered.launcher_type == "emulator" {
            normalize_controller_support(discovered.controller_support.as_deref().or(Some("controller")))
        } else {
            normalize_controller_support(discovered.controller_support.as_deref())
        };
        let generation_rules = load_generation_rules(conn);
        let is_rom = discovered.launcher_type == "emulator";
        let gen_id = compute_game_generation(
            is_rom,
            &discovered.platform_label,
            discovered.release_date.as_deref(),
            &generation_rules,
        );
        conn.execute(
            "INSERT INTO games (
                id, title, sort_title, release_date, controller_support,
                completion_status, is_favorite, is_hidden, added_at,
                is_series_manual_override, last_played_at, generation_id, is_generation_manual_override
             ) VALUES (?1, ?2, ?3, ?4, ?5, 'unplayed', 0, 0, ?6, 0, NULL, ?7, 0)",
            params![
                game_id,
                clean_title,
                sort_title,
                discovered.release_date,
                controller,
                now_iso(),
                gen_id,
            ],
        )
        .map_err(|e| format!("Failed to insert discovered game: {}", e))?;
    }

    let effective_edition_label = if !is_new_game && discovered.edition_label.is_none() {
        discovered
            .rom_path
            .as_deref()
            .and_then(|rp| Path::new(rp).file_stem().and_then(|s| s.to_str()))
            .and_then(crate::launchers::emulators::extract_disc_label)
    } else {
        discovered.edition_label.clone()
    };

    let source_id = Uuid::new_v4().to_string();
    conn.execute(
        "INSERT INTO game_sources (
            id, game_id, launcher_type, external_app_id, edition_label, platform_label,
            emulator_id, emulator_profile_id, rom_path, install_dir, executable_path, launch_uri, install_uri,
            launch_args, is_installed, is_default, install_size_bytes
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
        params![
            source_id,
            game_id,
            discovered.launcher_type,
            discovered.external_app_id,
            effective_edition_label,
            discovered.platform_label,
            discovered.emulator_id,
            discovered.emulator_profile_id,
            discovered.rom_path,
            discovered.install_dir,
            discovered.executable_path,
            discovered.launch_uri,
            discovered.install_uri,
            discovered.launch_args,
            if effective_installed { 1 } else { 0 },
            if is_new_game { 1 } else { 0 },
            discovered.install_size_bytes,
        ],
    )
    .map_err(|e| format!("Failed to insert game source: {}", e))?;

    Ok(Some(game_id))
}

/// Fast O(N) transactional batch upsert for store/emulator sync.
/// Skips blacklisted items, updates exact `(launcher_type, external_app_id)` or `rom_path`
/// matches, merges multi-disc ROM sets sharing `multi_disc_group_key`, creates standalone
/// `games` rows for all other items, and returns `(upserted_count, newly_created_game_ids)`.
pub fn upsert_discovered_games_batch(
    conn: &Connection,
    discovered: &[DiscoveredGame],
    generation_rules: &[GenerationRule],
) -> Result<(i32, Vec<String>), String> {
    if discovered.is_empty() {
        return Ok((0, Vec::new()));
    }

    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to start batch upsert transaction: {}", e))?;

    let tx = conn;
    let result = (|| -> Result<(i32, Vec<String>), String> {

    // Load blacklist once into a HashSet
    let mut blacklist: std::collections::HashSet<(String, String)> =
        std::collections::HashSet::new();
    {
        let mut stmt = tx
            .prepare("SELECT source_type, identifier FROM blacklisted_items")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(|e| e.to_string())?;
        for row in rows {
            let (st, ident) = row.map_err(|e| e.to_string())?;
            blacklist.insert(normalize_blacklist_key(&st, &ident));
        }
    }

    let mut batch_multi_disc_games: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    let mut upserted_count = 0i32;
    let mut created_ids = Vec::new();
    let now = now_iso();

    for d in discovered {
        let blacklist_type = if d.launcher_type == "emulator" {
            "rom"
        } else {
            d.launcher_type.as_str()
        };
        let clean_ext_id = d
            .external_app_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let identifier = clean_ext_id
            .or(d.rom_path.as_deref())
            .unwrap_or(d.title.as_str());

        if blacklist.contains(&normalize_blacklist_key(blacklist_type, identifier)) {
            continue;
        }

        // 1. Check exact existing source match
        let existing_source_game: Option<(String, String, String)> = if let Some(ext_id) = clean_ext_id {
            if matches!(d.launcher_type.as_str(), "emulator" | "xbox") {
                let norm = normalize_external_app_id_for_lookup(&d.launcher_type, ext_id)
                    .unwrap_or_default();
                tx.query_row(
                    "SELECT id, game_id, platform_label FROM game_sources
                     WHERE launcher_type = ?1
                       AND LOWER(REPLACE(COALESCE(external_app_id, ''), '/', '\\')) = ?2
                     LIMIT 1",
                    params![d.launcher_type, norm],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()
                .map_err(|e| e.to_string())?
            } else {
                tx.query_row(
                    "SELECT id, game_id, platform_label FROM game_sources WHERE launcher_type = ?1 AND external_app_id = ?2 LIMIT 1",
                    params![d.launcher_type, ext_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()
                .map_err(|e| e.to_string())?
            }
        } else if let Some(rom) = &d.rom_path {
            tx.query_row(
                "SELECT id, game_id, platform_label FROM game_sources
                 WHERE launcher_type = 'emulator' AND LOWER(REPLACE(COALESCE(rom_path, ''), '/', '\\')) = LOWER(REPLACE(?1, '/', '\\'))
                 LIMIT 1",
                params![rom],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?
        } else {
            None
        };

        let effective_installed = d.is_installed || d.launcher_type == "emulator";

        if let Some((source_id, game_id, existing_platform)) = existing_source_game {
            if let Some(ref gk) = d.multi_disc_group_key {
                batch_multi_disc_games.insert(gk.clone(), game_id.clone());
            }
            let is_rom = d.launcher_type == "emulator";
            let platform_changed = is_rom && existing_platform != d.platform_label;
            let next_platform = if platform_changed {
                d.platform_label.as_str()
            } else {
                existing_platform.as_str()
            };
            tx.execute(
                "UPDATE game_sources SET
                    is_installed = ?2,
                    install_dir = COALESCE(?3, install_dir),
                    executable_path = COALESCE(?4, executable_path),
                    launch_uri = COALESCE(?5, launch_uri),
                    install_uri = COALESCE(?6, install_uri),
                    install_size_bytes = COALESCE(?7, install_size_bytes),
                    emulator_id = COALESCE(?8, emulator_id),
                    emulator_profile_id = COALESCE(?9, emulator_profile_id),
                    launch_args = COALESCE(?10, launch_args),
                    edition_label = COALESCE(edition_label, ?11),
                    platform_label = ?12
                 WHERE id = ?1",
                params![
                    source_id,
                    if effective_installed { 1 } else { 0 },
                    d.install_dir,
                    d.executable_path,
                    d.launch_uri,
                    d.install_uri,
                    d.install_size_bytes,
                    d.emulator_id,
                    d.emulator_profile_id,
                    d.launch_args,
                    d.edition_label,
                    next_platform,
                ],
            )
            .map_err(|e| e.to_string())?;

            if is_primary_or_sole_source(&tx, &game_id, &source_id)? {
                // Recompute generation_id when an emulator ROM's platform changed (including NULL when unrecognized),
                // or backfill when missing.
                let computed_gen = compute_game_generation(
                    is_rom,
                    &d.platform_label,
                    d.release_date.as_deref(),
                    generation_rules,
                );
                if platform_changed {
                    tx.execute(
                        "UPDATE games SET generation_id = ?2 WHERE id = ?1 AND is_generation_manual_override = 0",
                        params![game_id, computed_gen],
                    )
                    .map_err(|e| e.to_string())?;
                } else if let Some(gen_id) = computed_gen {
                    tx.execute(
                        "UPDATE games SET generation_id = ?2 WHERE id = ?1 AND generation_id IS NULL AND is_generation_manual_override = 0",
                        params![game_id, gen_id],
                    )
                    .map_err(|e| e.to_string())?;
                }
            }

            upserted_count += 1;
            continue;
        }

        let clean_title = sanitize_title(&d.title);

        // 2. For multi-disc emulator ROMs, reuse batch or existing DB game_id.
        let existing_multi_game_id = if d.launcher_type == "emulator" {
            if let Some(ref gk) = d.multi_disc_group_key {
                if let Some(gid) = batch_multi_disc_games.get(gk) {
                    Some(gid.clone())
                } else {
                    let found = find_existing_multi_disc_game(&tx, d, &clean_title)?;
                    if let Some(ref gid) = found {
                        batch_multi_disc_games.insert(gk.clone(), gid.clone());
                    }
                    found
                }
            } else {
                None
            }
        } else {
            None
        };

        let is_new_game = existing_multi_game_id.is_none();
        let game_id = existing_multi_game_id.unwrap_or_else(|| Uuid::new_v4().to_string());

        if is_new_game {
            let sort_title = make_sort_title(&clean_title);
            let is_rom = d.launcher_type == "emulator";
            let controller = if is_rom {
                normalize_controller_support(d.controller_support.as_deref().or(Some("controller")))
            } else {
                normalize_controller_support(d.controller_support.as_deref())
            };
            let gen_id = compute_game_generation(
                is_rom,
                &d.platform_label,
                d.release_date.as_deref(),
                generation_rules,
            );
            tx.execute(
                "INSERT INTO games (
                    id, title, sort_title, release_date, controller_support,
                    completion_status, is_favorite, is_hidden, added_at,
                    is_series_manual_override, last_played_at, generation_id, is_generation_manual_override
                 ) VALUES (?1, ?2, ?3, ?4, ?5, 'unplayed', 0, 0, ?6, 0, NULL, ?7, 0)",
                params![
                    game_id,
                    clean_title,
                    sort_title,
                    d.release_date,
                    controller,
                    now,
                    gen_id,
                ],
            )
            .map_err(|e| format!("Failed to insert discovered game: {}", e))?;

            if let Some(ref gk) = d.multi_disc_group_key {
                batch_multi_disc_games.insert(gk.clone(), game_id.clone());
            }
            created_ids.push(game_id.clone());
        }

        let effective_edition_label = if !is_new_game && d.edition_label.is_none() {
            d.rom_path
                .as_deref()
                .and_then(|rp| Path::new(rp).file_stem().and_then(|s| s.to_str()))
                .and_then(crate::launchers::emulators::extract_disc_label)
        } else {
            d.edition_label.clone()
        };

        let source_id = Uuid::new_v4().to_string();
        tx.execute(
            "INSERT INTO game_sources (
                id, game_id, launcher_type, external_app_id, edition_label, platform_label,
                emulator_id, emulator_profile_id, rom_path, install_dir, executable_path, launch_uri, install_uri,
                launch_args, is_installed, is_default, install_size_bytes
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
            params![
                source_id,
                game_id,
                d.launcher_type,
                d.external_app_id,
                effective_edition_label,
                d.platform_label,
                d.emulator_id,
                d.emulator_profile_id,
                d.rom_path,
                d.install_dir,
                d.executable_path,
                d.launch_uri,
                d.install_uri,
                d.launch_args,
                if effective_installed { 1 } else { 0 },
                if is_new_game { 1 } else { 0 },
                d.install_size_bytes,
            ],
        )
        .map_err(|e| format!("Failed to insert game source: {}", e))?;

        upserted_count += 1;
    }

    Ok((upserted_count, created_ids))
    })();

    match result {
        Ok(val) => {
            conn.execute_batch("COMMIT")
                .map_err(|e| format!("Failed to commit batch upsert transaction: {}", e))?;
            Ok(val)
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

/// Records the current UTC timestamp as `last_played_at` for a launched game
/// and automatically transitions `completion_status` from `'unplayed'` to `'playing'`.
pub fn record_game_launched(conn: &Connection, game_id: &str) -> Result<(), String> {
    conn.execute(
        "UPDATE games
         SET last_played_at = ?2,
             completion_status = CASE WHEN completion_status = 'unplayed' THEN 'playing' ELSE completion_status END
         WHERE id = ?1",
        params![game_id, now_iso()],
    )
    .map_err(|e| format!("Failed to record game launch: {}", e))?;
    Ok(())
}

/// Returns up to `limit` most recently played games (ordered by `last_played_at DESC`) with `sources` attached.
pub fn list_recently_played_games(conn: &Connection, limit: usize) -> Result<Vec<Game>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, series_id, series_position, title, sort_title, description,
                    release_date, developer, publisher, controller_support,
                    completion_status, is_favorite, is_hidden,
                    poster_path, hero_path, logo_path, metadata_json,
                    added_at, is_series_manual_override,
                    last_played_at, generation_id, is_generation_manual_override, icon_path,
                    franchise, is_franchise_locked, extra_generation_ids, edition_tag
             FROM games
             WHERE last_played_at IS NOT NULL AND is_hidden = 0
             ORDER BY last_played_at DESC
             LIMIT ?1",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![limit as i64], map_game_row)
        .map_err(|e| e.to_string())?;
    let mut games = Vec::new();
    for r in rows {
        games.push(r.map_err(|e| e.to_string())?);
    }
    for g in &mut games {
        g.sources = Some(list_sources_for_game(conn, &g.id)?);
    }
    Ok(games)
}

/// Recomputes `generation_id` for every game where `is_generation_manual_override = 0`.
/// Returns the number of games whose `generation_id` changed.
pub fn recompute_all_generations(
    conn: &Connection,
    rules: &[GenerationRule],
) -> Result<usize, String> {
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to start generation recompute transaction: {}", e))?;

    let result = (|| -> Result<usize, String> {
        let games = list_games(conn, true)?;
        let all_sources = list_all_sources(conn)?;
        let mut sources_by_game: HashMap<String, Vec<GameSource>> = HashMap::new();
        for s in all_sources {
            sources_by_game.entry(s.game_id.clone()).or_default().push(s);
        }

        let mut updated = 0usize;
        for g in &games {
            if g.is_generation_manual_override {
                continue;
            }
            let primary_source = sources_by_game
                .get(&g.id)
                .and_then(|list| list.iter().find(|s| s.is_default).or_else(|| list.first()));
            let (is_rom, platform_label) = match primary_source {
                Some(s) => (s.launcher_type == "emulator", s.platform_label.as_str()),
                None => (false, "PC"),
            };
            let computed = compute_game_generation(
                is_rom,
                platform_label,
                g.release_date.as_deref(),
                rules,
            );
            if computed != g.generation_id {
                updated += conn
                    .execute(
                        "UPDATE games SET generation_id = ?2 WHERE id = ?1 AND is_generation_manual_override = 0",
                        params![g.id, computed],
                    )
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok(updated)
    })();

    match result {
        Ok(count) => {
            conn.execute_batch("COMMIT")
                .map_err(|e| format!("Failed to commit generation recompute transaction: {}", e))?;
            Ok(count)
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

/// Reconciles `is_installed` state for a store after a scan:
/// any previously installed source for `launcher_type` whose `external_app_id`
/// (or `rom_path` for emulators) was not seen in the current installed scan is marked `is_installed = 0`
/// and its stale local path/size columns are cleared atomically.
pub fn reconcile_store_installed_state(
    conn: &Connection,
    launcher_type: &str,
    seen_installed_ids: &[String],
) -> Result<usize, String> {
    let is_emu = launcher_type == "emulator";
    let is_xbox = launcher_type == "xbox";
    let norm_key = |p: &str| p.trim().replace('/', "\\").to_ascii_lowercase();

    let seen_set: HashSet<String> = seen_installed_ids
        .iter()
        .map(|s| {
            if is_emu || is_xbox {
                norm_key(s)
            } else {
                s.clone()
            }
        })
        .collect();

    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin reconcile_store_installed_state transaction: {e}"))?;

    let result = (|| -> Result<usize, String> {
        let to_unmark: Vec<String> = {
            let mut stmt = conn
                .prepare(
                    "SELECT id, external_app_id, rom_path
                     FROM game_sources
                     WHERE launcher_type = ?1 AND is_installed = 1",
                )
                .map_err(|e| e.to_string())?;

            let rows = stmt
                .query_map(params![launcher_type], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, Option<String>>(2)?,
                    ))
                })
                .map_err(|e| e.to_string())?;

            let mut ids = Vec::new();
            for row in rows {
                let (source_id, ext_id, rom_path) = row.map_err(|e| e.to_string())?;
                let key = if is_emu {
                    rom_path.as_deref().map(norm_key)
                } else if is_xbox {
                    ext_id.as_deref().map(norm_key)
                } else {
                    ext_id
                };
                if let Some(k) = key {
                    if !seen_set.contains(&k) {
                        ids.push(source_id);
                    }
                }
            }
            ids
        };

        let mut unmarked = 0usize;
        for source_id in to_unmark {
            unmarked += conn
                .execute(
                    "UPDATE game_sources
                     SET is_installed = 0,
                         install_dir = NULL,
                         executable_path = NULL,
                         install_size_bytes = NULL
                     WHERE id = ?1",
                    params![source_id],
                )
                .map_err(|e| e.to_string())?;
        }
        Ok(unmarked)
    })();

    match result {
        Ok(count) => {
            conn.execute_batch("COMMIT")
                .map_err(|e| format!("Failed to commit reconcile_store_installed_state transaction: {e}"))?;
            Ok(count)
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

// ---------------------------------------------------------------------------
// Game Sources CRUD
// ---------------------------------------------------------------------------

fn natural_cmp_str(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut ai, mut bi) = (a.chars().peekable(), b.chars().peekable());
    while let (Some(&ac), Some(&bc)) = (ai.peek(), bi.peek()) {
        if ac.is_ascii_digit() && bc.is_ascii_digit() {
            let mut an = String::new();
            while let Some(&c) = ai.peek() {
                if c.is_ascii_digit() {
                    an.push(c);
                    ai.next();
                } else {
                    break;
                }
            }
            let mut bn = String::new();
            while let Some(&c) = bi.peek() {
                if c.is_ascii_digit() {
                    bn.push(c);
                    bi.next();
                } else {
                    break;
                }
            }
            let a_trim = an.trim_start_matches('0');
            let b_trim = bn.trim_start_matches('0');
            match a_trim
                .len()
                .cmp(&b_trim.len())
                .then_with(|| a_trim.cmp(b_trim))
                .then_with(|| an.len().cmp(&bn.len()))
            {
                std::cmp::Ordering::Equal => continue,
                ord => return ord,
            }
        }
        let al = ac.to_ascii_lowercase();
        let bl = bc.to_ascii_lowercase();
        match al.cmp(&bl) {
            std::cmp::Ordering::Equal => {
                ai.next();
                bi.next();
            }
            ord => return ord,
        }
    }
    ai.peek().is_some().cmp(&bi.peek().is_some())
}

fn sort_game_sources(sources: &mut [GameSource]) {
    sources.sort_by(|a, b| {
        (!a.is_default)
            .cmp(&(!b.is_default))
            .then_with(|| (!a.is_installed).cmp(&(!b.is_installed)))
            .then_with(|| {
                let ka = a
                    .edition_label
                    .as_deref()
                    .or(a.rom_path.as_deref())
                    .unwrap_or(&a.id);
                let kb = b
                    .edition_label
                    .as_deref()
                    .or(b.rom_path.as_deref())
                    .unwrap_or(&b.id);
                natural_cmp_str(ka, kb)
            })
    });
}

pub fn list_all_sources(conn: &Connection) -> Result<Vec<GameSource>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, game_id, launcher_type, external_app_id, edition_label, platform_label,
                    emulator_id, rom_path, install_dir, executable_path, launch_uri, install_uri,
                    launch_args, is_installed, is_default, install_size_bytes, skip_launcher_override,
                    emulator_profile_id
             FROM game_sources",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], map_source_row)
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    sort_game_sources(&mut out);
    Ok(out)
}

pub fn list_sources_for_game(conn: &Connection, game_id: &str) -> Result<Vec<GameSource>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, game_id, launcher_type, external_app_id, edition_label, platform_label,
                    emulator_id, rom_path, install_dir, executable_path, launch_uri, install_uri,
                    launch_args, is_installed, is_default, install_size_bytes, skip_launcher_override,
                    emulator_profile_id
             FROM game_sources WHERE game_id = ?1",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![game_id], map_source_row)
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    sort_game_sources(&mut out);
    Ok(out)
}

pub fn get_game_source(conn: &Connection, source_id: &str) -> Result<Option<GameSource>, String> {
    conn.query_row(
        "SELECT id, game_id, launcher_type, external_app_id, edition_label, platform_label,
                emulator_id, rom_path, install_dir, executable_path, launch_uri, install_uri,
                launch_args, is_installed, is_default, install_size_bytes, skip_launcher_override,
                emulator_profile_id
         FROM game_sources WHERE id = ?1",
        params![source_id],
        map_source_row,
    )
    .optional()
    .map_err(|e| e.to_string())
}

fn map_source_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<GameSource> {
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

pub fn set_default_game_source(conn: &Connection, game_id: &str, source_id: &str) -> Result<(), String> {
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin set_default_game_source transaction: {}", e))?;
    let result = (|| -> Result<(), String> {
        let exists: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM game_sources WHERE id = ?1 AND game_id = ?2",
                params![source_id, game_id],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        if exists == 0 {
            return Err("Game source not found for the specified game".to_string());
        }
        conn.execute(
            "UPDATE game_sources SET is_default = 0 WHERE game_id = ?1",
            params![game_id],
        )
        .map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE game_sources SET is_default = 1 WHERE id = ?1 AND game_id = ?2",
            params![source_id, game_id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })();
    match result {
        Ok(()) => {
            conn.execute_batch("COMMIT").map_err(|e| e.to_string())?;
            Ok(())
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

pub fn unlink_game_source(conn: &Connection, source_id: &str) -> Result<(), String> {
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin unlink_game_source transaction: {}", e))?;
    let result = (|| -> Result<(), String> {
        let row: Option<(String, i32)> = conn
            .query_row(
                "SELECT game_id, is_default FROM game_sources WHERE id = ?1",
                params![source_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        let Some((game_id, was_default)) = row else {
            return Err("Game source not found".to_string());
        };
        let total: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM game_sources WHERE game_id = ?1",
                params![game_id],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        if total <= 1 {
            return Err("Cannot unlink the only source of a game".to_string());
        }
        conn.execute("DELETE FROM game_sources WHERE id = ?1", params![source_id])
            .map_err(|e| e.to_string())?;
        if was_default != 0 {
            if let Some(next_id) = conn
                .query_row(
                    "SELECT id FROM game_sources WHERE game_id = ?1 ORDER BY is_installed DESC, id ASC LIMIT 1",
                    params![game_id],
                    |r| r.get::<_, String>(0),
                )
                .optional()
                .map_err(|e| e.to_string())?
            {
                conn.execute(
                    "UPDATE game_sources SET is_default = 1 WHERE id = ?1",
                    params![next_id],
                )
                .map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    })();
    match result {
        Ok(()) => {
            conn.execute_batch("COMMIT").map_err(|e| e.to_string())?;
            Ok(())
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

pub fn update_game_source(conn: &Connection, source: &GameSource) -> Result<(), String> {
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin update_game_source transaction: {}", e))?;
    let result = (|| -> Result<(), String> {
        let exists: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM game_sources WHERE id = ?1 AND game_id = ?2)",
                params![source.id, source.game_id],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        if !exists {
            return Err("Game source not found".to_string());
        }
        if source.is_default {
            conn.execute(
                "UPDATE game_sources SET is_default = 0 WHERE game_id = ?1 AND id != ?2",
                params![source.game_id, source.id],
            )
            .map_err(|e| e.to_string())?;
        }
        let skip_override: Option<i32> = source.skip_launcher_override.map(|v| if v { 1 } else { 0 });
        conn.execute(
            "UPDATE game_sources SET
                edition_label = ?2,
                platform_label = ?3,
                emulator_id = ?4,
                launch_uri = ?5,
                install_uri = ?6,
                launch_args = ?7,
                executable_path = ?8,
                is_default = ?9,
                skip_launcher_override = ?10,
                emulator_profile_id = ?11
             WHERE id = ?1",
            params![
                source.id,
                source.edition_label,
                source.platform_label,
                source.emulator_id,
                source.launch_uri,
                source.install_uri,
                source.launch_args,
                source.executable_path,
                if source.is_default { 1 } else { 0 },
                skip_override,
                source.emulator_profile_id,
            ],
        )
        .map_err(|e| e.to_string())?;
        if !source.is_default {
            let has_default: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM game_sources WHERE game_id = ?1 AND is_default = 1)",
                    params![source.game_id],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            if !has_default {
                let promoted = conn
                    .execute(
                        "UPDATE game_sources SET is_default = 1
                         WHERE id = (
                             SELECT id FROM game_sources
                             WHERE game_id = ?1 AND id != ?2
                             ORDER BY is_installed DESC, id ASC
                             LIMIT 1
                         )",
                        params![source.game_id, source.id],
                    )
                    .map_err(|e| e.to_string())?;
                if promoted == 0 {
                    conn.execute(
                        "UPDATE game_sources SET is_default = 1 WHERE id = ?1",
                        params![source.id],
                    )
                    .map_err(|e| e.to_string())?;
                }
            }
        }
        Ok(())
    })();
    match result {
        Ok(()) => {
            conn.execute_batch("COMMIT").map_err(|e| e.to_string())?;
            Ok(())
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

/// Applies a partial update to a `game_sources` row inside `BEGIN IMMEDIATE` (CONF-09).
/// Only fields explicitly present on `patch` are modified. When `platform_label` changes,
/// recomputes `games.generation_id` if the game does not have `is_generation_manual_override = 1`.
pub fn patch_game_source(
    conn: &Connection,
    source_id: &str,
    patch: &crate::models::GameSourcePatch,
) -> Result<GameSource, String> {
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin patch_game_source transaction: {e}"))?;

    let result = (|| -> Result<GameSource, String> {
        let mut src = get_game_source(conn, source_id)?
            .ok_or_else(|| format!("Game source not found: {source_id}"))?;

        let prev_platform = src.platform_label.clone();

        if let Some(ref val) = patch.edition_label {
            src.edition_label = val.clone();
        }
        if let Some(ref val) = patch.platform_label {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                src.platform_label = trimmed.to_string();
            }
        }
        if let Some(ref val) = patch.emulator_id {
            src.emulator_id = val.clone();
        }
        if let Some(ref val) = patch.emulator_profile_id {
            src.emulator_profile_id = val.clone();
        }
        if let Some(ref val) = patch.skip_launcher_override {
            src.skip_launcher_override = *val;
        }
        if let Some(val) = patch.is_default {
            src.is_default = val;
        }
        if let Some(ref val) = patch.launch_args {
            src.launch_args = val.clone();
        }
        if let Some(ref val) = patch.executable_path {
            src.executable_path = val.clone();
        }

        if src.is_default {
            conn.execute(
                "UPDATE game_sources SET is_default = 0 WHERE game_id = ?1 AND id != ?2",
                params![src.game_id, src.id],
            )
            .map_err(|e| e.to_string())?;
        }

        let skip_override: Option<i32> = src.skip_launcher_override.map(|v| if v { 1 } else { 0 });
        conn.execute(
            "UPDATE game_sources SET
                edition_label = ?2,
                platform_label = ?3,
                emulator_id = ?4,
                emulator_profile_id = ?5,
                skip_launcher_override = ?6,
                is_default = ?7,
                launch_args = ?8,
                executable_path = ?9
             WHERE id = ?1",
            params![
                src.id,
                src.edition_label,
                src.platform_label,
                src.emulator_id,
                src.emulator_profile_id,
                skip_override,
                if src.is_default { 1 } else { 0 },
                src.launch_args,
                src.executable_path,
            ],
        )
        .map_err(|e| e.to_string())?;

        if !src.is_default {
            let has_default: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM game_sources WHERE game_id = ?1 AND is_default = 1)",
                    params![src.game_id],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            if !has_default {
                let promoted = conn
                    .execute(
                        "UPDATE game_sources SET is_default = 1
                         WHERE id = (
                             SELECT id FROM game_sources
                             WHERE game_id = ?1 AND id != ?2
                             ORDER BY is_installed DESC, id ASC
                             LIMIT 1
                         )",
                        params![src.game_id, src.id],
                    )
                    .map_err(|e| e.to_string())?;
                if promoted == 0 {
                    conn.execute(
                        "UPDATE game_sources SET is_default = 1 WHERE id = ?1",
                        params![src.id],
                    )
                    .map_err(|e| e.to_string())?;
                    src.is_default = true;
                }
            }
        }

        if src.platform_label != prev_platform
            && is_primary_or_sole_source(conn, &src.game_id, &src.id)?
        {
            let game_meta: Option<(i32, Option<String>)> = conn
                .query_row(
                    "SELECT is_generation_manual_override, release_date FROM games WHERE id = ?1",
                    params![src.game_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            if let Some((is_manual, release_date)) = game_meta {
                if is_manual == 0 {
                    let rules = load_generation_rules(conn);
                    let is_rom = src.launcher_type == "emulator";
                    let gen_id = compute_game_generation(
                        is_rom,
                        &src.platform_label,
                        release_date.as_deref(),
                        &rules,
                    );
                    conn.execute(
                        "UPDATE games SET generation_id = ?2 WHERE id = ?1 AND is_generation_manual_override = 0",
                        params![src.game_id, gen_id],
                    )
                    .map_err(|e| e.to_string())?;
                }
            }
        }

        Ok(src)
    })();

    match result {
        Ok(src) => {
            conn.execute_batch("COMMIT").map_err(|e| e.to_string())?;
            Ok(src)
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

/// Merges one or more secondary games into a primary game inside an atomic transaction.
/// Sources from secondary games are reassigned to `primary_game_id` with preserved/resolved labels,
/// manual categories are copied, and secondary `games` rows are deleted.
pub fn merge_games(
    conn: &Connection,
    primary_game_id: &str,
    secondary_game_ids: &[String],
    source_labels: Option<&HashMap<String, String>>,
) -> Result<(), String> {
    let clean_label = |raw: Option<&String>| -> Option<String> {
        raw.map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(String::from)
    };

    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin merge transaction: {}", e))?;

    let result = (|| -> Result<(), String> {
        let primary_title: String = conn
            .query_row(
                "SELECT title FROM games WHERE id = ?1",
                params![primary_game_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "Primary game not found".to_string())?;

        let mut seen: HashSet<&str> = HashSet::new();
        seen.insert(primary_game_id);
        let mut valid_secondaries: Vec<(String, String)> = Vec::new();
        for sec_id in secondary_game_ids {
            if !seen.insert(sec_id.as_str()) {
                continue;
            }
            let sec_title: Option<String> = conn
                .query_row(
                    "SELECT title FROM games WHERE id = ?1",
                    params![sec_id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            if let Some(title) = sec_title {
                valid_secondaries.push((sec_id.clone(), title));
            }
        }
        if valid_secondaries.is_empty() {
            return Ok(());
        }

        let primary_sources: Vec<(String, Option<String>)> = {
            let mut stmt = conn
                .prepare("SELECT id, edition_label FROM game_sources WHERE game_id = ?1")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![primary_game_id], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
                })
                .map_err(|e| e.to_string())?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?
        };

        for (src_id, existing_label) in primary_sources {
            let explicit = source_labels
                .and_then(|m| clean_label(m.get(&src_id)))
                .or_else(|| source_labels.and_then(|m| clean_label(m.get(primary_game_id))));
            let new_label = if let Some(lbl) = explicit {
                Some(lbl)
            } else if clean_label(existing_label.as_ref()).is_none() {
                Some(primary_title.clone())
            } else {
                None
            };
            if let Some(lbl) = new_label {
                conn.execute(
                    "UPDATE game_sources SET edition_label = ?1 WHERE id = ?2",
                    params![lbl, src_id],
                )
                .map_err(|e| e.to_string())?;
            }
        }

        for (sec_id, sec_title) in valid_secondaries {
            let sec_sources: Vec<(String, Option<String>)> = {
                let mut stmt = conn
                    .prepare("SELECT id, edition_label FROM game_sources WHERE game_id = ?1")
                    .map_err(|e| e.to_string())?;
                let rows = stmt
                    .query_map(params![sec_id], |r| {
                        Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
                    })
                    .map_err(|e| e.to_string())?;
                rows.collect::<Result<Vec<_>, _>>()
                    .map_err(|e| e.to_string())?
            };

            for (src_id, existing_label) in sec_sources {
                let label = source_labels
                    .and_then(|m| clean_label(m.get(&src_id)))
                    .or_else(|| source_labels.and_then(|m| clean_label(m.get(&sec_id))))
                    .or_else(|| clean_label(existing_label.as_ref()))
                    .unwrap_or_else(|| sec_title.clone());
                conn.execute(
                    "UPDATE game_sources SET game_id = ?1, is_default = 0, edition_label = ?2 WHERE id = ?3",
                    params![primary_game_id, label, src_id],
                )
                .map_err(|e| e.to_string())?;
            }

            let sec_cats: Vec<String> = {
                let mut stmt = conn
                    .prepare("SELECT category_id FROM category_items WHERE game_id = ?1")
                    .map_err(|e| e.to_string())?;
                let rows = stmt
                    .query_map(params![sec_id], |r| r.get::<_, String>(0))
                    .map_err(|e| e.to_string())?;
                rows.collect::<rusqlite::Result<Vec<_>>>()
                    .map_err(|e| e.to_string())?
            };
            for cid in sec_cats {
                let pos: i32 = conn
                    .query_row(
                        "SELECT COALESCE(MAX(position), -1) + 1 FROM category_items WHERE category_id = ?1",
                        params![cid],
                        |r| r.get(0),
                    )
                    .unwrap_or(0);
                conn.execute(
                    "INSERT OR IGNORE INTO category_items (category_id, game_id, position) VALUES (?1, ?2, ?3)",
                    params![cid, primary_game_id, pos],
                )
                .map_err(|e| e.to_string())?;
            }

            conn.execute("DELETE FROM games WHERE id = ?1", params![sec_id])
                .map_err(|e| e.to_string())?;
        }

        // Ensure primary game still has a default source before commit.
        let has_default: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM game_sources WHERE game_id = ?1 AND is_default = 1)",
                params![primary_game_id],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        if !has_default {
            conn.execute(
                "UPDATE game_sources SET is_default = 1
                 WHERE id = (
                     SELECT id FROM game_sources
                     WHERE game_id = ?1
                     ORDER BY is_installed DESC, id ASC
                     LIMIT 1
                 )",
                params![primary_game_id],
            )
            .map_err(|e| e.to_string())?;
        }

        Ok(())
    })();

    match result {
        Ok(()) => {
            conn.execute_batch("COMMIT")
                .map_err(|e| format!("Failed to commit merge transaction: {}", e))?;
            Ok(())
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

/// Splits a single source off its parent game into a new standalone game row.
/// Returns the newly created game ID.
pub fn split_game_source(conn: &Connection, source_id: &str) -> Result<String, String> {
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin split transaction: {}", e))?;

    let result = (|| -> Result<String, String> {
        let (parent_game_id, edition_label, launcher_type, platform_label): (
            String,
            Option<String>,
            String,
            String,
        ) = conn
            .query_row(
                "SELECT game_id, edition_label, launcher_type, platform_label FROM game_sources WHERE id = ?1",
                params![source_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "Game source not found".to_string())?;

        let source_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM game_sources WHERE game_id = ?1",
                params![parent_game_id],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        if source_count < 2 {
            return Err("Cannot split a game that has fewer than 2 sources".to_string());
        }

        let (parent_title, parent_controller, parent_gen, parent_release_date, parent_series_id, parent_franchise): (
            String,
            String,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
        ) = conn
            .query_row(
                "SELECT title, controller_support, generation_id, release_date, series_id, franchise FROM games WHERE id = ?1",
                params![parent_game_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "Parent game not found".to_string())?;

        let is_rom = launcher_type == "emulator";
        let rules = load_generation_rules(conn);
        let recomputed_gen = compute_game_generation(
            is_rom,
            &platform_label,
            parent_release_date.as_deref(),
            &rules,
        )
        .or(parent_gen);
        let controller_support = if is_rom {
            "controller".to_string()
        } else {
            normalize_controller_support(Some(&parent_controller))
        };

        let raw_title = edition_label
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .unwrap_or_else(|| parent_title.clone());
        let sanitized = sanitize_title(&raw_title);
        let new_title = if sanitized.is_empty() {
            parent_title
        } else {
            sanitized
        };
        let new_sort_title = make_sort_title(&new_title);
        let new_game_id = Uuid::new_v4().to_string();
        let now = now_iso();

        conn.execute(
            "INSERT INTO games (
                id, series_id, franchise, title, sort_title, controller_support, generation_id,
                added_at, completion_status, is_favorite, is_hidden
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'unplayed', 0, 0)",
            params![
                new_game_id,
                parent_series_id,
                parent_franchise,
                new_title,
                new_sort_title,
                controller_support,
                recomputed_gen,
                now,
            ],
        )
        .map_err(|e| format!("Failed to create split game row: {}", e))?;

        conn.execute(
            "UPDATE game_sources SET game_id = ?1, is_default = 1 WHERE id = ?2",
            params![new_game_id, source_id],
        )
        .map_err(|e| e.to_string())?;

        conn.execute(
            "UPDATE game_sources SET is_default = 1
             WHERE id = (
                 SELECT id FROM game_sources
                 WHERE game_id = ?1
                 ORDER BY is_default DESC, is_installed DESC, id ASC
                 LIMIT 1
             )",
            params![parent_game_id],
        )
        .map_err(|e| e.to_string())?;

        Ok(new_game_id)
    })();

    match result {
        Ok(new_game_id) => {
            conn.execute_batch("COMMIT")
                .map_err(|e| format!("Failed to commit split transaction: {}", e))?;
            Ok(new_game_id)
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

/// Updates installation state and local paths for a single `game_sources` row.
/// Returns `Ok(true)` if the row actually changed, `Ok(false)` if unchanged or not found.
pub fn update_source_install_state(
    conn: &Connection,
    source_id: &str,
    is_installed: bool,
    install_dir: Option<&str>,
    executable_path: Option<&str>,
    launch_args: Option<&str>,
) -> Result<bool, String> {
    let current: Option<(i32, Option<String>, Option<String>, Option<String>, Option<i64>)> = conn
        .query_row(
            "SELECT is_installed, install_dir, executable_path, launch_args, install_size_bytes
             FROM game_sources WHERE id = ?1",
            params![source_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;

    let Some((cur_installed_int, cur_dir, cur_exe, cur_args, cur_size)) = current else {
        return Ok(false);
    };
    let cur_installed = cur_installed_int != 0;

    if is_installed {
        let next_dir = install_dir
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or(cur_dir.as_deref());
        let next_exe = executable_path
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or(cur_exe.as_deref());
        let next_args = launch_args
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or(cur_args.as_deref());

        if cur_installed
            && next_dir == cur_dir.as_deref()
            && next_exe == cur_exe.as_deref()
            && next_args == cur_args.as_deref()
        {
            return Ok(false);
        }

        conn.execute(
            "UPDATE game_sources
             SET is_installed = 1, install_dir = ?2, executable_path = ?3, launch_args = ?4
             WHERE id = ?1",
            params![source_id, next_dir, next_exe, next_args],
        )
        .map_err(|e| e.to_string())?;
        Ok(true)
    } else {
        if !cur_installed && cur_dir.is_none() && cur_exe.is_none() && cur_size.is_none() {
            return Ok(false);
        }

        conn.execute(
            "UPDATE game_sources
             SET is_installed = 0, install_dir = NULL, executable_path = NULL, install_size_bytes = NULL
             WHERE id = ?1",
            params![source_id],
        )
        .map_err(|e| e.to_string())?;
        Ok(true)
    }
}

// ---------------------------------------------------------------------------
// Categories CRUD
// ---------------------------------------------------------------------------

pub fn list_categories(conn: &Connection) -> Result<Vec<Category>, String> {
    let mut stmt = conn
        .prepare("SELECT id, name, is_smart_filter, filter_rules_json, pin_to_home, poster_path FROM categories ORDER BY name ASC")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Category {
                id: r.get(0)?,
                name: r.get(1)?,
                is_smart_filter: r.get::<_, i32>(2)? != 0,
                filter_rules_json: r.get(3)?,
                pin_to_home: r.get::<_, i32>(4)? != 0,
                poster_path: r.get(5)?,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

pub fn list_all_category_items(conn: &Connection) -> Result<Vec<CategoryItem>, String> {
    let mut stmt = conn
        .prepare("SELECT category_id, game_id, position FROM category_items ORDER BY position ASC")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(CategoryItem {
                category_id: r.get(0)?,
                game_id: r.get(1)?,
                position: r.get(2)?,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

pub fn create_category(
    conn: &Connection,
    name: &str,
    is_smart_filter: bool,
    filter_rules_json: Option<&str>,
    pin_to_home: bool,
) -> Result<Category, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("Category name cannot be empty".to_string());
    }
    let id = Uuid::new_v4().to_string();
    conn.execute(
        "INSERT INTO categories (id, name, is_smart_filter, filter_rules_json, pin_to_home)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            id,
            trimmed,
            if is_smart_filter { 1 } else { 0 },
            filter_rules_json,
            if pin_to_home { 1 } else { 0 },
        ],
    )
    .map_err(|e| format!("Failed to create category: {}", e))?;
    Ok(Category {
        id,
        name: trimmed.to_string(),
        is_smart_filter,
        filter_rules_json: filter_rules_json.map(|s| s.to_string()),
        pin_to_home,
        poster_path: None,
    })
}

pub fn update_category(conn: &Connection, category: &Category) -> Result<(), String> {
    let trimmed = category.name.trim();
    if trimmed.is_empty() {
        return Err("Category name cannot be empty".to_string());
    }
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin update_category transaction: {e}"))?;
    let result = (|| -> Result<(), String> {
        let affected = conn
            .execute(
                "UPDATE categories SET name = ?2, is_smart_filter = ?3, filter_rules_json = ?4, pin_to_home = ?5, poster_path = ?6 WHERE id = ?1",
                params![
                    category.id,
                    trimmed,
                    if category.is_smart_filter { 1 } else { 0 },
                    category.filter_rules_json,
                    if category.pin_to_home { 1 } else { 0 },
                    category.poster_path,
                ],
            )
            .map_err(|e| e.to_string())?;
        if affected == 0 {
            return Err(format!("Category not found: {}", category.id));
        }
        if category.is_smart_filter {
            conn.execute(
                "DELETE FROM category_items WHERE category_id = ?1",
                params![category.id],
            )
            .map_err(|e| e.to_string())?;
        }
        Ok(())
    })();
    match result {
        Ok(()) => conn
            .execute_batch("COMMIT")
            .map_err(|e| format!("Failed to commit update_category transaction: {e}")),
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

/// Updates only `poster_path` for a category (CONF-13).
pub fn set_category_poster(
    conn: &Connection,
    category_id: &str,
    poster_path: Option<&str>,
) -> Result<(), String> {
    let affected = conn
        .execute(
            "UPDATE categories SET poster_path = ?2 WHERE id = ?1",
            params![category_id, poster_path],
        )
        .map_err(|e| format!("Failed to update category poster: {}", e))?;
    if affected == 0 {
        return Err(format!("Category not found: {}", category_id));
    }
    Ok(())
}

pub fn delete_category(conn: &Connection, category_id: &str) -> Result<(), String> {
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin delete_category transaction: {e}"))?;
    let result = (|| -> Result<(), String> {
        let affected = conn
            .execute("DELETE FROM categories WHERE id = ?1", params![category_id])
            .map_err(|e| e.to_string())?;
        if affected == 0 {
            return Err(format!("Category not found: {}", category_id));
        }
        if has_table(conn, "app_settings") {
            prune_sidebar_layout_categories(conn, |id| id != category_id)?;
        }
        Ok(())
    })();
    match result {
        Ok(()) => conn
            .execute_batch("COMMIT")
            .map_err(|e| format!("Failed to commit delete_category transaction: {e}")),
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

pub fn add_games_to_category(conn: &Connection, category_id: &str, game_ids: &[String]) -> Result<(), String> {
    if game_ids.is_empty() {
        return Ok(());
    }
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin add_games_to_category transaction: {e}"))?;
    let result = (|| -> Result<(), String> {
        let mut pos: i32 = conn
            .query_row(
                "SELECT COALESCE(MAX(position), -1) + 1 FROM category_items WHERE category_id = ?1",
                params![category_id],
                |r| r.get(0),
            )
            .unwrap_or(0);
        for gid in game_ids {
            let changed = conn
                .execute(
                    "INSERT OR IGNORE INTO category_items (category_id, game_id, position) VALUES (?1, ?2, ?3)",
                    params![category_id, gid, pos],
                )
                .map_err(|e| e.to_string())?;
            if changed == 1 {
                pos += 1;
            }
        }
        Ok(())
    })();
    match result {
        Ok(()) => conn
            .execute_batch("COMMIT")
            .map_err(|e| format!("Failed to commit add_games_to_category transaction: {e}")),
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

pub fn remove_game_from_category(conn: &Connection, category_id: &str, game_id: &str) -> Result<(), String> {
    conn.execute(
        "DELETE FROM category_items WHERE category_id = ?1 AND game_id = ?2",
        params![category_id, game_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn set_game_categories_inner(
    conn: &Connection,
    game_id: &str,
    category_ids: &[String],
) -> Result<(), String> {
    for cid in category_ids {
        let is_smart: Option<i32> = conn
            .query_row(
                "SELECT is_smart_filter FROM categories WHERE id = ?1",
                params![cid],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if is_smart == Some(1) {
            return Err(format!("Cannot manually assign games to smart filter category: {cid}"));
        }
    }
    conn.execute("DELETE FROM category_items WHERE game_id = ?1", params![game_id])
        .map_err(|e| e.to_string())?;
    for cid in category_ids {
        let pos: i32 = conn
            .query_row(
                "SELECT COALESCE(MAX(position), -1) + 1 FROM category_items WHERE category_id = ?1",
                params![cid],
                |r| r.get(0),
            )
            .unwrap_or(0);
        conn.execute(
            "INSERT OR IGNORE INTO category_items (category_id, game_id, position) VALUES (?1, ?2, ?3)",
            params![cid, game_id, pos],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn set_game_categories(conn: &Connection, game_id: &str, category_ids: &[String]) -> Result<(), String> {
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin set_game_categories transaction: {}", e))?;
    let result = set_game_categories_inner(conn, game_id, category_ids);
    match result {
        Ok(()) => {
            conn.execute_batch("COMMIT").map_err(|e| e.to_string())?;
            Ok(())
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

// ---------------------------------------------------------------------------
// Emulators CRUD
// ---------------------------------------------------------------------------

pub fn list_emulators(conn: &Connection) -> Result<Vec<Emulator>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, name, executable_path, working_dir, launch_args_template,
                    file_extensions_json, preset_id, auto_update_enabled, installed_version
             FROM emulators ORDER BY name ASC",
        )
        .map_err(|e| e.to_string())?;

    let rows = stmt
        .query_map([], |r| {
            Ok(Emulator {
                id: r.get(0)?,
                name: r.get(1)?,
                executable_path: r.get(2)?,
                working_dir: r.get(3)?,
                launch_args_template: r.get(4)?,
                file_extensions_json: r.get(5)?,
                preset_id: r.get(6)?,
                auto_update_enabled: r.get::<_, i32>(7)? != 0,
                installed_version: r.get(8)?,
                platforms: None,
            })
        })
        .map_err(|e| e.to_string())?;

    let mut emulators = Vec::new();
    for r in rows {
        let mut e = r.map_err(|e| e.to_string())?;
        e.platforms = Some(list_emulator_platforms(conn, &e.id)?);
        emulators.push(e);
    }
    Ok(emulators)
}

pub fn get_emulator(conn: &Connection, emulator_id: &str) -> Result<Option<Emulator>, String> {
    let mut emu = conn
        .query_row(
            "SELECT id, name, executable_path, working_dir, launch_args_template,
                    file_extensions_json, preset_id, auto_update_enabled, installed_version
             FROM emulators WHERE id = ?1",
            params![emulator_id],
            |r| {
                Ok(Emulator {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    executable_path: r.get(2)?,
                    working_dir: r.get(3)?,
                    launch_args_template: r.get(4)?,
                    file_extensions_json: r.get(5)?,
                    preset_id: r.get(6)?,
                    auto_update_enabled: r.get::<_, i32>(7)? != 0,
                    installed_version: r.get(8)?,
                    platforms: None,
                })
            },
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if let Some(ref mut e) = emu {
        e.platforms = Some(list_emulator_platforms(conn, &e.id)?);
    }
    Ok(emu)
}

pub fn list_emulator_platforms(conn: &Connection, emulator_id: &str) -> Result<Vec<EmulatorPlatform>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, emulator_id, platform_name, rom_folders_json, scan_subfolders,
                    group_multi_disc, exclude_patterns_json, profile_name,
                    launch_args_template, file_extensions_json
             FROM emulator_platforms WHERE emulator_id = ?1 ORDER BY platform_name ASC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![emulator_id], |r| {
            Ok(EmulatorPlatform {
                id: r.get(0)?,
                emulator_id: r.get(1)?,
                platform_name: r.get(2)?,
                rom_folders_json: r.get(3)?,
                scan_subfolders: r.get::<_, i32>(4)? != 0,
                group_multi_disc: r.get::<_, i32>(5)? != 0,
                exclude_patterns_json: r.get(6)?,
                profile_name: r.get(7)?,
                launch_args_template: r.get(8)?,
                file_extensions_json: r.get(9)?,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

pub fn save_emulator(conn: &Connection, emulator: &Emulator) -> Result<Emulator, String> {
    let emu_id = if emulator.id.is_empty() {
        Uuid::new_v4().to_string()
    } else {
        emulator.id.clone()
    };

    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin save_emulator transaction: {}", e))?;
    let result = (|| -> Result<(), String> {
        conn.execute(
            "INSERT INTO emulators (
                id, name, executable_path, working_dir, launch_args_template,
                file_extensions_json, preset_id, auto_update_enabled, installed_version
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                executable_path = excluded.executable_path,
                working_dir = excluded.working_dir,
                launch_args_template = excluded.launch_args_template,
                file_extensions_json = excluded.file_extensions_json,
                preset_id = excluded.preset_id,
                auto_update_enabled = excluded.auto_update_enabled,
                installed_version = excluded.installed_version",
            params![
                emu_id,
                emulator.name,
                emulator.executable_path,
                emulator.working_dir,
                emulator.launch_args_template,
                emulator.file_extensions_json,
                emulator.preset_id,
                if emulator.auto_update_enabled { 1 } else { 0 },
                emulator.installed_version,
            ],
        )
        .map_err(|e| format!("Failed to save emulator: {}", e))?;

        if let Some(platforms) = &emulator.platforms {
            let mut kept_profile_ids: HashSet<String> = HashSet::new();
            conn.execute(
                "DELETE FROM emulator_platforms WHERE emulator_id = ?1",
                params![emu_id],
            )
            .map_err(|e| e.to_string())?;
            for p in platforms {
                let mut pid = if p.id.trim().is_empty() {
                    Uuid::new_v4().to_string()
                } else {
                    p.id.trim().to_string()
                };
                let owned_by_other: bool = conn
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM emulator_platforms WHERE id = ?1 AND emulator_id != ?2)",
                        params![pid, emu_id],
                        |r| r.get(0),
                    )
                    .map_err(|e| e.to_string())?;
                if owned_by_other || kept_profile_ids.contains(&pid) {
                    pid = Uuid::new_v4().to_string();
                }
                kept_profile_ids.insert(pid.clone());
                conn.execute(
                    "INSERT INTO emulator_platforms (
                        id, emulator_id, platform_name, rom_folders_json, scan_subfolders,
                        group_multi_disc, exclude_patterns_json, profile_name,
                        launch_args_template, file_extensions_json
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    params![
                        pid,
                        emu_id,
                        p.platform_name,
                        p.rom_folders_json,
                        if p.scan_subfolders { 1 } else { 0 },
                        if p.group_multi_disc { 1 } else { 0 },
                        p.exclude_patterns_json,
                        p.profile_name,
                        p.launch_args_template,
                        p.file_extensions_json,
                    ],
                )
                .map_err(|e| e.to_string())?;
            }
            // DB-29: Clear stale emulator_profile_id references for removed platform profiles.
            let stale_ids: Vec<String> = {
                let mut stmt = conn
                    .prepare(
                        "SELECT DISTINCT emulator_profile_id FROM game_sources
                         WHERE emulator_id = ?1 AND emulator_profile_id IS NOT NULL",
                    )
                    .map_err(|e| e.to_string())?;
                let rows = stmt
                    .query_map(params![emu_id], |r| r.get::<_, String>(0))
                    .map_err(|e| e.to_string())?;
                rows.filter_map(|r| r.ok())
                    .filter(|id| !kept_profile_ids.contains(id))
                    .collect()
            };
            for stale_id in stale_ids {
                conn.execute(
                    "UPDATE game_sources SET emulator_profile_id = NULL
                     WHERE emulator_id = ?1 AND emulator_profile_id = ?2",
                    params![emu_id, stale_id],
                )
                .map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    })();
    match result {
        Ok(()) => {
            conn.execute_batch("COMMIT").map_err(|e| e.to_string())?;
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            return Err(err);
        }
    }

    get_emulator(conn, &emu_id)?.ok_or_else(|| "Saved emulator not found".to_string())
}

pub fn delete_emulator(conn: &Connection, emulator_id: &str) -> Result<(), String> {
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin delete_emulator transaction: {e}"))?;
    let result = (|| -> Result<(), String> {
        conn.execute(
            "UPDATE game_sources SET emulator_profile_id = NULL WHERE emulator_id = ?1",
            params![emulator_id],
        )
        .map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM emulators WHERE id = ?1", params![emulator_id])
            .map_err(|e| e.to_string())?;
        Ok(())
    })();
    match result {
        Ok(()) => conn
            .execute_batch("COMMIT")
            .map_err(|e| format!("Failed to commit delete_emulator transaction: {e}")),
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

// ---------------------------------------------------------------------------
// Blacklist (NEVER deletes files on disk!)
// ---------------------------------------------------------------------------

pub fn list_blacklisted_items(conn: &Connection) -> Result<Vec<BlacklistedItem>, String> {
    let mut stmt = conn
        .prepare("SELECT id, source_type, identifier, title, added_at FROM blacklisted_items ORDER BY added_at DESC")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(BlacklistedItem {
                id: r.get(0)?,
                source_type: r.get(1)?,
                identifier: r.get(2)?,
                title: r.get(3)?,
                added_at: r.get(4)?,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

pub fn add_blacklisted_item(
    conn: &Connection,
    source_type: &str,
    identifier: &str,
    title: &str,
) -> Result<BlacklistedItem, String> {
    let (norm_source, norm_ident) = normalize_blacklist_key(source_type, identifier);
    if norm_source.is_empty() || norm_ident.is_empty() {
        return Err("Blacklist source_type and identifier cannot be empty".to_string());
    }
    let id = Uuid::new_v4().to_string();
    let added_at = now_iso();
    let actual_id: String = conn
        .query_row(
            "INSERT INTO blacklisted_items (id, source_type, identifier, title, added_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(source_type, identifier) DO UPDATE SET
                 title = excluded.title,
                 added_at = excluded.added_at
             RETURNING id",
            params![id, norm_source, norm_ident, title, added_at],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    Ok(BlacklistedItem {
        id: actual_id,
        source_type: norm_source,
        identifier: norm_ident,
        title: title.to_string(),
        added_at,
    })
}

pub fn remove_blacklisted_item(conn: &Connection, id: &str) -> Result<(), String> {
    conn.execute("DELETE FROM blacklisted_items WHERE id = ?1", params![id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn is_blacklisted(conn: &Connection, source_type: &str, identifier: &str) -> Result<bool, String> {
    let (norm_source, norm_ident) = normalize_blacklist_key(source_type, identifier);
    let exists: Option<i32> = if norm_source == "rom" {
        conn.query_row(
            "SELECT 1 FROM blacklisted_items
             WHERE LOWER(source_type) = 'rom'
               AND LOWER(REPLACE(identifier, '/', '\\')) = ?1
             LIMIT 1",
            params![norm_ident],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
    } else if norm_source == "xbox" {
        conn.query_row(
            "SELECT 1 FROM blacklisted_items
             WHERE LOWER(source_type) = 'xbox'
               AND LOWER(identifier) = ?1
             LIMIT 1",
            params![norm_ident],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
    } else {
        conn.query_row(
            "SELECT 1 FROM blacklisted_items WHERE source_type = ?1 AND identifier = ?2 LIMIT 1",
            params![norm_source, norm_ident],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
    };
    Ok(exists.is_some())
}

pub fn clear_blacklist(conn: &Connection) -> Result<usize, String> {
    let deleted = conn
        .execute("DELETE FROM blacklisted_items", [])
        .map_err(|e| format!("Failed to clear blacklist: {}", e))?;
    Ok(deleted)
}

// ---------------------------------------------------------------------------
// App Settings & Sync State
// ---------------------------------------------------------------------------

pub fn count_games_per_launcher(conn: &Connection) -> Result<HashMap<String, i32>, String> {
    let mut stmt = conn
        .prepare("SELECT launcher_type, COUNT(DISTINCT game_id) FROM game_sources GROUP BY launcher_type")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i32>(1)?)))
        .map_err(|e| e.to_string())?;
    let mut map = HashMap::new();
    for r in rows {
        let (launcher, count) = r.map_err(|e| e.to_string())?;
        map.insert(launcher, count);
    }
    Ok(map)
}

/// Pure DB-only helper returning generation rules without querying OS Credential Manager (DB2-19).
pub fn load_generation_rules(conn: &Connection) -> Vec<GenerationRule> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'app_settings'",
            [],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();
    if let Some(json) = raw {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&json) {
            if let Some(gen_val) = val.get("generations") {
                if let Ok(rules) = serde_json::from_value::<Vec<GenerationRule>>(gen_val.clone()) {
                    if !rules.is_empty() {
                        return rules;
                    }
                }
            }
        }
    }
    crate::models::default_generations()
}

pub fn get_app_settings(conn: &Connection) -> Result<AppSettings, String> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'app_settings'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let mut settings: AppSettings = match raw {
        Some(json) => serde_json::from_str(&json).unwrap_or_else(|_| AppSettings::default()),
        None => AppSettings::default(),
    };

    for (k, v) in crate::models::default_source_metadata_routes() {
        settings.source_metadata_routes.entry(k).or_insert(v);
    }

    let counts = count_games_per_launcher(conn).unwrap_or_default();
    for store in ["steam", "epic", "gog", "ea", "xbox", "ubisoft", "emulator"] {
        let cfg = settings.stores.entry(store.to_string()).or_default();
        cfg.connected = crate::credentials::is_store_connected(store);
        cfg.last_game_count = *counts.get(store).unwrap_or(&0);
        if cfg.last_game_count == 0 && !cfg.connected {
            cfg.last_synced_at = None;
        }
    }

    Ok(settings)
}

pub fn save_app_settings(conn: &Connection, settings: &AppSettings) -> Result<(), String> {
    let json = serde_json::to_string(settings).map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
        params![json],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Atomically merges only the top-level keys present in `patch` into the stored `AppSettings` JSON (CONF-01).
/// - When `patch` contains `stores`, merges per-store `enabled` without overwriting backend-owned
///   `connected`, `last_synced_at`, or `last_game_count`.
/// - Never overwrites `custom_platform_banners` unless explicitly present in `patch`.
pub fn patch_app_settings(
    conn: &Connection,
    patch: &serde_json::Value,
) -> Result<AppSettings, String> {
    let patch_obj = patch
        .as_object()
        .ok_or_else(|| "Settings patch must be a JSON object".to_string())?;

    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin patch_app_settings transaction: {e}"))?;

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

        let base_obj = base_val
            .as_object_mut()
            .ok_or_else(|| "Stored app_settings is not a JSON object".to_string())?;

        for (k, v) in patch_obj {
            if k == "stores" {
                if let Some(patch_stores) = v.as_object() {
                    let base_stores_val = base_obj
                        .entry("stores".to_string())
                        .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
                    if let Some(base_stores) = base_stores_val.as_object_mut() {
                        for (store_key, store_patch_val) in patch_stores {
                            if let Some(store_patch_obj) = store_patch_val.as_object() {
                                if let Some(enabled_val) = store_patch_obj.get("enabled") {
                                    let entry = base_stores
                                        .entry(store_key.clone())
                                        .or_insert_with(|| {
                                            serde_json::json!({
                                                "enabled": false,
                                                "connected": false,
                                                "last_synced_at": null,
                                                "last_game_count": 0
                                            })
                                        });
                                    if let Some(entry_obj) = entry.as_object_mut() {
                                        entry_obj.insert("enabled".to_string(), enabled_val.clone());
                                    }
                                }
                            }
                        }
                    }
                }
            } else {
                base_obj.insert(k.clone(), v.clone());
            }
        }

        serde_json::from_value::<AppSettings>(base_val.clone())
            .map_err(|e| format!("Invalid app_settings patch: {e}"))?;

        let serialized = serde_json::to_string(&base_val)
            .map_err(|e| format!("Failed to serialize patched app_settings: {e}"))?;
        conn.execute(
            "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
            params![serialized],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })();

    match result {
        Ok(()) => {
            conn.execute_batch("COMMIT")
                .map_err(|e| format!("Failed to commit patch_app_settings transaction: {e}"))?;
            get_app_settings(conn)
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

pub fn get_sync_status(conn: &Connection) -> Result<SyncStatus, String> {
    let mut stmt = conn
        .prepare("SELECT store, status_json FROM sync_state")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(|e| e.to_string())?;

    let mut stores: HashMap<String, StoreSyncStatus> = HashMap::new();
    let mut is_syncing = false;
    let mut active_store = None;
    for r in rows {
        let (store, json) = r.map_err(|e| e.to_string())?;
        if let Ok(status) = serde_json::from_str::<StoreSyncStatus>(&json) {
            if status.is_running {
                is_syncing = true;
                active_store = Some(store.clone());
            }
            stores.insert(store, status);
        }
    }

    Ok(SyncStatus {
        is_syncing,
        active_store,
        stores,
    })
}

pub fn save_store_sync_status(conn: &Connection, status: &StoreSyncStatus) -> Result<(), String> {
    let json = serde_json::to_string(status).map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT OR REPLACE INTO sync_state (store, status_json) VALUES (?1, ?2)",
        params![status.store, json],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Resets any sync_state entries left in a running state after a crash or forced exit.
/// Returns the number of rows reset.
pub fn reset_stale_sync_states(conn: &Connection) -> Result<usize, String> {
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin reset_stale_sync_states transaction: {e}"))?;

    let result = (|| -> Result<usize, String> {
        let entries: Vec<(String, String)> = {
            let mut stmt = conn
                .prepare("SELECT store, status_json FROM sync_state")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                .map_err(|e| e.to_string())?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
                .map_err(|e| e.to_string())?
        };

        let mut reset_count = 0usize;
        for (store, json) in entries {
            if let Ok(mut status) = serde_json::from_str::<StoreSyncStatus>(&json) {
                let phase_is_active = matches!(
                    status.phase.as_str(),
                    "scanning_installed" | "syncing_owned" | "fetching_metadata" | "running" | "scanning" | "syncing" | "fetching" | "cancelling"
                );
                if status.is_running || phase_is_active {
                    status.is_running = false;
                    if phase_is_active {
                        status.phase = "idle".to_string();
                    }
                    let updated = serde_json::to_string(&status).map_err(|e| e.to_string())?;
                    conn.execute(
                        "INSERT OR REPLACE INTO sync_state (store, status_json) VALUES (?1, ?2)",
                        params![store, updated],
                    )
                    .map_err(|e| e.to_string())?;
                    reset_count += 1;
                }
            }
        }
        Ok(reset_count)
    })();

    match result {
        Ok(count) => {
            conn.execute_batch("COMMIT")
                .map_err(|e| format!("Failed to commit reset_stale_sync_states transaction: {e}"))?;
            Ok(count)
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

// ---------------------------------------------------------------------------
// Franchise -> Top-Level Collection Auto-Assignment
// ---------------------------------------------------------------------------

/// Assigns a game (and any other unlocked games sharing the same `franchise`)
/// to a top-level collection (`parent_series_id IS NULL`) matching `franchise_name`
/// (case-insensitive, trimmed).
/// - If no matching top-level collection exists and fewer than 2 games match
///   (`id = game_id OR lower(trim(COALESCE(franchise, ''))) = lower(trim(franchise_name))`),
///   NO collection is created and `Ok(None)` is returned.
/// - NEVER sets `is_series_manual_override = 1`, NEVER creates sub-collections,
///   and NEVER overwrites games that already have `is_series_manual_override = 1`.
/// Returns `Ok(Some(series_id))` if `game_id` now belongs to `series_id`,
/// otherwise `Ok(None)`.
pub fn assign_game_to_franchise_collection(
    conn: &Connection,
    game_id: &str,
    franchise_name: &str,
) -> Result<Option<String>, String> {
    let trimmed = franchise_name.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }

    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin franchise collection transaction: {}", e))?;

    let result = (|| -> Result<Option<String>, String> {
        let game_exists: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM games WHERE id = ?1)",
                params![game_id],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        if !game_exists {
            return Err(format!("Game not found: {game_id}"));
        }

        let clean_franchise = sanitize_title(trimmed);
        if clean_franchise.is_empty() {
            return Ok(None);
        }
        let suffixed = ensure_collection_suffix(&clean_franchise);
        let existing: Option<String> = conn
            .query_row(
                "SELECT id FROM series
                 WHERE (lower(trim(name)) = lower(trim(?1)) OR lower(trim(name)) = lower(trim(?2)))
                   AND parent_series_id IS NULL
                 LIMIT 1",
                params![clean_franchise, suffixed],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;

        // Count matching games using both raw and sanitized franchise names.
        let all_franchise_games: Vec<(String, Option<String>, Option<String>, i32)> = {
            let mut stmt = conn
                .prepare(
                    "SELECT id, franchise, series_id, is_series_manual_override
                     FROM games
                     WHERE (id = ?1 OR (franchise IS NOT NULL AND trim(franchise) != ''))
                       AND is_series_manual_override = 0",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![game_id], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                })
                .map_err(|e| e.to_string())?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
                .map_err(|e| e.to_string())?
        };
        let target_lower = clean_franchise.to_lowercase();
        let matching_ids: Vec<(String, Option<String>, i32)> = all_franchise_games
            .into_iter()
            .filter(|(id, fr, _, _)| {
                id == game_id
                    || fr
                        .as_deref()
                        .map(|s| sanitize_title(s).to_lowercase() == target_lower)
                        .unwrap_or(false)
            })
            .map(|(id, _, sid, manual)| (id, sid, manual))
            .collect();

        let series_id = match existing {
            Some(id) => id,
            None if matching_ids.len() >= 2 => {
                create_series(conn, &suffixed, None, None, None, false)?.id
            }
            None => return Ok(None),
        };

        // Collect all descendant sub-collection IDs under series_id so we never flatten them.
        let descendants: std::collections::HashSet<String> = {
            let mut stmt = conn
                .prepare(
                    "WITH RECURSIVE d(id) AS (
                         SELECT id FROM series WHERE id = ?1
                         UNION
                         SELECT s.id FROM series s JOIN d ON s.parent_series_id = d.id
                     )
                     SELECT id FROM d",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![series_id], |r| r.get::<_, String>(0))
                .map_err(|e| e.to_string())?;
            rows.collect::<rusqlite::Result<std::collections::HashSet<_>>>()
                .map_err(|e| e.to_string())?
        };

        let mut next_pos: i32 = conn
            .query_row(
                "SELECT COALESCE(MAX(series_position), -1) + 1 FROM games WHERE series_id = ?1",
                params![series_id],
                |r| r.get(0),
            )
            .unwrap_or(0);

        for (mid, cur_sid, is_manual) in matching_ids {
            if is_manual != 0 {
                continue;
            }
            // Only assign the target game or peers that are unassigned (never rip games out of sub-collections).
            let already_in_family = cur_sid
                .as_deref()
                .is_some_and(|sid| descendants.contains(sid));
            if already_in_family {
                continue;
            }
            if mid != game_id && cur_sid.is_some() {
                continue;
            }
            conn.execute(
                "UPDATE games SET series_id = ?2, series_position = ?3 WHERE id = ?1 AND is_series_manual_override = 0",
                params![mid, series_id, next_pos],
            )
            .map_err(|e| format!("Failed to assign game(s) to franchise collection: {}", e))?;
            next_pos += 1;
        }

        let current_series_id: Option<String> = conn
            .query_row(
                "SELECT series_id FROM games WHERE id = ?1",
                params![game_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?
            .flatten();

        if current_series_id.as_deref() == Some(series_id.as_str()) {
            Ok(Some(series_id))
        } else {
            Ok(None)
        }
    })();

    match result {
        Ok(val) => {
            conn.execute_batch("COMMIT")
                .map_err(|e| format!("Failed to commit franchise collection transaction: {}", e))?;
            Ok(val)
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

// ---------------------------------------------------------------------------
// Backup & Restore (SQLite file copy)
// ---------------------------------------------------------------------------

fn paths_refer_to_same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    if let (Ok(ca), Ok(cb)) = (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        return ca == cb;
    }
    if let (Some(ap), Some(af), Some(bp), Some(bf)) =
        (a.parent(), a.file_name(), b.parent(), b.file_name())
    {
        if af == bf {
            if let (Ok(cap), Ok(cbp)) = (std::fs::canonicalize(ap), std::fs::canonicalize(bp)) {
                return cap == cbp;
            }
        }
    }
    false
}

fn append_path_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut os = OsString::from(path.as_os_str());
    os.push(suffix);
    PathBuf::from(os)
}

fn atomic_replace_with_bak(tmp_path: &Path, dest_path: &Path, context: &str) -> Result<(), String> {
    let parent = dest_path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = dest_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "arcus.db".to_string());

    let bak_path = if dest_path.exists() {
        let b = parent.join(format!(".{file_name}.{}.bak", Uuid::new_v4()));
        std::fs::rename(dest_path, &b).map_err(|e| {
            let _ = std::fs::remove_file(tmp_path);
            format!("Failed to stage existing {context}: {e}")
        })?;
        Some(b)
    } else {
        None
    };

    if let Err(e) = std::fs::rename(tmp_path, dest_path) {
        let _ = std::fs::remove_file(tmp_path);
        if let Some(ref b) = bak_path {
            let _ = std::fs::rename(b, dest_path);
        }
        return Err(format!("Failed to finalize {context}: {e}"));
    }
    if let Some(b) = bak_path {
        let _ = std::fs::remove_file(b);
    }
    Ok(())
}

pub fn backup_database(src_path: &Path, dest_path: &Path) -> Result<u64, String> {
    if !src_path.exists() {
        return Err(format!("Database file not found: {}", src_path.display()));
    }
    if paths_refer_to_same_file(src_path, dest_path) {
        return Err("Backup destination cannot be the same file as the live database".to_string());
    }
    let parent = dest_path.parent().unwrap_or_else(|| Path::new("."));
    if !parent.as_os_str().is_empty() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    let file_name = dest_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "backup.db".to_string());
    let tmp_path = parent.join(format!(".{file_name}.{}.tmp", Uuid::new_v4()));
    if tmp_path.exists() {
        let _ = std::fs::remove_file(&tmp_path);
    }

    let conn = Connection::open(src_path)
        .map_err(|e| format!("Failed to open database for backup: {e}"))?;
    let _ = conn.busy_timeout(std::time::Duration::from_secs(5));
    let tmp_str = tmp_path.to_string_lossy().to_string();
    if let Err(e) = conn.execute("VACUUM INTO ?1", params![tmp_str]) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("VACUUM INTO backup failed: {e}"));
    }
    drop(conn);

    atomic_replace_with_bak(&tmp_path, dest_path, "backup")?;
    let meta = std::fs::metadata(dest_path)
        .map_err(|e| format!("Failed to stat backup file: {e}"))?;
    Ok(meta.len())
}

pub fn restore_database(src_path: &Path, dest_path: &Path) -> Result<u64, String> {
    if !src_path.exists() {
        return Err(format!("Backup file not found: {}", src_path.display()));
    }
    if paths_refer_to_same_file(src_path, dest_path) {
        return Err("Restore source cannot be the same file as the destination database".to_string());
    }
    let parent = dest_path.parent().unwrap_or_else(|| Path::new("."));
    if !parent.as_os_str().is_empty() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    // DB-30: Copy source backup (and any sibling -wal/-shm sidecars) to a writable temp copy
    // so WAL-mode backups located in read-only directories can be validated and restored cleanly.
    let copy_id = Uuid::new_v4();
    let src_copy_path = parent.join(format!(".restore-src-{copy_id}.db"));
    let src_wal = append_path_suffix(src_path, "-wal");
    let src_shm = append_path_suffix(src_path, "-shm");
    let copy_wal = append_path_suffix(&src_copy_path, "-wal");
    let copy_shm = append_path_suffix(&src_copy_path, "-shm");

    let cleanup_src_copy = || {
        let _ = std::fs::remove_file(&src_copy_path);
        let _ = std::fs::remove_file(&copy_wal);
        let _ = std::fs::remove_file(&copy_shm);
    };

    if let Err(e) = std::fs::copy(src_path, &src_copy_path) {
        cleanup_src_copy();
        return Err(format!("Failed to copy backup file for validation: {e}"));
    }
    if src_wal.exists() {
        if let Err(e) = std::fs::copy(&src_wal, &copy_wal) {
            cleanup_src_copy();
            return Err(format!("Failed to copy backup WAL sidecar for validation: {e}"));
        }
    }
    if src_shm.exists() {
        if let Err(e) = std::fs::copy(&src_shm, &copy_shm) {
            cleanup_src_copy();
            return Err(format!("Failed to copy backup SHM sidecar for validation: {e}"));
        }
    }

    let file_name = dest_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "arcus.db".to_string());
    let tmp_path = parent.join(format!(".{file_name}.{}.tmp", Uuid::new_v4()));
    if tmp_path.exists() {
        let _ = std::fs::remove_file(&tmp_path);
    }

    let stage_res = (|| -> Result<(), String> {
        let src_conn = Connection::open(&src_copy_path)
            .map_err(|e| format!("Backup file is not a valid SQLite database: {e}"))?;
        let _ = src_conn.busy_timeout(std::time::Duration::from_secs(5));

        let check: String = src_conn
            .query_row("PRAGMA quick_check", [], |r| r.get(0))
            .map_err(|e| format!("Backup integrity check failed: {e}"))?;
        if check.trim().to_ascii_lowercase() != "ok" {
            return Err(format!("Backup database failed integrity check: {check}"));
        }

        let has_games_table: i64 = src_conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'games'",
                [],
                |r| r.get(0),
            )
            .map_err(|e| format!("Failed to inspect backup schema: {e}"))?;
        if has_games_table == 0 {
            return Err("Backup database is missing required 'games' table".to_string());
        }

        let tmp_str = tmp_path.to_string_lossy().to_string();
        src_conn
            .execute("VACUUM INTO ?1", params![tmp_str])
            .map_err(|e| format!("Failed to stage restore snapshot: {e}"))?;
        Ok(())
    })();

    cleanup_src_copy();
    if let Err(e) = stage_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e);
    }

    // CORE-05(b): Hold the same per-DB init mutex used by `open_db()` across the swap and clear
    // `initialized_db_paths()` both before and after replacing the file so a concurrent `open_db()`
    // can never skip `init_schema()` on an older restored backup.
    let init_lock = canonical_db_key(dest_path).map(|k| db_init_mutex(&k));
    let _init_guard = match init_lock.as_ref() {
        Some(lock) => Some(
            lock.lock()
                .map_err(|_| "Database initialization lock poisoned".to_string())?,
        ),
        None => None,
    };
    clear_initialized_db_path(dest_path);

    // DB-03: Atomically move aside stale -wal/-shm sidecars alongside the DB swap so stale WAL
    // frames can never be replayed onto the restored database, and rollback sidecars on failure.
    let wal_path = append_path_suffix(dest_path, "-wal");
    let shm_path = append_path_suffix(dest_path, "-shm");
    let wal_bak = append_path_suffix(dest_path, "-wal.restore.bak");
    let shm_bak = append_path_suffix(dest_path, "-shm.restore.bak");
    let _ = std::fs::remove_file(&wal_bak);
    let _ = std::fs::remove_file(&shm_bak);

    let moved_wal = wal_path.exists() && std::fs::rename(&wal_path, &wal_bak).is_ok();
    let moved_shm = shm_path.exists() && std::fs::rename(&shm_path, &shm_bak).is_ok();

    if let Err(e) = atomic_replace_with_bak(&tmp_path, dest_path, "restore") {
        if moved_wal {
            let _ = std::fs::rename(&wal_bak, &wal_path);
        }
        if moved_shm {
            let _ = std::fs::rename(&shm_bak, &shm_path);
        }
        clear_initialized_db_path(dest_path);
        return Err(e);
    }

    let _ = std::fs::remove_file(&wal_bak);
    let _ = std::fs::remove_file(&shm_bak);
    let _ = std::fs::remove_file(&wal_path);
    let _ = std::fs::remove_file(&shm_path);
    clear_initialized_db_path(dest_path);
    drop(_init_guard);

    let meta = std::fs::metadata(dest_path)
        .map_err(|e| format!("Failed to stat restored database: {e}"))?;
    Ok(meta.len())
}

fn is_uri_scheme(value: &str) -> bool {
    let lower = value.trim().to_ascii_lowercase();
    if lower.starts_with("shell:")
        || lower.starts_with("steam://")
        || lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("com.epicgames.launcher://")
        || lower.starts_with("uplay://")
        || lower.starts_with("goggalaxy://")
    {
        return true;
    }
    if let Some((scheme, _rest)) = lower.split_once("://") {
        let mut chars = scheme.chars();
        if let Some(first) = chars.next() {
            return first.is_ascii_alphabetic()
                && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
        }
    }
    false
}

fn strip_surrounding_quotes(value: &str) -> &str {
    let s = value.trim();
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        s[1..s.len() - 1].trim()
    } else {
        s
    }
}

/// Returns `game_sources` rows that reference a concrete local filesystem path
/// (`rom_path` or `executable_path`, excluding URI schemes) that no longer exists on disk.
pub fn list_missing_file_sources(conn: &Connection) -> Result<Vec<MissingFileEntry>, String> {
    if !has_table(conn, "game_sources") || !has_table(conn, "games") {
        return Ok(Vec::new());
    }
    let mut stmt = conn
        .prepare(
            "SELECT gs.id, gs.game_id, g.title, gs.launcher_type, gs.platform_label, gs.rom_path, gs.executable_path, gs.install_dir
             FROM game_sources gs
             INNER JOIN games g ON g.id = gs.game_id
             WHERE gs.is_installed = 1 OR gs.launcher_type = 'emulator'
             ORDER BY g.sort_title COLLATE NOCASE ASC, gs.platform_label ASC",
        )
        .map_err(|e| format!("Failed to query game_sources for missing files: {e}"))?;

    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<String>>(7)?,
            ))
        })
        .map_err(|e| e.to_string())?;

    let mut missing = Vec::new();
    for item in rows {
        let (
            source_id,
            game_id,
            game_title,
            source_type,
            platform,
            rom_path,
            executable_path,
            install_dir,
        ) = item.map_err(|e| e.to_string())?;
        let candidate = rom_path
            .as_deref()
            .map(strip_surrounding_quotes)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                executable_path
                    .as_deref()
                    .map(strip_surrounding_quotes)
                    .filter(|s| !s.is_empty())
            });
        if let Some(path_str) = candidate {
            if is_uri_scheme(path_str) {
                continue;
            }
            let raw_path = Path::new(path_str);
            let resolved = if raw_path.is_relative() {
                if let Some(dir) = install_dir
                    .as_deref()
                    .map(strip_surrounding_quotes)
                    .filter(|s| !s.is_empty())
                {
                    Path::new(dir).join(raw_path)
                } else {
                    raw_path.to_path_buf()
                }
            } else {
                raw_path.to_path_buf()
            };
            if !resolved.exists() {
                missing.push(MissingFileEntry {
                    source_id,
                    game_id,
                    game_title,
                    source_type,
                    platform,
                    executable_path: path_str.to_string(),
                });
            }
        }
    }
    Ok(missing)
}

fn is_auto_backup_filename(name: &str) -> bool {
    // Exact format: `arcus-auto-YYYY-MM-DD.db` (24 ASCII chars)
    if name.len() != 24 {
        return false;
    }
    let Some(date_part) = name
        .strip_prefix("arcus-auto-")
        .and_then(|s| s.strip_suffix(".db"))
    else {
        return false;
    };
    if date_part.len() != 10 {
        return false;
    }
    let bytes = date_part.as_bytes();
    if bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    crate::models::parse_date_to_ymd(date_part).is_some()
}

/// Lists auto-backup files in `backup_dir`, sorted newest-first by filename.
pub fn list_auto_backups(backup_dir: &Path) -> Result<Vec<AutoBackupEntry>, String> {
    if !backup_dir.exists() {
        return Ok(Vec::new());
    }
    let mut entries = Vec::new();
    let rd = std::fs::read_dir(backup_dir)
        .map_err(|e| format!("Failed to read backup directory: {e}"))?;
    for entry_res in rd {
        let entry = entry_res.map_err(|e| format!("Failed to read backup directory entry: {e}"))?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let file_name = match path.file_name().and_then(|n| n.to_str()) {
            Some(n) if is_auto_backup_filename(n) => n.to_string(),
            _ => continue,
        };
        let meta = match entry.metadata() {
            Ok(m) => m,
            Err(_) => continue,
        };
        let created_at = meta
            .modified()
            .ok()
            .map(|t| chrono::DateTime::<Utc>::from(t).to_rfc3339())
            .unwrap_or_else(now_iso);
        entries.push(AutoBackupEntry {
            file_name,
            path: path.to_string_lossy().to_string(),
            size_bytes: meta.len(),
            created_at,
        });
    }
    entries.sort_by(|a, b| b.file_name.cmp(&a.file_name));
    Ok(entries)
}

fn auto_backup_mutex() -> &'static std::sync::Mutex<()> {
    static GUARD: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    GUARD.get_or_init(|| std::sync::Mutex::new(()))
}

/// Creates a daily SQLite backup `arcus-auto-YYYY-MM-DD.db` in `backup_dir`
/// using `VACUUM INTO` (via a temp file for atomic replacement) and prunes oldest
/// `arcus-auto-YYYY-MM-DD.db` files so at most `keep` remain (never pruning today's `dest_path`).
/// Returns `Ok(None)` when `force == false` and today's backup already exists.
pub fn run_daily_auto_backup(
    db_path: &Path,
    backup_dir: &Path,
    keep: usize,
    force: bool,
) -> Result<Option<AutoBackupEntry>, String> {
    let _guard = auto_backup_mutex()
        .lock()
        .map_err(|_| "Auto-backup lock poisoned".to_string())?;
    if keep == 0 {
        return Ok(None);
    }
    if !db_path.exists() {
        return Err(format!("Database file not found: {}", db_path.display()));
    }
    std::fs::create_dir_all(backup_dir)
        .map_err(|e| format!("Failed to create backup directory: {e}"))?;

    let today = Utc::now().format("%Y-%m-%d").to_string();
    let file_name = format!("arcus-auto-{today}.db");
    let dest_path = backup_dir.join(&file_name);

    if !force && dest_path.exists() {
        return Ok(None);
    }

    let tmp_path = backup_dir.join(format!(".{file_name}.{}.tmp", Uuid::new_v4()));
    if tmp_path.exists() {
        let _ = std::fs::remove_file(&tmp_path);
    }

    let conn = Connection::open(db_path)
        .map_err(|e| format!("Failed to open database for auto backup: {e}"))?;
    let _ = conn.busy_timeout(std::time::Duration::from_secs(5));
    let tmp_str = tmp_path.to_string_lossy().to_string();
    if let Err(e) = conn.execute("VACUUM INTO ?1", params![tmp_str]) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("VACUUM INTO failed for auto backup: {e}"));
    }
    drop(conn);

    atomic_replace_with_bak(&tmp_path, &dest_path, "auto backup")?;

    // Prune oldest backups so at most `keep` remain, always excluding `dest_path`.
    let existing = list_auto_backups(backup_dir)?; // newest-first
    let mut kept = 1usize; // count `dest_path` itself
    for item in existing {
        let item_path = Path::new(&item.path);
        if paths_refer_to_same_file(item_path, &dest_path) {
            continue;
        }
        if kept < keep {
            kept += 1;
        } else {
            let _ = std::fs::remove_file(item_path);
        }
    }

    let meta = std::fs::metadata(&dest_path)
        .map_err(|e| format!("Failed to stat auto backup: {e}"))?;
    let created_at = meta
        .modified()
        .ok()
        .map(|t| chrono::DateTime::<Utc>::from(t).to_rfc3339())
        .unwrap_or_else(now_iso);

    Ok(Some(AutoBackupEntry {
        file_name,
        path: dest_path.to_string_lossy().to_string(),
        size_bytes: meta.len(),
        created_at,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_fts_and_crud_roundtrip() {
        let conn = open_in_memory().unwrap();

        let series = create_series(&conn, "Final Fantasy", None, None, None, false).unwrap();
        let sub = create_series(
            &conn,
            "Spin-offs & Subtitled Titles",
            Some(&series.id),
            None,
            None,
            false,
        )
        .unwrap();

        let g1 = create_manual_game(
            &conn,
            &CreateManualGameRequest {
                title: "Final Fantasy VII".into(),
                executable_path: "/games/ff7.exe".into(),
                launch_args: None,
                working_dir: None,
                platform_label: Some("PC".into()),
                series_id: Some(series.id.clone()),
                launcher_type: None,
                external_app_id: None,
            },
        )
        .unwrap();

        // FTS5 search
        let hits = search_games_fts(&conn, "Fantasy").unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, g1.id);

        // Unmerge sub-series promotes to top-level
        unmerge_sub_series(&conn, &sub.id).unwrap();
        let all_series = list_series(&conn).unwrap();
        let promoted = all_series.iter().find(|s| s.id == sub.id).unwrap();
        assert!(promoted.parent_series_id.is_none());
        assert!(promoted.is_manual_override);

        // Manual override blocks automatic franchise collection assignment
        move_game_to_series(&conn, &g1.id, Some(&sub.id), Some(0), true).unwrap();
        let assigned = assign_game_to_franchise_collection(&conn, &g1.id, "Wrong Series").unwrap();
        assert!(assigned.is_none());
        let refreshed = get_game(&conn, &g1.id).unwrap().unwrap();
        assert_eq!(refreshed.series_id.as_deref(), Some(sub.id.as_str()));

        // Blacklist prevents future upsert
        add_blacklisted_item(&conn, "steam", "12345", "Blocked Game").unwrap();
        let blocked = DiscoveredGame {
            title: "Blocked Game".into(),
            launcher_type: "steam".into(),
            external_app_id: Some("12345".into()),
            edition_label: None,
            platform_label: "PC".into(),
            emulator_id: None,
            emulator_profile_id: None,
            multi_disc_group_key: None,
            rom_path: None,
            install_dir: None,
            executable_path: None,
            launch_uri: Some("steam://rungameid/12345".into()),
            install_uri: None,
            launch_args: None,
            is_installed: false,
            install_size_bytes: None,
            release_date: None,
            controller_support: Some("full".into()),
        };
        assert_eq!(upsert_discovered_game(&conn, &blocked).unwrap(), None);
    }

    #[test]
    fn bulk_update_and_controller_normalization_and_standalone_json() {
        let conn = open_in_memory().unwrap();
        let series = create_series(&conn, "Test Series", None, None, None, true).unwrap();
        let cat1 = create_category(&conn, "Favorites", false, None, false).unwrap();
        let cat2 = create_category(&conn, "Co-op", false, None, false).unwrap();

        let g1 = create_manual_game(
            &conn,
            &CreateManualGameRequest {
                title: "Game One".into(),
                executable_path: "/g1.exe".into(),
                launch_args: None,
                working_dir: None,
                platform_label: Some("PC".into()),
                series_id: Some(series.id.clone()),
                launcher_type: None,
                external_app_id: None,
            },
        )
        .unwrap();
        let mut g1_edit = g1.clone();
        g1_edit.poster_path = Some("/poster1.webp".into());
        update_game(&conn, &g1_edit).unwrap();

        let g2 = create_manual_game(
            &conn,
            &CreateManualGameRequest {
                title: "Game Two".into(),
                executable_path: "/g2.exe".into(),
                launch_args: None,
                working_dir: None,
                platform_label: Some("PC".into()),
                series_id: Some(series.id.clone()),
                launcher_type: None,
                external_app_id: None,
            },
        )
        .unwrap();

        // Parse JSON with explicit `series_id: null` -> Some(None) -> move to Standalone
        let req_json = serde_json::json!({
            "game_ids": [g1.id, g2.id],
            "series_id": null,
            "developer": "Studio X",
            "publisher": "Pub Y",
            "controller_support": "partial",
            "completion_status": "completed",
            "category_ids_set": [cat1.id],
            "category_ids_add": [cat2.id],
        });
        let req: BulkUpdateGamesRequest = serde_json::from_value(req_json).unwrap();
        assert_eq!(req.series_id, Some(None));
        bulk_update_games(&conn, &req).unwrap();

        let updated1 = get_game(&conn, &g1.id).unwrap().unwrap();
        assert_eq!(updated1.title, "Game One"); // title never touched
        assert_eq!(updated1.poster_path.as_deref(), Some("/poster1.webp")); // artwork never touched
        assert!(updated1.series_id.is_none()); // moved to Standalone
        assert!(updated1.is_series_manual_override);
        assert_eq!(updated1.developer.as_deref(), Some("Studio X"));
        assert_eq!(updated1.publisher.as_deref(), Some("Pub Y"));
        assert_eq!(updated1.controller_support, "controller"); // partial -> controller
        assert_eq!(updated1.completion_status, "completed");

        let cats = list_all_category_items(&conn).unwrap();
        let g1_cats: Vec<_> = cats.iter().filter(|c| c.game_id == g1.id).collect();
        assert_eq!(g1_cats.len(), 2);

        // Omitted series_id leaves series_id untouched
        let req2: BulkUpdateGamesRequest = serde_json::from_value(serde_json::json!({
            "game_ids": [g2.id],
            "controller_support": "unknown_value"
        }))
        .unwrap();
        assert_eq!(req2.series_id, None);
        bulk_update_games(&conn, &req2).unwrap();
        let updated2 = get_game(&conn, &g2.id).unwrap().unwrap();
        assert_eq!(updated2.controller_support, "km_only");
    }

    #[test]
    fn opens_v010_db_with_legacy_columns_and_normalizes() {
        let conn = Connection::open_in_memory().unwrap();
        configure_connection(&conn).unwrap();
        conn.execute_batch(
            "CREATE TABLE games (
                id TEXT PRIMARY KEY,
                series_id TEXT NULL,
                series_position INTEGER NOT NULL DEFAULT 0,
                title TEXT NOT NULL,
                sort_title TEXT NOT NULL,
                description TEXT NULL,
                release_date TEXT NULL,
                developer TEXT NULL,
                publisher TEXT NULL,
                controller_support TEXT NOT NULL DEFAULT 'full',
                completion_status TEXT NOT NULL DEFAULT 'unplayed',
                is_favorite INTEGER NOT NULL DEFAULT 0,
                is_hidden INTEGER NOT NULL DEFAULT 0,
                total_playtime_sec INTEGER NOT NULL DEFAULT 0,
                last_played_at TEXT NULL,
                poster_path TEXT NULL,
                hero_path TEXT NULL,
                logo_path TEXT NULL,
                metadata_json TEXT NULL,
                added_at TEXT NOT NULL,
                is_series_manual_override INTEGER NOT NULL DEFAULT 0
            );
            INSERT INTO games (id, title, sort_title, controller_support, total_playtime_sec, added_at)
            VALUES ('legacy1', 'Legacy Game', 'Legacy Game', 'partial', 9999, '2026-01-01T00:00:00Z');",
        )
        .unwrap();
        init_schema(&conn).unwrap();

        let g = get_game(&conn, "legacy1").unwrap().unwrap();
        assert_eq!(g.title, "Legacy Game");
        assert_eq!(g.controller_support, "controller");
    }

    #[test]
    fn reconciles_uninstalled_store_games() {
        let conn = open_in_memory().unwrap();
        let d1 = DiscoveredGame {
            title: "Installed Game".into(),
            launcher_type: "steam".into(),
            external_app_id: Some("100".into()),
            edition_label: None,
            platform_label: "PC".into(),
            emulator_id: None,
            emulator_profile_id: None,
            multi_disc_group_key: None,
            rom_path: None,
            install_dir: Some("C:/Games/100".into()),
            executable_path: None,
            launch_uri: Some("steam://rungameid/100".into()),
            install_uri: None,
            launch_args: None,
            is_installed: true,
            install_size_bytes: None,
            release_date: None,
            controller_support: Some("full".into()),
        };
        let d2 = DiscoveredGame {
            title: "Uninstalled Later".into(),
            external_app_id: Some("200".into()),
            ..d1.clone()
        };
        upsert_discovered_game(&conn, &d1).unwrap();
        upsert_discovered_game(&conn, &d2).unwrap();

        let unmarked = reconcile_store_installed_state(&conn, "steam", &["100".to_string()]).unwrap();
        assert_eq!(unmarked, 1);

        let all = list_all_sources(&conn).unwrap();
        let s100 = all.iter().find(|s| s.external_app_id.as_deref() == Some("100")).unwrap();
        let s200 = all.iter().find(|s| s.external_app_id.as_deref() == Some("200")).unwrap();
        assert!(s100.is_installed);
        assert!(!s200.is_installed);
    }

    #[test]
    fn resets_polluted_v010_store_state() {
        for s in ["steam", "epic", "gog", "ea", "xbox", "ubisoft"] {
            crate::credentials::clear_store_credentials(s);
        }

        let conn = Connection::open_in_memory().unwrap();
        configure_connection(&conn).unwrap();
        conn.execute_batch(
            "CREATE TABLE app_settings (key TEXT PRIMARY KEY, value_json TEXT NOT NULL);
             CREATE TABLE sync_state (store TEXT PRIMARY KEY, status_json TEXT NOT NULL);
             CREATE TABLE game_sources (
                id TEXT PRIMARY KEY,
                game_id TEXT NOT NULL,
                launcher_type TEXT NOT NULL,
                external_app_id TEXT NULL,
                rom_path TEXT NULL
             );",
        )
        .unwrap();

        let polluted = serde_json::json!({
            "stores": {
                "steam": { "enabled": true, "connected": true, "last_synced_at": "2026-01-01T00:00:00Z", "last_game_count": 412 },
                "gog": { "enabled": true, "connected": true, "last_synced_at": "2026-01-01T00:00:00Z", "last_game_count": 88 },
                "epic": { "enabled": false, "connected": true, "last_synced_at": "2026-01-01T00:00:00Z", "last_game_count": 55 }
            }
        });
        conn.execute(
            "INSERT INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
            params![polluted.to_string()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO sync_state (store, status_json) VALUES ('steam', '{}')",
            [],
        )
        .unwrap();

        init_schema(&conn).unwrap();

        let settings = get_app_settings(&conn).unwrap();
        for s in ["steam", "epic", "gog", "ea", "xbox", "ubisoft"] {
            let cfg = settings.stores.get(s).expect("store entry present");
            assert!(!cfg.connected, "{s} should be disconnected");
            assert_eq!(cfg.last_game_count, 0, "{s} should have 0 games");
            assert!(cfg.last_synced_at.is_none(), "{s} should have no last_synced_at");
            assert!(!cfg.enabled, "{s} should be disabled with 0 games and no creds");
        }
        let sync_count: i32 = conn
            .query_row("SELECT COUNT(*) FROM sync_state", [], |r| r.get(0))
            .unwrap();
        assert_eq!(sync_count, 0);
    }

    #[test]
    fn v040_batch_upsert_dedup_and_blacklist_and_generations() {
        let conn = open_in_memory().unwrap();
        let rules = crate::models::default_generations();
        add_blacklisted_item(&conn, "gog", "blocked-gog-1", "Blocked GOG").unwrap();

        let items = vec![
            DiscoveredGame {
                title: "Fallout: New Vegas".into(),
                launcher_type: "steam".into(),
                external_app_id: Some("22380".into()),
                edition_label: None,
                platform_label: "PC".into(),
                emulator_id: None,
            emulator_profile_id: None,
            multi_disc_group_key: None,
                rom_path: None,
                install_dir: None,
                executable_path: None,
                launch_uri: Some("steam://rungameid/22380".into()),
                install_uri: None,
                launch_args: None,
                is_installed: true,
                install_size_bytes: None,
                release_date: Some("2010-10-19".into()),
                controller_support: Some("full".into()),
            },
            // Same game from GOG must remain a separate standalone game (no cross-store merge)
            DiscoveredGame {
                title: "Fallout: New Vegas".into(),
                launcher_type: "gog".into(),
                external_app_id: Some("1454587428".into()),
                edition_label: Some("Ultimate Edition".into()),
                platform_label: "PC".into(),
                emulator_id: None,
            emulator_profile_id: None,
            multi_disc_group_key: None,
                rom_path: None,
                install_dir: None,
                executable_path: None,
                launch_uri: Some("goggalaxy://openGameView/1454587428".into()),
                install_uri: None,
                launch_args: None,
                is_installed: false,
                install_size_bytes: None,
                release_date: None,
                controller_support: None,
            },
            // Blacklisted item must be skipped
            DiscoveredGame {
                title: "Blocked GOG".into(),
                launcher_type: "gog".into(),
                external_app_id: Some("blocked-gog-1".into()),
                edition_label: None,
                platform_label: "PC".into(),
                emulator_id: None,
            emulator_profile_id: None,
            multi_disc_group_key: None,
                rom_path: None,
                install_dir: None,
                executable_path: None,
                launch_uri: None,
                install_uri: None,
                launch_args: None,
                is_installed: false,
                install_size_bytes: None,
                release_date: None,
                controller_support: None,
            },
        ];

        let (upserted, created) = upsert_discovered_games_batch(&conn, &items, &rules).unwrap();
        assert_eq!(upserted, 2);
        assert_eq!(created.len(), 2);
        assert_ne!(created[0], created[1]);

        let games = list_games(&conn, true).unwrap();
        assert_eq!(games.len(), 2);

        let steam_game = get_game(&conn, &created[0]).unwrap().unwrap();
        assert_eq!(steam_game.generation_id.as_deref(), Some("gen-7")); // 2010-10-19 -> Gen 7
        assert_eq!(list_sources_for_game(&conn, &steam_game.id).unwrap().len(), 1);

        let gog_game = get_game(&conn, &created[1]).unwrap().unwrap();
        assert_eq!(list_sources_for_game(&conn, &gog_game.id).unwrap().len(), 1);

        // Clear blacklist
        assert_eq!(clear_blacklist(&conn).unwrap(), 1);
        assert!(!is_blacklisted(&conn, "gog", "blocked-gog-1").unwrap());
    }

    #[test]
    fn v040_reset_stale_sync_states_and_recently_played_and_recompute() {
        let conn = open_in_memory().unwrap();
        let rules = crate::models::default_generations();

        save_store_sync_status(
            &conn,
            &StoreSyncStatus {
                store: "gog".into(),
                phase: "fetching_metadata".into(),
                is_running: true,
                progress_current: 5,
                progress_total: 10,
                last_synced_at: None,
                game_count: 10,
                error_message: None,
                detail_message: Some("Working...".into()),
            },
        )
        .unwrap();
        save_store_sync_status(
            &conn,
            &StoreSyncStatus {
                store: "steam".into(),
                phase: "complete".into(),
                is_running: false,
                progress_current: 20,
                progress_total: 20,
                last_synced_at: Some("2026-12-01T00:00:00Z".into()),
                game_count: 20,
                error_message: None,
                detail_message: None,
            },
        )
        .unwrap();

        assert_eq!(reset_stale_sync_states(&conn).unwrap(), 1);
        let status = get_sync_status(&conn).unwrap();
        assert!(!status.is_syncing);
        assert_eq!(status.stores["gog"].phase, "idle");
        assert!(!status.stores["gog"].is_running);
        assert_eq!(status.stores["steam"].phase, "complete");

        let g1 = create_manual_game(
            &conn,
            &CreateManualGameRequest {
                title: "Recent Game 1".into(),
                executable_path: "/r1.exe".into(),
                launch_args: None,
                working_dir: None,
                platform_label: Some("PC".into()),
                series_id: None,
                launcher_type: None,
                external_app_id: None,
            },
        )
        .unwrap();
        let mut g1_edit = g1.clone();
        g1_edit.release_date = Some("2020-11-10".into());
        update_game(&conn, &g1_edit).unwrap();

        let g2 = create_manual_game(
            &conn,
            &CreateManualGameRequest {
                title: "Locked Game 2".into(),
                executable_path: "/r2.exe".into(),
                launch_args: None,
                working_dir: None,
                platform_label: Some("PC".into()),
                series_id: None,
                launcher_type: None,
                external_app_id: None,
            },
        )
        .unwrap();
        let mut g2_edit = g2.clone();
        g2_edit.release_date = Some("2020-11-10".into());
        g2_edit.generation_id = Some("gen-4".into());
        g2_edit.is_generation_manual_override = true;
        update_game(&conn, &g2_edit).unwrap();

        assert_eq!(recompute_all_generations(&conn, &rules).unwrap(), 1);
        assert_eq!(get_game(&conn, &g1.id).unwrap().unwrap().generation_id.as_deref(), Some("gen-9"));
        assert_eq!(get_game(&conn, &g2.id).unwrap().unwrap().generation_id.as_deref(), Some("gen-4"));

        record_game_launched(&conn, &g1.id).unwrap();
        // Verify update_game with stale None last_played_at preserves recorded timestamp
        let mut stale = get_game(&conn, &g1.id).unwrap().unwrap();
        assert!(stale.last_played_at.is_some());
        stale.last_played_at = None;
        stale.developer = Some("Dev".into());
        update_game(&conn, &stale).unwrap();
        assert!(get_game(&conn, &g1.id).unwrap().unwrap().last_played_at.is_some());

        let recent = list_recently_played_games(&conn, 5).unwrap();
        assert_eq!(recent.len(), 1);
        assert_eq!(recent[0].id, g1.id);
    }

    #[test]
    fn v040_cleanup_removes_xbox360_backward_compat_once() {
        let conn = Connection::open_in_memory().unwrap();
        configure_connection(&conn).unwrap();
        conn.execute_batch(
            "CREATE TABLE app_settings (key TEXT PRIMARY KEY, value_json TEXT NOT NULL);
             CREATE TABLE games (
                id TEXT PRIMARY KEY,
                series_id TEXT NULL,
                series_position INTEGER NOT NULL DEFAULT 0,
                title TEXT NOT NULL,
                sort_title TEXT NOT NULL,
                description TEXT NULL,
                release_date TEXT NULL,
                developer TEXT NULL,
                publisher TEXT NULL,
                controller_support TEXT NOT NULL DEFAULT 'km_only',
                completion_status TEXT NOT NULL DEFAULT 'unplayed',
                is_favorite INTEGER NOT NULL DEFAULT 0,
                is_hidden INTEGER NOT NULL DEFAULT 0,
                poster_path TEXT NULL,
                hero_path TEXT NULL,
                logo_path TEXT NULL,
                metadata_json TEXT NULL,
                added_at TEXT NOT NULL,
                is_series_manual_override INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE game_sources (
                id TEXT PRIMARY KEY,
                game_id TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE,
                launcher_type TEXT NOT NULL,
                external_app_id TEXT NULL,
                rom_path TEXT NULL
             );
             INSERT INTO games (id, title, sort_title, added_at) VALUES
                ('bad1', 'Xbox360BackwardCompat_Foo', 'Xbox360BackwardCompat_Foo', '2026-01-01T00:00:00Z'),
                ('bad2', 'Some Hidden Package', 'Some Hidden Package', '2026-01-01T00:00:00Z'),
                ('good1', 'Halo Infinite', 'Halo Infinite', '2026-01-01T00:00:00Z');
             INSERT INTO game_sources (id, game_id, launcher_type, external_app_id) VALUES
                ('s1', 'bad2', 'xbox', 'Microsoft.Xbox360BackwardCompat.123'),
                ('s2', 'good1', 'xbox', 'Microsoft.254428597CFE2');",
        )
        .unwrap();

        init_schema(&conn).unwrap();
        // Idempotent second call
        init_schema(&conn).unwrap();

        let games = list_games(&conn, true).unwrap();
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].id, "good1");
    }

    #[test]
    fn batch_delete_move_and_blacklist_transactions() {
        let conn = open_in_memory().unwrap();
        let series = create_series(&conn, "Halo", None, None, None, false).unwrap();

        let make_req = |title: &str| CreateManualGameRequest {
            title: title.to_string(),
            executable_path: "C:/Games/game.exe".to_string(),
            launch_args: None,
            working_dir: None,
            platform_label: Some("PC".to_string()),
            series_id: None,
            launcher_type: None,
            external_app_id: None,
        };
        let g1 = create_manual_game(&conn, &make_req("Halo CE")).unwrap();
        let g2 = create_manual_game(&conn, &make_req("Halo 2")).unwrap();
        let g3 = create_manual_game(&conn, &make_req("Halo 3")).unwrap();

        move_games_to_series_batch(&conn, &[g1.id.clone(), g2.id.clone()], Some(&series.id), true)
            .unwrap();
        let g1_after = get_game(&conn, &g1.id).unwrap().unwrap();
        let g2_after = get_game(&conn, &g2.id).unwrap().unwrap();
        assert_eq!(g1_after.series_id.as_deref(), Some(series.id.as_str()));
        assert_eq!(g2_after.series_id.as_deref(), Some(series.id.as_str()));
        assert!(g1_after.is_series_manual_override);
        assert_eq!(g1_after.series_position, 0);
        assert_eq!(g2_after.series_position, 1);

        let bl = blacklist_games_batch(
            &conn,
            &[crate::models::BlacklistGameEntry {
                game_id: g1.id.clone(),
                source_type: "steam".to_string(),
                identifier: "976730".to_string(),
                title: "Halo CE".to_string(),
            }],
        )
        .unwrap();
        assert_eq!(bl.len(), 1);
        assert!(is_blacklisted(&conn, "steam", "976730").unwrap());
        assert!(get_game(&conn, &g1.id).unwrap().is_none());

        delete_games_batch(&conn, &[g2.id.clone(), g3.id.clone()]).unwrap();
        assert!(list_games(&conn, true).unwrap().is_empty());
    }

    #[test]
    fn v050_migration_renames_generations_and_flattens_auto_subgroups_once() {
        let conn = open_in_memory().unwrap();
        // Reset migration guard to simulate upgrading from v0.4.0
        conn.execute(
            "DELETE FROM app_settings WHERE key = 'migrated_v0_5_updates'",
            [],
        )
        .unwrap();

        let legacy_settings = serde_json::json!({
            "generations": [
                { "id": "gen-1", "name": "Gen 1", "sort_order": 0, "platforms": [], "year_start": 1972, "year_end": 1982 },
                { "id": "gen-5", "name": "Gen 5", "sort_order": 4, "platforms": [], "year_start": 1993, "year_end": 1999 },
                { "id": "gen-custom", "name": "Gen 1", "sort_order": 9, "platforms": [], "year_start": 2000, "year_end": 2005 }
            ]
        });
        conn.execute(
            "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
            params![legacy_settings.to_string()],
        )
        .unwrap();

        let parent = create_series(&conn, "Final Fantasy", None, None, None, false).unwrap();
        conn.execute(
            "INSERT INTO series (id, parent_series_id, name, sort_title, is_manual_override) VALUES
                ('sub-auto', ?1, 'Spin-offs & Subtitled Titles', 'Spin-offs & Subtitled Titles', 0),
                ('sub-manual', ?1, 'Spin-offs & Subtitled Titles', 'Spin-offs & Subtitled Titles', 1),
                ('sub-renamed', ?1, 'My Tactics Shelf', 'My Tactics Shelf', 0)",
            params![parent.id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO games (id, series_id, title, sort_title, added_at) VALUES
                ('g-auto', 'sub-auto', 'Final Fantasy Tactics', 'Final Fantasy Tactics', '2026-01-01T00:00:00Z'),
                ('g-manual', 'sub-manual', 'Final Fantasy X-2', 'Final Fantasy X-2', '2026-01-01T00:00:00Z'),
                ('g-renamed', 'sub-renamed', 'Final Fantasy Tactics Advance', 'Final Fantasy Tactics Advance', '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();

        migrate_v0_5_updates(&conn).unwrap();
        // Idempotent second call
        migrate_v0_5_updates(&conn).unwrap();

        // Check generation names renamed only for gen-1..=gen-9
        let raw: String = conn
            .query_row(
                "SELECT value_json FROM app_settings WHERE key = 'app_settings'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let val: serde_json::Value = serde_json::from_str(&raw).unwrap();
        let gens = val["generations"].as_array().unwrap();
        assert_eq!(gens[0]["name"], "Generation 1");
        assert_eq!(gens[1]["name"], "Generation 5");
        assert_eq!(gens[2]["name"], "Gen 1");

        // Auto sub-group flattened & deleted; manual and renamed preserved
        let series_list = list_series(&conn).unwrap();
        assert!(!series_list.iter().any(|s| s.id == "sub-auto"));
        assert!(series_list.iter().any(|s| s.id == "sub-manual"));
        assert!(series_list.iter().any(|s| s.id == "sub-renamed"));

        assert_eq!(
            get_game(&conn, "g-auto").unwrap().unwrap().series_id.as_deref(),
            Some(parent.id.as_str())
        );
        assert_eq!(
            get_game(&conn, "g-manual").unwrap().unwrap().series_id.as_deref(),
            Some("sub-manual")
        );
        assert_eq!(
            get_game(&conn, "g-renamed").unwrap().unwrap().series_id.as_deref(),
            Some("sub-renamed")
        );
    }

    #[test]
    fn list_series_sorts_alphabetically_case_insensitive() {
        let conn = open_in_memory().unwrap();
        create_series(&conn, "Zelda", None, None, None, false).unwrap();
        create_series(&conn, "alan Wake", None, None, None, false).unwrap();
        create_series(&conn, "BioShock", None, None, None, false).unwrap();

        let names: Vec<String> = list_series(&conn).unwrap().into_iter().map(|s| s.name).collect();
        assert_eq!(
            names,
            vec!["alan Wake Collection", "BioShock Collection", "Zelda Collection"]
        );
    }

    #[test]
    fn v060_icon_path_roundtrip() {
        let conn = open_in_memory().unwrap();
        let mut g = create_manual_game(
            &conn,
            &CreateManualGameRequest {
                title: "Icon Test Game".into(),
                executable_path: "/games/icon.exe".into(),
                launch_args: None,
                working_dir: None,
                platform_label: Some("PC".into()),
                series_id: None,
                launcher_type: None,
                external_app_id: None,
            },
        )
        .unwrap();
        assert!(g.icon_path.is_none());

        g.icon_path = Some("/cache/icons/icon-test.webp".into());
        update_game(&conn, &g).unwrap();

        let reloaded = get_game(&conn, &g.id).unwrap().unwrap();
        assert_eq!(reloaded.icon_path.as_deref(), Some("/cache/icons/icon-test.webp"));

        let fts_hits = search_games_fts(&conn, "Icon").unwrap();
        assert_eq!(fts_hits.len(), 1);
        assert_eq!(fts_hits[0].icon_path.as_deref(), Some("/cache/icons/icon-test.webp"));
    }

    #[test]
    fn v060_emulator_defaults_to_installed_and_migration_repairs_gog_icons() {
        let conn = open_in_memory().unwrap();

        // Upsert an emulator ROM with is_installed = false -> must become true
        let rom = DiscoveredGame {
            title: "Chrono Trigger".into(),
            launcher_type: "emulator".into(),
            external_app_id: None,
            edition_label: None,
            platform_label: "SNES".into(),
            emulator_id: None,
            emulator_profile_id: None,
            multi_disc_group_key: None,
            rom_path: Some("/roms/snes/chrono.sfc".into()),
            install_dir: None,
            executable_path: None,
            launch_uri: None,
            install_uri: None,
            launch_args: None,
            is_installed: false,
            install_size_bytes: None,
            release_date: None,
            controller_support: None,
        };
        let rom_game_id = upsert_discovered_game(&conn, &rom).unwrap().unwrap();
        let rom_sources = list_sources_for_game(&conn, &rom_game_id).unwrap();
        assert!(rom_sources[0].is_installed);

        // Simulate pre-v0.6 state: emulator marked uninstalled + GOG game with stale _sbicon metadata
        conn.execute(
            "UPDATE game_sources SET is_installed = 0 WHERE game_id = ?1",
            params![rom_game_id],
        )
        .unwrap();
        conn.execute(
            "DELETE FROM app_settings WHERE key = 'migrated_v0_6_updates'",
            [],
        )
        .unwrap();

        let gog_bad = DiscoveredGame {
            title: "Baldur's Gate".into(),
            launcher_type: "gog".into(),
            external_app_id: Some("1207658886".into()),
            edition_label: None,
            platform_label: "PC".into(),
            emulator_id: None,
            emulator_profile_id: None,
            multi_disc_group_key: None,
            rom_path: None,
            install_dir: None,
            executable_path: None,
            launch_uri: Some("goggalaxy://openGameView/1207658886".into()),
            install_uri: None,
            launch_args: None,
            is_installed: false,
            install_size_bytes: None,
            release_date: None,
            controller_support: None,
        };
        let gog_bad_id = upsert_discovered_game(&conn, &gog_bad).unwrap().unwrap();
        conn.execute(
            "UPDATE games SET poster_path = '/nonexistent/bad.webp', metadata_json = ?2 WHERE id = ?1",
            params![
                gog_bad_id,
                r#"{"steam_poster_url":"https://images.gog-statics.com/foo_sbicon.png"}"#
            ],
        )
        .unwrap();

        let gog_good = DiscoveredGame {
            title: "Hollow Knight".into(),
            external_app_id: Some("1308320804".into()),
            launch_uri: Some("goggalaxy://openGameView/1308320804".into()),
            ..gog_bad.clone()
        };
        let gog_good_id = upsert_discovered_game(&conn, &gog_good).unwrap().unwrap();
        conn.execute(
            "UPDATE games SET poster_path = '/nonexistent/good.webp', metadata_json = ?2 WHERE id = ?1",
            params![
                gog_good_id,
                r#"{"steam_poster_url":"https://images.gog-statics.com/boxart.jpg"}"#
            ],
        )
        .unwrap();

        migrate_v0_6_updates(&conn).unwrap();
        // Idempotent second call
        migrate_v0_6_updates(&conn).unwrap();

        let rom_sources_after = list_sources_for_game(&conn, &rom_game_id).unwrap();
        assert!(rom_sources_after[0].is_installed);

        let gog_bad_after = get_game(&conn, &gog_bad_id).unwrap().unwrap();
        assert!(gog_bad_after.poster_path.is_none());

        let gog_good_after = get_game(&conn, &gog_good_id).unwrap().unwrap();
        assert_eq!(gog_good_after.poster_path.as_deref(), Some("/nonexistent/good.webp"));

        let missing = list_store_game_ids_missing_poster(&conn, "gog").unwrap();
        assert_eq!(missing, vec![gog_bad_id.clone()]);

        let pending = take_pending_gog_poster_repair(&conn).unwrap();
        assert_eq!(pending, vec![gog_bad_id]);
        // Second call returns empty after clearing
        assert!(take_pending_gog_poster_repair(&conn).unwrap().is_empty());
    }

    #[test]
    fn v070_new_game_columns_roundtrip() {
        let conn = open_in_memory().unwrap();
        let mut g = create_manual_game(
            &conn,
            &CreateManualGameRequest {
                title: "Resident Evil 2".into(),
                executable_path: "/games/re2.exe".into(),
                launch_args: None,
                working_dir: None,
                platform_label: Some("PC".into()),
                series_id: None,
                launcher_type: None,
                external_app_id: None,
            },
        )
        .unwrap();
        assert!(g.franchise.is_none());
        assert!(!g.is_franchise_locked);
        assert!(g.extra_generation_ids.is_empty());
        assert!(g.edition_tag.is_none());

        g.franchise = Some("  Resident Evil  ".into());
        g.is_franchise_locked = true;
        g.extra_generation_ids = vec!["gen-8".into(), "gen-9".into(), " gen-8 ".into(), "".into()];
        g.edition_tag = Some("Remake".into());
        update_game(&conn, &g).unwrap();

        let reloaded = get_game(&conn, &g.id).unwrap().unwrap();
        assert_eq!(reloaded.franchise.as_deref(), Some("Resident Evil"));
        assert!(reloaded.is_franchise_locked);
        assert_eq!(reloaded.extra_generation_ids, vec!["gen-8", "gen-9"]);
        assert_eq!(reloaded.edition_tag.as_deref(), Some("remake"));

        let fts_hits = search_games_fts(&conn, "Resident").unwrap();
        assert_eq!(fts_hits.len(), 1);
        assert_eq!(fts_hits[0].franchise.as_deref(), Some("Resident Evil"));
        assert_eq!(fts_hits[0].edition_tag.as_deref(), Some("remake"));

        // Invalid JSON in extra_generation_ids falls back to empty Vec
        conn.execute(
            "UPDATE games SET extra_generation_ids = '{not-json' WHERE id = ?1",
            params![g.id],
        )
        .unwrap();
        let bad_json = get_game(&conn, &g.id).unwrap().unwrap();
        assert!(bad_json.extra_generation_ids.is_empty());
    }

    #[test]
    fn v070_bulk_update_franchise_lock_extra_gens_and_edition_tag() {
        let conn = open_in_memory().unwrap();
        let g = create_manual_game(
            &conn,
            &CreateManualGameRequest {
                title: "Metroid Prime Remastered".into(),
                executable_path: "/games/mpr.exe".into(),
                launch_args: None,
                working_dir: None,
                platform_label: Some("PC".into()),
                series_id: None,
                launcher_type: None,
                external_app_id: None,
            },
        )
        .unwrap();

        // Setting franchise auto-locks; extra_generation_ids deduplicates & trims; edition_tag sets
        let req: BulkUpdateGamesRequest = serde_json::from_value(serde_json::json!({
            "game_ids": [g.id],
            "franchise": "  Metroid  ",
            "extra_generation_ids": ["gen-6", "gen-8", "gen-6", "  "],
            "edition_tag": "remaster"
        }))
        .unwrap();
        assert_eq!(req.franchise, Some(Some("  Metroid  ".into())));
        assert_eq!(req.edition_tag, Some(Some("remaster".into())));
        bulk_update_games(&conn, &req).unwrap();

        let after1 = get_game(&conn, &g.id).unwrap().unwrap();
        assert_eq!(after1.franchise.as_deref(), Some("Metroid"));
        assert!(after1.is_franchise_locked);
        assert_eq!(after1.extra_generation_ids, vec!["gen-6", "gen-8"]);
        assert_eq!(after1.edition_tag.as_deref(), Some("remaster"));

        // Explicit unlock without changing franchise
        let req_unlock: BulkUpdateGamesRequest = serde_json::from_value(serde_json::json!({
            "game_ids": [g.id],
            "lock_franchise": false
        }))
        .unwrap();
        assert_eq!(req_unlock.franchise, None);
        bulk_update_games(&conn, &req_unlock).unwrap();

        let after2 = get_game(&conn, &g.id).unwrap().unwrap();
        assert_eq!(after2.franchise.as_deref(), Some("Metroid"));
        assert!(!after2.is_franchise_locked);

        // Explicit null clears franchise (auto-locking unless lock_franchise: false), clears edition_tag, empty extra_gens -> NULL
        let req_clear: BulkUpdateGamesRequest = serde_json::from_value(serde_json::json!({
            "game_ids": [g.id],
            "franchise": null,
            "lock_franchise": false,
            "extra_generation_ids": [],
            "edition_tag": null
        }))
        .unwrap();
        assert_eq!(req_clear.franchise, Some(None));
        assert_eq!(req_clear.edition_tag, Some(None));
        bulk_update_games(&conn, &req_clear).unwrap();

        let after3 = get_game(&conn, &g.id).unwrap().unwrap();
        assert!(after3.franchise.is_none());
        assert!(!after3.is_franchise_locked);
        assert!(after3.extra_generation_ids.is_empty());
        assert!(after3.edition_tag.is_none());
    }

    #[test]
    fn v070_assign_game_to_franchise_collection_respects_manual_override() {
        let conn = open_in_memory().unwrap();
        let mut g1 = create_manual_game(
            &conn,
            &CreateManualGameRequest {
                title: "BioShock".into(),
                executable_path: "/games/bs.exe".into(),
                launch_args: None,
                working_dir: None,
                platform_label: Some("PC".into()),
                series_id: None,
                launcher_type: None,
                external_app_id: None,
            },
        )
        .unwrap();

        // Blank name does nothing
        assert!(assign_game_to_franchise_collection(&conn, &g1.id, "   ").unwrap().is_none());

        // 1st single game stores franchise WITHOUT creating a series row
        g1.franchise = Some("BioShock".into());
        update_game(&conn, &g1).unwrap();
        assert!(assign_game_to_franchise_collection(&conn, &g1.id, "  BioShock  ")
            .unwrap()
            .is_none());
        assert!(list_series(&conn).unwrap().is_empty());
        assert!(get_game(&conn, &g1.id).unwrap().unwrap().series_id.is_none());

        // 2nd game with same franchise triggers top-level Collection creation and pulls BOTH unlocked games
        let g2 = create_manual_game(
            &conn,
            &CreateManualGameRequest {
                title: "BioShock 2".into(),
                executable_path: "/games/bs2.exe".into(),
                launch_args: None,
                working_dir: None,
                platform_label: Some("PC".into()),
                series_id: None,
                launcher_type: None,
                external_app_id: None,
            },
        )
        .unwrap();
        let sid = assign_game_to_franchise_collection(&conn, &g2.id, "bioshock")
            .unwrap()
            .expect("2nd game should create collection and assign both");
        let after1 = get_game(&conn, &g1.id).unwrap().unwrap();
        let after2 = get_game(&conn, &g2.id).unwrap().unwrap();
        assert_eq!(after1.series_id.as_deref(), Some(sid.as_str()));
        assert_eq!(after2.series_id.as_deref(), Some(sid.as_str()));
        assert!(!after1.is_series_manual_override);
        assert!(!after2.is_series_manual_override);
        assert_eq!(list_series(&conn).unwrap().len(), 1);

        // 3rd game with is_series_manual_override = 1 is skipped even when matching franchise
        let custom = create_series(&conn, "Favorites Shelf", None, None, None, true).unwrap();
        let mut g3 = create_manual_game(
            &conn,
            &CreateManualGameRequest {
                title: "BioShock Infinite".into(),
                executable_path: "/games/bsi.exe".into(),
                launch_args: None,
                working_dir: None,
                platform_label: Some("PC".into()),
                series_id: Some(custom.id.clone()),
                launcher_type: None,
                external_app_id: None,
            },
        )
        .unwrap();
        g3.franchise = Some("BioShock".into());
        update_game(&conn, &g3).unwrap();
        let blocked = assign_game_to_franchise_collection(&conn, &g3.id, "BioShock").unwrap();
        assert!(blocked.is_none());
        assert_eq!(
            get_game(&conn, &g3.id).unwrap().unwrap().series_id.as_deref(),
            Some(custom.id.as_str())
        );
    }

    #[test]
    fn v070_migrate_updates_idempotent() {
        let conn = open_in_memory().unwrap();
        // Fresh DB already ran migrate_v0_7_updates during open_in_memory:
        let initial_cats = list_categories(&conn).unwrap();
        assert_eq!(initial_cats.len(), 14);
        assert!(initial_cats.iter().all(|c| c.is_smart_filter));

        // Reset guard & simulate pre-v0.7 state
        conn.execute(
            "DELETE FROM app_settings WHERE key = 'migrated_v0_7_updates'",
            [],
        )
        .unwrap();
        conn.execute("DELETE FROM categories WHERE name = 'Remasters'", [])
            .unwrap();
        let existing_remakes = list_categories(&conn)
            .unwrap()
            .into_iter()
            .find(|c| c.name == "Remakes")
            .unwrap();
        let g = create_manual_game(
            &conn,
            &CreateManualGameRequest {
                title: "Halo CE".into(),
                executable_path: "/games/halo.exe".into(),
                launch_args: None,
                working_dir: None,
                platform_label: Some("PC".into()),
                series_id: None,
                launcher_type: None,
                external_app_id: None,
            },
        )
        .unwrap();
        conn.execute(
            "UPDATE games SET franchise = NULL, metadata_json = ?2 WHERE id = ?1",
            params![g.id, r#"{"franchise_name":"Halo"}"#],
        )
        .unwrap();

        let custom_settings = serde_json::json!({
            "generations": [
                { "id": "gen-4", "name": "Generation 4", "start_date": "1988-10-29", "platforms": ["SNES"], "is_custom": false }
            ]
        });
        conn.execute(
            "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
            params![custom_settings.to_string()],
        )
        .unwrap();

        migrate_v0_7_updates(&conn).unwrap();
        // Idempotent second call
        migrate_v0_7_updates(&conn).unwrap();

        // 1. Franchise backfilled from metadata_json
        assert_eq!(
            get_game(&conn, &g.id).unwrap().unwrap().franchise.as_deref(),
            Some("Halo")
        );

        // 2. gen-4 updated with Neo Geo CD & SNK Neo Geo CD without overwriting start_date
        let raw: String = conn
            .query_row(
                "SELECT value_json FROM app_settings WHERE key = 'app_settings'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let val: serde_json::Value = serde_json::from_str(&raw).unwrap();
        let gen4 = &val["generations"][0];
        assert_eq!(gen4["start_date"], "1988-10-29");
        let plats: Vec<&str> = gen4["platforms"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v.as_str())
            .collect();
        assert_eq!(plats, vec!["SNES", "Neo Geo CD", "SNK Neo Geo CD"]);

        // 3. Seeded Smart Categories skipped existing Remakes (preserving ID) and re-added missing Remasters
        let cats_after = list_categories(&conn).unwrap();
        assert_eq!(cats_after.len(), 14);
        let remakes_after = cats_after.iter().find(|c| c.name == "Remakes").unwrap();
        assert_eq!(remakes_after.id, existing_remakes.id);
    }

    #[test]
    fn v080_make_sort_title_keeps_leading_articles() {
        assert_eq!(make_sort_title("The Witcher 3"), "The Witcher 3");
        assert_eq!(make_sort_title("  A Hat in Time  "), "A Hat in Time");
        assert_eq!(make_sort_title("An Elder Scrolls Legend"), "An Elder Scrolls Legend");
        assert_eq!(make_sort_title("Halo"), "Halo");
    }

    #[test]
    fn v080_ensure_collection_suffix_cases() {
        assert_eq!(ensure_collection_suffix(""), "");
        assert_eq!(ensure_collection_suffix("   "), "");
        assert_eq!(ensure_collection_suffix("Anno"), "Anno Collection");
        assert_eq!(ensure_collection_suffix("Anno Collection"), "Anno Collection");
        assert_eq!(
            ensure_collection_suffix("BioShock: The Collection"),
            "BioShock: The Collection"
        );
        assert_eq!(ensure_collection_suffix("Collection"), "Collection");
        assert_eq!(ensure_collection_suffix("collection"), "collection");
        assert_eq!(ensure_collection_suffix("Recollection"), "Recollection Collection");
        assert_eq!(ensure_collection_suffix("My_Collection"), "My_Collection Collection");
        assert_eq!(ensure_collection_suffix("Sci-Fi-Collection"), "Sci-Fi-Collection");

        let conn = open_in_memory().unwrap();
        let top = create_series(&conn, "Anno", None, None, None, false).unwrap();
        assert_eq!(top.name, "Anno Collection");
        assert_eq!(top.sort_title, "Anno Collection");

        let sub = create_series(&conn, "Modern Era", Some(&top.id), None, None, false).unwrap();
        assert_eq!(sub.name, "Modern Era");
        assert_eq!(sub.sort_title, "Modern Era");

        // assign_game_to_franchise_collection matches existing "Anno Collection" for franchise "Anno"
        let mut g1 = create_manual_game(
            &conn,
            &CreateManualGameRequest {
                title: "Anno 1800".into(),
                executable_path: "/games/anno1800.exe".into(),
                launch_args: None,
                working_dir: None,
                platform_label: Some("PC".into()),
                series_id: None,
                launcher_type: None,
                external_app_id: None,
            },
        )
        .unwrap();
        g1.franchise = Some("Anno".into());
        update_game(&conn, &g1).unwrap();
        let matched = assign_game_to_franchise_collection(&conn, &g1.id, "Anno").unwrap();
        assert_eq!(matched.as_deref(), Some(top.id.as_str()));
        assert_eq!(
            get_game(&conn, &g1.id).unwrap().unwrap().franchise.as_deref(),
            Some("Anno")
        );
    }

    #[test]
    fn v080_delete_unused_series_cleans_up_correctly() {
        let conn = open_in_memory().unwrap();

        // Top-level with 0 games -> deleted
        let empty_top = create_series(&conn, "Empty", None, None, None, false).unwrap();
        // Top-level with 1 game -> deleted (game's series_id cleared, franchise kept)
        let single_top = create_series(&conn, "Single", None, None, None, false).unwrap();
        let mut g_single = create_manual_game(
            &conn,
            &CreateManualGameRequest {
                title: "Only One".into(),
                executable_path: "/games/only.exe".into(),
                launch_args: None,
                working_dir: None,
                platform_label: Some("PC".into()),
                series_id: Some(single_top.id.clone()),
                launcher_type: None,
                external_app_id: None,
            },
        )
        .unwrap();
        g_single.franchise = Some("Single".into());
        update_game(&conn, &g_single).unwrap();

        // Top-level with 1 game in child sub-collection -> both parent and child deleted
        let single_with_sub = create_series(&conn, "SingleSub", None, None, None, false).unwrap();
        let single_child =
            create_series(&conn, "Child", Some(&single_with_sub.id), None, None, false).unwrap();
        let g_sub = create_manual_game(
            &conn,
            &CreateManualGameRequest {
                title: "Sub Game".into(),
                executable_path: "/games/sub.exe".into(),
                launch_args: None,
                working_dir: None,
                platform_label: Some("PC".into()),
                series_id: Some(single_child.id.clone()),
                launcher_type: None,
                external_app_id: None,
            },
        )
        .unwrap();

        // Retained top-level with 2 games across parent + non-empty child, plus 1 empty child
        let kept_top = create_series(&conn, "Kept", None, None, None, false).unwrap();
        let kept_child =
            create_series(&conn, "Kept Sub", Some(&kept_top.id), None, None, false).unwrap();
        let empty_child =
            create_series(&conn, "Empty Sub", Some(&kept_top.id), None, None, false).unwrap();
        let _gk1 = create_manual_game(
            &conn,
            &CreateManualGameRequest {
                title: "Kept 1".into(),
                executable_path: "/games/k1.exe".into(),
                launch_args: None,
                working_dir: None,
                platform_label: Some("PC".into()),
                series_id: Some(kept_top.id.clone()),
                launcher_type: None,
                external_app_id: None,
            },
        )
        .unwrap();
        let _gk2 = create_manual_game(
            &conn,
            &CreateManualGameRequest {
                title: "Kept 2".into(),
                executable_path: "/games/k2.exe".into(),
                launch_args: None,
                working_dir: None,
                platform_label: Some("PC".into()),
                series_id: Some(kept_child.id.clone()),
                launcher_type: None,
                external_app_id: None,
            },
        )
        .unwrap();

        // Deleted: empty_top, single_top, single_with_sub, single_child, empty_child = 5
        let deleted = delete_unused_series(&conn).unwrap();
        assert_eq!(deleted, 5);

        let remaining_ids: Vec<String> = list_series(&conn).unwrap().into_iter().map(|s| s.id).collect();
        assert!(!remaining_ids.contains(&empty_top.id));
        assert!(!remaining_ids.contains(&single_top.id));
        assert!(!remaining_ids.contains(&single_with_sub.id));
        assert!(!remaining_ids.contains(&single_child.id));
        assert!(!remaining_ids.contains(&empty_child.id));
        assert!(remaining_ids.contains(&kept_top.id));
        assert!(remaining_ids.contains(&kept_child.id));

        let g_single_after = get_game(&conn, &g_single.id).unwrap().unwrap();
        assert!(g_single_after.series_id.is_none());
        assert_eq!(g_single_after.franchise.as_deref(), Some("Single"));

        let g_sub_after = get_game(&conn, &g_sub.id).unwrap().unwrap();
        assert!(g_sub_after.series_id.is_none());
    }

    #[test]
    fn v080_migrate_updates_idempotent() {
        let conn = open_in_memory().unwrap();
        conn.execute(
            "DELETE FROM app_settings WHERE key = 'migrated_v0_8_updates'",
            [],
        )
        .unwrap();

        // Games: one with stripped leading article, one with custom manual sort_title
        conn.execute(
            "INSERT INTO games (id, title, sort_title, added_at) VALUES
                ('g-art', 'The Witcher 3', 'Witcher 3', '2026-01-01T00:00:00Z'),
                ('g-custom', 'The Elder Scrolls V', 'TES5 Custom', '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();

        // Series:
        // - s-art: stripped article + needs Collection suffix
        // - s-already: already ends with Collection
        // - s-dup & s-dup-existing: conflict check skips renaming s-dup
        // - s-sub: sub-collection must NOT get Collection suffix (but gets sort_title restored)
        conn.execute(
            "INSERT INTO series (id, parent_series_id, name, sort_title, is_manual_override) VALUES
                ('s-art', NULL, 'The Witcher', 'Witcher', 0),
                ('s-already', NULL, 'BioShock: The Collection', 'BioShock: The Collection', 0),
                ('s-dup', NULL, 'Anno', 'Anno', 0),
                ('s-dup-existing', NULL, 'Anno Collection', 'Anno Collection', 0),
                ('s-sub', 's-art', 'A Sub Shelf', 'Sub Shelf', 0)",
            [],
        )
        .unwrap();

        migrate_v0_8_updates(&conn).unwrap();
        // Idempotent second call
        migrate_v0_8_updates(&conn).unwrap();

        assert_eq!(
            get_game(&conn, "g-art").unwrap().unwrap().sort_title,
            "The Witcher 3"
        );
        assert_eq!(
            get_game(&conn, "g-custom").unwrap().unwrap().sort_title,
            "TES5 Custom"
        );

        let all = list_series(&conn).unwrap();
        let s_art = all.iter().find(|s| s.id == "s-art").unwrap();
        assert_eq!(s_art.name, "The Witcher Collection");
        assert_eq!(s_art.sort_title, "The Witcher Collection");

        let s_already = all.iter().find(|s| s.id == "s-already").unwrap();
        assert_eq!(s_already.name, "BioShock: The Collection");

        let s_dup = all.iter().find(|s| s.id == "s-dup").unwrap();
        assert_eq!(s_dup.name, "Anno");

        let s_sub = all.iter().find(|s| s.id == "s-sub").unwrap();
        assert_eq!(s_sub.name, "A Sub Shelf");
        assert_eq!(s_sub.sort_title, "A Sub Shelf");
    }

    #[test]
    fn re2_original_and_remake_stay_separate_single_and_batch() {
        let re2_gog = DiscoveredGame {
            title: "Resident Evil 2".into(),
            launcher_type: "gog".into(),
            external_app_id: Some("1859238923".into()),
            edition_label: Some("Original 1998".into()),
            platform_label: "PC".into(),
            emulator_id: None,
            emulator_profile_id: None,
            multi_disc_group_key: None,
            rom_path: None,
            install_dir: None,
            executable_path: None,
            launch_uri: Some("goggalaxy://openGameView/1859238923".into()),
            install_uri: None,
            launch_args: None,
            is_installed: true,
            install_size_bytes: None,
            release_date: Some("1998-01-21".into()),
            controller_support: None,
        };
        let re2_steam = DiscoveredGame {
            title: "Resident Evil 2".into(),
            launcher_type: "steam".into(),
            external_app_id: Some("883710".into()),
            edition_label: None,
            platform_label: "PC".into(),
            emulator_id: None,
            emulator_profile_id: None,
            multi_disc_group_key: None,
            rom_path: None,
            install_dir: None,
            executable_path: None,
            launch_uri: Some("steam://rungameid/883710".into()),
            install_uri: None,
            launch_args: None,
            is_installed: true,
            install_size_bytes: None,
            release_date: Some("2019-01-25".into()),
            controller_support: Some("full".into()),
        };

        // Single upsert path
        let conn_single = open_in_memory().unwrap();
        let id_gog = upsert_discovered_game(&conn_single, &re2_gog)
            .unwrap()
            .unwrap();
        let id_steam = upsert_discovered_game(&conn_single, &re2_steam)
            .unwrap()
            .unwrap();
        assert_ne!(id_gog, id_steam);
        assert_eq!(list_games(&conn_single, true).unwrap().len(), 2);

        // Batch upsert path
        let conn_batch = open_in_memory().unwrap();
        let rules = crate::models::default_generations();
        let (upserted, created) =
            upsert_discovered_games_batch(&conn_batch, &[re2_gog, re2_steam], &rules).unwrap();
        assert_eq!(upserted, 2);
        assert_eq!(created.len(), 2);
        assert_ne!(created[0], created[1]);
        assert_eq!(list_games(&conn_batch, true).unwrap().len(), 2);
    }

    #[test]
    fn migrate_split_cross_source_games_v1_splits_idempotently() {
        let conn = open_in_memory().unwrap();
        // Reset flag so we can test the migration on a pre-merged multi-source game
        conn.execute(
            "DELETE FROM app_settings WHERE key = 'migrated_split_cross_source_games_v1'",
            [],
        )
        .unwrap();

        conn.execute(
            "INSERT INTO games (
                id, title, sort_title, description, release_date,
                controller_support, completion_status, is_favorite, is_hidden,
                poster_path, hero_path, logo_path, icon_path,
                added_at, is_series_manual_override, is_generation_manual_override
             ) VALUES (
                'g-merged', 'Resident Evil 2', 'Resident Evil 2', 'Classic 1998 RE2', '1998-01-21',
                'full', 'completed', 1, 0,
                '/posters/re2_1998.png', '/heroes/re2_1998.png', '/logos/re2_1998.png', '/icons/re2_1998.png',
                '2026-01-01T00:00:00Z', 0, 0
             )",
            [],
        )
        .unwrap();

        conn.execute(
            "INSERT INTO game_sources (
                id, game_id, launcher_type, external_app_id, platform_label, is_installed, is_default
             ) VALUES
                ('src-gog', 'g-merged', 'gog', '1859238923', 'PC', 1, 1),
                ('src-steam', 'g-merged', 'steam', '883710', 'PC', 1, 0)",
            [],
        )
        .unwrap();

        migrate_split_cross_source_games_v1(&conn).unwrap();
        // Idempotent second call must not split further
        migrate_split_cross_source_games_v1(&conn).unwrap();

        let games = list_games(&conn, true).unwrap();
        assert_eq!(games.len(), 2);

        let orig = get_game(&conn, "g-merged").unwrap().unwrap();
        assert_eq!(orig.poster_path.as_deref(), Some("/posters/re2_1998.png"));
        assert_eq!(orig.release_date.as_deref(), Some("1998-01-21"));
        let orig_sources = list_sources_for_game(&conn, "g-merged").unwrap();
        assert_eq!(orig_sources.len(), 1);
        assert_eq!(orig_sources[0].id, "src-gog");
        assert!(orig_sources[0].is_default);

        let split_src = get_game_source(&conn, "src-steam").unwrap().unwrap();
        assert_ne!(split_src.game_id, "g-merged");
        assert!(split_src.is_default);

        let split_game = get_game(&conn, &split_src.game_id).unwrap().unwrap();
        assert_eq!(split_game.title, "Resident Evil 2");
        assert!(split_game.poster_path.is_none());
        assert!(split_game.hero_path.is_none());
        assert!(split_game.logo_path.is_none());
        assert!(split_game.icon_path.is_none());
        assert!(split_game.release_date.is_none());
        assert!(split_game.description.is_none());
    }

    #[test]
    fn skip_launcher_override_round_trip() {
        let conn = open_in_memory().unwrap();
        let game = create_manual_game(
            &conn,
            &CreateManualGameRequest {
                title: "Test Game".into(),
                executable_path: "/games/test.exe".into(),
                working_dir: None,
                launch_args: None,
                platform_label: Some("PC".into()),
                series_id: None,
                launcher_type: None,
                external_app_id: None,
            },
        )
        .unwrap();

        let mut src = list_sources_for_game(&conn, &game.id)
            .unwrap()
            .into_iter()
            .next()
            .unwrap();
        assert_eq!(src.skip_launcher_override, None);

        src.skip_launcher_override = Some(true);
        update_game_source(&conn, &src).unwrap();
        assert_eq!(
            get_game_source(&conn, &src.id)
                .unwrap()
                .unwrap()
                .skip_launcher_override,
            Some(true)
        );

        src.skip_launcher_override = Some(false);
        update_game_source(&conn, &src).unwrap();
        assert_eq!(
            get_game_source(&conn, &src.id)
                .unwrap()
                .unwrap()
                .skip_launcher_override,
            Some(false)
        );

        src.skip_launcher_override = None;
        update_game_source(&conn, &src).unwrap();
        assert_eq!(
            get_game_source(&conn, &src.id)
                .unwrap()
                .unwrap()
                .skip_launcher_override,
            None
        );
    }

    #[test]
    fn update_source_install_state_detects_changes() {
        let conn = open_in_memory().unwrap();
        let d = DiscoveredGame {
            title: "State Test".into(),
            launcher_type: "gog".into(),
            external_app_id: Some("999".into()),
            edition_label: None,
            platform_label: "PC".into(),
            emulator_id: None,
            emulator_profile_id: None,
            multi_disc_group_key: None,
            rom_path: None,
            install_dir: None,
            executable_path: None,
            launch_uri: Some("goggalaxy://openGameView/999".into()),
            install_uri: None,
            launch_args: None,
            is_installed: false,
            install_size_bytes: None,
            release_date: None,
            controller_support: None,
        };
        let gid = upsert_discovered_game(&conn, &d).unwrap().unwrap();
        let sid = list_sources_for_game(&conn, &gid).unwrap()[0].id.clone();

        // Unknown source returns false
        assert!(!update_source_install_state(&conn, "missing", true, None, None, None).unwrap());

        // Already uninstalled with NULL paths -> false
        assert!(!update_source_install_state(&conn, &sid, false, None, None, None).unwrap());

        // Transition to installed -> true
        assert!(update_source_install_state(
            &conn,
            &sid,
            true,
            Some("/games/state"),
            Some("/games/state/game.exe"),
            Some("-windowed"),
        )
        .unwrap());

        // Identical installed state -> false
        assert!(!update_source_install_state(
            &conn,
            &sid,
            true,
            Some("/games/state"),
            Some("/games/state/game.exe"),
            Some("-windowed"),
        )
        .unwrap());

        // Passing None preserves existing paths -> false
        assert!(!update_source_install_state(&conn, &sid, true, None, None, None).unwrap());

        // Transition to uninstalled clears paths -> true
        assert!(update_source_install_state(&conn, &sid, false, None, None, None).unwrap());
        let after = get_game_source(&conn, &sid).unwrap().unwrap();
        assert!(!after.is_installed);
        assert!(after.install_dir.is_none());
        assert!(after.executable_path.is_none());

        // Calling uninstall again -> false
        assert!(!update_source_install_state(&conn, &sid, false, None, None, None).unwrap());
    }

    #[test]
    fn reorder_sub_series_persists_sort_position() {
        let conn = open_in_memory().unwrap();
        let parent = create_series(&conn, "Resident Evil", None, None, None, true).unwrap();
        assert_eq!(parent.display_mode, "sections");
        assert!(!parent.custom_sub_order);
        let original_sort_mode = parent.sort_mode.clone();

        let sub_a = create_series(&conn, "Revelations", Some(&parent.id), None, None, true).unwrap();
        let sub_b = create_series(&conn, "Outbreak", Some(&parent.id), None, None, true).unwrap();
        let sub_c = create_series(&conn, "Chronicles", Some(&parent.id), None, None, true).unwrap();

        reorder_sub_series(
            &conn,
            &[sub_b.id.clone(), sub_c.id.clone(), sub_a.id.clone()],
        )
        .unwrap();

        let all = list_series(&conn).unwrap();
        let pos_of = |id: &str| all.iter().find(|s| s.id == id).unwrap().sort_position;
        assert_eq!(pos_of(&sub_b.id), 0);
        assert_eq!(pos_of(&sub_c.id), 1);
        assert_eq!(pos_of(&sub_a.id), 2);

        let updated_parent = all.iter().find(|s| s.id == parent.id).unwrap();
        assert!(updated_parent.custom_sub_order);
        assert_eq!(updated_parent.sort_mode, original_sort_mode);
    }

    #[test]
    fn migrates_v090_series_table_missing_custom_sub_order() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE series (
                id TEXT PRIMARY KEY,
                parent_series_id TEXT NULL,
                name TEXT NOT NULL,
                sort_title TEXT NOT NULL,
                overview TEXT NULL,
                display_mode TEXT NOT NULL DEFAULT 'sections',
                sort_mode TEXT NOT NULL DEFAULT 'release_date',
                sort_position INTEGER NOT NULL DEFAULT 0,
                poster_path TEXT NULL,
                hero_path TEXT NULL,
                logo_path TEXT NULL,
                external_franchise_id TEXT NULL,
                is_manual_override INTEGER NOT NULL DEFAULT 0,
                collapse_in_library INTEGER NOT NULL DEFAULT 1
            );
            CREATE TABLE app_settings (
                key TEXT PRIMARY KEY,
                value_json TEXT NOT NULL
            );
            INSERT INTO app_settings (key, value_json) VALUES ('migrated_v0_7_0', 'true');
            INSERT INTO series (id, name, sort_title) VALUES ('s1', 'BioShock Collection', 'bioshock collection');",
        )
        .unwrap();

        init_schema(&conn).unwrap();
        let all = list_series(&conn).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].id, "s1");
        assert!(!all[0].custom_sub_order);
    }

    #[test]
    fn migrate_v0_11_emulator_igdb_default_upgrades_and_is_idempotent() {
        let conn = open_in_memory().unwrap();
        // Reset the migration flag so we can test upgrading a legacy DB with launchbox primary.
        conn.execute(
            "DELETE FROM app_settings WHERE key = 'migrated_v0_11_emulator_igdb_default'",
            [],
        )
        .unwrap();
        let legacy_json = serde_json::json!({
            "source_metadata_routes": {
                "emulator": {
                    "primary": "launchbox",
                    "fallback": "igdb",
                    "artwork": "same"
                },
                "steam": {
                    "primary": "steam",
                    "fallback": "igdb",
                    "artwork": "same"
                }
            }
        });
        conn.execute(
            "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
            params![legacy_json.to_string()],
        )
        .unwrap();

        migrate_v0_11_emulator_igdb_default(&conn).unwrap();
        let settings = get_app_settings(&conn).unwrap();
        assert_eq!(settings.source_metadata_routes["emulator"].primary, "igdb");
        assert_eq!(
            settings.source_metadata_routes["emulator"].fallback.as_deref(),
            Some("launchbox")
        );
        assert_eq!(settings.source_metadata_routes["emulator"].artwork, "same");

        // User explicitly switches back to launchbox after migration; re-running must be a no-op.
        let mut custom = settings.clone();
        if let Some(emu) = custom.source_metadata_routes.get_mut("emulator") {
            emu.primary = "launchbox".to_string();
            emu.fallback = Some("igdb".to_string());
        }
        save_app_settings(&conn, &custom).unwrap();
        migrate_v0_11_emulator_igdb_default(&conn).unwrap();
        let after = get_app_settings(&conn).unwrap();
        assert_eq!(after.source_metadata_routes["emulator"].primary, "launchbox");
    }

    #[test]
    fn merge_and_split_games_roundtrip() {
        let conn = open_in_memory().unwrap();
        let now = now_iso();
        conn.execute(
            "INSERT INTO games (id, title, sort_title, controller_support, completion_status, is_favorite, is_hidden, added_at)
             VALUES ('g1', 'Chrono Trigger', 'Chrono Trigger', 'controller', 'playing', 1, 0, ?1)",
            params![now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO games (id, title, sort_title, controller_support, completion_status, is_favorite, is_hidden, added_at)
             VALUES ('g2', 'Chrono Trigger (SNES)', 'Chrono Trigger (SNES)', 'controller', 'unplayed', 0, 0, ?1)",
            params![now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO game_sources (id, game_id, launcher_type, platform_label, is_installed, is_default)
             VALUES ('s1', 'g1', 'steam', 'PC', 1, 1)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO game_sources (id, game_id, launcher_type, platform_label, is_installed, is_default)
             VALUES ('s2', 'g2', 'emulator', 'SNES', 1, 1)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO categories (id, name, is_smart_filter, pin_to_home) VALUES ('c1', 'JRPGs', 0, 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO category_items (category_id, game_id, position) VALUES ('c1', 'g2', 0)",
            [],
        )
        .unwrap();

        let mut labels = HashMap::new();
        labels.insert("s1".to_string(), "PC Remaster".to_string());

        merge_games(&conn, "g1", &["g2".to_string()], Some(&labels)).unwrap();

        // Secondary game deleted
        assert!(get_game(&conn, "g2").unwrap().is_none());
        // Primary has both sources with preserved/resolved labels
        let g1 = get_game(&conn, "g1").unwrap().unwrap();
        let srcs = g1.sources.unwrap();
        assert_eq!(srcs.len(), 2);
        let s1 = srcs.iter().find(|s| s.id == "s1").unwrap();
        let s2 = srcs.iter().find(|s| s.id == "s2").unwrap();
        assert_eq!(s1.edition_label.as_deref(), Some("PC Remaster"));
        assert_eq!(s2.edition_label.as_deref(), Some("Chrono Trigger (SNES)"));
        assert!(s1.is_default);
        assert!(!s2.is_default);
        // Manual category preserved on primary
        let cat_items = list_all_category_items(&conn).unwrap();
        assert!(cat_items
            .iter()
            .any(|ci| ci.category_id == "c1" && ci.game_id == "g1"));

        // Split s2 back out
        let split_id = split_game_source(&conn, "s2").unwrap();
        let g1_after = get_game(&conn, "g1").unwrap().unwrap();
        let g1_srcs = g1_after.sources.unwrap();
        assert_eq!(g1_srcs.len(), 1);
        assert!(g1_srcs[0].is_default);
        assert_eq!(g1_srcs[0].id, "s1");

        let split_game = get_game(&conn, &split_id).unwrap().unwrap();
        assert_eq!(split_game.title, "Chrono Trigger (SNES)");
        let split_srcs = split_game.sources.unwrap();
        assert_eq!(split_srcs.len(), 1);
        assert_eq!(split_srcs[0].id, "s2");
        assert!(split_srcs[0].is_default);
    }

    #[test]
    fn migrate_v0_11_repairs_corrupted_resident_evil_rom_title() {
        let conn = open_in_memory().unwrap();
        conn.execute(
            "DELETE FROM app_settings WHERE key = 'migrated_v0_11_repair_corrupted_rom_titles'",
            [],
        )
        .unwrap();

        let rom_path = "/roms/ps2/Resident Evil - Code Veronica X (USA).iso";
        let corrupted = clean_rom_title_legacy("Resident Evil - Code Veronica X (USA)");
        assert_eq!(corrupted, "Re t Evil - Code Veronica X");

        let now = now_iso();
        conn.execute(
            "INSERT INTO games (id, title, sort_title, added_at) VALUES ('re-cvx', ?1, ?1, ?2)",
            params![corrupted, now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO game_sources (id, game_id, launcher_type, platform_label, rom_path, is_installed, is_default)
             VALUES ('src-re', 're-cvx', 'emulator', 'Sony PlayStation 2', ?1, 1, 1)",
            params![rom_path],
        )
        .unwrap();

        // Second game whose title was manually renamed by user — must NOT be overwritten.
        conn.execute(
            "INSERT INTO games (id, title, sort_title, added_at) VALUES ('re-manual', 'My Custom RE Title', 'my custom re title', ?1)",
            params![now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO game_sources (id, game_id, launcher_type, platform_label, rom_path, is_installed, is_default)
             VALUES ('src-manual', 're-manual', 'emulator', 'Sony PlayStation 2', '/roms/ps2/Resident Evil 4 (USA).iso', 1, 1)",
            [],
        )
        .unwrap();

        migrate_v0_11_repair_corrupted_rom_titles(&conn).unwrap();

        let repaired = get_game(&conn, "re-cvx").unwrap().unwrap();
        assert_eq!(repaired.title, "Resident Evil - Code Veronica X");
        assert_eq!(repaired.sort_title, "Resident Evil - Code Veronica X");

        let manual = get_game(&conn, "re-manual").unwrap().unwrap();
        assert_eq!(manual.title, "My Custom RE Title");

        // Idempotent second run must stay clean.
        migrate_v0_11_repair_corrupted_rom_titles(&conn).unwrap();
        assert_eq!(
            get_game(&conn, "re-cvx").unwrap().unwrap().title,
            "Resident Evil - Code Veronica X"
        );
    }

    #[test]
    fn migrates_v0_11_emulator_and_source_profile_columns() {
        let conn = Connection::open_in_memory().unwrap();
        // Simulate a v0.11.0-shaped DB missing the new profile columns.
        conn.execute_batch(
            "
            CREATE TABLE emulators (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                executable_path TEXT NOT NULL,
                working_dir TEXT NULL,
                launch_args_template TEXT NOT NULL DEFAULT '\"{rom_path}\"',
                file_extensions_json TEXT NOT NULL DEFAULT '[]',
                preset_id TEXT NULL,
                auto_update_enabled INTEGER NOT NULL DEFAULT 1,
                installed_version TEXT NULL
            );
            CREATE TABLE emulator_platforms (
                id TEXT PRIMARY KEY,
                emulator_id TEXT NOT NULL REFERENCES emulators(id) ON DELETE CASCADE,
                platform_name TEXT NOT NULL,
                rom_folders_json TEXT NOT NULL DEFAULT '[]',
                scan_subfolders INTEGER NOT NULL DEFAULT 1,
                group_multi_disc INTEGER NOT NULL DEFAULT 1,
                exclude_patterns_json TEXT NOT NULL DEFAULT '[]'
            );
            CREATE TABLE games (
                id TEXT PRIMARY KEY,
                series_id TEXT NULL,
                series_position INTEGER NOT NULL DEFAULT 0,
                title TEXT NOT NULL,
                sort_title TEXT NOT NULL,
                description TEXT NULL,
                release_date TEXT NULL,
                developer TEXT NULL,
                publisher TEXT NULL,
                controller_support TEXT NOT NULL DEFAULT 'km_only',
                completion_status TEXT NOT NULL DEFAULT 'unplayed',
                is_favorite INTEGER NOT NULL DEFAULT 0,
                is_hidden INTEGER NOT NULL DEFAULT 0,
                poster_path TEXT NULL,
                hero_path TEXT NULL,
                logo_path TEXT NULL,
                icon_path TEXT NULL,
                metadata_json TEXT NULL,
                added_at TEXT NOT NULL,
                is_series_manual_override INTEGER NOT NULL DEFAULT 0,
                last_played_at TEXT NULL,
                generation_id TEXT NULL,
                is_generation_manual_override INTEGER NOT NULL DEFAULT 0,
                franchise TEXT NULL,
                is_franchise_locked INTEGER NOT NULL DEFAULT 0,
                extra_generation_ids TEXT NULL,
                edition_tag TEXT NULL
            );
            CREATE TABLE game_sources (
                id TEXT PRIMARY KEY,
                game_id TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE,
                launcher_type TEXT NOT NULL,
                external_app_id TEXT NULL,
                edition_label TEXT NULL,
                platform_label TEXT NOT NULL DEFAULT 'PC',
                emulator_id TEXT NULL,
                rom_path TEXT NULL,
                install_dir TEXT NULL,
                executable_path TEXT NULL,
                launch_uri TEXT NULL,
                install_uri TEXT NULL,
                launch_args TEXT NULL,
                is_installed INTEGER NOT NULL DEFAULT 0,
                is_default INTEGER NOT NULL DEFAULT 0,
                install_size_bytes INTEGER NULL,
                skip_launcher_override INTEGER NULL
            );
            ",
        )
        .unwrap();

        init_schema(&conn).unwrap();

        let ep_cols: Vec<String> = conn
            .prepare("PRAGMA table_info(emulator_platforms)")
            .unwrap()
            .query_map([], |r| r.get::<_, String>(1))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert!(ep_cols.contains(&"profile_name".to_string()));
        assert!(ep_cols.contains(&"launch_args_template".to_string()));
        assert!(ep_cols.contains(&"file_extensions_json".to_string()));

        let gs_cols: Vec<String> = conn
            .prepare("PRAGMA table_info(game_sources)")
            .unwrap()
            .query_map([], |r| r.get::<_, String>(1))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert!(gs_cols.contains(&"emulator_profile_id".to_string()));

        // Running init_schema a second time must be idempotent.
        init_schema(&conn).unwrap();
    }

    #[test]
    fn migrate_v0_12_cover_defaults_upgrades_defaults_and_preserves_custom() {
        // Case 1: legacy defaults ("3:4", "cover") -> ("igdb", "auto")
        let conn = Connection::open_in_memory().unwrap();
        init_schema(&conn).unwrap();
        conn.execute(
            "DELETE FROM app_settings WHERE key = 'migrated_v0_12_cover_defaults'",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
            params![r#"{"cover_aspect_ratio":"3:4","cover_fit_mode":"cover"}"#],
        )
        .unwrap();

        migrate_v0_12_cover_defaults(&conn).unwrap();
        let settings = get_app_settings(&conn).unwrap();
        assert_eq!(settings.cover_aspect_ratio, "igdb");
        assert_eq!(settings.cover_fit_mode, "auto");

        // Second run must be a no-op even if user switches back to "3:4" / "cover".
        conn.execute(
            "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
            params![r#"{"cover_aspect_ratio":"3:4","cover_fit_mode":"cover"}"#],
        )
        .unwrap();
        migrate_v0_12_cover_defaults(&conn).unwrap();
        let settings_after = get_app_settings(&conn).unwrap();
        assert_eq!(settings_after.cover_aspect_ratio, "3:4");
        assert_eq!(settings_after.cover_fit_mode, "cover");

        // Case 2: explicit custom values ("2:3", "contain") are preserved.
        let conn2 = Connection::open_in_memory().unwrap();
        init_schema(&conn2).unwrap();
        conn2
            .execute(
                "DELETE FROM app_settings WHERE key = 'migrated_v0_12_cover_defaults'",
                [],
            )
            .unwrap();
        conn2
            .execute(
                "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
                params![r#"{"cover_aspect_ratio":"2:3","cover_fit_mode":"contain"}"#],
            )
            .unwrap();
        migrate_v0_12_cover_defaults(&conn2).unwrap();
        let custom = get_app_settings(&conn2).unwrap();
        assert_eq!(custom.cover_aspect_ratio, "2:3");
        assert_eq!(custom.cover_fit_mode, "contain");
    }

    #[test]
    fn emulator_profile_and_source_profile_id_round_trip() {
        let conn = Connection::open_in_memory().unwrap();
        init_schema(&conn).unwrap();

        let emu = Emulator {
            id: "ra-1".to_string(),
            name: "RetroArch".to_string(),
            executable_path: "/emus/retroarch".to_string(),
            working_dir: Some("/emus".to_string()),
            launch_args_template: "\"{rom_path}\"".to_string(),
            file_extensions_json: r#"[".zip",".7z"]"#.to_string(),
            preset_id: Some("retroarch".to_string()),
            auto_update_enabled: true,
            installed_version: None,
            platforms: Some(vec![EmulatorPlatform {
                id: "prof-gba".to_string(),
                emulator_id: "ra-1".to_string(),
                platform_name: "Nintendo Game Boy Advance".to_string(),
                rom_folders_json: r#"["/roms/gba"]"#.to_string(),
                scan_subfolders: false,
                group_multi_disc: false,
                exclude_patterns_json: "[]".to_string(),
                profile_name: Some("mGBA".to_string()),
                launch_args_template: Some(r#"-L ".\cores\mgba_libretro.dll" "{rom_path}""#.to_string()),
                file_extensions_json: Some(r#"[".gba",".zip"]"#.to_string()),
            }]),
        };

        let saved = save_emulator(&conn, &emu).unwrap();
        let plats = saved.platforms.unwrap();
        assert_eq!(plats.len(), 1);
        assert_eq!(plats[0].profile_name.as_deref(), Some("mGBA"));
        assert_eq!(
            plats[0].launch_args_template.as_deref(),
            Some(r#"-L ".\cores\mgba_libretro.dll" "{rom_path}""#)
        );
        assert_eq!(
            plats[0].file_extensions_json.as_deref(),
            Some(r#"[".gba",".zip"]"#)
        );
        assert!(!plats[0].scan_subfolders);

        let disc = DiscoveredGame {
            title: "Metroid Fusion".to_string(),
            launcher_type: "emulator".to_string(),
            external_app_id: Some("/roms/gba/Metroid Fusion.gba".to_string()),
            edition_label: None,
            platform_label: "Nintendo Game Boy Advance".to_string(),
            emulator_id: Some("ra-1".to_string()),
            emulator_profile_id: Some("prof-gba".to_string()),
            rom_path: Some("/roms/gba/Metroid Fusion.gba".to_string()),
            install_dir: Some("/roms/gba".to_string()),
            executable_path: None,
            launch_uri: None,
            install_uri: None,
            launch_args: None,
            is_installed: true,
            install_size_bytes: None,
            release_date: None,
            controller_support: Some("controller".to_string()),
            multi_disc_group_key: None,
        };

        let gid = upsert_discovered_game(&conn, &disc).unwrap().unwrap();
        let sources = list_sources_for_game(&conn, &gid).unwrap();
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].emulator_profile_id.as_deref(), Some("prof-gba"));

        // Re-upserting without profile id must preserve existing emulator_profile_id.
        let mut disc_no_profile = disc.clone();
        disc_no_profile.emulator_profile_id = None;
        upsert_discovered_game(&conn, &disc_no_profile).unwrap();
        let sources2 = list_sources_for_game(&conn, &gid).unwrap();
        assert_eq!(sources2[0].emulator_profile_id.as_deref(), Some("prof-gba"));
    }

    #[test]
    fn sanitize_title_and_migrate_v0_12_strip_trademarks() {
        assert_eq!(sanitize_title("BioShock™"), "BioShock");
        assert_eq!(sanitize_title("BioShock® 2"), "BioShock 2");
        assert_eq!(sanitize_title("BioShock® : Infinite"), "BioShock: Infinite");
        assert_eq!(
            sanitize_title("The Elder Scrolls® V: Skyrim™"),
            "The Elder Scrolls V: Skyrim"
        );
        // Preserves leading articles ("The", "A", "An").
        assert_eq!(
            make_sort_title("The Elder Scrolls® V: Skyrim™"),
            "The Elder Scrolls V: Skyrim"
        );

        let conn = Connection::open_in_memory().unwrap();
        init_schema(&conn).unwrap();
        conn.execute(
            "DELETE FROM app_settings WHERE key = 'migrated_v0_12_strip_trademarks'",
            [],
        )
        .unwrap();

        let now = now_iso();
        conn.execute(
            "INSERT INTO games (id, title, sort_title, added_at) VALUES ('g1', 'BioShock™', 'BioShock™', ?1)",
            params![now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO games (id, title, sort_title, added_at) VALUES ('g2', 'BioShock® 2', 'BioShock® 2', ?1)",
            params![now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO games (id, title, sort_title, added_at) VALUES ('g3', 'The Elder Scrolls® V: Skyrim™', 'The Elder Scrolls® V: Skyrim™', ?1)",
            params![now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO series (id, name, sort_title) VALUES ('s1', 'BioShock® Collection', 'BioShock® Collection')",
            [],
        )
        .unwrap();

        migrate_v0_12_strip_trademarks(&conn).unwrap();

        let g1 = get_game(&conn, "g1").unwrap().unwrap();
        assert_eq!(g1.title, "BioShock");
        assert_eq!(g1.sort_title, "BioShock");
        let g2 = get_game(&conn, "g2").unwrap().unwrap();
        assert_eq!(g2.title, "BioShock 2");
        assert_eq!(g2.sort_title, "BioShock 2");
        let g3 = get_game(&conn, "g3").unwrap().unwrap();
        assert_eq!(g3.title, "The Elder Scrolls V: Skyrim");
        assert_eq!(g3.sort_title, "The Elder Scrolls V: Skyrim");

        let (s_name, s_sort): (String, String) = conn
            .query_row(
                "SELECT name, sort_title FROM series WHERE id = 's1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(s_name, "BioShock Collection");
        assert_eq!(s_sort, "BioShock Collection");

        // Idempotent second run.
        migrate_v0_12_strip_trademarks(&conn).unwrap();
    }

    #[test]
    fn upsert_batch_merges_multi_disc_roms_and_backfills_disc_1() {
        let conn = Connection::open_in_memory().unwrap();
        init_schema(&conn).unwrap();
        let rules = crate::models::default_generations();

        let emu = Emulator {
            id: "pcsx2".to_string(),
            name: "PCSX2".to_string(),
            executable_path: "/emus/pcsx2".to_string(),
            working_dir: None,
            launch_args_template: "\"{rom_path}\"".to_string(),
            file_extensions_json: r#"[".chd"]"#.to_string(),
            preset_id: Some("pcsx2".to_string()),
            auto_update_enabled: false,
            installed_version: None,
            platforms: None,
        };
        save_emulator(&conn, &emu).unwrap();

        let gk = "pcsx2::/roms/ps2::devil may cry 2".to_string();
        let d1 = DiscoveredGame {
            title: "Devil May Cry 2".to_string(),
            launcher_type: "emulator".to_string(),
            external_app_id: Some("/roms/ps2/Devil May Cry 2 (Disc 1).chd".to_string()),
            edition_label: Some("Disc 1".to_string()),
            platform_label: "Sony PlayStation 2".to_string(),
            emulator_id: Some("pcsx2".to_string()),
            emulator_profile_id: None,
            rom_path: Some("/roms/ps2/Devil May Cry 2 (Disc 1).chd".to_string()),
            install_dir: Some("/roms/ps2".to_string()),
            executable_path: None,
            launch_uri: None,
            install_uri: None,
            launch_args: None,
            is_installed: true,
            install_size_bytes: None,
            release_date: None,
            controller_support: Some("controller".to_string()),
            multi_disc_group_key: Some(gk.clone()),
        };
        let d2 = DiscoveredGame {
            external_app_id: Some("/roms/ps2/Devil May Cry 2 (Disc 2).chd".to_string()),
            edition_label: Some("Disc 2".to_string()),
            rom_path: Some("/roms/ps2/Devil May Cry 2 (Disc 2).chd".to_string()),
            ..d1.clone()
        };

        // Case 1: Both discs scanned in the same batch -> 1 game with 2 sources.
        let (count, created) = upsert_discovered_games_batch(&conn, &[d1, d2], &rules).unwrap();
        assert_eq!(count, 2);
        assert_eq!(created.len(), 1);
        let sources = list_sources_for_game(&conn, &created[0]).unwrap();
        assert_eq!(sources.len(), 2);
        assert_eq!(sources[0].edition_label.as_deref(), Some("Disc 1"));
        assert!(sources[0].is_default);
        assert_eq!(sources[1].edition_label.as_deref(), Some("Disc 2"));
        assert!(!sources[1].is_default);

        // Case 2: Disc 1 already existed without edition_label, then Disc 2 arrives later.
        let conn2 = Connection::open_in_memory().unwrap();
        init_schema(&conn2).unwrap();
        save_emulator(&conn2, &emu).unwrap();
        let existing_d1 = DiscoveredGame {
            title: "Metal Gear Solid".to_string(),
            launcher_type: "emulator".to_string(),
            external_app_id: Some("/roms/ps1/Metal Gear Solid (Disc 1).chd".to_string()),
            edition_label: None,
            platform_label: "Sony PlayStation".to_string(),
            emulator_id: Some("pcsx2".to_string()),
            emulator_profile_id: None,
            rom_path: Some("/roms/ps1/Metal Gear Solid (Disc 1).chd".to_string()),
            install_dir: Some("/roms/ps1".to_string()),
            executable_path: None,
            launch_uri: None,
            install_uri: None,
            launch_args: None,
            is_installed: true,
            install_size_bytes: None,
            release_date: None,
            controller_support: Some("controller".to_string()),
            multi_disc_group_key: None,
        };
        let mgs_id = upsert_discovered_game(&conn2, &existing_d1).unwrap().unwrap();
        let new_d2 = DiscoveredGame {
            external_app_id: Some("/roms/ps1/Metal Gear Solid (Disc 2).chd".to_string()),
            edition_label: Some("Disc 2".to_string()),
            rom_path: Some("/roms/ps1/Metal Gear Solid (Disc 2).chd".to_string()),
            multi_disc_group_key: Some("pcsx2::/roms/ps1::metal gear solid".to_string()),
            ..existing_d1.clone()
        };
        let (_, created2) = upsert_discovered_games_batch(&conn2, &[new_d2], &rules).unwrap();
        assert_eq!(created2.len(), 0);
        let mgs_sources = list_sources_for_game(&conn2, &mgs_id).unwrap();
        assert_eq!(mgs_sources.len(), 2);
        assert_eq!(mgs_sources[0].edition_label.as_deref(), Some("Disc 1"));
        assert!(mgs_sources[0].is_default);
        assert_eq!(mgs_sources[1].edition_label.as_deref(), Some("Disc 2"));
        assert!(!mgs_sources[1].is_default);
    }

    #[test]
    fn migrate_v0_13_emulator_args_upgrades_defaults_and_preserves_custom() {
        let conn = Connection::open_in_memory().unwrap();
        init_schema(&conn).unwrap();

        // Insert legacy emulators and RetroArch platform profile
        conn.execute(
            "INSERT INTO emulators (id, name, executable_path, launch_args_template, file_extensions_json, preset_id, auto_update_enabled)
             VALUES ('pcsx2-1', 'PCSX2', 'C:\\pcsx2.exe', '\"{rom_path}\" --nogui --fullboot --fullscreen', '[\".iso\"]', 'pcsx2', 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO emulators (id, name, executable_path, launch_args_template, file_extensions_json, preset_id, auto_update_enabled)
             VALUES ('xbased-1', 'xbased', 'C:\\xbased.exe', '\"{rom_path}\"', '[\".iso\", \".xiso\"]', 'xbased', 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO emulators (id, name, executable_path, launch_args_template, file_extensions_json, preset_id, auto_update_enabled)
             VALUES ('dolphin-custom', 'Dolphin', 'C:\\dolphin.exe', '-b -e \"{rom_path}\" --my-custom-flag', '[\".rvz\"]', 'dolphin', 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO emulators (id, name, executable_path, launch_args_template, file_extensions_json, preset_id, auto_update_enabled)
             VALUES ('ra-1', 'RetroArch', 'C:\\retroarch.exe', '-L \".\\cores\\4do_libretro.dll\" \"{rom_path}\"', '[\".zip\"]', 'retroarch', 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO emulators (id, name, executable_path, launch_args_template, file_extensions_json, preset_id, auto_update_enabled)
             VALUES ('shadps4-1', 'shadPS4', 'C:\\shadps4.exe', '-g \"{rom_path}\"', '[\".bin\"]', 'shadps4', 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO emulators (id, name, executable_path, launch_args_template, file_extensions_json, preset_id, auto_update_enabled)
             VALUES ('azahar-1', 'Azahar', 'C:\\azahar.exe', '\"{rom_path}\"', '[\".3ds\"]', 'azahar', 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO emulator_platforms (id, emulator_id, platform_name, rom_folders_json, scan_subfolders, group_multi_disc, exclude_patterns_json, launch_args_template)
             VALUES ('prof-mgba', 'ra-1', 'Nintendo Game Boy Advance', '[]', 1, 0, '[]', '-L \".\\cores\\mgba_libretro.dll\" \"{rom_path}\"')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO emulator_platforms (id, emulator_id, platform_name, rom_folders_json, scan_subfolders, group_multi_disc, exclude_patterns_json, launch_args_template)
             VALUES ('prof-custom', 'ra-1', 'Nintendo SNES', '[]', 1, 0, '[]', '-f -L \".\\cores\\snes9x_libretro.dll\" \"{rom_path}\"')",
            [],
        )
        .unwrap();

        // Clear guard key and re-run migration
        conn.execute(
            "DELETE FROM app_settings WHERE key = 'migrated_v0_13_emulator_args'",
            [],
        )
        .unwrap();
        migrate_v0_13_emulator_args(&conn).unwrap();

        let pcsx2_args: String = conn
            .query_row("SELECT launch_args_template FROM emulators WHERE id = 'pcsx2-1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(pcsx2_args, r#"-batch -fullscreen -- "{rom_path}""#);

        let (xbased_args, xbased_exts): (String, String) = conn
            .query_row(
                "SELECT launch_args_template, file_extensions_json FROM emulators WHERE id = 'xbased-1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(xbased_args, r#""{rom_path}" fullscreen=1"#);
        assert_eq!(xbased_exts, r#"[".iso",".xiso",".chd",".cci"]"#);

        let dolphin_args: String = conn
            .query_row("SELECT launch_args_template FROM emulators WHERE id = 'dolphin-custom'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(dolphin_args, r#"-b -e "{rom_path}" --my-custom-flag"#);

        let ra_args: String = conn
            .query_row("SELECT launch_args_template FROM emulators WHERE id = 'ra-1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ra_args, r#"-f -L ".\cores\4do_libretro.dll" "{rom_path}""#);

        let shadps4_args: String = conn
            .query_row("SELECT launch_args_template FROM emulators WHERE id = 'shadps4-1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(shadps4_args, r#"-d -g "{rom_path}" --fullscreen true"#);

        let azahar_args: String = conn
            .query_row("SELECT launch_args_template FROM emulators WHERE id = 'azahar-1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(azahar_args, r#"-f "{rom_path}""#);

        let mgba_plat_args: String = conn
            .query_row("SELECT launch_args_template FROM emulator_platforms WHERE id = 'prof-mgba'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mgba_plat_args, r#"-f -L ".\cores\mgba_libretro.dll" "{rom_path}""#);

        let snes_plat_args: String = conn
            .query_row("SELECT launch_args_template FROM emulator_platforms WHERE id = 'prof-custom'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(snes_plat_args, r#"-f -L ".\cores\snes9x_libretro.dll" "{rom_path}""#);
    }

    #[test]
    fn migrate_v0_13_repair_multi_platform_rom_labels_updates_platform_and_respects_manual_override() {
        let conn = Connection::open_in_memory().unwrap();
        init_schema(&conn).unwrap();

        let emu = Emulator {
            id: "ra".to_string(),
            name: "RetroArch".to_string(),
            executable_path: "C:\\retroarch.exe".to_string(),
            working_dir: None,
            launch_args_template: r#"-f "{rom_path}""#.to_string(),
            file_extensions_json: r#"[".gb",".gbc",".gba"]"#.to_string(),
            preset_id: Some("retroarch".to_string()),
            auto_update_enabled: false,
            installed_version: None,
            platforms: None,
        };
        save_emulator(&conn, &emu).unwrap();

        let gb = DiscoveredGame {
            title: "Tetris".to_string(),
            launcher_type: "emulator".to_string(),
            external_app_id: Some("/roms/Tetris.gb".to_string()),
            edition_label: None,
            platform_label: "Nintendo Game Boy Advance".to_string(),
            emulator_id: Some("ra".to_string()),
            emulator_profile_id: None,
            rom_path: Some("/roms/Tetris.gb".to_string()),
            install_dir: Some("/roms".to_string()),
            executable_path: None,
            launch_uri: None,
            install_uri: None,
            launch_args: None,
            is_installed: true,
            install_size_bytes: None,
            release_date: None,
            controller_support: Some("controller".to_string()),
            multi_disc_group_key: None,
        };
        let gbc_locked = DiscoveredGame {
            title: "Pokemon Crystal".to_string(),
            external_app_id: Some("/roms/Pokemon Crystal.gbc".to_string()),
            rom_path: Some("/roms/Pokemon Crystal.gbc".to_string()),
            ..gb.clone()
        };

        let gb_id = upsert_discovered_game(&conn, &gb).unwrap().unwrap();
        let gbc_id = upsert_discovered_game(&conn, &gbc_locked).unwrap().unwrap();
        conn.execute(
            "UPDATE games SET generation_id = 'gen-custom', is_generation_manual_override = 1 WHERE id = ?1",
            params![gbc_id],
        )
        .unwrap();

        conn.execute(
            "DELETE FROM app_settings WHERE key = 'migrated_v0_13_repair_multi_platform_rom_labels'",
            [],
        )
        .unwrap();
        migrate_v0_13_repair_multi_platform_rom_labels(&conn).unwrap();

        let gb_platform: String = conn
            .query_row("SELECT platform_label FROM game_sources WHERE game_id = ?1", params![gb_id], |r| r.get(0))
            .unwrap();
        let gb_gen: Option<String> = conn
            .query_row("SELECT generation_id FROM games WHERE id = ?1", params![gb_id], |r| r.get(0))
            .unwrap();
        assert_eq!(gb_platform, "Nintendo Game Boy");
        assert_eq!(gb_gen.as_deref(), Some("gen-4"));

        let gbc_platform: String = conn
            .query_row("SELECT platform_label FROM game_sources WHERE game_id = ?1", params![gbc_id], |r| r.get(0))
            .unwrap();
        let gbc_gen: Option<String> = conn
            .query_row("SELECT generation_id FROM games WHERE id = ?1", params![gbc_id], |r| r.get(0))
            .unwrap();
        assert_eq!(gbc_platform, "Nintendo Game Boy Color");
        assert_eq!(gbc_gen.as_deref(), Some("gen-custom"));
    }

    #[test]
    fn upsert_discovered_games_batch_updates_emulator_platform_and_generation_on_rescan() {
        let conn = Connection::open_in_memory().unwrap();
        init_schema(&conn).unwrap();
        let rules = crate::models::default_generations();

        let emu = Emulator {
            id: "ra".to_string(),
            name: "RetroArch".to_string(),
            executable_path: "C:\\retroarch.exe".to_string(),
            working_dir: None,
            launch_args_template: r#"-f "{rom_path}""#.to_string(),
            file_extensions_json: r#"[".gb",".gbc",".gba"]"#.to_string(),
            preset_id: Some("retroarch".to_string()),
            auto_update_enabled: false,
            installed_version: None,
            platforms: None,
        };
        save_emulator(&conn, &emu).unwrap();

        let initial = DiscoveredGame {
            title: "Pokemon Yellow".to_string(),
            launcher_type: "emulator".to_string(),
            external_app_id: Some("/roms/Pokemon Yellow.gbc".to_string()),
            edition_label: None,
            platform_label: "Nintendo Game Boy Advance".to_string(),
            emulator_id: Some("ra".to_string()),
            emulator_profile_id: None,
            rom_path: Some("/roms/Pokemon Yellow.gbc".to_string()),
            install_dir: Some("/roms".to_string()),
            executable_path: None,
            launch_uri: None,
            install_uri: None,
            launch_args: None,
            is_installed: true,
            install_size_bytes: None,
            release_date: None,
            controller_support: Some("controller".to_string()),
            multi_disc_group_key: None,
        };

        let (_, created) = upsert_discovered_games_batch(&conn, &[initial.clone()], &rules).unwrap();
        let gid = created[0].clone();

        let rescanned = DiscoveredGame {
            platform_label: "Nintendo Game Boy Color".to_string(),
            ..initial
        };
        upsert_discovered_games_batch(&conn, &[rescanned], &rules).unwrap();

        let plat: String = conn
            .query_row("SELECT platform_label FROM game_sources WHERE game_id = ?1", params![gid], |r| r.get(0))
            .unwrap();
        let gen: Option<String> = conn
            .query_row("SELECT generation_id FROM games WHERE id = ?1", params![gid], |r| r.get(0))
            .unwrap();
        assert_eq!(plat, "Nintendo Game Boy Color");
        assert_eq!(gen.as_deref(), Some("gen-5"));
    }

    #[test]
    fn record_game_launched_auto_flips_unplayed_only() {
        let conn = open_in_memory().unwrap();
        for (id, status) in [
            ("g-unplayed", "unplayed"),
            ("g-playing", "playing"),
            ("g-completed", "completed"),
        ] {
            conn.execute(
                "INSERT INTO games (id, title, sort_title, controller_support, completion_status, is_favorite, is_hidden, added_at)
                 VALUES (?1, ?1, ?1, 'km_only', ?2, 0, 0, '2026-01-01T00:00:00Z')",
                params![id, status],
            )
            .unwrap();
        }

        record_game_launched(&conn, "g-unplayed").unwrap();
        record_game_launched(&conn, "g-playing").unwrap();
        record_game_launched(&conn, "g-completed").unwrap();

        let status_of = |id: &str| -> String {
            conn.query_row(
                "SELECT completion_status FROM games WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .unwrap()
        };
        let last_played_of = |id: &str| -> Option<String> {
            conn.query_row(
                "SELECT last_played_at FROM games WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .unwrap()
        };

        assert_eq!(status_of("g-unplayed"), "playing");
        assert_eq!(status_of("g-playing"), "playing");
        assert_eq!(status_of("g-completed"), "completed");
        assert!(last_played_of("g-unplayed").is_some());
        assert!(last_played_of("g-playing").is_some());
        assert!(last_played_of("g-completed").is_some());
    }

    #[test]
    fn migrate_v0_14_updates_is_idempotent() {
        let conn = Connection::open_in_memory().unwrap();
        init_schema(&conn).unwrap();

        conn.execute("DELETE FROM app_settings WHERE key = 'migrated_v0_14_updates'", [])
            .unwrap();
        conn.execute(
            "INSERT INTO games (id, title, sort_title, controller_support, completion_status, is_favorite, is_hidden, added_at)
             VALUES ('g1', 'Dropped Game', 'dropped game', 'km_only', 'dropped', 0, 0, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
            params![r#"{"cover_aspect_ratio":"3:4","source_metadata_routes":{"steam":{"primary":"steam","fallback":"igdb","artwork":"same"},"gog":{"primary":"gog","fallback":"steam","artwork":"same","logo_artwork":""},"emulator":{"primary":"igdb","fallback":"launchbox","artwork":"same","logo_artwork":"launchbox"}}}"#],
        )
        .unwrap();

        migrate_v0_14_updates(&conn).unwrap();

        let status: String = conn
            .query_row("SELECT completion_status FROM games WHERE id = 'g1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(status, "unplayed");

        let settings = get_app_settings(&conn).unwrap();
        assert_eq!(settings.cover_aspect_ratio, "igdb");
        assert_eq!(
            settings.source_metadata_routes["steam"].logo_artwork.as_deref(),
            Some("steamgriddb")
        );
        assert_eq!(
            settings.source_metadata_routes["gog"].logo_artwork.as_deref(),
            Some("steamgriddb")
        );
        assert_eq!(
            settings.source_metadata_routes["emulator"].logo_artwork.as_deref(),
            Some("launchbox")
        );

        // Second run must be a no-op because marker key is set.
        conn.execute(
            "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
            params![r#"{"cover_aspect_ratio":"2:3","source_metadata_routes":{"steam":{"primary":"steam","fallback":"igdb","artwork":"same","logo_artwork":""}}}"#],
        )
        .unwrap();
        migrate_v0_14_updates(&conn).unwrap();
        let settings_after = get_app_settings(&conn).unwrap();
        assert_eq!(settings_after.cover_aspect_ratio, "2:3");
        assert_eq!(
            settings_after.source_metadata_routes["steam"].logo_artwork.as_deref(),
            Some("")
        );
    }

    #[test]
    fn list_missing_file_sources_filters_uri_and_existing_paths() {
        let conn = open_in_memory().unwrap();
        let existing_file = std::env::temp_dir().join(format!("arcus_exists_{}.exe", Uuid::new_v4()));
        std::fs::write(&existing_file, b"ok").unwrap();
        let missing_file = std::env::temp_dir().join(format!("arcus_missing_{}.iso", Uuid::new_v4()));
        let _ = std::fs::remove_file(&missing_file);

        for (id, title) in [("g1", "Existing"), ("g2", "Missing ROM"), ("g3", "Steam URI")] {
            conn.execute(
                "INSERT INTO games (id, title, sort_title, controller_support, completion_status, is_favorite, is_hidden, added_at)
                 VALUES (?1, ?2, ?2, 'km_only', 'unplayed', 0, 0, '2026-01-01T00:00:00Z')",
                params![id, title],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO game_sources (id, game_id, launcher_type, platform_label, executable_path)
             VALUES ('s1', 'g1', 'custom', 'PC', ?1)",
            params![existing_file.to_string_lossy().to_string()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO game_sources (id, game_id, launcher_type, platform_label, rom_path)
             VALUES ('s2', 'g2', 'emulator', 'PS2', ?1)",
            params![missing_file.to_string_lossy().to_string()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO game_sources (id, game_id, launcher_type, platform_label, executable_path)
             VALUES ('s3', 'g3', 'steam', 'PC', 'steam://rungameid/12345')",
            [],
        )
        .unwrap();

        let missing = list_missing_file_sources(&conn).unwrap();
        let _ = std::fs::remove_file(&existing_file);

        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].source_id, "s2");
        assert_eq!(missing[0].game_id, "g2");
        assert_eq!(missing[0].game_title, "Missing ROM");
        assert_eq!(missing[0].source_type, "emulator");
        assert_eq!(missing[0].platform, "PS2");
        assert_eq!(missing[0].executable_path, missing_file.to_string_lossy().to_string());
    }

    #[test]
    fn daily_auto_backup_creates_dedups_forces_and_prunes() {
        let root = std::env::temp_dir().join(format!("arcus_backup_test_{}", Uuid::new_v4()));
        let db_file = root.join("arcus.db");
        let backup_dir = root.join("backups");
        std::fs::create_dir_all(&backup_dir).unwrap();

        let conn = open_db(&db_file).unwrap();
        conn.execute(
            "INSERT INTO games (id, title, sort_title, controller_support, completion_status, is_favorite, is_hidden, added_at)
             VALUES ('g1', 'Test Game', 'test game', 'km_only', 'unplayed', 0, 0, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        drop(conn);

        // Seed 6 older auto-backups so pruning to keep=5 is verified.
        for day in ["2025-01-01", "2025-01-02", "2025-01-03", "2025-01-04", "2025-01-05", "2025-01-06"] {
            std::fs::write(backup_dir.join(format!("arcus-auto-{day}.db")), b"old").unwrap();
        }

        let created = run_daily_auto_backup(&db_file, &backup_dir, 5, false).unwrap();
        assert!(created.is_some());
        let entry = created.unwrap();
        assert!(entry.size_bytes > 0);

        let listed = list_auto_backups(&backup_dir).unwrap();
        assert_eq!(listed.len(), 5);
        assert_eq!(listed[0].file_name, entry.file_name);

        // Dedup same day when force == false.
        let skipped = run_daily_auto_backup(&db_file, &backup_dir, 5, false).unwrap();
        assert!(skipped.is_none());

        // Overwrite when force == true.
        let forced = run_daily_auto_backup(&db_file, &backup_dir, 5, true).unwrap();
        assert!(forced.is_some());
        let listed_after_force = list_auto_backups(&backup_dir).unwrap();
        assert_eq!(listed_after_force.len(), 5);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn run_daily_auto_backup_keep_zero_returns_none() {
        let root = std::env::temp_dir().join(format!("arcus_autobak_zero_{}", Uuid::new_v4()));
        let db_file = root.join("arcus.db");
        let backup_dir = root.join("backups");
        let conn = open_db(&db_file).unwrap();
        drop(conn);

        let res = run_daily_auto_backup(&db_file, &backup_dir, 0, true).unwrap();
        assert!(res.is_none());
        assert!(list_auto_backups(&backup_dir).unwrap().is_empty());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn wal_backup_and_restore_removes_stale_wal_and_rejects_corrupt() {
        let root = std::env::temp_dir().join(format!("arcus_wal_bak_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let db_file = root.join("arcus.db");
        let backup_file = root.join("arcus-backup.db");
        let corrupt_file = root.join("corrupt.db");
        let no_games_file = root.join("nogames.db");

        // Create a WAL database with a game written and committed (still potentially in WAL).
        let conn = open_db(&db_file).unwrap();
        conn.execute(
            "INSERT INTO games (id, title, sort_title, added_at) VALUES ('g1', 'Chrono Trigger', 'Chrono Trigger', '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();

        // Backup while writer connection is still open in WAL mode.
        let bak_size = backup_database(&db_file, &backup_file).unwrap();
        assert!(bak_size > 0);
        drop(conn);

        // Corrupt source must be rejected.
        std::fs::write(&corrupt_file, b"not a sqlite database").unwrap();
        assert!(restore_database(&corrupt_file, &db_file).is_err());

        // Valid SQLite DB without `games` table must be rejected.
        {
            let ng = Connection::open(&no_games_file).unwrap();
            ng.execute("CREATE TABLE other (id INTEGER)", []).unwrap();
        }
        assert!(restore_database(&no_games_file, &db_file).is_err());

        // Place stale -wal and -shm sidecars and verify restore deletes them and restores data.
        let wal_path = append_path_suffix(&db_file, "-wal");
        let shm_path = append_path_suffix(&db_file, "-shm");
        std::fs::write(&wal_path, b"stale wal").unwrap();
        std::fs::write(&shm_path, b"stale shm").unwrap();

        let restored_size = restore_database(&backup_file, &db_file).unwrap();
        assert!(restored_size > 0);
        assert!(!wal_path.exists(), "stale -wal sidecar must be removed");
        assert!(!shm_path.exists(), "stale -shm sidecar must be removed");

        let conn_after = open_db(&db_file).unwrap();
        let title: String = conn_after
            .query_row("SELECT title FROM games WHERE id = 'g1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(title, "Chrono Trigger");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn unlink_and_update_game_source_invariants() {
        let conn = open_in_memory().unwrap();
        conn.execute(
            "INSERT INTO games (id, title, sort_title, added_at) VALUES ('g1', 'Hades', 'Hades', '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO game_sources (id, game_id, launcher_type, platform_label, is_installed, is_default)
             VALUES ('s1', 'g1', 'steam', 'PC', 1, 1)",
            [],
        )
        .unwrap();

        // Sole source cannot be unlinked.
        let err = unlink_game_source(&conn, "s1").unwrap_err();
        assert!(err.contains("only source"), "unexpected error: {err}");

        // Add second source (non-default).
        conn.execute(
            "INSERT INTO game_sources (id, game_id, launcher_type, platform_label, is_installed, is_default)
             VALUES ('s2', 'g1', 'epic', 'PC', 1, 0)",
            [],
        )
        .unwrap();

        // set_default_game_source with invalid ID must NOT clear s1's default flag.
        assert!(set_default_game_source(&conn, "g1", "nonexistent").is_err());
        let s1_def: i32 = conn
            .query_row("SELECT is_default FROM game_sources WHERE id = 's1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(s1_def, 1);

        // update_game_source setting s2 as default must clear s1.
        let s2 = GameSource {
            id: "s2".into(),
            game_id: "g1".into(),
            launcher_type: "epic".into(),
            external_app_id: None,
            edition_label: None,
            platform_label: "PC".into(),
            emulator_id: None,
            emulator_profile_id: None,
            rom_path: None,
            install_dir: None,
            executable_path: None,
            launch_uri: None,
            install_uri: None,
            launch_args: None,
            is_installed: true,
            is_default: true,
            install_size_bytes: None,
            skip_launcher_override: None,
        };
        update_game_source(&conn, &s2).unwrap();
        let s1_def_after: i32 = conn
            .query_row("SELECT is_default FROM game_sources WHERE id = 's1'", [], |r| r.get(0))
            .unwrap();
        let s2_def_after: i32 = conn
            .query_row("SELECT is_default FROM game_sources WHERE id = 's2'", [], |r| r.get(0))
            .unwrap();
        assert_eq!((s1_def_after, s2_def_after), (0, 1));

        // Unlinking default s2 must promote remaining sibling s1 to default.
        unlink_game_source(&conn, "s2").unwrap();
        let s1_promoted: i32 = conn
            .query_row("SELECT is_default FROM game_sources WHERE id = 's1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(s1_promoted, 1);
    }

    #[test]
    fn migrate_v0_14_1_updates_is_idempotent() {
        let conn = open_in_memory().unwrap();
        conn.execute(
            "DELETE FROM app_settings WHERE key = 'migrated_v0_14_1_updates'",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO categories (id, name, is_smart_filter, filter_rules_json, pin_to_home)
             VALUES ('cat-dropped', 'Dropped', 1, '{\"completion_statuses\":[\"dropped\"]}', 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO categories (id, name, is_smart_filter, filter_rules_json, pin_to_home)
             VALUES ('cat-keep', 'Completed', 1, '{\"completion_statuses\":[\"completed\"]}', 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO emulators (id, name, executable_path, launch_args_template, file_extensions_json, preset_id, auto_update_enabled)
             VALUES ('vita3k', 'Vita3K', 'C:/Vita3K/Vita3K.exe', '--fullscreen \"{rom_path}\"', '[\".vpk\"]', 'vita3k', 1)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO emulator_platforms (id, emulator_id, platform_name, rom_folders_json, scan_subfolders, group_multi_disc, exclude_patterns_json, launch_args_template)
             VALUES ('ep-vita', 'vita3k', 'PS Vita', '[]', 1, 0, '[]', '--fullscreen \"{rom_path}\"')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO emulators (id, name, executable_path, launch_args_template, file_extensions_json, preset_id, auto_update_enabled)
             VALUES ('vita3k-custom', 'Vita3K Custom', 'C:/Vita3K/Vita3K.exe', '--custom \"{rom_path}\"', '[\".vpk\"]', 'vita3k', 1)",
            [],
        )
        .unwrap();

        migrate_v0_14_1_updates(&conn).unwrap();

        let dropped_exists: i64 = conn
            .query_row("SELECT COUNT(*) FROM categories WHERE id = 'cat-dropped'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(dropped_exists, 0);
        let keep_exists: i64 = conn
            .query_row("SELECT COUNT(*) FROM categories WHERE id = 'cat-keep'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(keep_exists, 1);

        let vita_args: String = conn
            .query_row("SELECT launch_args_template FROM emulators WHERE id = 'vita3k'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(vita_args, "-r \"{title_id}\"");
        let vita_plat_args: String = conn
            .query_row("SELECT launch_args_template FROM emulator_platforms WHERE id = 'ep-vita'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(vita_plat_args, "-r \"{title_id}\"");
        let custom_args: String = conn
            .query_row("SELECT launch_args_template FROM emulators WHERE id = 'vita3k-custom'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(custom_args, "--custom \"{rom_path}\"");

        // Running again must be a no-op (idempotent).
        migrate_v0_14_1_updates(&conn).unwrap();
        let vita_args_again: String = conn
            .query_row("SELECT launch_args_template FROM emulators WHERE id = 'vita3k'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(vita_args_again, "-r \"{title_id}\"");
    }

    #[test]
    fn multi_disc_unicode_and_group_key_db2_01() {
        let conn = open_in_memory().unwrap();
        conn.execute(
            "INSERT INTO emulators (id, name, executable_path, launch_args_template, file_extensions_json, preset_id, auto_update_enabled)
             VALUES ('pcsx2', 'PCSX2', 'pcsx2.exe', '\"{rom_path}\"', '[\".iso\"]', 'pcsx2', 0)",
            [],
        )
        .unwrap();
        let d1 = DiscoveredGame {
            title: "Ōkami".to_string(),
            launcher_type: "emulator".to_string(),
            external_app_id: Some("C:\\roms\\Ōkami (Disc 1).iso".to_string()),
            edition_label: None,
            platform_label: "PlayStation 2".to_string(),
            emulator_id: Some("pcsx2".to_string()),
            emulator_profile_id: None,
            rom_path: Some("C:\\roms\\Ōkami (Disc 1).iso".to_string()),
            install_dir: Some("C:\\roms".to_string()),
            executable_path: None,
            launch_uri: None,
            install_uri: None,
            launch_args: None,
            is_installed: true,
            install_size_bytes: None,
            release_date: None,
            controller_support: Some("controller".to_string()),
            multi_disc_group_key: Some("pcsx2|ōkami".to_string()),
        };
        let d2 = DiscoveredGame {
            title: "ōkami".to_string(),
            external_app_id: Some("C:\\roms\\Ōkami (Disc 2).iso".to_string()),
            rom_path: Some("C:\\roms\\Ōkami (Disc 2).iso".to_string()),
            edition_label: Some("Disc 2".to_string()),
            ..d1.clone()
        };
        let g1 = upsert_discovered_game(&conn, &d1).unwrap().unwrap();
        let g2 = upsert_discovered_game(&conn, &d2).unwrap().unwrap();
        assert_eq!(g1, g2);
        assert_eq!(list_sources_for_game(&conn, &g1).unwrap().len(), 2);
    }

    #[test]
    fn upsert_case_insensitive_rom_and_blank_id_db2_02() {
        let conn = open_in_memory().unwrap();
        let g1 = DiscoveredGame {
            title: "Halo".to_string(),
            launcher_type: "xbox".to_string(),
            external_app_id: Some("Microsoft.HaloInfinite_8wekyb3d8bbwe".to_string()),
            edition_label: None,
            platform_label: "PC".to_string(),
            emulator_id: None,
            emulator_profile_id: None,
            rom_path: None,
            install_dir: None,
            executable_path: None,
            launch_uri: None,
            install_uri: None,
            launch_args: None,
            is_installed: true,
            install_size_bytes: None,
            release_date: None,
            controller_support: None,
            multi_disc_group_key: None,
        };
        let g1_lower = DiscoveredGame {
            external_app_id: Some("microsoft.haloinfinite_8wekyb3d8bbwe".to_string()),
            ..g1.clone()
        };
        let id1 = upsert_discovered_game(&conn, &g1).unwrap().unwrap();
        let id2 = upsert_discovered_game(&conn, &g1_lower).unwrap().unwrap();
        assert_eq!(id1, id2);

        // Blank external_app_id should not collide with another blank external_app_id game.
        let b1 = DiscoveredGame {
            title: "Game A".to_string(),
            external_app_id: Some("   ".to_string()),
            ..g1.clone()
        };
        let b2 = DiscoveredGame {
            title: "Game B".to_string(),
            external_app_id: Some("".to_string()),
            ..g1
        };
        let bid1 = upsert_discovered_game(&conn, &b1).unwrap().unwrap();
        let bid2 = upsert_discovered_game(&conn, &b2).unwrap().unwrap();
        assert_ne!(bid1, bid2);
    }

    #[test]
    fn backup_database_rejects_same_path_db2_03() {
        let dir = std::env::temp_dir().join(format!("arcus_db2_03_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_file = dir.join("arcus.db");
        let conn = Connection::open(&db_file).unwrap();
        init_schema(&conn).unwrap();
        drop(conn);

        let err = backup_database(&db_file, &db_file).unwrap_err();
        assert!(err.contains("same file"), "unexpected error: {err}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrate_v0_13_4do_preserves_core_flag_db2_04() {
        let conn = open_in_memory().unwrap();
        conn.execute(
            "INSERT INTO emulators (id, name, executable_path, launch_args_template, file_extensions_json, preset_id, auto_update_enabled)
             VALUES ('ra-3do', 'RetroArch', 'C:\\retroarch.exe', '-L \".\\cores\\4do_libretro.dll\" \"{rom_path}\"', '[\".iso\"]', 'retroarch', 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "DELETE FROM app_settings WHERE key = 'migrated_v0_13_emulator_args'",
            [],
        )
        .unwrap();
        migrate_v0_13_emulator_args(&conn).unwrap();

        let args: String = conn
            .query_row(
                "SELECT launch_args_template FROM emulators WHERE id = 'ra-3do'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(args.contains("4do_libretro.dll"), "lost -L core flag: {args}");
        assert!(args.starts_with("-f "), "missing -f prefix: {args}");
    }

    #[test]
    fn franchise_assignment_preserves_subcollections_and_sanitizes_tm_db2_07_08() {
        let conn = open_in_memory().unwrap();
        let top = create_series(&conn, "BioShock", None, None, None, false).unwrap();
        let sub = create_series(&conn, "Infinite Era", Some(&top.id), None, None, false).unwrap();

        let g1 = create_manual_game(
            &conn,
            &CreateManualGameRequest {
                title: "BioShock Infinite".into(),
                executable_path: "/g/bsi.exe".into(),
                launch_args: None,
                working_dir: None,
                platform_label: Some("PC".into()),
                series_id: Some(sub.id.clone()),
                launcher_type: None,
                external_app_id: None,
            },
        )
        .unwrap();
        conn.execute(
            "UPDATE games SET franchise = 'BioShock™' WHERE id = ?1",
            params![g1.id],
        )
        .unwrap();

        let g2 = create_manual_game(
            &conn,
            &CreateManualGameRequest {
                title: "BioShock".into(),
                executable_path: "/g/bs1.exe".into(),
                launch_args: None,
                working_dir: None,
                platform_label: Some("PC".into()),
                series_id: None,
                launcher_type: None,
                external_app_id: None,
            },
        )
        .unwrap();
        conn.execute(
            "UPDATE games SET franchise = 'BioShock' WHERE id = ?1",
            params![g2.id],
        )
        .unwrap();

        let assigned = assign_game_to_franchise_collection(&conn, &g2.id, "BioShock™")
            .unwrap()
            .unwrap();
        // Should reuse existing "BioShock Collection", not create a duplicate.
        assert_eq!(assigned, top.id);
        // g1 must remain inside its sub-collection!
        let g1_after = get_game(&conn, &g1.id).unwrap().unwrap();
        assert_eq!(g1_after.series_id.as_deref(), Some(sub.id.as_str()));
        assert_eq!(list_series(&conn).unwrap().len(), 2);
    }

    #[test]
    fn recently_played_excludes_hidden_db2_12() {
        let conn = open_in_memory().unwrap();
        let g_vis = create_manual_game(
            &conn,
            &CreateManualGameRequest {
                title: "Visible".into(),
                executable_path: "/g/vis.exe".into(),
                launch_args: None,
                working_dir: None,
                platform_label: Some("PC".into()),
                series_id: None,
                launcher_type: None,
                external_app_id: None,
            },
        )
        .unwrap();
        let g_hid = create_manual_game(
            &conn,
            &CreateManualGameRequest {
                title: "Hidden".into(),
                executable_path: "/g/hid.exe".into(),
                launch_args: None,
                working_dir: None,
                platform_label: Some("PC".into()),
                series_id: None,
                launcher_type: None,
                external_app_id: None,
            },
        )
        .unwrap();
        record_game_launched(&conn, &g_vis.id).unwrap();
        record_game_launched(&conn, &g_hid.id).unwrap();
        conn.execute("UPDATE games SET is_hidden = 1 WHERE id = ?1", params![g_hid.id])
            .unwrap();

        let recent = list_recently_played_games(&conn, 10).unwrap();
        assert_eq!(recent.len(), 1);
        assert_eq!(recent[0].id, g_vis.id);
    }

    #[test]
    fn save_emulator_avoids_pk_collision_across_emulators_db2_15() {
        let conn = open_in_memory().unwrap();
        let p = EmulatorPlatform {
            id: "shared-plat-id".into(),
            emulator_id: "emu-a".into(),
            platform_name: "SNES".into(),
            rom_folders_json: "[]".into(),
            scan_subfolders: false,
            group_multi_disc: false,
            exclude_patterns_json: "[]".into(),
            profile_name: None,
            launch_args_template: None,
            file_extensions_json: None,
        };
        let emu_a = Emulator {
            id: "emu-a".into(),
            name: "Emu A".into(),
            executable_path: "a.exe".into(),
            working_dir: None,
            launch_args_template: "\"{rom_path}\"".into(),
            file_extensions_json: "[]".into(),
            preset_id: None,
            auto_update_enabled: false,
            installed_version: None,
            platforms: Some(vec![p.clone()]),
        };
        let emu_b = Emulator {
            id: "emu-b".into(),
            name: "Emu B".into(),
            executable_path: "b.exe".into(),
            platforms: Some(vec![EmulatorPlatform {
                emulator_id: "emu-b".into(),
                ..p
            }]),
            ..emu_a.clone()
        };
        save_emulator(&conn, &emu_a).unwrap();
        let saved_b = save_emulator(&conn, &emu_b).unwrap();
        let b_plats = saved_b.platforms.unwrap();
        assert_eq!(b_plats.len(), 1);
        assert_ne!(b_plats[0].id, "shared-plat-id");
    }

    #[test]
    fn migrate_v0_14_1_strips_dropped_from_combined_smart_category_db2_21() {
        let conn = open_in_memory().unwrap();
        let cat = create_category(
            &conn,
            "Backlog",
            true,
            Some(r#"["unplayed","dropped"]"#),
            false,
        )
        .unwrap();
        conn.execute(
            "DELETE FROM app_settings WHERE key = 'migrated_v0_14_1_updates'",
            [],
        )
        .unwrap();
        migrate_v0_14_1_updates(&conn).unwrap();

        let rules: String = conn
            .query_row(
                "SELECT filter_rules_json FROM categories WHERE id = ?1",
                params![cat.id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(rules, r#"["unplayed"]"#);
    }

    #[test]
    fn patch_app_settings_preserves_backend_owned_keys_conf_01() {
        let conn = open_in_memory().unwrap();
        let mut s = AppSettings::default();
        s.custom_platform_banners.insert("SNES".into(), "custom.webp".into());
        let st = s.stores.entry("steam".into()).or_default();
        st.enabled = false;
        st.last_synced_at = Some("2026-01-01T00:00:00Z".into());
        save_app_settings(&conn, &s).unwrap();

        let patched = patch_app_settings(
            &conn,
            &serde_json::json!({
                "stores": { "steam": { "enabled": true } }
            }),
        )
        .unwrap();
        assert!(patched.stores["steam"].enabled);
        assert_eq!(
            patched.custom_platform_banners.get("SNES").map(String::as_str),
            Some("custom.webp")
        );
    }

    #[test]
    fn patch_game_source_updates_only_supplied_fields_and_generation_conf_09() {
        let conn = open_in_memory().unwrap();
        conn.execute(
            "INSERT INTO emulators (id, name, executable_path, launch_args_template, file_extensions_json, preset_id, auto_update_enabled)
             VALUES ('emu-1', 'Emu 1', 'e1.exe', '\"{rom_path}\"', '[\".sfc\"]', NULL, 0),
                    ('emu-2', 'Emu 2', 'e2.exe', '\"{rom_path}\"', '[\".iso\"]', NULL, 0)",
            [],
        )
        .unwrap();
        let d = DiscoveredGame {
            title: "Chrono Trigger".into(),
            launcher_type: "emulator".into(),
            external_app_id: Some("C:\\roms\\ct.sfc".into()),
            edition_label: Some("USA".into()),
            platform_label: "SNES".into(),
            emulator_id: Some("emu-1".into()),
            emulator_profile_id: None,
            rom_path: Some("C:\\roms\\ct.sfc".into()),
            install_dir: Some("C:\\roms".into()),
            executable_path: Some("C:\\emu\\snes.exe".into()),
            launch_uri: None,
            install_uri: None,
            launch_args: Some("-f".into()),
            is_installed: true,
            install_size_bytes: None,
            release_date: None,
            controller_support: Some("controller".into()),
            multi_disc_group_key: None,
        };
        let gid = upsert_discovered_game(&conn, &d).unwrap().unwrap();
        let src = list_sources_for_game(&conn, &gid).unwrap().remove(0);

        let patch: crate::models::GameSourcePatch = serde_json::from_value(serde_json::json!({
            "emulator_id": "emu-2",
            "platform_label": "PlayStation 2"
        }))
        .unwrap();
        let updated = patch_game_source(&conn, &src.id, &patch).unwrap();
        assert_eq!(updated.emulator_id.as_deref(), Some("emu-2"));
        assert_eq!(updated.platform_label, "PlayStation 2");
        // Untouched fields preserved
        assert_eq!(updated.edition_label.as_deref(), Some("USA"));
        assert_eq!(updated.launch_args.as_deref(), Some("-f"));
        // Generation recomputed from SNES (gen-4) -> PS2 (gen-6)
        let g_after = get_game(&conn, &gid).unwrap().unwrap();
        assert_eq!(g_after.generation_id.as_deref(), Some("gen-6"));
    }

    #[test]
    fn db01_search_games_fts_splits_punctuation() {
        let conn = open_in_memory().unwrap();
        conn.execute(
            "INSERT INTO games (id, title, sort_title, controller_support, completion_status, is_favorite, is_hidden, added_at)
             VALUES ('g1', 'Half-Life 2', 'Half-Life 2', 'km_only', 'unplayed', 0, 0, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        let hits = search_games_fts(&conn, "Half-Life").unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, "g1");
    }

    #[test]
    fn db04_init_schema_rebuilds_empty_fts_for_existing_games() {
        let conn = Connection::open_in_memory().unwrap();
        configure_connection(&conn).unwrap();
        conn.execute_batch(
            "CREATE TABLE games (
                id TEXT PRIMARY KEY,
                series_id TEXT NULL,
                series_position INTEGER NOT NULL DEFAULT 0,
                title TEXT NOT NULL,
                sort_title TEXT NOT NULL,
                description TEXT NULL,
                release_date TEXT NULL,
                developer TEXT NULL,
                publisher TEXT NULL,
                controller_support TEXT NOT NULL DEFAULT 'km_only',
                completion_status TEXT NOT NULL DEFAULT 'unplayed',
                is_favorite INTEGER NOT NULL DEFAULT 0,
                is_hidden INTEGER NOT NULL DEFAULT 0,
                poster_path TEXT NULL,
                hero_path TEXT NULL,
                logo_path TEXT NULL,
                metadata_json TEXT NULL,
                added_at TEXT NOT NULL,
                is_series_manual_override INTEGER NOT NULL DEFAULT 0
            );
            INSERT INTO games (id, title, sort_title, added_at)
            VALUES ('legacy-1', 'Chrono Trigger', 'Chrono Trigger', '2024-01-01T00:00:00Z');",
        )
        .unwrap();
        init_schema(&conn).unwrap();
        let hits = search_games_fts(&conn, "Chrono").unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, "legacy-1");
    }

    #[test]
    fn db06_migrate_split_cross_source_skips_multi_disc_same_launcher() {
        let conn = open_in_memory().unwrap();
        conn.execute(
            "DELETE FROM app_settings WHERE key = 'migrated_split_cross_source_games_v1'",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO games (id, title, sort_title, controller_support, completion_status, is_favorite, is_hidden, added_at)
             VALUES ('ff7', 'Final Fantasy VII', 'Final Fantasy VII', 'controller', 'unplayed', 0, 0, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO game_sources (id, game_id, launcher_type, platform_label, edition_label, is_installed, is_default)
             VALUES ('s1', 'ff7', 'emulator', 'PlayStation', 'Disc 1', 1, 1),
                    ('s2', 'ff7', 'emulator', 'PlayStation', 'Disc 2', 1, 0)",
            [],
        )
        .unwrap();
        migrate_split_cross_source_games_v1(&conn).unwrap();
        let game_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM games", [], |r| r.get(0))
            .unwrap();
        assert_eq!(game_count, 1);
    }

    #[test]
    fn db08_update_series_rejects_self_parent_and_cycle() {
        let conn = open_in_memory().unwrap();
        let a = create_series(&conn, "Series A", None, None, None, false).unwrap();
        let mut b = create_series(&conn, "Series B", Some(&a.id), None, None, false).unwrap();
        let c = create_series(&conn, "Series C", Some(&b.id), None, None, false).unwrap();

        let mut self_parent = a.clone();
        self_parent.parent_series_id = Some(a.id.clone());
        assert!(update_series(&conn, &self_parent).is_err());

        let mut cyclic = a.clone();
        cyclic.parent_series_id = Some(c.id.clone());
        assert!(update_series(&conn, &cyclic).is_err());

        // Valid reparent succeeds
        b.parent_series_id = None;
        assert!(update_series(&conn, &b).is_ok());
    }

    #[test]
    fn db09_migrate_v0_14_1_preserves_manual_dropped_category() {
        let conn = open_in_memory().unwrap();
        conn.execute(
            "DELETE FROM app_settings WHERE key = 'migrated_v0_14_1_updates'",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO categories (id, name, is_smart_filter, filter_rules_json, pin_to_home)
             VALUES ('cat-manual', 'Dropped', 0, NULL, 0),
                    ('cat-smart', 'Dropped', 1, '[\"dropped\"]', 0)",
            [],
        )
        .unwrap();
        migrate_v0_14_1_updates(&conn).unwrap();
        let manual_exists: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM categories WHERE id = 'cat-manual')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let smart_exists: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM categories WHERE id = 'cat-smart')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(manual_exists);
        assert!(!smart_exists);
    }

    #[test]
    fn db10_delete_unused_series_counts_deep_descendants() {
        let conn = open_in_memory().unwrap();
        let root = create_series(&conn, "Root", None, None, None, false).unwrap();
        let mid = create_series(&conn, "Mid", Some(&root.id), None, None, false).unwrap();
        let leaf = create_series(&conn, "Leaf", Some(&mid.id), None, None, false).unwrap();
        conn.execute(
            "INSERT INTO games (id, series_id, title, sort_title, controller_support, completion_status, is_favorite, is_hidden, added_at)
             VALUES ('g1', ?1, 'G1', 'G1', 'km_only', 'unplayed', 0, 0, '2026-01-01T00:00:00Z'),
                    ('g2', ?1, 'G2', 'G2', 'km_only', 'unplayed', 0, 0, '2026-01-01T00:00:00Z')",
            params![leaf.id],
        )
        .unwrap();
        let deleted = delete_unused_series(&conn).unwrap();
        assert_eq!(deleted, 0);
        let remaining: i64 = conn
            .query_row("SELECT COUNT(*) FROM series", [], |r| r.get(0))
            .unwrap();
        assert_eq!(remaining, 3);
    }

    #[test]
    fn db11_is_auto_backup_filename_strict() {
        assert!(is_auto_backup_filename("arcus-auto-2026-12-30.db"));
        assert!(!is_auto_backup_filename("arcus-auto-2026-02-31.db"));
        assert!(!is_auto_backup_filename("arcus-auto-2026-12-30-extra.db"));
        assert!(!is_auto_backup_filename("arcus-auto-backup.db"));
        assert!(!is_auto_backup_filename("arcus-auto-2026-12-3.db"));
    }

    #[test]
    fn db12_list_missing_file_sources_filters_and_resolves() {
        let conn = open_in_memory().unwrap();
        conn.execute(
            "INSERT INTO games (id, title, sort_title, controller_support, completion_status, is_favorite, is_hidden, added_at)
             VALUES ('g1', 'Uninstalled', 'Uninstalled', 'km_only', 'unplayed', 0, 0, '2026-01-01T00:00:00Z'),
                    ('g2', 'Shell App', 'Shell App', 'km_only', 'unplayed', 0, 0, '2026-01-01T00:00:00Z'),
                    ('g3', 'Missing Quoted', 'Missing Quoted', 'km_only', 'unplayed', 0, 0, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO game_sources (id, game_id, launcher_type, platform_label, executable_path, is_installed, is_default)
             VALUES ('s1', 'g1', 'steam', 'PC', '/nonexistent/uninstalled.exe', 0, 1),
                    ('s2', 'g2', 'xbox', 'PC', 'shell:AppsFolder\\Some.App!Game', 1, 1),
                    ('s3', 'g3', 'custom', 'PC', '\"/nonexistent/quoted.exe\"', 1, 1)",
            [],
        )
        .unwrap();
        let missing = list_missing_file_sources(&conn).unwrap();
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].source_id, "s3");
        assert_eq!(missing[0].executable_path, "/nonexistent/quoted.exe");
    }

    #[test]
    fn db14_assign_game_to_franchise_collection_excludes_manual_override_from_count() {
        let conn = open_in_memory().unwrap();
        conn.execute(
            "INSERT INTO games (id, title, sort_title, franchise, is_series_manual_override, controller_support, completion_status, is_favorite, is_hidden, added_at)
             VALUES ('g1', 'Halo CE', 'Halo CE', 'Halo', 0, 'km_only', 'unplayed', 0, 0, '2026-01-01T00:00:00Z'),
                    ('g2', 'Halo 2', 'Halo 2', 'Halo', 1, 'km_only', 'unplayed', 0, 0, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        let created = assign_game_to_franchise_collection(&conn, "g1", "Halo").unwrap();
        assert!(created.is_none());
    }

    #[test]
    fn db24_member_posters_exclude_hidden_and_sort_null_release_last() {
        let conn = open_in_memory().unwrap();
        let s = create_series(&conn, "Test Series", None, None, None, false).unwrap();
        let cat = create_category(&conn, "Test Cat", false, None, false).unwrap();
        conn.execute(
            "INSERT INTO games (id, series_id, series_position, title, sort_title, release_date, poster_path, is_hidden, controller_support, completion_status, is_favorite, added_at)
             VALUES ('g-null', ?1, 0, 'No Date', 'No Date', NULL, 'null.webp', 0, 'km_only', 'unplayed', 0, '2026-01-01T00:00:00Z'),
                    ('g-1999', ?1, 1, 'Old', 'Old', '1999-01-01', '1999.webp', 0, 'km_only', 'unplayed', 0, '2026-01-01T00:00:00Z'),
                    ('g-hid', ?1, 2, 'Hidden', 'Hidden', '1995-01-01', 'hid.webp', 1, 'km_only', 'unplayed', 0, '2026-01-01T00:00:00Z')",
            params![s.id],
        )
        .unwrap();
        add_games_to_category(&conn, &cat.id, &["g-null".into(), "g-1999".into(), "g-hid".into()])
            .unwrap();
        let sp = get_series_member_posters(&conn, &s.id, 10).unwrap();
        assert_eq!(sp, vec!["1999.webp", "null.webp"]);
        let cp = get_category_member_posters(&conn, &cat.id, 10).unwrap();
        assert_eq!(cp, vec!["null.webp", "1999.webp"]);
    }

    #[test]
    fn db29_save_and_delete_emulator_clear_stale_profile_ids() {
        let conn = open_in_memory().unwrap();
        let emu = Emulator {
            id: "emu-test".into(),
            name: "RetroArch".into(),
            executable_path: "/bin/ra".into(),
            working_dir: None,
            launch_args_template: "\"{rom_path}\"".into(),
            file_extensions_json: "[]".into(),
            preset_id: None,
            auto_update_enabled: false,
            installed_version: None,
            platforms: Some(vec![EmulatorPlatform {
                id: "prof-a".into(),
                emulator_id: "emu-test".into(),
                platform_name: "SNES".into(),
                rom_folders_json: "[]".into(),
                scan_subfolders: false,
                group_multi_disc: true,
                exclude_patterns_json: "[]".into(),
                profile_name: Some("Profile A".into()),
                launch_args_template: None,
                file_extensions_json: None,
            }]),
        };
        save_emulator(&conn, &emu).unwrap();
        conn.execute(
            "INSERT INTO games (id, title, sort_title, controller_support, completion_status, is_favorite, is_hidden, added_at)
             VALUES ('g1', 'SMW', 'SMW', 'controller', 'unplayed', 0, 0, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO game_sources (id, game_id, launcher_type, platform_label, emulator_id, emulator_profile_id, is_installed, is_default)
             VALUES ('s1', 'g1', 'emulator', 'SNES', 'emu-test', 'prof-a', 1, 1)",
            [],
        )
        .unwrap();

        // Save emulator with prof-a removed -> emulator_profile_id cleared to NULL
        let mut emu_no_prof = emu.clone();
        emu_no_prof.platforms = Some(vec![]);
        save_emulator(&conn, &emu_no_prof).unwrap();
        let prof_after_save: Option<String> = conn
            .query_row(
                "SELECT emulator_profile_id FROM game_sources WHERE id = 's1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(prof_after_save, None);

        // Re-set prof and delete emulator -> emulator_profile_id cleared to NULL
        conn.execute(
            "UPDATE game_sources SET emulator_profile_id = 'prof-a' WHERE id = 's1'",
            [],
        )
        .unwrap();
        delete_emulator(&conn, "emu-test").unwrap();
        let prof_after_del: Option<String> = conn
            .query_row(
                "SELECT emulator_profile_id FROM game_sources WHERE id = 's1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(prof_after_del, None);
    }

    #[test]
    fn delete_category_prunes_sidebar_layout_hidden_categories() {
        let conn = Connection::open_in_memory().unwrap();
        init_schema(&conn).unwrap();

        conn.execute(
            "INSERT INTO categories (id, name, is_smart_filter) VALUES ('cat-keep', 'Keep', 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO categories (id, name, is_smart_filter) VALUES ('cat-del', 'Delete Me', 0)",
            [],
        )
        .unwrap();
        let settings_json = serde_json::json!({
            "sidebar_layout": {
                "hidden_categories": ["cat-keep", "cat-del"],
                "pinned_categories": ["cat-del", "cat-keep"],
                "category_order": ["cat-keep", "cat-del"]
            }
        })
        .to_string();
        conn.execute(
            "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
            params![settings_json],
        )
        .unwrap();

        delete_category(&conn, "cat-del").unwrap();

        let err = delete_category(&conn, "cat-del").unwrap_err();
        assert!(err.contains("Category not found: cat-del"));

        let saved: String = conn
            .query_row(
                "SELECT value_json FROM app_settings WHERE key = 'app_settings'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let val: serde_json::Value = serde_json::from_str(&saved).unwrap();
        assert_eq!(
            val["sidebar_layout"]["hidden_categories"],
            serde_json::json!(["cat-keep"])
        );
        assert_eq!(
            val["sidebar_layout"]["pinned_categories"],
            serde_json::json!(["cat-keep"])
        );
        assert_eq!(
            val["sidebar_layout"]["category_order"],
            serde_json::json!(["cat-keep"])
        );
    }

    #[test]
    fn migrate_v0_14_4_updates_prunes_and_normalizes_idempotently() {
        let conn = Connection::open_in_memory().unwrap();
        init_schema(&conn).unwrap();

        // Reset migration marker so we can simulate a pre-v0.14.4 database.
        conn.execute(
            "DELETE FROM app_settings WHERE key = 'migrated_v0_14_4_updates'",
            [],
        )
        .unwrap();

        conn.execute(
            "INSERT INTO categories (id, name, is_smart_filter) VALUES ('cat-valid', 'Valid', 0)",
            [],
        )
        .unwrap();
        let settings_json = serde_json::json!({
            "sidebar_layout": {
                "hidden_categories": ["cat-valid", "cat-orphan-uuid"],
                "categories_order": ["cat-valid", "cat-orphan-uuid"],
                "pinned_categories": ["cat-valid", "cat-orphan-uuid"],
                "category_order": ["cat-valid", "cat-orphan-uuid"],
                "nav_order": ["home", "library", "collections"],
                "hidden_nav": ["favorites"],
                "sources_order": ["steam", "gog"],
                "hidden_sources": ["epic"]
            }
        })
        .to_string();
        conn.execute(
            "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
            params![settings_json],
        )
        .unwrap();

        conn.execute(
            "INSERT INTO games (id, title, sort_title, release_date, controller_support, completion_status, is_favorite, is_hidden, added_at)
             VALUES ('g-dmy', 'Game DMY', 'Game DMY', '3 Aug, 2020', 'none', 'unplayed', 0, 0, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO games (id, title, sort_title, release_date, controller_support, completion_status, is_favorite, is_hidden, added_at)
             VALUES ('g-dot', 'Game Dot', 'Game Dot', '2008.04.08', 'none', 'unplayed', 0, 0, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO games (id, title, sort_title, release_date, controller_support, completion_status, is_favorite, is_hidden, added_at)
             VALUES ('g-iso', 'Game ISO', 'Game ISO', '2021-11-05', 'none', 'unplayed', 0, 0, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();

        migrate_v0_14_4_updates(&conn).unwrap();

        let saved: String = conn
            .query_row(
                "SELECT value_json FROM app_settings WHERE key = 'app_settings'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let val: serde_json::Value = serde_json::from_str(&saved).unwrap();
        assert_eq!(
            val["sidebar_layout"]["hidden_categories"],
            serde_json::json!(["cat-valid"])
        );
        assert_eq!(
            val["sidebar_layout"]["categories_order"],
            serde_json::json!(["cat-valid"])
        );
        assert_eq!(
            val["sidebar_layout"]["pinned_categories"],
            serde_json::json!(["cat-valid"])
        );
        assert_eq!(
            val["sidebar_layout"]["category_order"],
            serde_json::json!(["cat-valid"])
        );
        // DB-01: Non-category arrays must survive intact.
        assert_eq!(
            val["sidebar_layout"]["nav_order"],
            serde_json::json!(["home", "library", "collections"])
        );
        assert_eq!(
            val["sidebar_layout"]["hidden_nav"],
            serde_json::json!(["favorites"])
        );
        assert_eq!(
            val["sidebar_layout"]["sources_order"],
            serde_json::json!(["steam", "gog"])
        );
        assert_eq!(
            val["sidebar_layout"]["hidden_sources"],
            serde_json::json!(["epic"])
        );

        let get_rd = |id: &str| -> String {
            conn.query_row(
                "SELECT release_date FROM games WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert_eq!(get_rd("g-dmy"), "2020-08-03");
        assert_eq!(get_rd("g-dot"), "2008-04-08");
        assert_eq!(get_rd("g-iso"), "2021-11-05");

        let marker: String = conn
            .query_row(
                "SELECT value_json FROM app_settings WHERE key = 'migrated_v0_14_4_updates'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(marker, "true");

        // Re-running migration must be a no-op (gated by marker).
        conn.execute(
            "UPDATE games SET release_date = '1 Jan, 1999' WHERE id = 'g-iso'",
            [],
        )
        .unwrap();
        migrate_v0_14_4_updates(&conn).unwrap();
        assert_eq!(get_rd("g-iso"), "1 Jan, 1999");
    }

    #[test]
    fn db02_patch_app_settings_rejects_invalid_value_without_resetting() {
        let conn = open_in_memory().unwrap();
        let mut initial = AppSettings::default();
        initial.close_to_tray = false;
        save_app_settings(&conn, &initial).unwrap();

        let bad_null = serde_json::json!({ "close_to_tray": null });
        assert!(patch_app_settings(&conn, &bad_null).is_err());
        assert!(!get_app_settings(&conn).unwrap().close_to_tray);

        let bad_type = serde_json::json!({ "close_to_tray": "not-a-bool" });
        assert!(patch_app_settings(&conn, &bad_type).is_err());
        assert!(!get_app_settings(&conn).unwrap().close_to_tray);
    }

    #[test]
    fn db03_normalize_external_app_id_for_lookup_uses_ascii_lowercase() {
        assert_eq!(
            normalize_external_app_id_for_lookup("emulator", "C:/Roms/Pokémon/É.iso").as_deref(),
            Some("c:\\roms\\pokémon\\É.iso")
        );
        assert_eq!(
            normalize_external_app_id_for_lookup("xbox", "Microsoft.Halo_8WEKYB3D8BBWE!App")
                .as_deref(),
            Some("microsoft.halo_8wekyb3d8bbwe!app")
        );
    }

    #[test]
    fn db04_reconcile_store_installed_state_normalizes_xbox_case() {
        let conn = open_in_memory().unwrap();
        conn.execute(
            "INSERT INTO games (id, title, sort_title, controller_support, completion_status, is_favorite, is_hidden, added_at)
             VALUES ('gx', 'Halo', 'Halo', 'none', 'unplayed', 0, 0, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO game_sources (id, game_id, launcher_type, external_app_id, platform_label, install_dir, is_installed, is_default)
             VALUES ('sx', 'gx', 'xbox', 'Microsoft.Halo_8WEKYB3D8BBWE!App', 'PC', 'C:\\XboxGames\\Halo', 1, 1)",
            [],
        )
        .unwrap();

        let unmarked = reconcile_store_installed_state(
            &conn,
            "xbox",
            &["microsoft.halo_8wekyb3d8bbwe!app".to_string()],
        )
        .unwrap();
        assert_eq!(unmarked, 0);

        let (is_installed, install_dir): (i32, Option<String>) = conn
            .query_row(
                "SELECT is_installed, install_dir FROM game_sources WHERE id = 'sx'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(is_installed, 1);
        assert_eq!(install_dir.as_deref(), Some("C:\\XboxGames\\Halo"));
    }

    #[test]
    fn db05_patch_game_source_promotes_sibling_or_keeps_self_default() {
        let conn = open_in_memory().unwrap();
        conn.execute(
            "INSERT INTO games (id, title, sort_title, controller_support, completion_status, is_favorite, is_hidden, added_at)
             VALUES ('g1', 'Solo', 'Solo', 'none', 'unplayed', 0, 0, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO game_sources (id, game_id, launcher_type, platform_label, is_installed, is_default)
             VALUES ('s1', 'g1', 'steam', 'PC', 1, 1)",
            [],
        )
        .unwrap();

        let clear_default = crate::models::GameSourcePatch {
            is_default: Some(false),
            ..Default::default()
        };
        let patched = patch_game_source(&conn, "s1", &clear_default).unwrap();
        assert!(patched.is_default, "sole source must stay default");

        // Add a sibling source and clear default on s1 -> s2 must be promoted.
        conn.execute(
            "INSERT INTO game_sources (id, game_id, launcher_type, platform_label, is_installed, is_default)
             VALUES ('s2', 'g1', 'gog', 'PC', 1, 0)",
            [],
        )
        .unwrap();
        patch_game_source(&conn, "s1", &clear_default).unwrap();
        let s1_def: i32 = conn
            .query_row("SELECT is_default FROM game_sources WHERE id = 's1'", [], |r| r.get(0))
            .unwrap();
        let s2_def: i32 = conn
            .query_row("SELECT is_default FROM game_sources WHERE id = 's2'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(s1_def, 0);
        assert_eq!(s2_def, 1);
    }

    #[test]
    fn db12_migrate_v0_14_1_strips_dropped_from_completion_statuses_non_dropped_name() {
        let conn = open_in_memory().unwrap();
        conn.execute(
            "DELETE FROM app_settings WHERE key = 'migrated_v0_14_1_updates'",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO categories (id, name, is_smart_filter, filter_rules_json)
             VALUES ('cat-mix', 'Backlog Mix', 1, '{\"completion_statuses\":[\"unplayed\",\"dropped\"]}')",
            [],
        )
        .unwrap();

        migrate_v0_14_1_updates(&conn).unwrap();

        let updated: String = conn
            .query_row(
                "SELECT filter_rules_json FROM categories WHERE id = 'cat-mix'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let val: serde_json::Value = serde_json::from_str(&updated).unwrap();
        assert_eq!(val["completion_statuses"], serde_json::json!(["unplayed"]));
    }

    #[test]
    fn db15_xbox_blacklist_is_ascii_case_insensitive() {
        let conn = open_in_memory().unwrap();
        add_blacklisted_item(
            &conn,
            "xbox",
            "Microsoft.Halo_8WEKYB3D8BBWE!App",
            "Halo",
        )
        .unwrap();
        assert!(is_blacklisted(&conn, "xbox", "microsoft.halo_8wekyb3d8bbwe!app").unwrap());
        assert!(is_blacklisted(&conn, "XBOX", "MICROSOFT.HALO_8WEKYB3D8BBWE!APP").unwrap());
    }

    #[test]
    fn db16_delete_series_reparents_direct_children_to_grandparent() {
        let conn = open_in_memory().unwrap();
        conn.execute(
            "INSERT INTO series (id, name, sort_title, parent_series_id) VALUES ('sA', 'A', 'A', NULL)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO series (id, name, sort_title, parent_series_id) VALUES ('sB', 'B', 'B', 'sA')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO series (id, name, sort_title, parent_series_id) VALUES ('sC', 'C', 'C', 'sB')",
            [],
        )
        .unwrap();

        delete_series(&conn, "sB").unwrap();

        let c_parent: Option<String> = conn
            .query_row(
                "SELECT parent_series_id FROM series WHERE id = 'sC'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(c_parent.as_deref(), Some("sA"));
    }

    #[test]
    fn core02_get_app_settings_includes_emulator_last_game_count() {
        let conn = open_in_memory().unwrap();
        for (gid, sid) in [("ge1", "se1"), ("ge2", "se2")] {
            conn.execute(
                "INSERT INTO games (id, title, sort_title, controller_support, completion_status, is_favorite, is_hidden, added_at)
                 VALUES (?1, ?1, ?1, 'controller', 'unplayed', 0, 0, '2026-01-01T00:00:00Z')",
                params![gid],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO game_sources (id, game_id, launcher_type, platform_label, is_installed, is_default)
                 VALUES (?1, ?2, 'emulator', 'PS2', 1, 1)",
                params![sid, gid],
            )
            .unwrap();
        }
        let settings = get_app_settings(&conn).unwrap();
        assert_eq!(
            settings.stores.get("emulator").map(|c| c.last_game_count),
            Some(2)
        );
    }

    #[test]
    fn db10_update_category_clears_items_when_converted_to_smart_filter() {
        let conn = open_in_memory().unwrap();
        conn.execute(
            "INSERT INTO games (id, title, sort_title, controller_support, completion_status, is_favorite, is_hidden, added_at)
             VALUES ('gc1', 'CatGame', 'CatGame', 'none', 'unplayed', 0, 0, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        let cat = create_category(&conn, "ManualCat", false, None, false).unwrap();
        conn.execute(
            "INSERT INTO category_items (category_id, game_id) VALUES (?1, 'gc1')",
            params![cat.id],
        )
        .unwrap();
        let updated = Category {
            is_smart_filter: true,
            filter_rules_json: Some("{}".to_string()),
            ..cat.clone()
        };
        update_category(&conn, &updated).unwrap();
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM category_items WHERE category_id = ?1",
                params![cat.id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 0);
    }

    #[test]
    fn db11_save_emulator_regenerates_duplicate_platform_ids() {
        let conn = open_in_memory().unwrap();
        let emu = Emulator {
            id: "emu-dup".to_string(),
            name: "DupEmu".to_string(),
            executable_path: "C:\\emu.exe".to_string(),
            working_dir: None,
            launch_args_template: "\"{rom_path}\"".to_string(),
            file_extensions_json: "[\".iso\"]".to_string(),
            preset_id: None,
            auto_update_enabled: false,
            installed_version: None,
            platforms: Some(vec![
                EmulatorPlatform {
                    id: "same-pid".to_string(),
                    emulator_id: "emu-dup".to_string(),
                    platform_name: "PS1".to_string(),
                    rom_folders_json: "[]".to_string(),
                    scan_subfolders: true,
                    group_multi_disc: true,
                    exclude_patterns_json: "[]".to_string(),
                    profile_name: Some("P1".to_string()),
                    launch_args_template: None,
                    file_extensions_json: None,
                },
                EmulatorPlatform {
                    id: "same-pid".to_string(),
                    emulator_id: "emu-dup".to_string(),
                    platform_name: "PS2".to_string(),
                    rom_folders_json: "[]".to_string(),
                    scan_subfolders: true,
                    group_multi_disc: true,
                    exclude_patterns_json: "[]".to_string(),
                    profile_name: Some("P2".to_string()),
                    launch_args_template: None,
                    file_extensions_json: None,
                },
            ]),
        };
        save_emulator(&conn, &emu).unwrap();
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM emulator_platforms WHERE emulator_id = 'emu-dup'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 2);
    }
}
