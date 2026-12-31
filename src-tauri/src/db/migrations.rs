use crate::models::compute_game_generation;
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
use super::load_generation_rules;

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
/// 2. Populates `logo_artwork = "steamgriddb"` in `source_metadata_routes` where missing or empty.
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

/// Idempotent v0.14.4 migration:
/// Normalizes non-ISO `games.release_date` strings (e.g. `"3 Aug, 2020"`, `"2008.04.08"`) to `"YYYY-MM-DD"`
/// and backfills `generation_id` for affected non-emulator rows where it is `NULL` and not manually overridden.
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
