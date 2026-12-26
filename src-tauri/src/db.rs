//! Arcus SQLite Database Layer
//!
//! Configured for instant startup and low memory footprint:
//! - WAL journaling
//! - Foreign keys ON
//! - `synchronous = NORMAL`
//! - `temp_store = MEMORY`
//! - FTS5 full-text search index kept in sync via triggers
//! - `is_series_manual_override` and `is_manual_override` flags protect user edits from Smart Match.

use crate::models::{
    AppSettings, BlacklistedItem, Category, CategoryItem, CreateManualGameRequest, DiscoveredGame,
    Emulator, EmulatorPlatform, Game, GameSource, LibraryPayload, PlaySession, Series,
    SmartMatchResult, StoreSyncStatus, SyncStatus,
};
use crate::smart_match;
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use uuid::Uuid;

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
    init_schema(&conn)?;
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
            collapse_in_library INTEGER NOT NULL DEFAULT 1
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
            scan_subfolders INTEGER NOT NULL DEFAULT 1,
            group_multi_disc INTEGER NOT NULL DEFAULT 1,
            exclude_patterns_json TEXT NOT NULL DEFAULT '[]'
        );

        CREATE TABLE IF NOT EXISTS game_sources (
            id TEXT PRIMARY KEY,
            game_id TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE,
            launcher_type TEXT NOT NULL,
            external_app_id TEXT NULL,
            edition_label TEXT NULL,
            platform_label TEXT NOT NULL DEFAULT 'PC',
            emulator_id TEXT NULL REFERENCES emulators(id) ON DELETE SET NULL,
            rom_path TEXT NULL,
            install_dir TEXT NULL,
            executable_path TEXT NULL,
            launch_uri TEXT NULL,
            install_uri TEXT NULL,
            launch_args TEXT NULL,
            is_installed INTEGER NOT NULL DEFAULT 0,
            is_default INTEGER NOT NULL DEFAULT 0,
            install_size_bytes INTEGER NULL
        );

        CREATE TABLE IF NOT EXISTS play_sessions (
            id TEXT PRIMARY KEY,
            game_id TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE,
            source_id TEXT NOT NULL REFERENCES game_sources(id) ON DELETE CASCADE,
            started_at TEXT NOT NULL,
            ended_at TEXT NULL,
            duration_sec INTEGER NOT NULL DEFAULT 0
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
        CREATE INDEX IF NOT EXISTS idx_games_last_played ON games(last_played_at);
        CREATE INDEX IF NOT EXISTS idx_games_hidden ON games(is_hidden);
        CREATE INDEX IF NOT EXISTS idx_sources_game ON game_sources(game_id);
        CREATE INDEX IF NOT EXISTS idx_sources_launcher_ext ON game_sources(launcher_type, external_app_id);
        CREATE INDEX IF NOT EXISTS idx_sources_rom_path ON game_sources(rom_path);
        CREATE INDEX IF NOT EXISTS idx_emu_platforms_emu ON emulator_platforms(emulator_id);
        CREATE INDEX IF NOT EXISTS idx_play_sessions_game ON play_sessions(game_id);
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

        CREATE TRIGGER IF NOT EXISTS games_fts_au AFTER UPDATE ON games BEGIN
            INSERT INTO games_fts(games_fts, rowid, id, title, description, developer, publisher)
            VALUES ('delete', old.rowid, old.id, old.title, COALESCE(old.description, ''), COALESCE(old.developer, ''), COALESCE(old.publisher, ''));
            INSERT INTO games_fts(rowid, id, title, description, developer, publisher)
            VALUES (new.rowid, new.id, new.title, COALESCE(new.description, ''), COALESCE(new.developer, ''), COALESCE(new.publisher, ''));
        END;
        ",
    )
    .map_err(|e| format!("Failed to initialize SQLite schema: {}", e))
}

fn now_iso() -> String {
    Utc::now().to_rfc3339()
}

pub fn make_sort_title(title: &str) -> String {
    let trimmed = title.trim();
    let lower = trimmed.to_ascii_lowercase();
    for article in ["the ", "a ", "an "] {
        if lower.starts_with(article) && trimmed.len() > article.len() {
            return trimmed[article.len()..].to_string();
        }
    }
    trimmed.to_string()
}

// ---------------------------------------------------------------------------
// Library Load & Search
// ---------------------------------------------------------------------------

pub fn load_library_payload(conn: &Connection) -> Result<LibraryPayload, String> {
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
    let settings = get_app_settings(conn)?;

    Ok(LibraryPayload {
        games,
        series,
        categories,
        category_items,
        emulators,
        settings,
        banner_summary: None, // Populated by command handler from artwork::load_banner_summary
    })
}

pub fn search_games_fts(conn: &Connection, query: &str) -> Result<Vec<Game>, String> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return list_games(conn, true);
    }

    // Build safe prefix FTS5 query
    let sanitized: Vec<String> = trimmed
        .split_whitespace()
        .map(|tok| {
            let clean: String = tok.chars().filter(|c| c.is_alphanumeric()).collect();
            format!("\"{}\"*", clean)
        })
        .filter(|s| s != "\"\"*")
        .collect();

    if sanitized.is_empty() {
        return Ok(vec![]);
    }
    let fts_query = sanitized.join(" AND ");

    let mut stmt = conn
        .prepare(
            "SELECT g.id, g.series_id, g.series_position, g.title, g.sort_title, g.description,
                    g.release_date, g.developer, g.publisher, g.controller_support,
                    g.completion_status, g.is_favorite, g.is_hidden, g.total_playtime_sec,
                    g.last_played_at, g.poster_path, g.hero_path, g.logo_path, g.metadata_json,
                    g.added_at, g.is_series_manual_override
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
                    is_manual_override, collapse_in_library
             FROM series
             ORDER BY sort_position ASC, sort_title ASC",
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
    let id = Uuid::new_v4().to_string();
    let sort_title = make_sort_title(name);
    let display_mode = display_mode.unwrap_or("cards");
    let sort_mode = sort_mode.unwrap_or("release_date");
    let sort_position: i32 = conn
        .query_row("SELECT COALESCE(MAX(sort_position), -1) + 1 FROM series", [], |r| r.get(0))
        .unwrap_or(0);

    conn.execute(
        "INSERT INTO series (
            id, parent_series_id, name, sort_title, display_mode, sort_mode,
            sort_position, is_manual_override, collapse_in_library
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1)",
        params![
            id,
            parent_series_id,
            name,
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
        name: name.to_string(),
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
    })
}

pub fn update_series(conn: &Connection, series: &Series) -> Result<(), String> {
    conn.execute(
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
            collapse_in_library = ?14
         WHERE id = ?1",
        params![
            series.id,
            series.parent_series_id,
            series.name,
            series.sort_title,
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
        ],
    )
    .map_err(|e| format!("Failed to update series: {}", e))?;
    Ok(())
}

/// Promotes a Sub-Series out of its parent Main Series into an independent top-level Series card.
pub fn unmerge_sub_series(conn: &Connection, series_id: &str) -> Result<(), String> {
    conn.execute(
        "UPDATE series SET parent_series_id = NULL, is_manual_override = 1 WHERE id = ?1",
        params![series_id],
    )
    .map_err(|e| format!("Failed to unmerge sub-series: {}", e))?;
    Ok(())
}

pub fn delete_series(conn: &Connection, series_id: &str) -> Result<(), String> {
    conn.execute(
        "UPDATE series SET parent_series_id = NULL WHERE parent_series_id = ?1",
        params![series_id],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "UPDATE games SET series_id = NULL WHERE series_id = ?1",
        params![series_id],
    )
    .map_err(|e| e.to_string())?;
    conn.execute("DELETE FROM series WHERE id = ?1", params![series_id])
        .map_err(|e| format!("Failed to delete series: {}", e))?;
    Ok(())
}

pub fn get_series_member_posters(
    conn: &Connection,
    series_id: &str,
    limit: usize,
) -> Result<Vec<String>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT g.poster_path
             FROM games g
             LEFT JOIN series s ON g.series_id = s.id
             WHERE (g.series_id = ?1 OR s.parent_series_id = ?1)
               AND g.poster_path IS NOT NULL
               AND g.poster_path != ''
             ORDER BY g.release_date ASC, g.series_position ASC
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
                completion_status, is_favorite, is_hidden, total_playtime_sec,
                last_played_at, poster_path, hero_path, logo_path, metadata_json,
                added_at, is_series_manual_override
         FROM games ORDER BY sort_title ASC"
    } else {
        "SELECT id, series_id, series_position, title, sort_title, description,
                release_date, developer, publisher, controller_support,
                completion_status, is_favorite, is_hidden, total_playtime_sec,
                last_played_at, poster_path, hero_path, logo_path, metadata_json,
                added_at, is_series_manual_override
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
                    completion_status, is_favorite, is_hidden, total_playtime_sec,
                    last_played_at, poster_path, hero_path, logo_path, metadata_json,
                    added_at, is_series_manual_override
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

fn map_game_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Game> {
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
        controller_support: row.get(9)?,
        completion_status: row.get(10)?,
        is_favorite: row.get::<_, i32>(11)? != 0,
        is_hidden: row.get::<_, i32>(12)? != 0,
        total_playtime_sec: row.get(13)?,
        last_played_at: row.get(14)?,
        poster_path: row.get(15)?,
        hero_path: row.get(16)?,
        logo_path: row.get(17)?,
        metadata_json: row.get(18)?,
        added_at: row.get(19)?,
        is_series_manual_override: row.get::<_, i32>(20)? != 0,
        sources: None,
    })
}

pub fn create_manual_game(conn: &Connection, req: &CreateManualGameRequest) -> Result<Game, String> {
    let game_id = Uuid::new_v4().to_string();
    let source_id = Uuid::new_v4().to_string();
    let sort_title = make_sort_title(&req.title);
    let added_at = now_iso();
    let platform = req.platform_label.as_deref().unwrap_or("PC");
    let install_dir = req
        .working_dir
        .clone()
        .or_else(|| Path::new(&req.executable_path).parent().map(|p| p.to_string_lossy().to_string()));

    conn.execute(
        "INSERT INTO games (
            id, series_id, series_position, title, sort_title, controller_support,
            completion_status, is_favorite, is_hidden, total_playtime_sec, added_at,
            is_series_manual_override
         ) VALUES (?1, ?2, 0, ?3, ?4, 'full', 'unplayed', 0, 0, 0, ?5, ?6)",
        params![
            game_id,
            req.series_id,
            req.title,
            sort_title,
            added_at,
            if req.series_id.is_some() { 1 } else { 0 }
        ],
    )
    .map_err(|e| format!("Failed to create manual game: {}", e))?;

    conn.execute(
        "INSERT INTO game_sources (
            id, game_id, launcher_type, platform_label, install_dir, executable_path,
            launch_args, is_installed, is_default
         ) VALUES (?1, ?2, 'custom', ?3, ?4, ?5, ?6, 1, 1)",
        params![
            source_id,
            game_id,
            platform,
            install_dir,
            req.executable_path,
            req.launch_args
        ],
    )
    .map_err(|e| format!("Failed to create manual game source: {}", e))?;

    get_game(conn, &game_id)?.ok_or_else(|| "Created game not found".to_string())
}

pub fn update_game(conn: &Connection, game: &Game) -> Result<(), String> {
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
            total_playtime_sec = ?14,
            last_played_at = ?15,
            poster_path = ?16,
            hero_path = ?17,
            logo_path = ?18,
            metadata_json = ?19,
            is_series_manual_override = ?20
         WHERE id = ?1",
        params![
            game.id,
            game.series_id,
            game.series_position,
            game.title,
            game.sort_title,
            game.description,
            game.release_date,
            game.developer,
            game.publisher,
            game.controller_support,
            game.completion_status,
            if game.is_favorite { 1 } else { 0 },
            if game.is_hidden { 1 } else { 0 },
            game.total_playtime_sec,
            game.last_played_at,
            game.poster_path,
            game.hero_path,
            game.logo_path,
            game.metadata_json,
            if game.is_series_manual_override { 1 } else { 0 },
        ],
    )
    .map_err(|e| format!("Failed to update game: {}", e))?;
    Ok(())
}

/// Removes a game entry from SQLite ONLY. Never deletes any files on disk.
pub fn delete_game_from_db(conn: &Connection, game_id: &str) -> Result<(), String> {
    conn.execute("DELETE FROM games WHERE id = ?1", params![game_id])
        .map_err(|e| format!("Failed to delete game from database: {}", e))?;
    Ok(())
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

pub fn reorder_games_in_series(conn: &Connection, ordered_game_ids: &[String]) -> Result<(), String> {
    for (idx, gid) in ordered_game_ids.iter().enumerate() {
        conn.execute(
            "UPDATE games SET series_position = ?2 WHERE id = ?1",
            params![gid, idx as i32],
        )
        .map_err(|e| format!("Failed to reorder game: {}", e))?;
    }
    Ok(())
}

pub fn set_games_hidden(conn: &Connection, game_ids: &[String], is_hidden: bool) -> Result<(), String> {
    let flag = if is_hidden { 1 } else { 0 };
    for gid in game_ids {
        conn.execute("UPDATE games SET is_hidden = ?2 WHERE id = ?1", params![gid, flag])
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn set_games_completion_status(
    conn: &Connection,
    game_ids: &[String],
    status: &str,
) -> Result<(), String> {
    for gid in game_ids {
        conn.execute(
            "UPDATE games SET completion_status = ?2 WHERE id = ?1",
            params![gid, status],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Inserts or merges a discovered game from a store or emulator scan.
/// Skips blacklisted items and uses release-date-aware duplicate merging.
pub fn upsert_discovered_game(conn: &Connection, discovered: &DiscoveredGame) -> Result<Option<String>, String> {
    let blacklist_type = if discovered.launcher_type == "emulator" {
        "rom"
    } else {
        discovered.launcher_type.as_str()
    };
    let identifier = discovered
        .external_app_id
        .as_deref()
        .or(discovered.rom_path.as_deref())
        .unwrap_or(discovered.title.as_str());

    if is_blacklisted(conn, blacklist_type, identifier)? {
        return Ok(None);
    }

    // 1. Check exact existing source match
    let existing_source_game: Option<(String, String)> = if let Some(ext_id) = &discovered.external_app_id {
        conn.query_row(
            "SELECT id, game_id FROM game_sources WHERE launcher_type = ?1 AND external_app_id = ?2 LIMIT 1",
            params![discovered.launcher_type, ext_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?
    } else if let Some(rom) = &discovered.rom_path {
        conn.query_row(
            "SELECT id, game_id FROM game_sources WHERE rom_path = ?1 LIMIT 1",
            params![rom],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?
    } else {
        None
    };

    if let Some((source_id, game_id)) = existing_source_game {
        conn.execute(
            "UPDATE game_sources SET
                is_installed = ?2,
                install_dir = COALESCE(?3, install_dir),
                executable_path = COALESCE(?4, executable_path),
                launch_uri = COALESCE(?5, launch_uri),
                install_uri = COALESCE(?6, install_uri),
                install_size_bytes = COALESCE(?7, install_size_bytes)
             WHERE id = ?1",
            params![
                source_id,
                if discovered.is_installed { 1 } else { 0 },
                discovered.install_dir,
                discovered.executable_path,
                discovered.launch_uri,
                discovered.install_uri,
                discovered.install_size_bytes,
            ],
        )
        .map_err(|e| e.to_string())?;

        if let Some(pt) = discovered.playtime_sec {
            conn.execute(
                "UPDATE games SET total_playtime_sec = MAX(total_playtime_sec, ?2) WHERE id = ?1",
                params![game_id, pt],
            )
            .map_err(|e| e.to_string())?;
        }
        return Ok(Some(game_id));
    }

    // 2. Check release-date-aware duplicate merge across different launchers
    let mut target_game_id: Option<String> = None;
    if discovered.launcher_type != "emulator" {
        let existing_games = list_games(conn, true)?;
        for g in existing_games {
            if smart_match::should_merge_as_duplicate(
                &g.title,
                g.release_date.as_deref(),
                &discovered.title,
                discovered.release_date.as_deref(),
            ) {
                target_game_id = Some(g.id);
                break;
            }
        }
    }

    let is_new_game = target_game_id.is_none();
    let game_id = target_game_id.unwrap_or_else(|| Uuid::new_v4().to_string());

    if is_new_game {
        let sort_title = make_sort_title(&discovered.title);
        let controller = discovered
            .controller_support
            .as_deref()
            .unwrap_or(if discovered.launcher_type == "emulator" { "full" } else { "full" });
        conn.execute(
            "INSERT INTO games (
                id, title, sort_title, release_date, controller_support,
                completion_status, is_favorite, is_hidden, total_playtime_sec, added_at,
                is_series_manual_override
             ) VALUES (?1, ?2, ?3, ?4, ?5, 'unplayed', 0, 0, ?6, ?7, 0)",
            params![
                game_id,
                discovered.title,
                sort_title,
                discovered.release_date,
                controller,
                discovered.playtime_sec.unwrap_or(0),
                now_iso(),
            ],
        )
        .map_err(|e| format!("Failed to insert discovered game: {}", e))?;
    }

    let source_id = Uuid::new_v4().to_string();
    conn.execute(
        "INSERT INTO game_sources (
            id, game_id, launcher_type, external_app_id, edition_label, platform_label,
            emulator_id, rom_path, install_dir, executable_path, launch_uri, install_uri,
            launch_args, is_installed, is_default, install_size_bytes
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
        params![
            source_id,
            game_id,
            discovered.launcher_type,
            discovered.external_app_id,
            discovered.edition_label,
            discovered.platform_label,
            discovered.emulator_id,
            discovered.rom_path,
            discovered.install_dir,
            discovered.executable_path,
            discovered.launch_uri,
            discovered.install_uri,
            discovered.launch_args,
            if discovered.is_installed { 1 } else { 0 },
            if is_new_game { 1 } else { 0 },
            discovered.install_size_bytes,
        ],
    )
    .map_err(|e| format!("Failed to insert game source: {}", e))?;

    Ok(Some(game_id))
}

// ---------------------------------------------------------------------------
// Game Sources CRUD
// ---------------------------------------------------------------------------

pub fn list_all_sources(conn: &Connection) -> Result<Vec<GameSource>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, game_id, launcher_type, external_app_id, edition_label, platform_label,
                    emulator_id, rom_path, install_dir, executable_path, launch_uri, install_uri,
                    launch_args, is_installed, is_default, install_size_bytes
             FROM game_sources ORDER BY is_default DESC, is_installed DESC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], map_source_row)
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

pub fn list_sources_for_game(conn: &Connection, game_id: &str) -> Result<Vec<GameSource>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, game_id, launcher_type, external_app_id, edition_label, platform_label,
                    emulator_id, rom_path, install_dir, executable_path, launch_uri, install_uri,
                    launch_args, is_installed, is_default, install_size_bytes
             FROM game_sources WHERE game_id = ?1 ORDER BY is_default DESC, is_installed DESC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![game_id], map_source_row)
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

pub fn get_game_source(conn: &Connection, source_id: &str) -> Result<Option<GameSource>, String> {
    conn.query_row(
        "SELECT id, game_id, launcher_type, external_app_id, edition_label, platform_label,
                emulator_id, rom_path, install_dir, executable_path, launch_uri, install_uri,
                launch_args, is_installed, is_default, install_size_bytes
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
        rom_path: row.get(7)?,
        install_dir: row.get(8)?,
        executable_path: row.get(9)?,
        launch_uri: row.get(10)?,
        install_uri: row.get(11)?,
        launch_args: row.get(12)?,
        is_installed: row.get::<_, i32>(13)? != 0,
        is_default: row.get::<_, i32>(14)? != 0,
        install_size_bytes: row.get(15)?,
    })
}

pub fn set_default_game_source(conn: &Connection, game_id: &str, source_id: &str) -> Result<(), String> {
    conn.execute("UPDATE game_sources SET is_default = 0 WHERE game_id = ?1", params![game_id])
        .map_err(|e| e.to_string())?;
    conn.execute(
        "UPDATE game_sources SET is_default = 1 WHERE id = ?1 AND game_id = ?2",
        params![source_id, game_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn unlink_game_source(conn: &Connection, source_id: &str) -> Result<(), String> {
    conn.execute("DELETE FROM game_sources WHERE id = ?1", params![source_id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn update_game_source(conn: &Connection, source: &GameSource) -> Result<(), String> {
    conn.execute(
        "UPDATE game_sources SET
            edition_label = ?2,
            platform_label = ?3,
            launch_uri = ?4,
            install_uri = ?5,
            launch_args = ?6,
            executable_path = ?7,
            is_default = ?8
         WHERE id = ?1",
        params![
            source.id,
            source.edition_label,
            source.platform_label,
            source.launch_uri,
            source.install_uri,
            source.launch_args,
            source.executable_path,
            if source.is_default { 1 } else { 0 },
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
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
    let id = Uuid::new_v4().to_string();
    conn.execute(
        "INSERT INTO categories (id, name, is_smart_filter, filter_rules_json, pin_to_home)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            id,
            name,
            if is_smart_filter { 1 } else { 0 },
            filter_rules_json,
            if pin_to_home { 1 } else { 0 },
        ],
    )
    .map_err(|e| format!("Failed to create category: {}", e))?;
    Ok(Category {
        id,
        name: name.to_string(),
        is_smart_filter,
        filter_rules_json: filter_rules_json.map(|s| s.to_string()),
        pin_to_home,
        poster_path: None,
    })
}

pub fn update_category(conn: &Connection, category: &Category) -> Result<(), String> {
    conn.execute(
        "UPDATE categories SET name = ?2, is_smart_filter = ?3, filter_rules_json = ?4, pin_to_home = ?5, poster_path = ?6 WHERE id = ?1",
        params![
            category.id,
            category.name,
            if category.is_smart_filter { 1 } else { 0 },
            category.filter_rules_json,
            if category.pin_to_home { 1 } else { 0 },
            category.poster_path,
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn delete_category(conn: &Connection, category_id: &str) -> Result<(), String> {
    conn.execute("DELETE FROM categories WHERE id = ?1", params![category_id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn add_games_to_category(conn: &Connection, category_id: &str, game_ids: &[String]) -> Result<(), String> {
    let mut pos: i32 = conn
        .query_row(
            "SELECT COALESCE(MAX(position), -1) + 1 FROM category_items WHERE category_id = ?1",
            params![category_id],
            |r| r.get(0),
        )
        .unwrap_or(0);
    for gid in game_ids {
        conn.execute(
            "INSERT OR IGNORE INTO category_items (category_id, game_id, position) VALUES (?1, ?2, ?3)",
            params![category_id, gid, pos],
        )
        .map_err(|e| e.to_string())?;
        pos += 1;
    }
    Ok(())
}

pub fn remove_game_from_category(conn: &Connection, category_id: &str, game_id: &str) -> Result<(), String> {
    conn.execute(
        "DELETE FROM category_items WHERE category_id = ?1 AND game_id = ?2",
        params![category_id, game_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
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
                    group_multi_disc, exclude_patterns_json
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
        conn.execute(
            "DELETE FROM emulator_platforms WHERE emulator_id = ?1",
            params![emu_id],
        )
        .map_err(|e| e.to_string())?;
        for p in platforms {
            let pid = if p.id.is_empty() {
                Uuid::new_v4().to_string()
            } else {
                p.id.clone()
            };
            conn.execute(
                "INSERT INTO emulator_platforms (
                    id, emulator_id, platform_name, rom_folders_json, scan_subfolders,
                    group_multi_disc, exclude_patterns_json
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    pid,
                    emu_id,
                    p.platform_name,
                    p.rom_folders_json,
                    if p.scan_subfolders { 1 } else { 0 },
                    if p.group_multi_disc { 1 } else { 0 },
                    p.exclude_patterns_json,
                ],
            )
            .map_err(|e| e.to_string())?;
        }
    }

    get_emulator(conn, &emu_id)?.ok_or_else(|| "Saved emulator not found".to_string())
}

pub fn delete_emulator(conn: &Connection, emulator_id: &str) -> Result<(), String> {
    conn.execute("DELETE FROM emulators WHERE id = ?1", params![emulator_id])
        .map_err(|e| e.to_string())?;
    Ok(())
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
    let id = Uuid::new_v4().to_string();
    let added_at = now_iso();
    conn.execute(
        "INSERT OR REPLACE INTO blacklisted_items (id, source_type, identifier, title, added_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![id, source_type, identifier, title, added_at],
    )
    .map_err(|e| e.to_string())?;
    Ok(BlacklistedItem {
        id,
        source_type: source_type.to_string(),
        identifier: identifier.to_string(),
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
    let exists: Option<i32> = conn
        .query_row(
            "SELECT 1 FROM blacklisted_items WHERE source_type = ?1 AND identifier = ?2 LIMIT 1",
            params![source_type, identifier],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    Ok(exists.is_some())
}

// ---------------------------------------------------------------------------
// Play Sessions
// ---------------------------------------------------------------------------

pub fn log_play_session(
    conn: &Connection,
    game_id: &str,
    source_id: &str,
    started_at: &str,
    ended_at: Option<&str>,
    duration_sec: i64,
) -> Result<PlaySession, String> {
    let id = Uuid::new_v4().to_string();
    conn.execute(
        "INSERT INTO play_sessions (id, game_id, source_id, started_at, ended_at, duration_sec)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, game_id, source_id, started_at, ended_at, duration_sec],
    )
    .map_err(|e| e.to_string())?;

    conn.execute(
        "UPDATE games SET total_playtime_sec = total_playtime_sec + ?2, last_played_at = ?3 WHERE id = ?1",
        params![game_id, duration_sec, ended_at.unwrap_or(started_at)],
    )
    .map_err(|e| e.to_string())?;

    Ok(PlaySession {
        id,
        game_id: game_id.to_string(),
        source_id: source_id.to_string(),
        started_at: started_at.to_string(),
        ended_at: ended_at.map(|s| s.to_string()),
        duration_sec,
    })
}

pub fn list_play_sessions(conn: &Connection, game_id: &str) -> Result<Vec<PlaySession>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, game_id, source_id, started_at, ended_at, duration_sec
             FROM play_sessions WHERE game_id = ?1 ORDER BY started_at DESC LIMIT 50",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![game_id], |r| {
            Ok(PlaySession {
                id: r.get(0)?,
                game_id: r.get(1)?,
                source_id: r.get(2)?,
                started_at: r.get(3)?,
                ended_at: r.get(4)?,
                duration_sec: r.get(5)?,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// App Settings & Sync State
// ---------------------------------------------------------------------------

pub fn get_app_settings(conn: &Connection) -> Result<AppSettings, String> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'app_settings'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    match raw {
        Some(json) => serde_json::from_str(&json).or_else(|_| Ok(AppSettings::default())),
        None => Ok(AppSettings::default()),
    }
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

// ---------------------------------------------------------------------------
// Smart Match Reconciliation (protects manual overrides!)
// ---------------------------------------------------------------------------

pub fn apply_smart_match_results(
    conn: &Connection,
    results: &[SmartMatchResult],
) -> Result<Vec<SmartMatchResult>, String> {
    let mut updated = Vec::with_capacity(results.len());
    for res in results {
        if res.source == "manual_override" || res.matched_series_name.is_none() {
            updated.push(res.clone());
            continue;
        }

        // Double-check DB flag so manual overrides are NEVER overwritten
        let is_locked: Option<i32> = conn
            .query_row(
                "SELECT is_series_manual_override FROM games WHERE id = ?1",
                params![res.game_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if is_locked.unwrap_or(0) != 0 {
            updated.push(res.clone());
            continue;
        }

        let main_name = res.matched_series_name.as_deref().unwrap();
        let main_id = find_or_create_series(conn, main_name, None)?;
        let target_id = if res.is_sub_group {
            let sub_name = res
                .suggested_sub_group_name
                .as_deref()
                .unwrap_or(smart_match::DEFAULT_SUB_GROUP_NAME);
            find_or_create_series(conn, sub_name, Some(&main_id))?
        } else {
            main_id
        };

        let pos = res.canonical_number.unwrap_or(999);
        conn.execute(
            "UPDATE games SET series_id = ?2, series_position = ?3 WHERE id = ?1 AND is_series_manual_override = 0",
            params![res.game_id, target_id, pos],
        )
        .map_err(|e| e.to_string())?;

        let mut copy = res.clone();
        copy.matched_series_id = Some(target_id);
        updated.push(copy);
    }
    Ok(updated)
}

fn find_or_create_series(
    conn: &Connection,
    name: &str,
    parent_series_id: Option<&str>,
) -> Result<String, String> {
    let existing: Option<String> = match parent_series_id {
        Some(pid) => conn
            .query_row(
                "SELECT id FROM series WHERE lower(name) = lower(?1) AND parent_series_id = ?2 LIMIT 1",
                params![name, pid],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?,
        None => conn
            .query_row(
                "SELECT id FROM series WHERE lower(name) = lower(?1) AND parent_series_id IS NULL LIMIT 1",
                params![name],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?,
    };
    if let Some(id) = existing {
        return Ok(id);
    }
    Ok(create_series(conn, name, parent_series_id, None, None, false)?.id)
}

// ---------------------------------------------------------------------------
// Backup & Restore (SQLite file copy)
// ---------------------------------------------------------------------------

pub fn backup_database(src_path: &Path, dest_path: &Path) -> Result<u64, String> {
    if let Some(parent) = dest_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::copy(src_path, dest_path).map_err(|e| format!("Backup copy failed: {}", e))
}

pub fn restore_database(src_path: &Path, dest_path: &Path) -> Result<u64, String> {
    if !src_path.exists() {
        return Err(format!("Backup file not found: {}", src_path.display()));
    }
    if let Some(parent) = dest_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::copy(src_path, dest_path).map_err(|e| format!("Restore copy failed: {}", e))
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

        // Manual override blocks Smart Match overwrite
        move_game_to_series(&conn, &g1.id, Some(&sub.id), Some(0), true).unwrap();
        let sm = vec![SmartMatchResult {
            game_id: g1.id.clone(),
            matched_series_id: None,
            matched_series_name: Some("Wrong Series".into()),
            is_sub_group: false,
            suggested_sub_group_name: None,
            canonical_number: Some(1),
            confidence: 0.9,
            source: "igdb".into(),
            release_year: Some(1997),
        }];
        apply_smart_match_results(&conn, &sm).unwrap();
        let refreshed = get_game(&conn, &g1.id).unwrap().unwrap();
        assert_eq!(refreshed.series_id.as_deref(), Some(sub.id.as_str()));

        // Play session logging increments playtime
        let sid = refreshed.sources.as_ref().unwrap()[0].id.clone();
        log_play_session(&conn, &g1.id, &sid, "2026-12-26T10:00:00Z", Some("2026-12-26T11:00:00Z"), 3600).unwrap();
        let refreshed2 = get_game(&conn, &g1.id).unwrap().unwrap();
        assert_eq!(refreshed2.total_playtime_sec, 3600);

        // Blacklist prevents future upsert
        add_blacklisted_item(&conn, "steam", "12345", "Blocked Game").unwrap();
        let blocked = DiscoveredGame {
            title: "Blocked Game".into(),
            launcher_type: "steam".into(),
            external_app_id: Some("12345".into()),
            edition_label: None,
            platform_label: "PC".into(),
            emulator_id: None,
            rom_path: None,
            install_dir: None,
            executable_path: None,
            launch_uri: Some("steam://rungameid/12345".into()),
            install_uri: None,
            launch_args: None,
            is_installed: false,
            install_size_bytes: None,
            playtime_sec: None,
            release_date: None,
            controller_support: Some("full".into()),
        };
        assert_eq!(upsert_discovered_game(&conn, &blocked).unwrap(), None);
    }
}
