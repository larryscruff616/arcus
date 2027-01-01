use crate::models::{compute_game_generation, normalize_controller_support, BlacklistedItem, BulkUpdateGamesRequest, CreateManualGameRequest, DiscoveredGame, Game, GameSource, GenerationRule};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use uuid::Uuid;
use super::{create_series, ensure_collection_suffix, list_all_sources, list_sources_for_game, load_generation_rules, make_sort_title, map_game_row, next_series_position, normalize_blacklist_key, normalize_completion_status, normalize_edition_tag, normalize_optional_trimmed, now_iso, query_all, sanitize_title, serialize_extra_generation_ids, with_immediate_tx, GAME_COLS};

pub fn list_games(conn: &Connection, include_hidden: bool) -> Result<Vec<Game>, String> {
    let where_clause = if include_hidden { "" } else { "WHERE is_hidden = 0 " };
    query_all(
        conn,
        &format!("SELECT {GAME_COLS} FROM games {where_clause}ORDER BY sort_title ASC"),
        [],
        map_game_row,
    )
}

pub fn get_game(conn: &Connection, game_id: &str) -> Result<Option<Game>, String> {
    let mut game = conn
        .query_row(&format!("SELECT {GAME_COLS} FROM games WHERE id = ?1"), params![game_id], map_game_row)
        .optional()
        .map_err(|e| e.to_string())?;
    if let Some(ref mut g) = game {
        g.sources = Some(list_sources_for_game(conn, &g.id)?);
    }
    Ok(game)
}

pub fn create_manual_game(conn: &Connection, req: &CreateManualGameRequest) -> Result<Game, String> {
    let game_id = Uuid::new_v4().to_string();
    let source_id = Uuid::new_v4().to_string();
    let clean_title = sanitize_title(&req.title);
    let sort_title = make_sort_title(&clean_title);
    let added_at = now_iso();
    let platform = req.platform_label.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("PC");
    let install_dir = normalize_optional_trimmed(req.working_dir.as_deref()).or_else(|| {
        Path::new(&req.executable_path)
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .filter(|s| !s.trim().is_empty())
    });

    let launcher_raw = req.launcher_type.as_deref().map(|s| s.trim().to_ascii_lowercase());
    let launcher = match launcher_raw.as_deref() {
        Some(l @ ("steam" | "epic" | "gog" | "ea" | "xbox" | "ubisoft" | "emulator" | "custom")) => l,
        _ => "custom",
    };
    let is_emulator = launcher == "emulator";
    let controller_support = if is_emulator { "controller" } else { "km_only" };
    let generation_id = if is_emulator {
        let rules = load_generation_rules(conn);
        compute_game_generation(true, platform, None, &rules)
    } else {
        None
    };

    let clean_series_id = normalize_optional_trimmed(req.series_id.as_deref());
    let series_position = clean_series_id.as_deref().map_or(0, |sid| next_series_position(conn, sid));

    with_immediate_tx(conn, "create_manual_game", || {
        conn.execute(
            "INSERT INTO games (
                id, series_id, series_position, title, sort_title, controller_support,
                completion_status, is_favorite, is_hidden, added_at,
                is_series_manual_override, last_played_at, generation_id, is_generation_manual_override
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'unplayed', 0, 0, ?7, ?8, NULL, ?9, 0)",
            params![
                game_id, clean_series_id, series_position, clean_title, sort_title,
                controller_support, added_at, i32::from(clean_series_id.is_some()), generation_id,
            ],
        )
        .map_err(|e| format!("Failed to create manual game: {e}"))?;

        let external_app_id = normalize_optional_trimmed(req.external_app_id.as_deref());
        conn.execute(
            "INSERT INTO game_sources (
                id, game_id, launcher_type, external_app_id, platform_label, install_dir, executable_path,
                launch_args, is_installed, is_default
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1, 1)",
            params![
                source_id, game_id, launcher, external_app_id, platform,
                install_dir, req.executable_path, req.launch_args,
            ],
        )
        .map_err(|e| format!("Failed to create manual game source: {e}"))?;
        Ok(())
    })?;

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
    let clean_sort = if clean_sort_raw.is_empty() { make_sort_title(&clean_title) } else { clean_sort_raw };
    conn.execute(
        "UPDATE games SET
            series_id = ?2, series_position = ?3, title = ?4, sort_title = ?5,
            description = ?6, release_date = ?7, developer = ?8, publisher = ?9,
            controller_support = ?10, completion_status = ?11, is_favorite = ?12, is_hidden = ?13,
            poster_path = ?14, hero_path = ?15, logo_path = ?16, metadata_json = ?17,
            is_series_manual_override = ?18, last_played_at = COALESCE(?19, last_played_at),
            generation_id = ?20, is_generation_manual_override = ?21, icon_path = ?22,
            franchise = ?23, is_franchise_locked = ?24, extra_generation_ids = ?25, edition_tag = ?26
         WHERE id = ?1",
        params![
            game.id, game.series_id, game.series_position, clean_title, clean_sort,
            game.description, game.release_date, game.developer, game.publisher,
            controller, completion_status, i32::from(game.is_favorite), i32::from(game.is_hidden),
            game.poster_path, game.hero_path, game.logo_path, game.metadata_json,
            i32::from(game.is_series_manual_override), game.last_played_at,
            game.generation_id, i32::from(game.is_generation_manual_override), game.icon_path,
            franchise, i32::from(game.is_franchise_locked), extra_gens, edition_tag,
        ],
    )
    .map_err(|e| format!("Failed to update game: {e}"))?;
    Ok(())
}

fn set_game_col<V: rusqlite::ToSql>(
    conn: &Connection,
    gid: &str,
    col: &str,
    val: V,
) -> Result<(), String> {
    conn.execute(&format!("UPDATE games SET {col} = ?2 WHERE id = ?1"), params![gid, val])
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn update_lockable_col(
    conn: &Connection,
    gid: &str,
    val_col: &str,
    lock_col: &str,
    val_opt: Option<&Option<String>>,
    lock_opt: Option<bool>,
) -> Result<(), String> {
    if let Some(raw) = val_opt {
        let val = normalize_optional_trimmed(raw.as_deref());
        let lock_flag = i32::from(lock_opt.unwrap_or(true));
        conn.execute(
            &format!("UPDATE games SET {val_col} = ?2, {lock_col} = ?3 WHERE id = ?1"),
            params![gid, val, lock_flag],
        )
        .map_err(|e| e.to_string())?;
    } else if let Some(lock) = lock_opt {
        set_game_col(conn, gid, lock_col, i32::from(lock))?;
    }
    Ok(())
}

/// Bulk-updates shared metadata/organization fields for multiple games.
/// NEVER modifies `title`, `sort_title`, `release_date`, `description`,
/// `poster_path`, `hero_path`, `logo_path`, or `game_sources`.
pub fn bulk_update_games(conn: &Connection, req: &BulkUpdateGamesRequest) -> Result<(), String> {
    if req.game_ids.is_empty() {
        return Ok(());
    }
    let normalized_controller = req.controller_support.as_deref().map(|c| normalize_controller_support(Some(c)));

    with_immediate_tx(conn, "bulk_update_games", || {
        for gid in &req.game_ids {
            if let Some(ref series_opt) = req.series_id {
                let norm_sid = normalize_optional_trimmed(series_opt.as_deref());
                let pos = norm_sid.as_deref().map_or(0, |s| next_series_position(conn, s));
                let lock_flag = i32::from(req.lock_series.unwrap_or(true));
                conn.execute(
                    "UPDATE games SET series_id = ?2, series_position = ?3, is_series_manual_override = ?4 WHERE id = ?1",
                    params![gid, norm_sid, pos, lock_flag],
                )
                .map_err(|e| e.to_string())?;
            } else if let Some(lock) = req.lock_series {
                set_game_col(conn, gid, "is_series_manual_override", i32::from(lock))?;
            }
            if let Some(ref dev_opt) = req.developer {
                set_game_col(conn, gid, "developer", normalize_optional_trimmed(dev_opt.as_deref()))?;
            }
            if let Some(ref pub_opt) = req.publisher {
                set_game_col(conn, gid, "publisher", normalize_optional_trimmed(pub_opt.as_deref()))?;
            }
            if let Some(ref cs) = normalized_controller {
                set_game_col(conn, gid, "controller_support", cs)?;
            }
            if let Some(ref status) = req.completion_status {
                set_game_col(conn, gid, "completion_status", normalize_completion_status(status))?;
            }
            update_lockable_col(conn, gid, "generation_id", "is_generation_manual_override", req.generation_id.as_ref(), req.lock_generation)?;
            update_lockable_col(conn, gid, "franchise", "is_franchise_locked", req.franchise.as_ref(), req.lock_franchise)?;
            if let Some(ref extra_list) = req.extra_generation_ids {
                set_game_col(conn, gid, "extra_generation_ids", serialize_extra_generation_ids(extra_list))?;
            }
            if let Some(ref tag_opt) = req.edition_tag {
                set_game_col(conn, gid, "edition_tag", normalize_edition_tag(tag_opt.as_deref()))?;
            }
        }
        Ok(())
    })
}

/// Removes multiple game entries from SQLite in a single transaction.
/// Never deletes any files on disk.
pub fn delete_games_batch(conn: &Connection, game_ids: &[String]) -> Result<(), String> {
    if game_ids.is_empty() {
        return Ok(());
    }
    with_immediate_tx(conn, "delete_games_batch", || {
        let mut stmt = conn
            .prepare("DELETE FROM games WHERE id = ?1")
            .map_err(|e| format!("Failed to prepare batch delete: {e}"))?;
        for gid in game_ids {
            stmt.execute(params![gid])
                .map_err(|e| format!("Failed to delete game {gid} from database: {e}"))?;
        }
        Ok(())
    })
}

pub fn blacklist_games_batch(
    conn: &Connection,
    items: &[crate::models::BlacklistGameEntry],
) -> Result<Vec<BlacklistedItem>, String> {
    if items.is_empty() {
        return Ok(Vec::new());
    }
    with_immediate_tx(conn, "blacklist_games_batch", || {
        let added_at = now_iso();
        let mut seen_keys = HashSet::new();
        let mut created = Vec::with_capacity(items.len());
        let mut ins = conn
            .prepare(
                "INSERT INTO blacklisted_items (id, source_type, identifier, title, added_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(source_type, identifier) DO UPDATE SET
                     title = excluded.title, added_at = excluded.added_at
                 RETURNING id",
            )
            .map_err(|e| e.to_string())?;
        let mut del = conn.prepare("DELETE FROM games WHERE id = ?1").map_err(|e| e.to_string())?;
        for entry in items {
            let (norm_source, norm_ident) = normalize_blacklist_key(&entry.source_type, &entry.identifier);
            if norm_source.is_empty() || norm_ident.is_empty() {
                return Err(format!("Cannot blacklist game {} with blank source_type or identifier", entry.game_id));
            }
            del.execute(params![entry.game_id])
                .map_err(|e| format!("Failed to delete game {}: {e}", entry.game_id))?;
            if !seen_keys.insert((norm_source.clone(), norm_ident.clone())) {
                continue;
            }
            let actual_id: String = ins
                .query_row(params![Uuid::new_v4().to_string(), norm_source, norm_ident, entry.title, added_at], |r| r.get(0))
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
    })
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
    with_immediate_tx(conn, "move_games_to_series_batch", || {
        let mut next_pos = series_id.map_or(0, |sid| next_series_position(conn, sid));
        let lock_flag = i32::from(lock_manual_override);
        let mut stmt = conn
            .prepare("UPDATE games SET series_id = ?2, series_position = ?3, is_series_manual_override = ?4 WHERE id = ?1")
            .map_err(|e| format!("Failed to prepare batch move: {e}"))?;
        for gid in game_ids {
            let pos = if series_id.is_some() { let p = next_pos; next_pos += 1; p } else { 0 };
            stmt.execute(params![gid, series_id, pos, lock_flag])
                .map_err(|e| format!("Failed to move game {gid} to series: {e}"))?;
        }
        Ok(())
    })
}

pub fn reorder_games_in_series(conn: &Connection, ordered_game_ids: &[String]) -> Result<(), String> {
    if ordered_game_ids.is_empty() {
        return Ok(());
    }
    with_immediate_tx(conn, "reorder_games_in_series", || {
        let mut stmt = conn.prepare("UPDATE games SET series_position = ?2 WHERE id = ?1").map_err(|e| e.to_string())?;
        for (idx, gid) in ordered_game_ids.iter().enumerate() {
            stmt.execute(params![gid, idx as i32])
                .map_err(|e| format!("Failed to reorder game: {e}"))?;
        }
        Ok(())
    })
}

pub fn reorder_sub_series(conn: &Connection, ordered_series_ids: &[String]) -> Result<(), String> {
    if ordered_series_ids.is_empty() {
        return Ok(());
    }
    with_immediate_tx(conn, "reorder_sub_series", || {
        for (idx, sid) in ordered_series_ids.iter().enumerate() {
            conn.execute("UPDATE series SET sort_position = ?1 WHERE id = ?2", params![idx as i32, sid])
                .map_err(|e| format!("Failed to reorder sub-collections: {e}"))?;
            conn.execute(
                "UPDATE series SET custom_sub_order = 1
                 WHERE id IN (SELECT DISTINCT parent_series_id FROM series WHERE id = ?1 AND parent_series_id IS NOT NULL)",
                params![sid],
            )
            .map_err(|e| format!("Failed to mark parent custom_sub_order: {e}"))?;
        }
        Ok(())
    })
}

fn set_games_col_batch<V: rusqlite::ToSql + Copy>(
    conn: &Connection,
    label: &str,
    sql: &str,
    game_ids: &[String],
    val: V,
) -> Result<(), String> {
    if game_ids.is_empty() {
        return Ok(());
    }
    with_immediate_tx(conn, label, || {
        let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
        for gid in game_ids {
            stmt.execute(params![gid, val]).map_err(|e| e.to_string())?;
        }
        Ok(())
    })
}

pub fn set_games_hidden(conn: &Connection, game_ids: &[String], is_hidden: bool) -> Result<(), String> {
    set_games_col_batch(conn, "set_games_hidden", "UPDATE games SET is_hidden = ?2 WHERE id = ?1", game_ids, i32::from(is_hidden))
}

pub fn set_games_completion_status(conn: &Connection, game_ids: &[String], status: &str) -> Result<(), String> {
    let normalized = normalize_completion_status(status);
    set_games_col_batch(conn, "set_games_completion_status", "UPDATE games SET completion_status = ?2 WHERE id = ?1", game_ids, normalized.as_str())
}

pub(super) fn normalize_external_app_id_for_lookup(launcher_type: &str, raw: &str) -> Option<String> {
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

pub(super) fn is_primary_or_sole_source(conn: &Connection, game_id: &str, source_id: &str) -> Result<bool, String> {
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
    let Some(emu_id) = discovered.emulator_id.as_deref() else { return Ok(None) };
    let install_dir = discovered.install_dir.as_deref().map(str::trim).unwrap_or("");
    if install_dir.is_empty() {
        return Ok(None);
    }
    let target_lower = clean_title.to_lowercase();
    let group_key_lower = discovered.multi_disc_group_key.as_deref().map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty());

    let rows: Vec<(String, String, Option<String>, Option<String>)> = query_all(
        conn,
        "SELECT gs.id, gs.game_id, gs.rom_path, gs.edition_label
         FROM game_sources gs
         INNER JOIN games g ON g.id = gs.game_id
         WHERE gs.launcher_type = 'emulator'
           AND gs.emulator_id = ?1
           AND LOWER(COALESCE(gs.install_dir, '')) = LOWER(?2)
           AND LOWER(gs.platform_label) = LOWER(?4)
           AND (LOWER(g.title) = LOWER(?3) OR gs.rom_path LIKE '%(%' OR gs.rom_path LIKE '%Disc%' OR gs.rom_path LIKE '%Disk%')",
        params![emu_id, install_dir, clean_title, discovered.platform_label],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?;

    for (src_id, game_id, rom_path, existing_label) in rows {
        let Some(ref rp) = rom_path else { continue };
        let file_name = rp.rsplit(['/', '\\']).next().unwrap_or(rp.as_str());
        let Some(stem) = Path::new(file_name).file_stem().and_then(|s| s.to_str()) else { continue };
        let existing_lower = sanitize_title(&crate::launchers::emulators::clean_rom_title(stem)).to_lowercase();
        let key_matches = group_key_lower
            .as_deref()
            .is_some_and(|gk| existing_lower == gk || format!("{}|{}", emu_id.to_lowercase(), existing_lower) == gk);
        if (existing_lower == target_lower || key_matches) && crate::launchers::emulators::has_disc_marker(stem) {
            if existing_label.as_deref().map(str::trim).is_none_or(|s| s.is_empty()) {
                if let Some(backfill) = crate::launchers::emulators::extract_disc_label(stem) {
                    conn.execute("UPDATE game_sources SET edition_label = ?2 WHERE id = ?1", params![src_id, backfill])
                        .map_err(|e| e.to_string())?;
                }
            }
            return Ok(Some(game_id));
        }
    }
    Ok(None)
}

fn find_existing_source_game(
    tx: &Connection,
    d: &DiscoveredGame,
    clean_ext_id: Option<&str>,
) -> Result<Option<(String, String, String)>, String> {
    let map_row = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?, r.get(2)?));
    if let Some(ext_id) = clean_ext_id {
        if matches!(d.launcher_type.as_str(), "emulator" | "xbox") {
            let norm = normalize_external_app_id_for_lookup(&d.launcher_type, ext_id).unwrap_or_default();
            tx.query_row(
                "SELECT id, game_id, platform_label FROM game_sources
                 WHERE launcher_type = ?1 AND LOWER(REPLACE(COALESCE(external_app_id, ''), '/', '\\')) = ?2 LIMIT 1",
                params![d.launcher_type, norm],
                map_row,
            )
            .optional()
            .map_err(|e| e.to_string())
        } else {
            tx.query_row(
                "SELECT id, game_id, platform_label FROM game_sources WHERE launcher_type = ?1 AND external_app_id = ?2 LIMIT 1",
                params![d.launcher_type, ext_id],
                map_row,
            )
            .optional()
            .map_err(|e| e.to_string())
        }
    } else if let Some(rom) = &d.rom_path {
        tx.query_row(
            "SELECT id, game_id, platform_label FROM game_sources
             WHERE launcher_type = 'emulator' AND LOWER(REPLACE(COALESCE(rom_path, ''), '/', '\\')) = LOWER(REPLACE(?1, '/', '\\')) LIMIT 1",
            params![rom],
            map_row,
        )
        .optional()
        .map_err(|e| e.to_string())
    } else {
        Ok(None)
    }
}

/// Inserts or merges a discovered game from a store or emulator scan.
/// Skips blacklisted items and matches exact `(launcher_type, external_app_id)` or `rom_path`,
/// plus multi-disc emulator ROM sets sharing `multi_disc_group_key`.
pub fn upsert_discovered_game(conn: &Connection, discovered: &DiscoveredGame) -> Result<Option<String>, String> {
    let generation_rules = load_generation_rules(conn);
    let (_, _, resolved_ids) = upsert_discovered_games_inner(conn, std::slice::from_ref(discovered), &generation_rules)?;
    Ok(resolved_ids.into_iter().next().flatten())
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
    with_immediate_tx(conn, "batch upsert", || {
        upsert_discovered_games_inner(conn, discovered, generation_rules).map(|(c, ids, _)| (c, ids))
    })
}

fn upsert_discovered_games_inner(
    tx: &Connection,
    discovered: &[DiscoveredGame],
    generation_rules: &[GenerationRule],
) -> Result<(i32, Vec<String>, Vec<Option<String>>), String> {
    let blacklist: HashSet<(String, String)> = query_all(
        tx,
        "SELECT source_type, identifier FROM blacklisted_items",
        [],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
    )?
    .into_iter()
    .map(|(st, ident)| normalize_blacklist_key(&st, &ident))
    .collect();

    let mut batch_multi_disc_games: HashMap<String, String> = HashMap::new();
    let mut upserted_count = 0i32;
    let mut created_ids = Vec::new();
    let mut resolved_ids = Vec::with_capacity(discovered.len());
    let now = now_iso();

    for d in discovered {
        let blacklist_type = if d.launcher_type == "emulator" { "rom" } else { d.launcher_type.as_str() };
        let clean_ext_id = d.external_app_id.as_deref().map(str::trim).filter(|s| !s.is_empty());
        let identifier = clean_ext_id.or(d.rom_path.as_deref()).unwrap_or(d.title.as_str());
        if blacklist.contains(&normalize_blacklist_key(blacklist_type, identifier)) {
            resolved_ids.push(None);
            continue;
        }

        let is_rom = d.launcher_type == "emulator";
        let effective_installed = d.is_installed || is_rom;

        if let Some((source_id, game_id, existing_platform)) = find_existing_source_game(tx, d, clean_ext_id)? {
            if let Some(ref gk) = d.multi_disc_group_key {
                batch_multi_disc_games.insert(gk.clone(), game_id.clone());
            }
            let platform_changed = is_rom && existing_platform != d.platform_label;
            let next_platform = if platform_changed { d.platform_label.as_str() } else { existing_platform.as_str() };
            tx.execute(
                "UPDATE game_sources SET
                    is_installed = ?2, install_dir = COALESCE(?3, install_dir),
                    executable_path = COALESCE(?4, executable_path), launch_uri = COALESCE(?5, launch_uri),
                    install_uri = COALESCE(?6, install_uri), install_size_bytes = COALESCE(?7, install_size_bytes),
                    emulator_id = COALESCE(?8, emulator_id), emulator_profile_id = COALESCE(?9, emulator_profile_id),
                    launch_args = COALESCE(?10, launch_args), edition_label = COALESCE(edition_label, ?11),
                    platform_label = ?12
                 WHERE id = ?1",
                params![
                    source_id, i32::from(effective_installed), d.install_dir, d.executable_path,
                    d.launch_uri, d.install_uri, d.install_size_bytes, d.emulator_id,
                    d.emulator_profile_id, d.launch_args, d.edition_label, next_platform,
                ],
            )
            .map_err(|e| e.to_string())?;

            if is_primary_or_sole_source(tx, &game_id, &source_id)? {
                let computed_gen = compute_game_generation(is_rom, &d.platform_label, d.release_date.as_deref(), generation_rules);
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
            resolved_ids.push(Some(game_id));
            continue;
        }

        let clean_title = sanitize_title(&d.title);
        let existing_multi_game_id = if is_rom {
            if let Some(ref gk) = d.multi_disc_group_key {
                if let Some(gid) = batch_multi_disc_games.get(gk) {
                    Some(gid.clone())
                } else {
                    let found = find_existing_multi_disc_game(tx, d, &clean_title)?;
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
            let controller = normalize_controller_support(d.controller_support.as_deref().or(is_rom.then_some("controller")));
            let gen_id = compute_game_generation(is_rom, &d.platform_label, d.release_date.as_deref(), generation_rules);
            tx.execute(
                "INSERT INTO games (
                    id, title, sort_title, release_date, controller_support,
                    completion_status, is_favorite, is_hidden, added_at,
                    is_series_manual_override, last_played_at, generation_id, is_generation_manual_override
                 ) VALUES (?1, ?2, ?3, ?4, ?5, 'unplayed', 0, 0, ?6, 0, NULL, ?7, 0)",
                params![game_id, clean_title, sort_title, d.release_date, controller, now, gen_id],
            )
            .map_err(|e| format!("Failed to insert discovered game: {e}"))?;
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

        tx.execute(
            "INSERT INTO game_sources (
                id, game_id, launcher_type, external_app_id, edition_label, platform_label,
                emulator_id, emulator_profile_id, rom_path, install_dir, executable_path, launch_uri, install_uri,
                launch_args, is_installed, is_default, install_size_bytes
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
            params![
                Uuid::new_v4().to_string(), game_id, d.launcher_type, d.external_app_id,
                effective_edition_label, d.platform_label, d.emulator_id, d.emulator_profile_id,
                d.rom_path, d.install_dir, d.executable_path, d.launch_uri, d.install_uri,
                d.launch_args, i32::from(effective_installed), i32::from(is_new_game), d.install_size_bytes,
            ],
        )
        .map_err(|e| format!("Failed to insert game source: {e}"))?;

        upserted_count += 1;
        resolved_ids.push(Some(game_id));
    }

    Ok((upserted_count, created_ids, resolved_ids))
}

/// Records the current UTC timestamp as `last_played_at` for a launched game
/// and automatically transitions `completion_status` from `'unplayed'` to `'playing'`.
pub fn record_game_launched(conn: &Connection, game_id: &str) -> Result<(), String> {
    conn.execute(
        "UPDATE games SET last_played_at = ?2,
             completion_status = CASE WHEN completion_status = 'unplayed' THEN 'playing' ELSE completion_status END
         WHERE id = ?1",
        params![game_id, now_iso()],
    )
    .map_err(|e| format!("Failed to record game launch: {e}"))?;
    Ok(())
}

/// Returns up to `limit` most recently played games (ordered by `last_played_at DESC`) with `sources` attached.
pub fn list_recently_played_games(conn: &Connection, limit: usize) -> Result<Vec<Game>, String> {
    let mut games = query_all(
        conn,
        &format!("SELECT {GAME_COLS} FROM games WHERE last_played_at IS NOT NULL AND is_hidden = 0 ORDER BY last_played_at DESC LIMIT ?1"),
        params![limit as i64],
        map_game_row,
    )?;
    for g in &mut games {
        g.sources = Some(list_sources_for_game(conn, &g.id)?);
    }
    Ok(games)
}

/// Recomputes `generation_id` for every game where `is_generation_manual_override = 0`.
/// Returns the number of games whose `generation_id` changed.
pub fn recompute_all_generations(conn: &Connection, rules: &[GenerationRule]) -> Result<usize, String> {
    with_immediate_tx(conn, "generation recompute", || {
        let games = list_games(conn, true)?;
        let mut sources_by_game: HashMap<String, Vec<GameSource>> = HashMap::new();
        for s in list_all_sources(conn)? {
            sources_by_game.entry(s.game_id.clone()).or_default().push(s);
        }
        let mut updated = 0usize;
        for g in &games {
            if g.is_generation_manual_override {
                continue;
            }
            let primary = sources_by_game.get(&g.id).and_then(|l| l.iter().find(|s| s.is_default).or_else(|| l.first()));
            let (is_rom, platform_label) = match primary {
                Some(s) => (s.launcher_type == "emulator", s.platform_label.as_str()),
                None => (false, "PC"),
            };
            let computed = compute_game_generation(is_rom, platform_label, g.release_date.as_deref(), rules);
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
    })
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
        .map(|s| if is_emu || is_xbox { norm_key(s) } else { s.clone() })
        .collect();

    with_immediate_tx(conn, "reconcile_store_installed_state", || {
        let rows: Vec<(String, Option<String>, Option<String>)> = query_all(
            conn,
            "SELECT id, external_app_id, rom_path FROM game_sources WHERE launcher_type = ?1 AND is_installed = 1",
            params![launcher_type],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let mut unmarked = 0usize;
        for (source_id, ext_id, rom_path) in rows {
            let key = if is_emu {
                rom_path.as_deref().map(norm_key)
            } else if is_xbox {
                ext_id.as_deref().map(norm_key)
            } else {
                ext_id
            };
            if let Some(k) = key {
                if !seen_set.contains(&k) {
                    unmarked += conn
                        .execute(
                            "UPDATE game_sources SET is_installed = 0, install_dir = NULL, executable_path = NULL, install_size_bytes = NULL WHERE id = ?1",
                            params![source_id],
                        )
                        .map_err(|e| e.to_string())?;
                }
            }
        }
        Ok(unmarked)
    })
}

fn list_source_ids_and_labels(conn: &Connection, game_id: &str) -> Result<Vec<(String, Option<String>)>, String> {
    query_all(
        conn,
        "SELECT id, edition_label FROM game_sources WHERE game_id = ?1",
        params![game_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
}

/// Merges one or more secondary games into a primary game inside an atomic transaction.
/// Sources from secondary games are reassigned to `primary_game_id` with preserved/resolved labels,
/// and secondary `games` rows are deleted.
pub fn merge_games(
    conn: &Connection,
    primary_game_id: &str,
    secondary_game_ids: &[String],
    source_labels: Option<&HashMap<String, String>>,
) -> Result<(), String> {
    let clean_label = |raw: Option<&String>| -> Option<String> {
        raw.map(|s| s.trim()).filter(|s| !s.is_empty()).map(String::from)
    };
    with_immediate_tx(conn, "merge", || {
        let primary_title: String = conn
            .query_row("SELECT title FROM games WHERE id = ?1", params![primary_game_id], |r| r.get(0))
            .optional()
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "Primary game not found".to_string())?;

        let mut seen = HashSet::from([primary_game_id]);
        let mut valid_secondaries: Vec<(String, String)> = Vec::new();
        for sec_id in secondary_game_ids {
            if !seen.insert(sec_id.as_str()) {
                continue;
            }
            if let Some(title) = conn
                .query_row("SELECT title FROM games WHERE id = ?1", params![sec_id], |r| r.get::<_, String>(0))
                .optional()
                .map_err(|e| e.to_string())?
            {
                valid_secondaries.push((sec_id.clone(), title));
            }
        }
        if valid_secondaries.is_empty() {
            return Ok(());
        }

        for (src_id, existing_label) in list_source_ids_and_labels(conn, primary_game_id)? {
            let explicit = source_labels
                .and_then(|m| clean_label(m.get(&src_id)).or_else(|| clean_label(m.get(primary_game_id))));
            let new_label = explicit.or_else(|| clean_label(existing_label.as_ref()).is_none().then(|| primary_title.clone()));
            if let Some(lbl) = new_label {
                conn.execute("UPDATE game_sources SET edition_label = ?1 WHERE id = ?2", params![lbl, src_id])
                    .map_err(|e| e.to_string())?;
            }
        }

        for (sec_id, sec_title) in valid_secondaries {
            for (src_id, existing_label) in list_source_ids_and_labels(conn, &sec_id)? {
                let label = source_labels
                    .and_then(|m| clean_label(m.get(&src_id)).or_else(|| clean_label(m.get(&sec_id))))
                    .or_else(|| clean_label(existing_label.as_ref()))
                    .unwrap_or_else(|| sec_title.clone());
                conn.execute(
                    "UPDATE game_sources SET game_id = ?1, is_default = 0, edition_label = ?2 WHERE id = ?3",
                    params![primary_game_id, label, src_id],
                )
                .map_err(|e| e.to_string())?;
            }
            conn.execute("DELETE FROM games WHERE id = ?1", params![sec_id])
                .map_err(|e| e.to_string())?;
        }

        let has_default: bool = conn
            .query_row("SELECT EXISTS(SELECT 1 FROM game_sources WHERE game_id = ?1 AND is_default = 1)", params![primary_game_id], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if !has_default {
            conn.execute(
                "UPDATE game_sources SET is_default = 1
                 WHERE id = (SELECT id FROM game_sources WHERE game_id = ?1 ORDER BY is_installed DESC, id ASC LIMIT 1)",
                params![primary_game_id],
            )
            .map_err(|e| e.to_string())?;
        }
        Ok(())
    })
}

/// Assigns a game (and any other unlocked games sharing the same `franchise`)
/// to a top-level collection (`parent_series_id IS NULL`) matching `franchise_name`
/// (case-insensitive, trimmed).
/// - If no matching top-level collection exists and fewer than 2 games match, NO collection is created and `Ok(None)` is returned.
/// - NEVER sets `is_series_manual_override = 1`, NEVER creates sub-collections,
///   and NEVER overwrites games that already have `is_series_manual_override = 1`.
pub fn assign_game_to_franchise_collection(
    conn: &Connection,
    game_id: &str,
    franchise_name: &str,
) -> Result<Option<String>, String> {
    let trimmed = franchise_name.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }

    with_immediate_tx(conn, "franchise collection", || {
        let game_exists: bool = conn
            .query_row("SELECT EXISTS(SELECT 1 FROM games WHERE id = ?1)", params![game_id], |r| r.get(0))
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
                   AND parent_series_id IS NULL LIMIT 1",
                params![clean_franchise, suffixed],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;

        let target_lower = clean_franchise.to_lowercase();
        let matching_ids: Vec<(String, Option<String>)> = query_all(
            conn,
            "SELECT id, franchise, series_id FROM games
             WHERE (id = ?1 OR (franchise IS NOT NULL AND trim(franchise) != ''))
               AND is_series_manual_override = 0",
            params![game_id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, Option<String>>(2)?)),
        )?
        .into_iter()
        .filter(|(id, fr, _)| {
            id == game_id || fr.as_deref().is_some_and(|s| sanitize_title(s).to_lowercase() == target_lower)
        })
        .map(|(id, _, sid)| (id, sid))
        .collect();

        let series_id = match existing {
            Some(id) => id,
            None if matching_ids.len() >= 2 => create_series(conn, &suffixed, None, None, None, false)?.id,
            None => return Ok(None),
        };

        let descendants: HashSet<String> = query_all(
            conn,
            "WITH RECURSIVE d(id) AS (
                 SELECT id FROM series WHERE id = ?1
                 UNION
                 SELECT s.id FROM series s JOIN d ON s.parent_series_id = d.id
             )
             SELECT id FROM d",
            params![series_id],
            |r| r.get::<_, String>(0),
        )?
        .into_iter()
        .collect();

        let mut next_pos = next_series_position(conn, &series_id);
        for (mid, cur_sid) in matching_ids {
            if cur_sid.as_deref().is_some_and(|sid| descendants.contains(sid)) {
                continue;
            }
            if mid != game_id && cur_sid.is_some() {
                continue;
            }
            conn.execute(
                "UPDATE games SET series_id = ?2, series_position = ?3 WHERE id = ?1 AND is_series_manual_override = 0",
                params![mid, series_id, next_pos],
            )
            .map_err(|e| format!("Failed to assign game(s) to franchise collection: {e}"))?;
            next_pos += 1;
        }

        let current_series_id: Option<String> = conn
            .query_row("SELECT series_id FROM games WHERE id = ?1", params![game_id], |r| r.get(0))
            .optional()
            .map_err(|e| e.to_string())?
            .flatten();
        Ok((current_series_id.as_deref() == Some(series_id.as_str())).then_some(series_id))
    })
}
