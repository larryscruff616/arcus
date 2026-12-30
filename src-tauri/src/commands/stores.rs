//! Store auth, connection state, and store sync commands.

use super::{
    emit_library_updated, emit_sync_progress, get_active_sync_store, is_job_cancelled,
    is_job_in_flight, is_sync_cancelled, open_default_db, persist_and_emit_sync_status,
    read_emulator_definitions_json, set_active_sync_store, update_app_settings_json, JobGuard,
    ACTIVE_JOB_ID, CANCELLED_JOB_ID, SYNC_CANCEL,
};
use crate::credentials;
use crate::db;
use crate::launchers;
use crate::models::{
    default_source_metadata_routes, DiscoveredGame, EmulatorPresetDatabase,
    StoreConnectionSettings, StoreSyncStatus, SyncStatus,
};
use chrono::Utc;
use std::collections::HashSet;
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Emitter};

// ---------------------------------------------------------------------------
// Store Auth WebView2 Popup & Connection State
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn open_store_login(app: AppHandle, store: String) -> Result<(), String> {
    crate::store_auth::open_store_login(app, store).await
}

#[tauri::command]
pub async fn disconnect_store(app: AppHandle, store: String) -> Result<(), String> {
    let key = store.trim().to_ascii_lowercase();
    crate::store_auth::store_login_url(&key)?;
    let expected_gen = credentials::bump_auth_generation(&key);

    if let Some(active_store) = get_active_sync_store() {
        if active_store == key || active_store == "all" {
            let active_id = ACTIVE_JOB_ID.load(Ordering::SeqCst);
            SYNC_CANCEL.store(true, Ordering::SeqCst);
            if active_id > 0 {
                CANCELLED_JOB_ID.store(active_id, Ordering::SeqCst);
            }
        }
    }

    let label = crate::store_auth::login_window_label(&key);
    if let Some(win) = app.get_webview_window(&label) {
        let _ = win.close();
    }

    credentials::clear_store_credentials(&key);

    let profile_dir = db::app_data_dir().join("auth_profiles").join(&key);
    let key_for_thread = key.clone();
    std::thread::spawn(move || {
        for _ in 0..5 {
            if credentials::auth_generation(&key_for_thread) != expected_gen {
                break;
            }
            if !profile_dir.exists() || std::fs::remove_dir_all(&profile_dir).is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    });

    let key_for_db = key.clone();
    tokio::task::spawn_blocking(move || -> Result<(), String> {
        let conn = open_default_db()?;
        update_app_settings_json(&conn, |base| {
            let base_obj = base
                .as_object_mut()
                .ok_or_else(|| "Stored app_settings is not a JSON object".to_string())?;
            let stores_obj = base_obj
                .entry("stores".to_string())
                .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()))
                .as_object_mut()
                .ok_or_else(|| "Stored app_settings.stores is not a JSON object".to_string())?;
            let entry = stores_obj
                .entry(key_for_db)
                .or_insert_with(|| serde_json::to_value(StoreConnectionSettings::default()).unwrap_or_default());
            if let Some(entry_obj) = entry.as_object_mut() {
                entry_obj.insert("connected".to_string(), serde_json::Value::Bool(false));
                entry_obj.insert("enabled".to_string(), serde_json::Value::Bool(false));
            }
            Ok(())
        })
    })
    .await
    .map_err(|e| format!("Failed to join disconnect task: {e}"))??;

    let _ = app.emit(
        "store-auth-changed",
        serde_json::json!({ "store": key, "connected": false }),
    );
    Ok(())
}

#[tauri::command]
pub fn save_store_connection(
    store: String,
    connected: bool,
    token: Option<String>,
    account_id: Option<String>,
) -> Result<(), String> {
    let key = store.trim().to_ascii_lowercase();
    const ALLOWED_STORES: &[&str] = &["steam", "gog", "epic", "ea", "xbox", "ubisoft"];
    if !ALLOWED_STORES.contains(&key.as_str()) {
        return Err(format!("Unsupported store: {key}"));
    }

    if let Some(ref t) = token {
        if !t.trim().is_empty() {
            let token_key = match key.as_str() {
                "steam" => "steam_web_token".to_string(),
                "gog" => "gog_access_token".to_string(),
                "ea" => "ea_access_token".to_string(),
                "epic" => "epic_access_token".to_string(),
                "xbox" => "xbox_xsts_token".to_string(),
                "ubisoft" => "ubisoft_access_token".to_string(),
                _ => return Err(format!("Unsupported store: {key}")),
            };
            credentials::save_secret(&token_key, t.trim())?;
        }
    }
    if let Some(ref acct) = account_id {
        if !acct.trim().is_empty() {
            let acct_key = match key.as_str() {
                "gog" => "gog_user_id".to_string(),
                "xbox" => "xbox_xuid".to_string(),
                other => format!("{other}_account_id"),
            };
            credentials::save_secret(&acct_key, acct.trim())?;
        }
    }
    if !connected {
        credentials::bump_auth_generation(&key);
        credentials::clear_store_credentials(&key);
    }

    let conn = open_default_db()?;
    update_app_settings_json(&conn, |base| {
        let base_obj = base
            .as_object_mut()
            .ok_or_else(|| "Stored app_settings is not a JSON object".to_string())?;
        let stores_obj = base_obj
            .entry("stores".to_string())
            .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()))
            .as_object_mut()
            .ok_or_else(|| "Stored app_settings.stores is not a JSON object".to_string())?;
        let entry = stores_obj
            .entry(key)
            .or_insert_with(|| serde_json::to_value(StoreConnectionSettings::default()).unwrap_or_default());
        if let Some(entry_obj) = entry.as_object_mut() {
            entry_obj.insert("connected".to_string(), serde_json::Value::Bool(connected));
            if connected {
                entry_obj.insert("enabled".to_string(), serde_json::Value::Bool(true));
            }
        }
        Ok(())
    })
}


// ---------------------------------------------------------------------------
// Store Sync & Metadata Enrichment
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn get_sync_status() -> Result<SyncStatus, String> {
    let conn = open_default_db()?;
    db::get_sync_status(&conn)
}

#[tauri::command]
pub fn cancel_sync(app: AppHandle) -> Result<(), String> {
    let active_id = ACTIVE_JOB_ID.load(Ordering::SeqCst);
    SYNC_CANCEL.store(true, Ordering::SeqCst);
    if active_id > 0 {
        CANCELLED_JOB_ID.store(active_id, Ordering::SeqCst);
        let store = get_active_sync_store().unwrap_or_else(|| "all".to_string());
        let cancelling = StoreSyncStatus {
            store,
            phase: "cancelling".to_string(),
            is_running: true,
            progress_current: 0,
            progress_total: 0,
            last_synced_at: None,
            game_count: 0,
            error_message: None,
            detail_message: Some("Cancelling sync...".to_string()),
        };
        persist_and_emit_sync_status(&app, &cancelling);
    } else if !is_job_in_flight() {
        let conn = open_default_db()?;
        let _ = db::reset_stale_sync_states(&conn);
        let cancelled = StoreSyncStatus {
            store: "all".to_string(),
            phase: "cancelled".to_string(),
            is_running: false,
            progress_current: 0,
            progress_total: 0,
            last_synced_at: None,
            game_count: 0,
            error_message: None,
            detail_message: Some("Sync cancelled".to_string()),
        };
        emit_sync_progress(&app, &cancelled);
        emit_library_updated(&app);
    }
    Ok(())
}

async fn sync_store_inner(
    app: AppHandle,
    store: String,
    include_owned: bool,
    reset_cancel: bool,
    job_id: u64,
) -> Result<StoreSyncStatus, String> {
    if reset_cancel {
        SYNC_CANCEL.store(false, Ordering::SeqCst);
    }

    let store_key = store.trim().to_ascii_lowercase();
    let initial_phase = if include_owned && store_key != "emulator" {
        "syncing_owned"
    } else {
        "scanning_installed"
    };
    let started = StoreSyncStatus {
        store: store_key.clone(),
        phase: initial_phase.to_string(),
        is_running: true,
        progress_current: 0,
        progress_total: 0,
        last_synced_at: None,
        game_count: 0,
        error_message: None,
        detail_message: None,
    };
    persist_and_emit_sync_status(&app, &started);

    let discovered_result: Result<Vec<_>, String> = if store_key == "emulator" {
        tokio::task::spawn_blocking(move || -> Result<Vec<_>, String> {
            let conn = open_default_db()?;
            let emulators = db::list_emulators(&conn)?;
            let mut all_roms = Vec::new();
            for emu in &emulators {
                if is_job_cancelled(job_id) {
                    break;
                }
                match launchers::scan_emulator_roms(emu) {
                    Ok(mut roms) => all_roms.append(&mut roms),
                    Err(e) => {
                        eprintln!("[arcus] ROM scan error for {}: {}", emu.name, e);
                    }
                }
            }
            Ok(all_roms)
        })
        .await
        .map_err(|e| format!("Failed to join ROM scan task: {}", e))?
    } else {
        launchers::scan_store(&store_key, include_owned).await
    };

    if is_job_cancelled(job_id) {
        let cancelled = StoreSyncStatus {
            store: store_key,
            phase: "cancelled".to_string(),
            is_running: false,
            progress_current: 0,
            progress_total: 0,
            last_synced_at: None,
            game_count: 0,
            error_message: None,
            detail_message: Some("Sync cancelled".to_string()),
        };
        persist_and_emit_sync_status(&app, &cancelled);
        return Ok(cancelled);
    }

    match discovered_result {
        Ok(discovered) => {
            let prep_store_key = store_key.clone();
            let prep_res = tokio::task::spawn_blocking(move || -> Result<_, String> {
                let conn = open_default_db()?;
                let settings = db::get_app_settings(&conn)?;
                let (count, mut new_ids) =
                    db::upsert_discovered_games_batch(&conn, &discovered, &settings.generations)?;

                if prep_store_key != "emulator" {
                    let seen_installed: Vec<String> = discovered
                        .iter()
                        .filter(|d| d.is_installed)
                        .filter_map(|d| d.external_app_id.clone())
                        .collect();

                    // Reconcile previously installed sources that are no longer installed
                    let _ =
                        db::reconcile_store_installed_state(&conn, &prep_store_key, &seen_installed);
                }

                // Also re-enrich games in this store that are still missing a poster
                if let Ok(missing_ids) =
                    db::list_store_game_ids_missing_poster(&conn, &prep_store_key)
                {
                    let mut seen: std::collections::HashSet<String> =
                        new_ids.iter().cloned().collect();
                    for mid in missing_ids {
                        if seen.insert(mid.clone()) {
                            new_ids.push(mid);
                        }
                    }
                }

                let routes = if settings.source_metadata_routes.is_empty() {
                    default_source_metadata_routes()
                } else {
                    settings.source_metadata_routes.clone()
                };
                Ok((count, new_ids, routes, settings.generations))
            })
            .await
            .map_err(|e| format!("Failed to join sync DB task: {e}"))
            .and_then(|r| r);

            let (count, new_game_ids, routes, generations) = match prep_res {
                Ok(v) => v,
                Err(err) => {
                    let failed = StoreSyncStatus {
                        store: store_key,
                        phase: "error".to_string(),
                        is_running: false,
                        progress_current: 0,
                        progress_total: 0,
                        last_synced_at: None,
                        game_count: 0,
                        error_message: Some(err.clone()),
                        detail_message: None,
                    };
                    persist_and_emit_sync_status(&app, &failed);
                    return Err(err);
                }
            };

            // Emit immediately so all discovered games appear in UI BEFORE metadata enrichment runs
            emit_library_updated(&app);

            let mut enrich_failed = 0i32;
            if !new_game_ids.is_empty() && !is_job_cancelled(job_id) {
                let fetching_status = StoreSyncStatus {
                    store: store_key.clone(),
                    phase: "fetching_metadata".to_string(),
                    is_running: true,
                    progress_current: 0,
                    progress_total: new_game_ids.len() as i32,
                    last_synced_at: None,
                    game_count: count,
                    error_message: None,
                    detail_message: None,
                };
                persist_and_emit_sync_status(&app, &fetching_status);
                if let Ok(failed) = super::metadata::enrich_new_games_with_metadata(
                    &app,
                    &store_key,
                    &new_game_ids,
                    &routes,
                    &generations,
                )
                .await
                {
                    enrich_failed = failed;
                }
            }

            let was_cancelled = is_job_cancelled(job_id);
            let now = Utc::now().to_rfc3339();
            let store_for_update = store_key.clone();
            let now_for_update = now.clone();
            let persisted_count = tokio::task::spawn_blocking(move || -> i32 {
                let mut out_count = count;
                if let Ok(conn) = open_default_db() {
                    if !was_cancelled {
                        let sk = store_for_update.clone();
                        let ts = now_for_update.clone();
                        if let Err(e) = update_app_settings_json(&conn, |base| {
                            let base_obj = base.as_object_mut().ok_or_else(|| {
                                "Stored app_settings is not a JSON object".to_string()
                            })?;
                            let stores_obj = base_obj
                                .entry("stores".to_string())
                                .or_insert_with(|| {
                                    serde_json::Value::Object(serde_json::Map::new())
                                })
                                .as_object_mut()
                                .ok_or_else(|| {
                                    "Stored app_settings.stores is not a JSON object".to_string()
                                })?;
                            let entry = stores_obj.entry(sk).or_insert_with(|| {
                                serde_json::to_value(StoreConnectionSettings::default())
                                    .unwrap_or_default()
                            });
                            if let Some(entry_obj) = entry.as_object_mut() {
                                entry_obj.insert(
                                    "last_synced_at".to_string(),
                                    serde_json::Value::String(ts),
                                );
                            }
                            Ok(())
                        }) {
                            eprintln!(
                                "[arcus] Failed to persist last_synced_at for {store_for_update}: {e}"
                            );
                        }
                    }
                    if store_for_update == "emulator" {
                        out_count = count;
                    } else if let Ok(settings) = db::get_app_settings(&conn) {
                        if let Some(entry) = settings.stores.get(&store_for_update) {
                            out_count = entry.last_game_count;
                        }
                    }
                }
                out_count
            })
            .await
            .unwrap_or(count);

            let done = StoreSyncStatus {
                store: store_key,
                phase: if was_cancelled {
                    "cancelled".to_string()
                } else {
                    "complete".to_string()
                },
                is_running: false,
                progress_current: persisted_count,
                progress_total: persisted_count,
                last_synced_at: if was_cancelled { None } else { Some(now) },
                game_count: persisted_count,
                error_message: None,
                detail_message: if was_cancelled {
                    Some("Sync cancelled".to_string())
                } else if enrich_failed > 0 {
                    Some(format!(
                        "Completed with {enrich_failed} metadata write failure(s)"
                    ))
                } else {
                    None
                },
            };
            persist_and_emit_sync_status(&app, &done);
            emit_library_updated(&app);
            Ok(done)
        }
        Err(err) => {
            let failed = StoreSyncStatus {
                store: store_key,
                phase: "error".to_string(),
                is_running: false,
                progress_current: 0,
                progress_total: 0,
                last_synced_at: None,
                game_count: 0,
                error_message: Some(err.clone()),
                detail_message: None,
            };
            persist_and_emit_sync_status(&app, &failed);
            Err(err)
        }
    }
}

#[tauri::command]
pub async fn sync_store(
    app: AppHandle,
    store: String,
    include_owned: bool,
) -> Result<StoreSyncStatus, String> {
    let mut job_guard = JobGuard::try_acquire()?;
    let job_id = job_guard.id();
    let store_key = store.trim().to_ascii_lowercase();
    job_guard.set_emit_target(app.clone(), store_key);
    let res = sync_store_inner(app, store, include_owned, true, job_id).await;
    job_guard.emit_target = None;
    res
}

#[tauri::command]
pub async fn sync_all_stores(
    app: AppHandle,
    include_owned: bool,
) -> Result<Vec<StoreSyncStatus>, String> {
    let mut job_guard = JobGuard::try_acquire()?;
    let job_id = job_guard.id();
    job_guard.set_emit_target(app.clone(), "all".to_string());
    SYNC_CANCEL.store(false, Ordering::SeqCst);

    let (enabled_stores, has_emulators) =
        tokio::task::spawn_blocking(|| -> Result<(Vec<String>, bool), String> {
            let conn = open_default_db()?;
            let settings = db::get_app_settings(&conn)?;
            let enabled: Vec<String> = settings
                .stores
                .iter()
                .filter(|(_, cfg)| cfg.enabled)
                .map(|(k, _)| k.clone())
                .collect();
            let has_emu = !db::list_emulators(&conn)?.is_empty();
            Ok((enabled, has_emu))
        })
        .await
        .map_err(|e| format!("Failed to join sync setup task: {e}"))??;

    const STORE_ORDER: &[&str] = &["gog", "steam", "epic", "ea", "xbox", "ubisoft"];
    let mut targets: Vec<String> = Vec::new();
    for preferred in STORE_ORDER {
        if enabled_stores.iter().any(|s| s == preferred) {
            targets.push((*preferred).to_string());
        }
    }
    for s in enabled_stores {
        if !targets.contains(&s) && s != "emulator" {
            targets.push(s);
        }
    }
    if has_emulators && !targets.contains(&"emulator".to_string()) {
        targets.push("emulator".to_string());
    }

    let mut results = Vec::new();
    let mut was_cancelled = false;
    for s in targets {
        if is_job_cancelled(job_id) {
            was_cancelled = true;
            break;
        }
        set_active_sync_store(Some(s.clone()));
        match sync_store_inner(app.clone(), s.clone(), include_owned, false, job_id).await {
            Ok(status) => {
                let cancelled = status.phase == "cancelled";
                results.push(status);
                if cancelled {
                    was_cancelled = true;
                    break;
                }
            }
            Err(e) => {
                let failed = StoreSyncStatus {
                    store: s,
                    phase: "error".to_string(),
                    is_running: false,
                    progress_current: 0,
                    progress_total: 0,
                    last_synced_at: None,
                    game_count: 0,
                    error_message: Some(e),
                    detail_message: None,
                };
                persist_and_emit_sync_status(&app, &failed);
                results.push(failed);
            }
        }
    }
    if !was_cancelled {
        job_guard.emit_target = None;
    }
    Ok(results)
}

