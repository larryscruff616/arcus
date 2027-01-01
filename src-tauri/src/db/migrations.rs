use crate::models::compute_game_generation;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashSet;
use std::path::Path;
use super::{get_setting_json, load_generation_rules, query_all, set_setting_json, with_immediate_tx};

fn table_columns(conn: &Connection, table: &str) -> Result<Vec<String>, String> {
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info({table})"))
        .map_err(|e| format!("Failed to inspect {table} columns: {e}"))?;
    let cols = stmt
        .query_map([], |r| r.get::<_, String>(1))
        .map_err(|e| e.to_string())?
        .filter_map(|r| r.ok())
        .collect();
    Ok(cols)
}

fn add_columns_if_missing(
    conn: &Connection,
    table: &str,
    required: &[(&str, &str)],
) -> Result<(), String> {
    let cols = table_columns(conn, table)?;
    // Only attempt ALTER TABLE when the table exists (older test fixtures may omit it)
    if cols.is_empty() {
        return Ok(());
    }
    for (name, sql_def) in required {
        if !cols.iter().any(|c| c.eq_ignore_ascii_case(name)) {
            conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {name} {sql_def}"))
                .map_err(|e| format!("Failed to add column {name} to {table}: {e}"))?;
        }
    }
    Ok(())
}

/// Idempotently adds v0.4.0+ columns to `games` for existing databases.
pub(super) fn migrate_game_columns(conn: &Connection) -> Result<(), String> {
    add_columns_if_missing(
        conn,
        "games",
        &[
            ("last_played_at", "TEXT NULL"),
            ("generation_id", "TEXT NULL"),
            ("is_generation_manual_override", "INTEGER NOT NULL DEFAULT 0"),
            ("icon_path", "TEXT NULL"),
            ("franchise", "TEXT NULL"),
            ("is_franchise_locked", "INTEGER NOT NULL DEFAULT 0"),
            ("extra_generation_ids", "TEXT NULL"),
            ("edition_tag", "TEXT NULL"),
        ],
    )
}

/// Idempotently adds new columns to `game_sources` for existing databases.
pub(super) fn migrate_game_source_columns(conn: &Connection) -> Result<(), String> {
    add_columns_if_missing(
        conn,
        "game_sources",
        &[
            ("skip_launcher_override", "INTEGER NULL"),
            ("emulator_profile_id", "TEXT NULL"),
        ],
    )
}

/// Idempotently adds profile columns to `emulator_platforms` for existing databases.
pub(super) fn migrate_emulator_platform_columns(conn: &Connection) -> Result<(), String> {
    add_columns_if_missing(
        conn,
        "emulator_platforms",
        &[
            ("profile_name", "TEXT NULL"),
            ("launch_args_template", "TEXT NULL"),
            ("file_extensions_json", "TEXT NULL"),
        ],
    )
}

/// Idempotently adds new columns to `series` for existing databases.
pub(super) fn migrate_series_columns(conn: &Connection) -> Result<(), String> {
    add_columns_if_missing(
        conn,
        "series",
        &[("custom_sub_order", "INTEGER NOT NULL DEFAULT 0")],
    )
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

pub(super) fn has_column(conn: &Connection, table: &str, column: &str) -> bool {
    table_columns(conn, table)
        .map(|cols| cols.iter().any(|c| c.eq_ignore_ascii_case(column)))
        .unwrap_or(false)
}

fn run_once_migration(
    conn: &Connection,
    key: &str,
    transactional_label: Option<&str>,
    f: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    if !has_table(conn, "app_settings") || get_setting_json(conn, key)?.is_some() {
        return Ok(());
    }
    if let Some(label) = transactional_label {
        with_immediate_tx(conn, label, || {
            f()?;
            set_setting_json(conn, key, "true")
        })
    } else {
        f()?;
        set_setting_json(conn, key, "true")
    }
}

fn has_fullscreen_flag(args: &str) -> bool {
    args.split_whitespace()
        .any(|tok| tok == "-f" || tok.eq_ignore_ascii_case("--fullscreen"))
}

fn upgraded_v0_13_args(key: &str, trimmed: &str) -> Option<&'static str> {
    match key {
        "pcsx2" => matches!(
            trimmed,
            r#""{rom_path}" --nogui --fullboot --fullscreen"#
                | r#"--nogui --fullscreen "{rom_path}""#
                | r#""{rom_path}""#
        )
        .then_some(r#"-batch -fullscreen -- "{rom_path}""#),
        "xbased" => (trimmed == r#""{rom_path}""#).then_some(r#""{rom_path}" fullscreen=1"#),
        "dolphin" => matches!(trimmed, r#"--exec="{rom_path}" --batch"# | r#"-b -e "{rom_path}""#)
            .then_some(r#"--exec="{rom_path}" --batch -C Dolphin.Display.Fullscreen=True"#),
        "flycast" => (trimmed == r#""{rom_path}""#).then_some(r#"-config window:fullscreen=yes "{rom_path}""#),
        "rpcs3" => (trimmed == r#"--no-gui "{rom_path}""#).then_some(r#"--no-gui --fullscreen "{rom_path}""#),
        "xenia" | "xenia_edge" => (trimmed == r#""{rom_path}""#).then_some(r#"--fullscreen=true "{rom_path}""#),
        "yuzu" | "suyu" | "sudachi" | "citron" | "eden" => matches!(trimmed, r#"-g "{rom_path}""# | r#""{rom_path}""#)
            .then_some(r#"-f -g "{rom_path}""#),
        "mgba" | "azahar" | "lime3ds" | "borked3ds" | "visualboyadvance-m" => (trimmed == r#""{rom_path}""#)
            .then_some(r#"-f "{rom_path}""#),
        "dosbox" | "dosbox_x" => (trimmed == r#"-conf "{rom_path}" -noconsole"#)
            .then_some(r#"-conf "{rom_path}" -noconsole -fullscreen"#),
        "dosbox_staging" => (trimmed == r#"--conf "{rom_path}""#).then_some(r#"--conf "{rom_path}" -fullscreen"#),
        "fs-uae" | "atari800" | "redream" | "vita3k" | "ruffle" | "sameboy" => (trimmed == r#""{rom_path}""#)
            .then_some(r#"--fullscreen "{rom_path}""#),
        "mednafen" => (trimmed == r#""{rom_path}""#).then_some(r#"-video.fs 1 "{rom_path}""#),
        "mesen-s" => (trimmed == r#""{rom_path}""#).then_some(r#"/fullscreen "{rom_path}""#),
        "altirra" => (trimmed == r#""{rom_path}""#).then_some(r#"/f "{rom_path}""#),
        "shadps4" => matches!(trimmed, r#""{rom_path}""# | r#"-g "{rom_path}""#)
            .then_some(r#"-d -g "{rom_path}" --fullscreen true"#),
        "desmume" => (trimmed == r#""{rom_path}""#).then_some(r#"--windowed-fullscreen "{rom_path}""#),
        _ => None,
    }
}

/// One-time v0.13.0 migration upgrading unmodified legacy emulator launch args to
/// fullscreen defaults (plus xbased `.chd`/`.cci` extensions) and prepending `-f `
/// to RetroArch core profile args that start with `-L `. Custom user-edited args
/// are preserved untouched.
pub(super) fn migrate_v0_13_emulator_args(conn: &Connection) -> Result<(), String> {
    run_once_migration(conn, "migrated_v0_13_emulator_args", None, || {
        if !has_table(conn, "emulators") {
            return Ok(());
        }
        let emulators: Vec<(String, String, Option<String>, String, String)> = query_all(
            conn,
            "SELECT id, name, preset_id, launch_args_template, file_extensions_json FROM emulators",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )?;
        let mut retroarch_ids = HashSet::new();

        for (id, name, preset_id, raw_args, raw_exts) in emulators {
            let id_lower = id.trim().to_ascii_lowercase();
            let preset_lower = preset_id.as_deref().map(|s| s.trim().to_ascii_lowercase()).unwrap_or_default();
            let key = if !preset_lower.is_empty() { preset_lower.as_str() } else { id_lower.as_str() };
            if key == "retroarch" || id_lower == "retroarch" || name.trim().to_ascii_lowercase().contains("retroarch") {
                retroarch_ids.insert(id.clone());
            }

            let trimmed = raw_args.trim();
            let new_args = upgraded_v0_13_args(key, trimmed)
                .map(str::to_string)
                .or_else(|| {
                    (key == "retroarch"
                        && trimmed.to_ascii_lowercase().contains("4do_libretro.dll")
                        && !has_fullscreen_flag(trimmed))
                    .then(|| format!("-f {trimmed}"))
                });
            if let Some(updated_args) = new_args {
                conn.execute("UPDATE emulators SET launch_args_template = ?2 WHERE id = ?1", params![id, updated_args])
                    .map_err(|e| format!("Failed to update emulator args for {id}: {e}"))?;
            }

            if key == "xbased" {
                if let Ok(exts) = serde_json::from_str::<Vec<String>>(&raw_exts) {
                    let norm: Vec<String> = exts.into_iter().map(|e| e.trim().to_ascii_lowercase()).collect();
                    if norm == [".iso", ".xiso"] {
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
            let platforms: Vec<(String, String, Option<String>)> = query_all(
                conn,
                "SELECT id, emulator_id, launch_args_template FROM emulator_platforms",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?;
            for (plat_id, emu_id, tmpl_opt) in platforms {
                if !retroarch_ids.contains(&emu_id) {
                    continue;
                }
                let Some(tmpl) = tmpl_opt else { continue };
                let trimmed = tmpl.trim();
                if trimmed.to_ascii_lowercase().starts_with("-l ") && !has_fullscreen_flag(trimmed) {
                    conn.execute(
                        "UPDATE emulator_platforms SET launch_args_template = ?2 WHERE id = ?1",
                        params![plat_id, format!("-f {trimmed}")],
                    )
                    .map_err(|e| format!("Failed to update RetroArch platform args for {plat_id}: {e}"))?;
                }
            }
        }
        Ok(())
    })
}

/// One-time v0.13.0 migration repairing `platform_label` (and recomputing
/// `generation_id` when not manually overridden) for emulator ROMs whose
/// extension uniquely identifies their platform.
pub(super) fn migrate_v0_13_repair_multi_platform_rom_labels(conn: &Connection) -> Result<(), String> {
    let key = "migrated_v0_13_repair_multi_platform_rom_labels";
    if !has_table(conn, "app_settings") || get_setting_json(conn, key)?.is_some() {
        return Ok(());
    }
    let ready = has_table(conn, "game_sources")
        && has_table(conn, "games")
        && has_column(conn, "game_sources", "platform_label")
        && has_column(conn, "game_sources", "rom_path")
        && has_column(conn, "games", "generation_id")
        && has_column(conn, "games", "is_generation_manual_override");
    if !ready {
        return set_setting_json(conn, key, "true");
    }

    let generation_rules = load_generation_rules(conn);
    let rows: Vec<(String, String, String, String, i32)> = query_all(
        conn,
        "SELECT id, game_id, platform_label, rom_path, is_default
         FROM game_sources
         WHERE launcher_type = 'emulator' AND rom_path IS NOT NULL AND rom_path != ''",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    )?;

    with_immediate_tx(conn, "v0.13 ROM label migration", || {
        for (source_id, game_id, current_platform, rom_path, is_default) in rows {
            let path = Path::new(&rom_path);
            // Avoid synchronous ZIP archive disk I/O during schema initialization.
            if path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
                continue;
            }
            let inferred = crate::launchers::emulators::infer_platform_from_rom_path(path, &current_platform);
            if inferred != current_platform {
                conn.execute("UPDATE game_sources SET platform_label = ?2 WHERE id = ?1", params![source_id, inferred])
                    .map_err(|e| format!("Failed to update platform_label for {source_id}: {e}"))?;
                let is_sole_source: bool = conn
                    .query_row("SELECT COUNT(*) = 1 FROM game_sources WHERE game_id = ?1", params![game_id], |r| r.get(0))
                    .unwrap_or(false);
                if is_default != 0 || is_sole_source {
                    let gen_id = compute_game_generation(true, &inferred, None, &generation_rules);
                    conn.execute(
                        "UPDATE games SET generation_id = ?2 WHERE id = ?1 AND is_generation_manual_override = 0",
                        params![game_id, gen_id],
                    )
                    .map_err(|e| format!("Failed to update generation_id for {game_id}: {e}"))?;
                }
            }
        }
        set_setting_json(conn, key, "true")
    })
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
    run_once_migration(conn, "migrated_v0_14_updates", None, || {
        if has_table(conn, "games") && has_column(conn, "games", "completion_status") {
            conn.execute("UPDATE games SET completion_status = 'unplayed' WHERE LOWER(completion_status) = 'dropped'", [])
                .map_err(|e| format!("Failed to migrate dropped completion_status: {e}"))?;
        }
        if let Some(json_str) = get_setting_json(conn, "app_settings")? {
            if let Ok(mut value) = serde_json::from_str::<serde_json::Value>(&json_str) {
                let mut changed = false;
                if let Some(routes) = value.get_mut("source_metadata_routes").and_then(|v| v.as_object_mut()) {
                    for route_val in routes.values_mut() {
                        if let Some(route_obj) = route_val.as_object_mut() {
                            let needs_logo = match route_obj.get("logo_artwork") {
                                None | Some(serde_json::Value::Null) => true,
                                Some(serde_json::Value::String(s)) => s.trim().is_empty(),
                                _ => false,
                            };
                            if needs_logo {
                                route_obj.insert("logo_artwork".to_string(), serde_json::json!("steamgriddb"));
                                changed = true;
                            }
                        }
                    }
                }
                if changed {
                    let serialized = serde_json::to_string(&value)
                        .map_err(|e| format!("Failed to serialize v0.14.0 app_settings: {e}"))?;
                    set_setting_json(conn, "app_settings", &serialized)?;
                }
            }
        }
        Ok(())
    })
}

/// Idempotent v0.14.1 migration:
/// Updates untouched Vita3K `launch_args_template` from `--fullscreen "{rom_path}"` to `-r "{title_id}"`
/// on `emulators` and their `emulator_platforms`.
pub(super) fn migrate_v0_14_1_updates(conn: &Connection) -> Result<(), String> {
    run_once_migration(conn, "migrated_v0_14_1_updates", Some("v0.14.1 migration"), || {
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
        Ok(())
    })
}

/// Idempotent v0.14.4 migration:
/// Normalizes non-ISO `games.release_date` strings (e.g. `"3 Aug, 2020"`, `"2008.04.08"`) to `"YYYY-MM-DD"`
/// and backfills `generation_id` for affected non-emulator rows where it is `NULL` and not manually overridden.
pub(super) fn migrate_v0_14_4_updates(conn: &Connection) -> Result<(), String> {
    run_once_migration(conn, "migrated_v0_14_4_updates", Some("v0.14.4 migration"), || {
        if !has_table(conn, "games") || !has_column(conn, "games", "release_date") {
            return Ok(());
        }
        let can_backfill_gen = has_column(conn, "games", "generation_id")
            && has_column(conn, "games", "is_generation_manual_override")
            && has_table(conn, "game_sources");
        let generation_rules = if can_backfill_gen { load_generation_rules(conn) } else { Vec::new() };
        let rows: Vec<(String, String)> = query_all(
            conn,
            "SELECT id, release_date FROM games WHERE release_date IS NOT NULL AND TRIM(release_date) != ''",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        for (id, rd) in rows {
            let Some(norm) = crate::metadata::normalize_release_date_iso(&rd) else { continue };
            if norm == rd {
                continue;
            }
            conn.execute("UPDATE games SET release_date = ?1 WHERE id = ?2", params![norm, id])
                .map_err(|e| format!("Failed to normalize release_date for {id}: {e}"))?;
            if !can_backfill_gen {
                continue;
            }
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
                        "SELECT launcher_type, platform_label FROM game_sources
                         WHERE game_id = ?1 ORDER BY is_default DESC, id ASC LIMIT 1",
                        params![id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()
                    .map_err(|e| e.to_string())?;
                if let Some((launcher, platform_label)) = primary_src {
                    if launcher != "emulator" {
                        if let Some(gen_id) = compute_game_generation(false, &platform_label, Some(&norm), &generation_rules) {
                            conn.execute(
                                "UPDATE games SET generation_id = ?1
                                 WHERE id = ?2 AND generation_id IS NULL AND is_generation_manual_override = 0",
                                params![gen_id, id],
                            )
                            .map_err(|e| format!("Failed to backfill generation_id for {id}: {e}"))?;
                        }
                    }
                }
            }
        }
        Ok(())
    })
}

/// Returns distinct game IDs linked to a source of `launcher_type` whose `poster_path` is missing or empty.
pub fn list_store_game_ids_missing_poster(conn: &Connection, launcher_type: &str) -> Result<Vec<String>, String> {
    query_all(
        conn,
        "SELECT DISTINCT g.id FROM games g
         INNER JOIN game_sources gs ON gs.game_id = g.id
         WHERE gs.launcher_type = ?1 AND (g.poster_path IS NULL OR g.poster_path = '')",
        params![launcher_type],
        |r| r.get::<_, String>(0),
    )
}
