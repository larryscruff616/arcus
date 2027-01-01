use crate::models::{AppSettings, BlacklistedItem, GenerationRule, StoreSyncStatus};
use rusqlite::{params, Connection};
use std::collections::HashMap;
use super::{get_setting_json, query_all, set_setting_json, with_immediate_tx};

pub fn list_blacklisted_items(conn: &Connection) -> Result<Vec<BlacklistedItem>, String> {
    query_all(
        conn,
        "SELECT id, source_type, identifier, title, added_at FROM blacklisted_items ORDER BY added_at DESC",
        [],
        |r| Ok(BlacklistedItem {
            id: r.get(0)?,
            source_type: r.get(1)?,
            identifier: r.get(2)?,
            title: r.get(3)?,
            added_at: r.get(4)?,
        }),
    )
}

pub fn remove_blacklisted_item(conn: &Connection, id: &str) -> Result<(), String> {
    conn.execute("DELETE FROM blacklisted_items WHERE id = ?1", params![id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn clear_blacklist(conn: &Connection) -> Result<usize, String> {
    conn.execute("DELETE FROM blacklisted_items", [])
        .map_err(|e| format!("Failed to clear blacklist: {e}"))
}

pub fn count_games_per_launcher(conn: &Connection) -> Result<HashMap<String, i32>, String> {
    let rows = query_all(
        conn,
        "SELECT launcher_type, COUNT(DISTINCT game_id) FROM game_sources GROUP BY launcher_type",
        [],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, i32>(1)?)),
    )?;
    Ok(rows.into_iter().collect())
}

/// Pure DB-only helper returning generation rules without querying OS Credential Manager (DB2-19).
pub fn load_generation_rules(conn: &Connection) -> Vec<GenerationRule> {
    get_setting_json(conn, "app_settings")
        .ok()
        .flatten()
        .and_then(|json| serde_json::from_str::<serde_json::Value>(&json).ok())
        .and_then(|val| val.get("generations").cloned())
        .and_then(|gen_val| serde_json::from_value::<Vec<GenerationRule>>(gen_val).ok())
        .filter(|rules| !rules.is_empty())
        .unwrap_or_else(crate::models::default_generations)
}

pub fn get_app_settings(conn: &Connection) -> Result<AppSettings, String> {
    let mut settings: AppSettings = get_setting_json(conn, "app_settings")?
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default();

    for (k, v) in crate::models::default_source_metadata_routes() {
        settings.source_metadata_routes.entry(k).or_insert(v);
    }

    let counts = count_games_per_launcher(conn).unwrap_or_default();
    for store in ["steam", "epic", "gog", "ea", "xbox", "ubisoft", "emulator"] {
        let cfg = settings.stores.entry(store.to_string()).or_default();
        cfg.connected = crate::credentials::is_store_connected(store);
        cfg.last_game_count = *counts.get(store).unwrap_or(&0);
        if cfg.last_game_count == 0 && !cfg.connected {
            cfg.last_synced_at = None;
        }
    }
    Ok(settings)
}

/// Atomically merges only the top-level keys present in `patch` into the stored `AppSettings` JSON (CONF-01).
/// - When `patch` contains `stores`, merges per-store `enabled` without overwriting backend-owned
///   `connected`, `last_synced_at`, or `last_game_count`.
/// - Never overwrites `custom_platform_banners` unless explicitly present in `patch`.
pub fn patch_app_settings(conn: &Connection, patch: &serde_json::Value) -> Result<AppSettings, String> {
    let patch_obj = patch.as_object().ok_or_else(|| "Settings patch must be a JSON object".to_string())?;

    with_immediate_tx(conn, "patch_app_settings", || {
        let mut base_val: serde_json::Value = get_setting_json(conn, "app_settings")?
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_else(|| serde_json::to_value(AppSettings::default()).unwrap_or_default());
        let base_obj = base_val
            .as_object_mut()
            .ok_or_else(|| "Stored app_settings is not a JSON object".to_string())?;

        for (k, v) in patch_obj {
            if k == "stores" {
                if let Some(patch_stores) = v.as_object() {
                    let base_stores = base_obj
                        .entry("stores".to_string())
                        .or_insert_with(|| serde_json::json!({}));
                    if let Some(base_stores) = base_stores.as_object_mut() {
                        for (store_key, store_patch_val) in patch_stores {
                            if let Some(enabled_val) = store_patch_val.as_object().and_then(|o| o.get("enabled")) {
                                let entry = base_stores.entry(store_key.clone()).or_insert_with(|| {
                                    serde_json::json!({
                                        "enabled": false, "connected": false,
                                        "last_synced_at": null, "last_game_count": 0
                                    })
                                });
                                if let Some(entry_obj) = entry.as_object_mut() {
                                    entry_obj.insert("enabled".to_string(), enabled_val.clone());
                                }
                            }
                        }
                    }
                }
            } else {
                base_obj.insert(k.clone(), v.clone());
            }
        }

        serde_json::from_value::<AppSettings>(base_val.clone())
            .map_err(|e| format!("Invalid app_settings patch: {e}"))?;
        let serialized = serde_json::to_string(&base_val)
            .map_err(|e| format!("Failed to serialize patched app_settings: {e}"))?;
        set_setting_json(conn, "app_settings", &serialized)
    })?;
    get_app_settings(conn)
}

pub fn save_store_sync_status(conn: &Connection, status: &StoreSyncStatus) -> Result<(), String> {
    let json = serde_json::to_string(status).map_err(|e| e.to_string())?;
    conn.execute("INSERT OR REPLACE INTO sync_state (store, status_json) VALUES (?1, ?2)", params![status.store, json])
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Resets any sync_state entries left in a running state after a crash or forced exit.
/// Returns the number of rows reset.
pub fn reset_stale_sync_states(conn: &Connection) -> Result<usize, String> {
    with_immediate_tx(conn, "reset_stale_sync_states", || {
        let entries = query_all(
            conn,
            "SELECT store, status_json FROM sync_state",
            [],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )?;
        let mut reset_count = 0usize;
        for (store, json) in entries {
            if let Ok(mut status) = serde_json::from_str::<StoreSyncStatus>(&json) {
                let phase_is_active = matches!(
                    status.phase.as_str(),
                    "scanning_installed" | "syncing_owned" | "fetching_metadata" | "running" | "scanning" | "syncing" | "fetching" | "cancelling"
                );
                if status.is_running || phase_is_active {
                    status.is_running = false;
                    if phase_is_active {
                        status.phase = "idle".to_string();
                    }
                    let updated = serde_json::to_string(&status).map_err(|e| e.to_string())?;
                    conn.execute("INSERT OR REPLACE INTO sync_state (store, status_json) VALUES (?1, ?2)", params![store, updated])
                        .map_err(|e| e.to_string())?;
                    reset_count += 1;
                }
            }
        }
        Ok(reset_count)
    })
}
