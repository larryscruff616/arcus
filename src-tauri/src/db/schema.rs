use rusqlite::Connection;
use super::{has_column, migrate_emulator_platform_columns, migrate_game_columns, migrate_game_source_columns, migrate_series_columns, migrate_split_cross_source_games_v1, migrate_v0_11_emulator_igdb_default, migrate_v0_11_repair_corrupted_rom_titles, migrate_v0_12_cover_defaults, migrate_v0_12_strip_trademarks, migrate_v0_13_emulator_args, migrate_v0_13_repair_multi_platform_rom_labels, migrate_v0_14_1_updates, migrate_v0_14_4_updates, migrate_v0_14_updates, migrate_v0_3_store_reset, migrate_v0_4_cleanup, migrate_v0_5_updates, migrate_v0_6_updates, migrate_v0_7_updates, migrate_v0_8_updates};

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
