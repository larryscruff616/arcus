//! Store auth, connection state, and store sync commands.

use super::{
    emit_library_updated, emit_sync_progress, get_active_sync_store, is_job_cancelled,
    is_job_in_flight, make_sync_status, open_default_db, persist_and_emit_sync_status,
    set_active_sync_store, update_settings_map_entry, JobGuard, ACTIVE_JOB_ID, CANCELLED_JOB_ID,
    SYNC_CANCEL,
};
use crate::credentials;
use crate::db;
use crate::launchers;
use crate::models::{
    default_source_metadata_routes, StoreConnectionSettings, StoreSyncStatus,
};
use chrono::Utc;
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Emitter, Manager};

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
    if key != "ubisoft" {
        crate::store_auth::store_login_url(&key)?;
    }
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
        update_settings_map_entry(
            &conn,
            "stores",
            key_for_db,
            || serde_json::to_value(StoreConnectionSettings::default()).unwrap_or_default(),
            |entry_obj| {
                entry_obj.insert("connected".to_string(), serde_json::Value::Bool(false));
                entry_obj.insert("enabled".to_string(), serde_json::Value::Bool(false));
            },
        )
    })
    .await
    .map_err(|e| format!("Failed to join disconnect task: {e}"))??;

    let _ = app.emit(
        "store-auth-changed",
        serde_json::json!({ "store": key, "connected": false }),
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// Store Sync & Metadata Enrichment
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn cancel_sync(app: AppHandle) -> Result<(), String> {
    let active_id = ACTIVE_JOB_ID.load(Ordering::SeqCst);
    SYNC_CANCEL.store(true, Ordering::SeqCst);
    if active_id > 0 {
        CANCELLED_JOB_ID.store(active_id, Ordering::SeqCst);
        let store = get_active_sync_store().unwrap_or_else(|| "all".to_string());
        let cancelling = make_sync_status(
            store,
            "cancelling",
            true,
            0,
            0,
            0,
            None,
            None,
            Some("Cancelling sync...".to_string()),
        );
        persist_and_emit_sync_status(&app, &cancelling);
    } else if !is_job_in_flight() {
        let conn = open_default_db()?;
        let _ = db::reset_stale_sync_states(&conn);
        let cancelled = make_sync_status(
            "all".to_string(),
            "cancelled",
            false,
            0,
            0,
            0,
            None,
            None,
            Some("Sync cancelled".to_string()),
        );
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
    let started = make_sync_status(store_key.clone(), initial_phase, true, 0, 0, 0, None, None, None);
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
        let cancelled = make_sync_status(
            store_key,
            "cancelled",
            false,
            0,
            0,
            0,
            None,
            None,
            Some("Sync cancelled".to_string()),
        );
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
                    let failed = make_sync_status(
                        store_key,
                        "error",
                        false,
                        0,
                        0,
                        0,
                        None,
                        Some(err.clone()),
                        None,
                    );
                    persist_and_emit_sync_status(&app, &failed);
                    return Err(err);
                }
            };

            // Emit immediately so all discovered games appear in UI BEFORE metadata enrichment runs
            emit_library_updated(&app);

            let mut enrich_failed = 0i32;
            if !new_game_ids.is_empty() && !is_job_cancelled(job_id) {
                let fetching_status = make_sync_status(
                    store_key.clone(),
                    "fetching_metadata",
                    true,
                    0,
                    new_game_ids.len() as i32,
                    count,
                    None,
                    None,
                    None,
                );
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
                        if let Err(e) = update_settings_map_entry(
                            &conn,
                            "stores",
                            sk,
                            || {
                                serde_json::to_value(StoreConnectionSettings::default())
                                    .unwrap_or_default()
                            },
                            |entry_obj| {
                                entry_obj.insert(
                                    "last_synced_at".to_string(),
                                    serde_json::Value::String(ts),
                                );
                            },
                        ) {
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

            let done = make_sync_status(
                store_key,
                if was_cancelled { "cancelled" } else { "complete" },
                false,
                persisted_count,
                persisted_count,
                persisted_count,
                (!was_cancelled).then_some(now),
                None,
                if was_cancelled {
                    Some("Sync cancelled".to_string())
                } else if enrich_failed > 0 {
                    Some(format!(
                        "Completed with {enrich_failed} metadata write failure(s)"
                    ))
                } else {
                    None
                },
            );
            persist_and_emit_sync_status(&app, &done);
            emit_library_updated(&app);
            Ok(done)
        }
        Err(err) => {
            let failed = make_sync_status(
                store_key,
                "error",
                false,
                0,
                0,
                0,
                None,
                Some(err.clone()),
                None,
            );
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
                let failed = make_sync_status(s, "error", false, 0, 0, 0, None, Some(e), None);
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

