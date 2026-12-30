use crate::models::{compute_game_generation, normalize_controller_support, BlacklistedItem, BulkUpdateGamesRequest, CreateManualGameRequest, DiscoveredGame, Game, GameSource, GenerationRule};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use uuid::Uuid;
use super::{create_series, ensure_collection_suffix, is_blacklisted, list_all_sources, list_sources_for_game, load_generation_rules, make_sort_title, map_game_row, normalize_blacklist_key, normalize_completion_status, normalize_edition_tag, normalize_optional_trimmed, now_iso, sanitize_title, serialize_extra_generation_ids, set_game_categories_inner};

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

pub(super) fn is_primary_or_sole_source(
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
