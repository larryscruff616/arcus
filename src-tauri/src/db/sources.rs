use crate::models::{compute_game_generation, normalize_controller_support, GameSource, MissingFileEntry};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
use uuid::Uuid;
use super::{has_table, is_primary_or_sole_source, load_generation_rules, make_sort_title, map_source_row, now_iso, sanitize_title};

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
