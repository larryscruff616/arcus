use crate::models::{Game, GameSource, LibraryPayload, StoreSyncStatus, SyncStatus};
use rusqlite::{params, Connection};
use std::collections::HashMap;
use super::{get_app_settings, list_all_category_items, list_all_sources, list_blacklisted_items, list_categories, list_emulators, list_games, list_series, map_game_row};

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
