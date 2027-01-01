use crate::models::{GameSource, LibraryPayload, StoreSyncStatus, SyncStatus};
use rusqlite::Connection;
use std::collections::HashMap;
use super::{get_app_settings, list_all_sources, list_blacklisted_items, list_emulators, list_games, list_series, query_all, with_tx};

pub fn load_library_payload(conn: &Connection) -> Result<LibraryPayload, String> {
    with_tx(conn, "BEGIN DEFERRED", "library snapshot", || {
        let series = list_series(conn)?;
        let mut games = list_games(conn, true)?;
        let mut sources_by_game: HashMap<String, Vec<GameSource>> = HashMap::new();
        for s in list_all_sources(conn)? {
            sources_by_game.entry(s.game_id.clone()).or_default().push(s);
        }
        for g in &mut games {
            g.sources = Some(sources_by_game.remove(&g.id).unwrap_or_default());
        }
        Ok(LibraryPayload {
            series,
            games,
            emulators: list_emulators(conn)?,
            blacklist: list_blacklisted_items(conn)?,
            settings: get_app_settings(conn)?,
            sync_status: get_sync_status(conn)?,
            banner_summary: None, // Populated by command handler from artwork::load_banner_summary
        })
    })
}

pub fn get_sync_status(conn: &Connection) -> Result<SyncStatus, String> {
    let rows = query_all(
        conn,
        "SELECT store, status_json FROM sync_state",
        [],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
    )?;
    let mut stores = HashMap::new();
    let mut is_syncing = false;
    let mut active_store = None;
    for (store, json) in rows {
        if let Ok(status) = serde_json::from_str::<StoreSyncStatus>(&json) {
            if status.is_running {
                is_syncing = true;
                active_store = Some(store.clone());
            }
            stores.insert(store, status);
        }
    }
    Ok(SyncStatus { is_syncing, active_store, stores })
}
