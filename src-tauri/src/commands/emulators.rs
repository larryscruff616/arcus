//! Emulator CRUD, Playnite presets, auto-detection, ROM scanning, and RetroArch core commands.

use super::{
    cached_emulators_path, emit_library_updated, enrich_new_games_with_metadata, is_job_cancelled,
    open_default_db, persist_and_emit_sync_status, read_emulator_definitions_json,
    resolve_resource_path, JobGuard, PLAYNITE_EMULATORS_RAW_BASE, SYNC_CANCEL,
};
use crate::artwork;
use crate::db;
use crate::launchers;
use crate::models::{
    default_source_metadata_routes, DetectedEmulator, Emulator, EmulatorPresetDatabase,
    EmulatorUpdateInfo, RetroArchCoreInfo, StoreSyncStatus,
};
use chrono::Utc;
use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tauri::AppHandle;

// ---------------------------------------------------------------------------
// Emulators CRUD, Playnite Presets, Auto-Detect & ROM Scanning
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn list_emulators() -> Result<Vec<Emulator>, String> {
    let conn = open_default_db()?;
    db::list_emulators(&conn)
}

#[tauri::command]
pub fn save_emulator(emulator: Emulator) -> Result<Emulator, String> {
    let conn = open_default_db()?;
    db::save_emulator(&conn, &emulator)
}

#[tauri::command]
pub fn delete_emulator(emulator_id: String) -> Result<(), String> {
    let conn = open_default_db()?;
    db::delete_emulator(&conn, &emulator_id)
}

#[tauri::command]
pub fn list_emulator_presets(app: AppHandle) -> Result<EmulatorPresetDatabase, String> {
    let raw = read_emulator_definitions_json(&app)?;
    serde_json::from_str(&raw).map_err(|e| format!("Failed to parse emulators.json: {}", e))
}

#[tauri::command]
pub async fn refresh_emulator_definitions(app: AppHandle) -> Result<usize, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .user_agent(concat!("Arcus-Launcher/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| e.to_string())?;

    // Preserve known GitHub update_repo mappings from bundled resources/emulators.json
    let bundled_path = resolve_resource_path(&app, "resources/emulators.json");
    let known_update_repos = Arc::new(
        std::fs::read_to_string(&bundled_path)
            .map(|s| crate::playnite_yaml::extract_update_repos(&s))
            .unwrap_or_default(),
    );

    const MAX_REMOTE_TEXT_BYTES: usize = 16 * 1024 * 1024;

    // Load Playnite Platforms.yaml to map platform IDs -> display names
    let platforms_url =
        "https://raw.githubusercontent.com/JosefNemec/Playnite/master/source/Playnite/Emulation/Platforms.yaml";
    let platform_names = Arc::new(match client.get(platforms_url).send().await {
        Ok(resp) if resp.status().is_success() => artwork::read_response_text_limited(resp, MAX_REMOTE_TEXT_BYTES)
            .await
            .map(|t| crate::playnite_yaml::parse_platforms_yaml(&t))
            .unwrap_or_default(),
        _ => std::collections::HashMap::new(),
    });

    let api_url =
        "https://api.github.com/repos/JosefNemec/Playnite/contents/source/Playnite/Emulation/Emulators";
    let resp = client
        .get(api_url)
        .send()
        .await
        .map_err(|e| format!("Failed to query Playnite GitHub API: {}", e))?;
    if !resp.status().is_success() {
        return Err(format!("GitHub API returned HTTP {}", resp.status()));
    }
    let dirs: Vec<serde_json::Value> = artwork::read_response_json_limited(resp, MAX_REMOTE_TEXT_BYTES)
        .await
        .map_err(|e| format!("Failed to parse GitHub directory listing: {}", e))?;

    let ids: Vec<String> = dirs
        .into_iter()
        .filter(|entry| entry.get("type").and_then(|t| t.as_str()) == Some("dir"))
        .filter_map(|entry| entry.get("name").and_then(|n| n.as_str()).map(String::from))
        .collect();

    let semaphore = Arc::new(tokio::sync::Semaphore::new(8));
    let mut join_set = tokio::task::JoinSet::new();
    for id in ids {
        let sem = Arc::clone(&semaphore);
        let client_clone = client.clone();
        let plat_names = Arc::clone(&platform_names);
        let repos = Arc::clone(&known_update_repos);
        join_set.spawn(async move {
            let Ok(_permit) = sem.acquire_owned().await else {
                return None;
            };
            let yaml_url = format!("{}/{}/emulator.yaml", PLAYNITE_EMULATORS_RAW_BASE, id);
            let yaml_resp = client_clone.get(&yaml_url).send().await.ok()?;
            if !yaml_resp.status().is_success() {
                return None;
            }
            let text = artwork::read_response_text_limited(yaml_resp, MAX_REMOTE_TEXT_BYTES)
                .await
                .ok()?;
            crate::playnite_yaml::parse_emulator_yaml(&id, &text, &plat_names, &repos)
        });
    }

    let mut emulators_out: Vec<serde_json::Value> = Vec::new();
    while let Some(res) = join_set.join_next().await {
        if let Ok(Some(parsed)) = res {
            emulators_out.push(parsed);
        }
    }
    emulators_out.sort_by(|a, b| {
        let ka = a.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let kb = b.get("id").and_then(|v| v.as_str()).unwrap_or("");
        ka.cmp(kb)
    });

    if emulators_out.is_empty() {
        return Err("No emulator definitions could be downloaded from GitHub".to_string());
    }

    let count = emulators_out.len();
    let payload = serde_json::json!({
        "source": "https://github.com/JosefNemec/Playnite/tree/master/source/Playnite/Emulation/Emulators",
        "emulator_count": count,
        "emulators": emulators_out,
    });
    let cache_path = cached_emulators_path();
    if let Some(parent) = cache_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let serialized = serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?;
    let tmp_path = cache_path.with_extension(format!("json.tmp.{}", uuid::Uuid::new_v4()));
    if let Err(e) = std::fs::write(&tmp_path, serialized) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("Failed to write temporary emulators.json: {}", e));
    }
    if let Err(e) = std::fs::rename(&tmp_path, &cache_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("Failed to cache emulators.json: {}", e));
    }
    Ok(count)
}

#[tauri::command]
pub async fn detect_emulators(
    app: AppHandle,
    search_dirs: Vec<String>,
) -> Result<Vec<DetectedEmulator>, String> {
    tokio::task::spawn_blocking(move || {
        let defs_json = read_emulator_definitions_json(&app)?;
        launchers::detect_emulators(search_dirs, &defs_json)
    })
    .await
    .map_err(|e| format!("Failed to join emulator detection task: {}", e))?
}

#[tauri::command]
pub async fn scan_emulator_roms(app: AppHandle, emulator_id: String) -> Result<i32, String> {
    let mut job_guard = JobGuard::try_acquire()?;
    SYNC_CANCEL.store(false, Ordering::SeqCst);

    let (imported, ids_to_enrich, routes, generations) =
        tokio::task::spawn_blocking(move || -> Result<_, String> {
            let conn = open_default_db()?;
            let emu = db::get_emulator(&conn, &emulator_id)?
                .ok_or_else(|| "Emulator not found".to_string())?;
            let settings = db::get_app_settings(&conn)?;
            let discovered = launchers::scan_emulator_roms(&emu)?;
            let (imported, created_ids) =
                db::upsert_discovered_games_batch(&conn, &discovered, &settings.generations)?;

            let mut seen: HashSet<String> = HashSet::new();
            let mut ids_to_enrich: Vec<String> = Vec::new();
            for id in created_ids {
                if seen.insert(id.clone()) {
                    ids_to_enrich.push(id);
                }
            }

            {
                let mut stmt = conn
                    .prepare(
                        "SELECT DISTINCT gs.game_id
                         FROM game_sources gs
                         INNER JOIN games g ON g.id = gs.game_id
                         WHERE gs.emulator_id = ?1
                           AND (g.poster_path IS NULL OR g.poster_path = '' OR g.description IS NULL OR g.description = '')",
                    )
                    .map_err(|e| e.to_string())?;
                let rows = stmt
                    .query_map(rusqlite::params![emulator_id], |r| r.get::<_, String>(0))
                    .map_err(|e| e.to_string())?;
                for row in rows {
                    let gid = row.map_err(|e| format!("Failed to decode ROM game ID row: {e}"))?;
                    if seen.insert(gid.clone()) {
                        ids_to_enrich.push(gid);
                    }
                }
            }

            let routes = if settings.source_metadata_routes.is_empty() {
                default_source_metadata_routes()
            } else {
                settings.source_metadata_routes.clone()
            };

            Ok((imported, ids_to_enrich, routes, settings.generations))
        })
        .await
        .map_err(|e| format!("Failed to join ROM scan task: {}", e))??;

    emit_library_updated(&app);

    if !ids_to_enrich.is_empty() {
        let job_id = job_guard.id();
        job_guard.set_emit_target(app.clone(), "emulator".to_string());
        let total = ids_to_enrich.len() as i32;
        let fetching_status = StoreSyncStatus {
            store: "emulator".to_string(),
            phase: "fetching_metadata".to_string(),
            is_running: true,
            progress_current: 0,
            progress_total: total,
            last_synced_at: None,
            game_count: imported,
            error_message: None,
            detail_message: None,
        };
        persist_and_emit_sync_status(&app, &fetching_status);

        let app_handle = app.clone();
        tauri::async_runtime::spawn(async move {
            let mut _guard = job_guard;
            let _ = enrich_new_games_with_metadata(
                &app_handle,
                "emulator",
                &ids_to_enrich,
                &routes,
                &generations,
            )
            .await;
            let was_cancelled = is_job_cancelled(job_id) || SYNC_CANCEL.load(Ordering::SeqCst);
            let done = StoreSyncStatus {
                store: "emulator".to_string(),
                phase: if was_cancelled {
                    "cancelled".to_string()
                } else {
                    "complete".to_string()
                },
                is_running: false,
                progress_current: total,
                progress_total: total,
                last_synced_at: if was_cancelled {
                    None
                } else {
                    Some(Utc::now().to_rfc3339())
                },
                game_count: imported,
                error_message: None,
                detail_message: if was_cancelled {
                    Some("Sync cancelled".to_string())
                } else {
                    None
                },
            };
            persist_and_emit_sync_status(&app_handle, &done);
            emit_library_updated(&app_handle);
            _guard.emit_target = None;
        });
    }

    Ok(imported)
}

#[tauri::command]
pub async fn check_emulator_update(
    update_repo: String,
    installed_version: Option<String>,
) -> Result<EmulatorUpdateInfo, String> {
    launchers::check_emulator_update(&update_repo, installed_version.as_deref()).await
}

#[tauri::command]
pub fn list_retroarch_cores(executable_path: Option<String>) -> Vec<RetroArchCoreInfo> {
    launchers::list_retroarch_cores(executable_path.as_deref())
}

