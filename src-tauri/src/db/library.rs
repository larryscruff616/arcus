use crate::models::{GameSource, LibraryPayload, StoreSyncStatus, SyncStatus};
use rusqlite::Connection;
use std::collections::HashMap;
use super::{get_app_settings, list_all_sources, list_blacklisted_items, list_emulators, list_games, list_series};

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

        let emulators = list_emulators(conn)?;
        let blacklist = list_blacklisted_items(conn)?;
        let settings = get_app_settings(conn)?;
        let sync_status = get_sync_status(conn)?;

        Ok(LibraryPayload {
            series,
            games,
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
