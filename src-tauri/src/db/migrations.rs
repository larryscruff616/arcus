use crate::models::compute_game_generation;
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
use uuid::Uuid;
use super::{count_games_per_launcher, create_category, ensure_collection_suffix, load_generation_rules, make_sort_title, now_iso, sanitize_title};

/// Idempotently adds v0.4.0+ columns to `games` for existing databases.
pub(super) fn migrate_game_columns(conn: &Connection) -> Result<(), String> {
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
pub(super) fn migrate_game_source_columns(conn: &Connection) -> Result<(), String> {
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
pub(super) fn migrate_emulator_platform_columns(conn: &Connection) -> Result<(), String> {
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
pub(super) fn migrate_v0_12_cover_defaults(conn: &Connection) -> Result<(), String> {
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
pub(super) fn migrate_v0_12_strip_trademarks(conn: &Connection) -> Result<(), String> {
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
pub(super) fn migrate_series_columns(conn: &Connection) -> Result<(), String> {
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
pub(super) fn migrate_split_cross_source_games_v1(conn: &Connection) -> Result<(), String> {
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
pub(super) fn migrate_v0_11_emulator_igdb_default(conn: &Connection) -> Result<(), String> {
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
pub(super) fn clean_rom_title_legacy(stem: &str) -> String {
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
pub(super) fn migrate_v0_11_repair_corrupted_rom_titles(conn: &Connection) -> Result<(), String> {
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

pub(super) fn has_table(conn: &Connection, table: &str) -> bool {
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
pub(super) fn migrate_v0_13_emulator_args(conn: &Connection) -> Result<(), String> {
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

pub(super) fn has_column(conn: &Connection, table: &str, column: &str) -> bool {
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
pub(super) fn migrate_v0_13_repair_multi_platform_rom_labels(conn: &Connection) -> Result<(), String> {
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

pub(super) fn normalize_completion_status(raw: &str) -> String {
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
pub(super) fn migrate_v0_14_updates(conn: &Connection) -> Result<(), String> {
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
pub(super) fn migrate_v0_14_1_updates(conn: &Connection) -> Result<(), String> {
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
pub(super) fn prune_sidebar_layout_categories<F>(conn: &Connection, keep: F) -> Result<(), String>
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
pub(super) fn migrate_v0_14_4_updates(conn: &Connection) -> Result<(), String> {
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
pub(super) fn migrate_v0_4_cleanup(conn: &Connection) -> Result<(), String> {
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
pub(super) fn migrate_v0_5_updates(conn: &Connection) -> Result<(), String> {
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
pub(super) fn migrate_v0_6_updates(conn: &Connection) -> Result<(), String> {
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
pub(super) fn migrate_v0_7_updates(conn: &Connection) -> Result<(), String> {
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
pub(super) fn migrate_v0_8_updates(conn: &Connection) -> Result<(), String> {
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

pub(super) fn migrate_v0_3_store_reset(conn: &Connection) -> Result<(), String> {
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
