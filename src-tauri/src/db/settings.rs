use crate::models::{AppSettings, BlacklistedItem, GenerationRule, StoreSyncStatus};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;
use uuid::Uuid;
use super::{normalize_blacklist_key, now_iso};

pub fn list_blacklisted_items(conn: &Connection) -> Result<Vec<BlacklistedItem>, String> {
    let mut stmt = conn
        .prepare("SELECT id, source_type, identifier, title, added_at FROM blacklisted_items ORDER BY added_at DESC")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(BlacklistedItem {
                id: r.get(0)?,
                source_type: r.get(1)?,
                identifier: r.get(2)?,
                title: r.get(3)?,
                added_at: r.get(4)?,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

pub fn add_blacklisted_item(
    conn: &Connection,
    source_type: &str,
    identifier: &str,
    title: &str,
) -> Result<BlacklistedItem, String> {
    let (norm_source, norm_ident) = normalize_blacklist_key(source_type, identifier);
    if norm_source.is_empty() || norm_ident.is_empty() {
        return Err("Blacklist source_type and identifier cannot be empty".to_string());
    }
    let id = Uuid::new_v4().to_string();
    let added_at = now_iso();
    let actual_id: String = conn
        .query_row(
            "INSERT INTO blacklisted_items (id, source_type, identifier, title, added_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(source_type, identifier) DO UPDATE SET
                 title = excluded.title,
                 added_at = excluded.added_at
             RETURNING id",
            params![id, norm_source, norm_ident, title, added_at],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    Ok(BlacklistedItem {
        id: actual_id,
        source_type: norm_source,
        identifier: norm_ident,
        title: title.to_string(),
        added_at,
    })
}

pub fn remove_blacklisted_item(conn: &Connection, id: &str) -> Result<(), String> {
    conn.execute("DELETE FROM blacklisted_items WHERE id = ?1", params![id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn is_blacklisted(conn: &Connection, source_type: &str, identifier: &str) -> Result<bool, String> {
    let (norm_source, norm_ident) = normalize_blacklist_key(source_type, identifier);
    let exists: Option<i32> = if norm_source == "rom" {
        conn.query_row(
            "SELECT 1 FROM blacklisted_items
             WHERE LOWER(source_type) = 'rom'
               AND LOWER(REPLACE(identifier, '/', '\\')) = ?1
             LIMIT 1",
            params![norm_ident],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
    } else if norm_source == "xbox" {
        conn.query_row(
            "SELECT 1 FROM blacklisted_items
             WHERE LOWER(source_type) = 'xbox'
               AND LOWER(identifier) = ?1
             LIMIT 1",
            params![norm_ident],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
    } else {
        conn.query_row(
            "SELECT 1 FROM blacklisted_items WHERE source_type = ?1 AND identifier = ?2 LIMIT 1",
            params![norm_source, norm_ident],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
    };
    Ok(exists.is_some())
}

pub fn clear_blacklist(conn: &Connection) -> Result<usize, String> {
    let deleted = conn
        .execute("DELETE FROM blacklisted_items", [])
        .map_err(|e| format!("Failed to clear blacklist: {}", e))?;
    Ok(deleted)
}

pub fn count_games_per_launcher(conn: &Connection) -> Result<HashMap<String, i32>, String> {
    let mut stmt = conn
        .prepare("SELECT launcher_type, COUNT(DISTINCT game_id) FROM game_sources GROUP BY launcher_type")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i32>(1)?)))
        .map_err(|e| e.to_string())?;
    let mut map = HashMap::new();
    for r in rows {
        let (launcher, count) = r.map_err(|e| e.to_string())?;
        map.insert(launcher, count);
    }
    Ok(map)
}

/// Pure DB-only helper returning generation rules without querying OS Credential Manager (DB2-19).
pub fn load_generation_rules(conn: &Connection) -> Vec<GenerationRule> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'app_settings'",
            [],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();
    if let Some(json) = raw {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&json) {
            if let Some(gen_val) = val.get("generations") {
                if let Ok(rules) = serde_json::from_value::<Vec<GenerationRule>>(gen_val.clone()) {
                    if !rules.is_empty() {
                        return rules;
                    }
                }
            }
        }
    }
    crate::models::default_generations()
}

pub fn get_app_settings(conn: &Connection) -> Result<AppSettings, String> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'app_settings'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let mut settings: AppSettings = match raw {
        Some(json) => serde_json::from_str(&json).unwrap_or_else(|_| AppSettings::default()),
        None => AppSettings::default(),
    };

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

pub fn save_app_settings(conn: &Connection, settings: &AppSettings) -> Result<(), String> {
    let json = serde_json::to_string(settings).map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
        params![json],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Atomically merges only the top-level keys present in `patch` into the stored `AppSettings` JSON (CONF-01).
/// - When `patch` contains `stores`, merges per-store `enabled` without overwriting backend-owned
///   `connected`, `last_synced_at`, or `last_game_count`.
/// - Never overwrites `custom_platform_banners` unless explicitly present in `patch`.
pub fn patch_app_settings(
    conn: &Connection,
    patch: &serde_json::Value,
) -> Result<AppSettings, String> {
    let patch_obj = patch
        .as_object()
        .ok_or_else(|| "Settings patch must be a JSON object".to_string())?;

    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin patch_app_settings transaction: {e}"))?;

    let result = (|| -> Result<(), String> {
        let raw: Option<String> = conn
            .query_row(
                "SELECT value_json FROM app_settings WHERE key = 'app_settings'",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;

        let mut base_val: serde_json::Value = match raw {
            Some(ref json) => serde_json::from_str(json)
                .unwrap_or_else(|_| serde_json::to_value(AppSettings::default()).unwrap_or_default()),
            None => serde_json::to_value(AppSettings::default()).unwrap_or_default(),
        };

        let base_obj = base_val
            .as_object_mut()
            .ok_or_else(|| "Stored app_settings is not a JSON object".to_string())?;

        for (k, v) in patch_obj {
            if k == "stores" {
                if let Some(patch_stores) = v.as_object() {
                    let base_stores_val = base_obj
                        .entry("stores".to_string())
                        .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
                    if let Some(base_stores) = base_stores_val.as_object_mut() {
                        for (store_key, store_patch_val) in patch_stores {
                            if let Some(store_patch_obj) = store_patch_val.as_object() {
                                if let Some(enabled_val) = store_patch_obj.get("enabled") {
                                    let entry = base_stores
                                        .entry(store_key.clone())
                                        .or_insert_with(|| {
                                            serde_json::json!({
                                                "enabled": false,
                                                "connected": false,
                                                "last_synced_at": null,
                                                "last_game_count": 0
                                            })
                                        });
                                    if let Some(entry_obj) = entry.as_object_mut() {
                                        entry_obj.insert("enabled".to_string(), enabled_val.clone());
                                    }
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
        conn.execute(
            "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
            params![serialized],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })();

    match result {
        Ok(()) => {
            conn.execute_batch("COMMIT")
                .map_err(|e| format!("Failed to commit patch_app_settings transaction: {e}"))?;
            get_app_settings(conn)
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

pub fn save_store_sync_status(conn: &Connection, status: &StoreSyncStatus) -> Result<(), String> {
    let json = serde_json::to_string(status).map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT OR REPLACE INTO sync_state (store, status_json) VALUES (?1, ?2)",
        params![status.store, json],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Resets any sync_state entries left in a running state after a crash or forced exit.
/// Returns the number of rows reset.
pub fn reset_stale_sync_states(conn: &Connection) -> Result<usize, String> {
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| format!("Failed to begin reset_stale_sync_states transaction: {e}"))?;

    let result = (|| -> Result<usize, String> {
        let entries: Vec<(String, String)> = {
            let mut stmt = conn
                .prepare("SELECT store, status_json FROM sync_state")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                .map_err(|e| e.to_string())?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
                .map_err(|e| e.to_string())?
        };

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
                    conn.execute(
                        "INSERT OR REPLACE INTO sync_state (store, status_json) VALUES (?1, ?2)",
                        params![store, updated],
                    )
                    .map_err(|e| e.to_string())?;
                    reset_count += 1;
                }
            }
        }
        Ok(reset_count)
    })();

    match result {
        Ok(count) => {
            conn.execute_batch("COMMIT")
                .map_err(|e| format!("Failed to commit reset_stale_sync_states transaction: {e}"))?;
            Ok(count)
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}
