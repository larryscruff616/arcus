use crate::models::{compute_game_generation, normalize_controller_support, GameSource, MissingFileEntry};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
use uuid::Uuid;
use super::{has_table, is_primary_or_sole_source, load_generation_rules, make_sort_title, map_source_row, normalize_optional_trimmed, now_iso, query_all, sanitize_title, with_immediate_tx, SOURCE_COLS};

fn take_digits(iter: &mut std::iter::Peekable<std::str::Chars<'_>>) -> String {
    let mut digits = String::new();
    while let Some(&c) = iter.peek() {
        if c.is_ascii_digit() {
            digits.push(c);
            iter.next();
        } else {
            break;
        }
    }
    digits
}

fn natural_cmp_str(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut ai, mut bi) = (a.chars().peekable(), b.chars().peekable());
    while let (Some(&ac), Some(&bc)) = (ai.peek(), bi.peek()) {
        if ac.is_ascii_digit() && bc.is_ascii_digit() {
            let (an, bn) = (take_digits(&mut ai), take_digits(&mut bi));
            let (a_trim, b_trim) = (an.trim_start_matches('0'), bn.trim_start_matches('0'));
            let ord = a_trim
                .len()
                .cmp(&b_trim.len())
                .then_with(|| a_trim.cmp(b_trim))
                .then_with(|| an.len().cmp(&bn.len()));
            if ord != std::cmp::Ordering::Equal {
                return ord;
            }
            continue;
        }
        match ac.to_ascii_lowercase().cmp(&bc.to_ascii_lowercase()) {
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
                let ka = a.edition_label.as_deref().or(a.rom_path.as_deref()).unwrap_or(&a.id);
                let kb = b.edition_label.as_deref().or(b.rom_path.as_deref()).unwrap_or(&b.id);
                natural_cmp_str(ka, kb)
            })
    });
}

fn promote_default_source(conn: &Connection, game_id: &str, exclude_id: Option<&str>) -> Result<usize, String> {
    if let Some(ex) = exclude_id {
        conn.execute(
            "UPDATE game_sources SET is_default = 1
             WHERE id = (
                 SELECT id FROM game_sources
                 WHERE game_id = ?1 AND id != ?2
                 ORDER BY is_installed DESC, id ASC LIMIT 1
             )",
            params![game_id, ex],
        )
    } else {
        conn.execute(
            "UPDATE game_sources SET is_default = 1
             WHERE id = (
                 SELECT id FROM game_sources
                 WHERE game_id = ?1
                 ORDER BY is_default DESC, is_installed DESC, id ASC LIMIT 1
             )",
            params![game_id],
        )
    }
    .map_err(|e| e.to_string())
}

pub fn list_all_sources(conn: &Connection) -> Result<Vec<GameSource>, String> {
    let mut out = query_all(conn, &format!("SELECT {SOURCE_COLS} FROM game_sources"), [], map_source_row)?;
    sort_game_sources(&mut out);
    Ok(out)
}

pub fn list_sources_for_game(conn: &Connection, game_id: &str) -> Result<Vec<GameSource>, String> {
    let mut out = query_all(
        conn,
        &format!("SELECT {SOURCE_COLS} FROM game_sources WHERE game_id = ?1"),
        params![game_id],
        map_source_row,
    )?;
    sort_game_sources(&mut out);
    Ok(out)
}

pub fn get_game_source(conn: &Connection, source_id: &str) -> Result<Option<GameSource>, String> {
    conn.query_row(
        &format!("SELECT {SOURCE_COLS} FROM game_sources WHERE id = ?1"),
        params![source_id],
        map_source_row,
    )
    .optional()
    .map_err(|e| e.to_string())
}

pub fn unlink_game_source(conn: &Connection, source_id: &str) -> Result<(), String> {
    with_immediate_tx(conn, "unlink_game_source", || {
        let Some((game_id, was_default)) = conn
            .query_row(
                "SELECT game_id, is_default FROM game_sources WHERE id = ?1",
                params![source_id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, i32>(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?
        else {
            return Err("Game source not found".to_string());
        };
        let total: i64 = conn
            .query_row("SELECT COUNT(*) FROM game_sources WHERE game_id = ?1", params![game_id], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if total <= 1 {
            return Err("Cannot unlink the only source of a game".to_string());
        }
        conn.execute("DELETE FROM game_sources WHERE id = ?1", params![source_id])
            .map_err(|e| e.to_string())?;
        if was_default != 0 {
            promote_default_source(conn, &game_id, None)?;
        }
        Ok(())
    })
}

/// Applies a partial update to a `game_sources` row inside `BEGIN IMMEDIATE` (CONF-09).
/// Only fields explicitly present on `patch` are modified. When `platform_label` changes,
/// recomputes `games.generation_id` if the game does not have `is_generation_manual_override = 1`.
pub fn patch_game_source(
    conn: &Connection,
    source_id: &str,
    patch: &crate::models::GameSourcePatch,
) -> Result<GameSource, String> {
    with_immediate_tx(conn, "patch_game_source", || {
        let mut src = get_game_source(conn, source_id)?
            .ok_or_else(|| format!("Game source not found: {source_id}"))?;
        let prev_platform = src.platform_label.clone();

        if let Some(ref val) = patch.edition_label { src.edition_label = val.clone(); }
        if let Some(ref val) = patch.platform_label {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                src.platform_label = trimmed.to_string();
            }
        }
        if let Some(ref val) = patch.emulator_id { src.emulator_id = val.clone(); }
        if let Some(ref val) = patch.emulator_profile_id { src.emulator_profile_id = val.clone(); }
        if let Some(ref val) = patch.skip_launcher_override { src.skip_launcher_override = *val; }
        if let Some(val) = patch.is_default { src.is_default = val; }
        if let Some(ref val) = patch.launch_args { src.launch_args = val.clone(); }
        if let Some(ref val) = patch.executable_path { src.executable_path = val.clone(); }

        if src.is_default {
            conn.execute(
                "UPDATE game_sources SET is_default = 0 WHERE game_id = ?1 AND id != ?2",
                params![src.game_id, src.id],
            )
            .map_err(|e| e.to_string())?;
        }

        conn.execute(
            "UPDATE game_sources SET
                edition_label = ?2, platform_label = ?3, emulator_id = ?4,
                emulator_profile_id = ?5, skip_launcher_override = ?6,
                is_default = ?7, launch_args = ?8, executable_path = ?9
             WHERE id = ?1",
            params![
                src.id, src.edition_label, src.platform_label, src.emulator_id,
                src.emulator_profile_id, src.skip_launcher_override.map(i32::from),
                i32::from(src.is_default), src.launch_args, src.executable_path,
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
            if !has_default && promote_default_source(conn, &src.game_id, Some(&src.id))? == 0 {
                conn.execute("UPDATE game_sources SET is_default = 1 WHERE id = ?1", params![src.id])
                    .map_err(|e| e.to_string())?;
                src.is_default = true;
            }
        }

        if src.platform_label != prev_platform && is_primary_or_sole_source(conn, &src.game_id, &src.id)? {
            let game_meta: Option<(i32, Option<String>)> = conn
                .query_row(
                    "SELECT is_generation_manual_override, release_date FROM games WHERE id = ?1",
                    params![src.game_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            if let Some((0, release_date)) = game_meta {
                let rules = load_generation_rules(conn);
                let gen_id = compute_game_generation(
                    src.launcher_type == "emulator",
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
        Ok(src)
    })
}

/// Splits a single source off its parent game into a new standalone game row.
/// Returns the newly created game ID.
pub fn split_game_source(conn: &Connection, source_id: &str) -> Result<String, String> {
    with_immediate_tx(conn, "split", || {
        let (parent_game_id, edition_label, launcher_type, platform_label): (String, Option<String>, String, String) = conn
            .query_row(
                "SELECT game_id, edition_label, launcher_type, platform_label FROM game_sources WHERE id = ?1",
                params![source_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "Game source not found".to_string())?;

        let source_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM game_sources WHERE game_id = ?1", params![parent_game_id], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if source_count < 2 {
            return Err("Cannot split a game that has fewer than 2 sources".to_string());
        }

        let (parent_title, parent_controller, parent_gen, parent_release_date, parent_series_id, parent_franchise): (
            String, String, Option<String>, Option<String>, Option<String>, Option<String>,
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
        let recomputed_gen = compute_game_generation(is_rom, &platform_label, parent_release_date.as_deref(), &rules).or(parent_gen);
        let controller_support = if is_rom { "controller".to_string() } else { normalize_controller_support(Some(&parent_controller)) };
        let raw_title = normalize_optional_trimmed(edition_label.as_deref()).unwrap_or_else(|| parent_title.clone());
        let sanitized = sanitize_title(&raw_title);
        let new_title = if sanitized.is_empty() { parent_title } else { sanitized };
        let new_sort_title = make_sort_title(&new_title);
        let new_game_id = Uuid::new_v4().to_string();

        conn.execute(
            "INSERT INTO games (
                id, series_id, franchise, title, sort_title, controller_support, generation_id,
                added_at, completion_status, is_favorite, is_hidden
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'unplayed', 0, 0)",
            params![new_game_id, parent_series_id, parent_franchise, new_title, new_sort_title, controller_support, recomputed_gen, now_iso()],
        )
        .map_err(|e| format!("Failed to create split game row: {e}"))?;
        conn.execute("UPDATE game_sources SET game_id = ?1, is_default = 1 WHERE id = ?2", params![new_game_id, source_id])
            .map_err(|e| e.to_string())?;
        promote_default_source(conn, &parent_game_id, None)?;
        Ok(new_game_id)
    })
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
    let Some((cur_installed_int, cur_dir, cur_exe, cur_args, cur_size)) = conn
        .query_row(
            "SELECT is_installed, install_dir, executable_path, launch_args, install_size_bytes
             FROM game_sources WHERE id = ?1",
            params![source_id],
            |r| Ok((r.get::<_, i32>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, Option<String>>(3)?, r.get::<_, Option<i64>>(4)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?
    else {
        return Ok(false);
    };
    let cur_installed = cur_installed_int != 0;

    if is_installed {
        fn trim_or<'a>(v: Option<&'a str>, fallback: Option<&'a str>) -> Option<&'a str> {
            v.map(str::trim).filter(|s| !s.is_empty()).or(fallback)
        }
        let next_dir = trim_or(install_dir, cur_dir.as_deref());
        let next_exe = trim_or(executable_path, cur_exe.as_deref());
        let next_args = trim_or(launch_args, cur_args.as_deref());
        if cur_installed && next_dir == cur_dir.as_deref() && next_exe == cur_exe.as_deref() && next_args == cur_args.as_deref() {
            return Ok(false);
        }
        conn.execute(
            "UPDATE game_sources SET is_installed = 1, install_dir = ?2, executable_path = ?3, launch_args = ?4 WHERE id = ?1",
            params![source_id, next_dir, next_exe, next_args],
        )
        .map_err(|e| e.to_string())?;
        Ok(true)
    } else {
        if !cur_installed && cur_dir.is_none() && cur_exe.is_none() && cur_size.is_none() {
            return Ok(false);
        }
        conn.execute(
            "UPDATE game_sources SET is_installed = 0, install_dir = NULL, executable_path = NULL, install_size_bytes = NULL WHERE id = ?1",
            params![source_id],
        )
        .map_err(|e| e.to_string())?;
        Ok(true)
    }
}

fn is_uri_scheme(value: &str) -> bool {
    let lower = value.trim().to_ascii_lowercase();
    if lower.starts_with("shell:")
        || ["steam://", "http://", "https://", "com.epicgames.launcher://", "uplay://", "goggalaxy://"]
            .iter()
            .any(|p| lower.starts_with(p))
    {
        return true;
    }
    lower.split_once("://").is_some_and(|(scheme, _)| {
        let mut chars = scheme.chars();
        chars.next().is_some_and(|c| c.is_ascii_alphabetic())
            && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    })
}

fn strip_surrounding_quotes(value: &str) -> &str {
    let s = value.trim();
    if s.len() >= 2 && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\''))) {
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
    let rows = query_all(
        conn,
        "SELECT gs.id, gs.game_id, g.title, gs.launcher_type, gs.platform_label, gs.rom_path, gs.executable_path, gs.install_dir
         FROM game_sources gs
         INNER JOIN games g ON g.id = gs.game_id
         WHERE gs.is_installed = 1 OR gs.launcher_type = 'emulator'
         ORDER BY g.sort_title COLLATE NOCASE ASC, gs.platform_label ASC",
        [],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?, r.get::<_, Option<String>>(5)?, r.get::<_, Option<String>>(6)?, r.get::<_, Option<String>>(7)?)),
    )?;

    fn clean_path(p: Option<&str>) -> Option<&str> {
        p.map(strip_surrounding_quotes).filter(|s| !s.is_empty())
    }
    let mut missing = Vec::new();
    for (source_id, game_id, game_title, source_type, platform, rom_path, executable_path, install_dir) in rows {
        let Some(path_str) = clean_path(rom_path.as_deref()).or_else(|| clean_path(executable_path.as_deref())) else {
            continue;
        };
        if is_uri_scheme(path_str) {
            continue;
        }
        let raw_path = Path::new(path_str);
        let resolved = if raw_path.is_relative() {
            clean_path(install_dir.as_deref()).map_or_else(|| raw_path.to_path_buf(), |dir| Path::new(dir).join(raw_path))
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
    Ok(missing)
}
