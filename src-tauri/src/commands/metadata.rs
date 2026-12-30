//! Metadata enrichment, bulk metadata updates, artwork/banner depot, and credential commands.

use super::{
    apply_franchise_and_collection, emit_library_updated, emit_sync_progress, is_blank,
    is_job_cancelled, open_default_db, persist_and_emit_sync_status, resolve_resource_path,
    resolve_route_for_launcher, update_app_settings_json, GameMetadataGuard, JobGuard,
    ACTIVE_JOB_ID, SYNC_CANCEL,
};
use crate::artwork;
use crate::credentials;
use crate::db;
use crate::metadata;
use crate::models::{
    compute_game_generation, default_source_metadata_routes, normalize_controller_support,
    ApplyMetadataResult, ArtworkCandidates, ArtworkPaths, BannerManifest, BannerUpdateStatus,
    BulkSelectedMetadataRequest, FetchedMetadata, Game, GameSource, GenerationRule,
    MetadataSearchResult, SourceMetadataRoute, StoreSyncStatus,
};
use crate::smart_match;
use chrono::Utc;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Arc;
use tauri::AppHandle;

struct GameMetadataTarget {
    title: String,
    release_year: Option<i32>,
    steam_app_id: Option<String>,
    gog_product_id: Option<String>,
    is_rom: bool,
    primary_launcher: String,
    platform_label: String,
    missing_poster: bool,
    missing_hero: bool,
    missing_logo: bool,
}

fn load_game_metadata_target(
    game_id: &str,
    skip_if_complete: bool,
    fallback_launcher: &str,
    force_emulator_launcher: bool,
) -> Option<GameMetadataTarget> {
    let conn = open_default_db().ok()?;
    let g = db::get_game(&conn, game_id).ok()??;
    if skip_if_complete && !is_blank(&g.description) && !is_blank(&g.poster_path) {
        return None;
    }
    let missing_poster = is_blank(&g.poster_path);
    let missing_hero = is_blank(&g.hero_path);
    let missing_logo = is_blank(&g.logo_path);
    let release_year = smart_match::extract_release_year(g.release_date.as_deref())
        .or_else(|| smart_match::extract_paren_year(&g.title));
    let steam_app_id = g.sources.as_ref().and_then(|srcs| {
        srcs.iter()
            .find(|s| s.launcher_type == "steam")
            .and_then(|s| s.external_app_id.clone())
            .filter(|s| !s.trim().is_empty())
    });
    let gog_product_id = g.sources.as_ref().and_then(|srcs| {
        srcs.iter()
            .find(|s| s.launcher_type == "gog")
            .and_then(|s| s.external_app_id.clone())
            .filter(|s| !s.trim().is_empty())
    });
    let primary_src = g.sources.as_ref().and_then(|srcs| {
        srcs.iter()
            .find(|s| s.is_default)
            .or_else(|| srcs.first())
    });
    let is_rom = g
        .sources
        .as_ref()
        .map(|srcs| srcs.iter().any(|s| s.launcher_type == "emulator"))
        .unwrap_or(false);
    let primary_launcher = if force_emulator_launcher && is_rom {
        "emulator".to_string()
    } else {
        primary_src
            .map(|s| s.launcher_type.clone())
            .unwrap_or_else(|| fallback_launcher.to_string())
    };
    let platform_label = primary_src
        .map(|s| s.platform_label.clone())
        .unwrap_or_default();
    Some(GameMetadataTarget {
        title: g.title,
        release_year,
        steam_app_id,
        gog_product_id,
        is_rom,
        primary_launcher,
        platform_label,
        missing_poster,
        missing_hero,
        missing_logo,
    })
}

fn normalize_release_date(rd: &str) -> Option<String> {
    metadata::normalize_release_date_iso(rd).or_else(|| {
        let t = rd.trim();
        if t.is_empty() {
            None
        } else {
            Some(t.to_string())
        }
    })
}

async fn download_metadata_artwork(
    game_id: &str,
    poster_url: Option<&str>,
    hero_url: Option<&str>,
    logo_url: Option<&str>,
) -> (Option<String>, Option<String>, Option<String>) {
    let poster_fut = async {
        if let Some(url) = poster_url {
            match artwork::import_auto_poster_from_url(url, game_id).await {
                Ok(p) => Some(p.full_path),
                Err(_) if url.ends_with("library_600x900_2x.jpg") => {
                    let fallback_url =
                        url.replace("library_600x900_2x.jpg", "library_600x900.jpg");
                    artwork::import_auto_poster_from_url(&fallback_url, game_id)
                        .await
                        .ok()
                        .map(|p| p.full_path)
                }
                Err(_) => None,
            }
        } else {
            None
        }
    };
    let hero_fut = async {
        if let Some(url) = hero_url {
            artwork::import_artwork_from_url(url, "hero", game_id)
                .await
                .ok()
                .map(|p| p.full_path)
        } else {
            None
        }
    };
    let logo_fut = async {
        if let Some(url) = logo_url {
            artwork::import_artwork_from_url(url, "logo", game_id)
                .await
                .ok()
                .map(|p| p.full_path)
        } else {
            None
        }
    };
    tokio::join!(poster_fut, hero_fut, logo_fut)
}

async fn persist_game_metadata_with_guard<F>(
    game_id: &str,
    context_label: &str,
    fail_counter: &AtomicI32,
    apply: F,
) where
    F: FnOnce(&rusqlite::Connection, &mut Game) -> Result<(), String> + Send + 'static,
{
    let save_game_id = game_id.to_string();
    let save_res = tokio::task::spawn_blocking(move || -> Result<(), String> {
        let _meta_guard = GameMetadataGuard::try_acquire(&save_game_id)?;
        let conn = open_default_db()?;
        let Some(mut game) = db::get_game(&conn, &save_game_id)? else {
            return Ok(());
        };
        apply(&conn, &mut game)
    })
    .await
    .map_err(|e| format!("Failed to join {context_label} save task: {e}"))
    .and_then(|r| r);

    if let Err(e) = save_res {
        eprintln!("[arcus] Failed to persist {context_label} for {game_id}: {e}");
        fail_counter.fetch_add(1, Ordering::SeqCst);
    }
}

fn emit_missing_metadata_progress(
    app: &AppHandle,
    store: String,
    done_counter: &AtomicI32,
    total: i32,
    persist: bool,
) {
    let done = done_counter.fetch_add(1, Ordering::SeqCst) + 1;
    let progress = StoreSyncStatus {
        store,
        phase: "fetching_metadata".to_string(),
        is_running: true,
        progress_current: done,
        progress_total: total,
        last_synced_at: None,
        game_count: total,
        error_message: None,
        detail_message: None,
    };
    if persist {
        persist_and_emit_sync_status(app, &progress);
    } else {
        emit_sync_progress(app, &progress);
    }
}

fn emit_completed_metadata_progress(
    app: &AppHandle,
    store: String,
    title: String,
    done_counter: &AtomicI32,
    total: i32,
    last_emit: &std::sync::Mutex<std::time::Instant>,
    emit_interval: std::time::Duration,
) {
    let done = done_counter.fetch_add(1, Ordering::SeqCst) + 1;
    let progress = StoreSyncStatus {
        store,
        phase: "fetching_metadata".to_string(),
        is_running: true,
        progress_current: done,
        progress_total: total,
        last_synced_at: None,
        game_count: total,
        error_message: None,
        detail_message: Some(title),
    };
    persist_and_emit_sync_status(app, &progress);
    let should_emit = if let Ok(mut guard) = last_emit.lock() {
        if done % 15 == 0 || guard.elapsed() >= emit_interval {
            *guard = std::time::Instant::now();
            true
        } else {
            false
        }
    } else {
        done % 15 == 0
    };
    if should_emit {
        emit_library_updated(app);
    }
}

fn finalize_bulk_metadata_job(
    app: &AppHandle,
    job_guard: &mut JobGuard,
    job_id: u64,
    status_key: String,
    completed: &AtomicI32,
    failed_writes: &AtomicI32,
    total: i32,
) -> StoreSyncStatus {
    let was_cancelled = is_job_cancelled(job_id);
    let fail_count = failed_writes.load(Ordering::SeqCst);
    let final_done = if was_cancelled {
        completed.load(Ordering::SeqCst)
    } else {
        total
    };
    let finished = StoreSyncStatus {
        store: status_key,
        phase: if was_cancelled {
            "cancelled".to_string()
        } else {
            "complete".to_string()
        },
        is_running: false,
        progress_current: final_done,
        progress_total: total,
        last_synced_at: if was_cancelled {
            None
        } else {
            Some(Utc::now().to_rfc3339())
        },
        game_count: total,
        error_message: None,
        detail_message: if was_cancelled {
            Some("Metadata update cancelled".to_string())
        } else if fail_count > 0 {
            Some(format!("Completed with {fail_count} failed game write(s)"))
        } else {
            None
        },
    };
    persist_and_emit_sync_status(app, &finished);
    emit_library_updated(app);
    job_guard.emit_target = None;
    finished
}

pub(super) async fn enrich_new_games_with_metadata(
    app: &AppHandle,
    store_key: &str,
    new_game_ids: &[String],
    routes: &HashMap<String, SourceMetadataRoute>,
    generations: &[GenerationRule],
) -> Result<i32, String> {
    let total = new_game_ids.len() as i32;
    if total == 0 {
        return Ok(0);
    }

    let job_id = ACTIVE_JOB_ID.load(Ordering::SeqCst);
    let semaphore = Arc::new(tokio::sync::Semaphore::new(6));
    let completed = Arc::new(AtomicI32::new(0));
    let failed_writes = Arc::new(AtomicI32::new(0));
    let last_library_emit = Arc::new(std::sync::Mutex::new(std::time::Instant::now()));
    let mut join_set = tokio::task::JoinSet::new();

    for gid in new_game_ids {
        if is_job_cancelled(job_id) {
            break;
        }

        let sem = Arc::clone(&semaphore);
        let done_counter = Arc::clone(&completed);
        let fail_counter = Arc::clone(&failed_writes);
        let last_emit = Arc::clone(&last_library_emit);
        let app_handle = app.clone();
        let store = store_key.to_string();
        let game_id = gid.clone();
        let routes_map = routes.clone();
        let gen_rules = generations.to_vec();

        join_set.spawn(async move {
            let Ok(_permit) = sem.acquire_owned().await else {
                return;
            };
            if is_job_cancelled(job_id) {
                return;
            }

            let load_game_id = game_id.clone();
            let load_store = store.clone();
            let loaded = tokio::task::spawn_blocking(move || {
                load_game_metadata_target(&load_game_id, true, &load_store, false)
            })
            .await
            .ok()
            .flatten();

            let Some(target) = loaded else {
                emit_missing_metadata_progress(&app_handle, store, &done_counter, total, false);
                return;
            };

            let route = resolve_route_for_launcher(&routes_map, &target.primary_launcher);
            let meta_res = metadata::fetch_game_metadata_with_route(
                &target.title,
                target.release_year,
                target.steam_app_id.as_deref(),
                target.gog_product_id.as_deref(),
                target.is_rom,
                &route,
            )
            .await;

            if is_job_cancelled(job_id) || SYNC_CANCEL.load(Ordering::SeqCst) {
                return;
            }

            if let Ok(meta) = meta_res {
                let (poster_path, hero_path, logo_path) = download_metadata_artwork(
                    &game_id,
                    target
                        .missing_poster
                        .then_some(meta.steam_poster_url.as_deref())
                        .flatten(),
                    target
                        .missing_hero
                        .then_some(meta.steam_hero_url.as_deref())
                        .flatten(),
                    target
                        .missing_logo
                        .then_some(meta.steam_logo_url.as_deref())
                        .flatten(),
                )
                .await;

                if is_job_cancelled(job_id) || SYNC_CANCEL.load(Ordering::SeqCst) {
                    return;
                }

                let is_rom = target.is_rom;
                let save_platform = target.platform_label.clone();
                persist_game_metadata_with_guard(
                    &game_id,
                    "metadata",
                    &fail_counter,
                    move |conn, g| {
                        if is_blank(&g.description) {
                            if let Some(ref d) = meta.description {
                                if !d.trim().is_empty() {
                                    g.description = Some(d.clone());
                                }
                            }
                        }
                        if is_blank(&g.release_date) {
                            if let Some(ref rd) = meta.release_date {
                                g.release_date = normalize_release_date(rd);
                            }
                        }
                        if is_blank(&g.developer) {
                            if let Some(ref dev) = meta.developer {
                                if !dev.trim().is_empty() {
                                    g.developer = Some(dev.clone());
                                }
                            }
                        }
                        if is_blank(&g.publisher) {
                            if let Some(ref pub_name) = meta.publisher {
                                if !pub_name.trim().is_empty() {
                                    g.publisher = Some(pub_name.clone());
                                }
                            }
                        }
                        if let Some(ref cs) = meta.controller_support {
                            let norm = normalize_controller_support(Some(cs));
                            if g.controller_support != "controller" && norm == "controller" {
                                g.controller_support = norm;
                            }
                        }
                        if is_blank(&g.poster_path) {
                            if let Some(ref p) = poster_path {
                                if !p.trim().is_empty() {
                                    g.poster_path = Some(p.clone());
                                }
                            }
                        }
                        if is_blank(&g.hero_path) {
                            if let Some(ref p) = hero_path {
                                if !p.trim().is_empty() {
                                    g.hero_path = Some(p.clone());
                                }
                            }
                        }
                        if is_blank(&g.logo_path) {
                            if let Some(ref p) = logo_path {
                                if !p.trim().is_empty() {
                                    g.logo_path = Some(p.clone());
                                }
                            }
                        }
                        if !g.is_generation_manual_override {
                            g.generation_id = compute_game_generation(
                                is_rom,
                                &save_platform,
                                g.release_date.as_deref(),
                                &gen_rules,
                            );
                        }
                        if meta.source != "none" {
                            g.metadata_json = serde_json::to_string(&meta).ok();
                        }
                        apply_franchise_and_collection(conn, g, meta.franchise_name.as_deref())
                    },
                )
                .await;
            }

            emit_completed_metadata_progress(
                &app_handle,
                store,
                target.title,
                &done_counter,
                total,
                &last_emit,
                std::time::Duration::from_secs(2),
            );
        });
    }

    while let Some(_res) = join_set.join_next().await {}
    Ok(failed_writes.load(Ordering::SeqCst))
}

// ---------------------------------------------------------------------------
// Artwork & Banner Depot
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn import_artwork_local(
    source_path: String,
    kind: String,
    entity_id: String,
) -> Result<ArtworkPaths, String> {
    artwork::import_artwork_from_local_file(Path::new(&source_path), &kind, &entity_id)
}

#[tauri::command]
pub async fn import_artwork_url(
    url: String,
    kind: String,
    entity_id: String,
) -> Result<ArtworkPaths, String> {
    artwork::import_artwork_from_url(&url, &kind, &entity_id).await
}

#[tauri::command]
pub fn set_series_poster(
    series_id: String,
    poster_path: Option<String>,
    manual_override: Option<bool>,
) -> Result<(), String> {
    let conn = open_default_db()?;
    db::set_series_poster(
        &conn,
        &series_id,
        poster_path.as_deref(),
        manual_override.unwrap_or(true),
    )
}

#[tauri::command]
pub fn generate_series_collage(
    series_id: String,
    preview_only: Option<bool>,
) -> Result<String, String> {
    let conn = open_default_db()?;
    let exists = db::list_series(&conn)?.iter().any(|s| s.id == series_id);
    if !exists {
        return Err(format!("Series not found: {series_id}"));
    }
    let posters = db::get_series_member_posters(&conn, &series_id, 12)?;
    let paths = artwork::composite_collage_poster(&posters, &series_id)?;
    if preview_only != Some(true) {
        if let Err(e) = db::set_series_poster(&conn, &series_id, Some(&paths.full_path), false) {
            let _ = std::fs::remove_file(&paths.full_path);
            let _ = std::fs::remove_file(&paths.thumb_path);
            return Err(e);
        }
    }
    Ok(paths.full_path)
}

#[tauri::command]
pub fn generate_category_collage(category_id: String) -> Result<ArtworkPaths, String> {
    let conn = open_default_db()?;
    let exists = db::list_categories(&conn)?
        .iter()
        .any(|c| c.id == category_id);
    if !exists {
        return Err(format!("Category not found: {category_id}"));
    }
    let posters = db::get_category_member_posters(&conn, &category_id, 12)?;
    let paths = artwork::composite_collage_poster(&posters, &category_id)?;
    if let Err(e) = db::set_category_poster(&conn, &category_id, Some(&paths.full_path)) {
        let _ = std::fs::remove_file(&paths.full_path);
        let _ = std::fs::remove_file(&paths.thumb_path);
        return Err(e);
    }
    Ok(paths)
}

#[tauri::command]
pub async fn fetch_artwork_candidates(
    title: String,
    steam_app_id: Option<String>,
    release_year: Option<i32>,
    is_rom: Option<bool>,
) -> Result<ArtworkCandidates, String> {
    let year = release_year.or_else(|| smart_match::extract_paren_year(&title));
    metadata::fetch_artwork_by_source_with_year(
        &title,
        "steamgriddb",
        steam_app_id.as_deref(),
        year,
        is_rom.unwrap_or(false),
    )
    .await
}

#[tauri::command]
pub async fn fetch_artwork_by_source(
    title: String,
    source: String,
    steam_app_id: Option<String>,
    release_year: Option<i32>,
    is_rom: Option<bool>,
) -> Result<ArtworkCandidates, String> {
    let year = release_year.or_else(|| smart_match::extract_paren_year(&title));
    metadata::fetch_artwork_by_source_with_year(
        &title,
        &source,
        steam_app_id.as_deref(),
        year,
        is_rom.unwrap_or(false),
    )
    .await
}

#[tauri::command]
pub fn load_banner_manifest(app: AppHandle) -> Result<BannerManifest, String> {
    let path = resolve_resource_path(&app, "resources/banners/manifest.json");
    artwork::load_banner_manifest(&path)
}

#[tauri::command]
pub async fn check_banner_updates(app: AppHandle) -> BannerUpdateStatus {
    let path = resolve_resource_path(&app, "resources/banners/manifest.json");
    artwork::check_banner_depot_updates(&path).await
}

#[tauri::command]
pub fn upload_custom_banner(platform_id: String, source_path: String) -> Result<ArtworkPaths, String> {
    let paths = artwork::import_artwork_from_local_file(Path::new(&source_path), "banner", &platform_id)?;
    let save_res = (|| -> Result<(), String> {
        let conn = open_default_db()?;
        let banner_path = paths.full_path.clone();
        update_app_settings_json(&conn, |base| {
            let base_obj = base
                .as_object_mut()
                .ok_or_else(|| "Stored app_settings is not a JSON object".to_string())?;
            let banners_obj = base_obj
                .entry("custom_platform_banners".to_string())
                .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()))
                .as_object_mut()
                .ok_or_else(|| {
                    "Stored app_settings.custom_platform_banners is not a JSON object".to_string()
                })?;
            banners_obj.insert(platform_id, serde_json::Value::String(banner_path));
            Ok(())
        })
    })();
    if let Err(e) = save_res {
        let _ = std::fs::remove_file(&paths.full_path);
        let _ = std::fs::remove_file(&paths.thumb_path);
        return Err(e);
    }
    Ok(paths)
}

// ---------------------------------------------------------------------------
// Metadata & Credentials
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn refetch_game_metadata(
    app: AppHandle,
    game_id: String,
) -> Result<FetchedMetadata, String> {
    let _meta_guard = GameMetadataGuard::try_acquire(&game_id)?;

    let (game, route, generations) = {
        let conn = open_default_db()?;
        let game = db::get_game(&conn, &game_id)?.ok_or_else(|| "Game not found".to_string())?;
        let settings = db::get_app_settings(&conn)?;
        let primary_launcher = game
            .sources
            .as_ref()
            .and_then(|srcs| {
                srcs.iter()
                    .find(|s| s.is_default)
                    .or_else(|| srcs.first())
            })
            .map(|s| s.launcher_type.as_str())
            .unwrap_or("custom");
        let route = resolve_route_for_launcher(&settings.source_metadata_routes, primary_launcher);
        (game, route, settings.generations)
    };

    let release_year = smart_match::extract_release_year(game.release_date.as_deref())
        .or_else(|| smart_match::extract_paren_year(&game.title));
    let steam_app_id = game.sources.as_ref().and_then(|srcs| {
        srcs.iter()
            .find(|s| s.launcher_type == "steam")
            .and_then(|s| s.external_app_id.clone())
            .filter(|s| !s.trim().is_empty())
    });
    let gog_product_id = game.sources.as_ref().and_then(|srcs| {
        srcs.iter()
            .find(|s| s.launcher_type == "gog")
            .and_then(|s| s.external_app_id.clone())
            .filter(|s| !s.trim().is_empty())
    });
    let primary_src = game.sources.as_ref().and_then(|srcs| {
        srcs.iter()
            .find(|s| s.is_default)
            .or_else(|| srcs.first())
    });
    let platform_label = primary_src
        .map(|s| s.platform_label.clone())
        .unwrap_or_default();
    let is_rom = game
        .sources
        .as_ref()
        .map(|srcs| srcs.iter().any(|s| s.launcher_type == "emulator"))
        .unwrap_or(false);

    let meta = metadata::fetch_game_metadata_with_route(
        &game.title,
        release_year,
        steam_app_id.as_deref(),
        gog_product_id.as_deref(),
        is_rom,
        &route,
    )
    .await?;

    // Re-check game still exists before downloading/writing artwork (CONF-05).
    {
        let conn = open_default_db()?;
        if db::get_game(&conn, &game_id)?.is_none() {
            return Err("Game not found".to_string());
        }
    }

    let poster_fut = async {
        if let Some(ref url) = meta.steam_poster_url {
            match artwork::import_auto_poster_from_url(url, &game_id).await {
                Ok(p) => Some(p.full_path),
                Err(_) if url.ends_with("library_600x900_2x.jpg") => {
                    let fallback_url =
                        url.replace("library_600x900_2x.jpg", "library_600x900.jpg");
                    artwork::import_auto_poster_from_url(&fallback_url, &game_id)
                        .await
                        .ok()
                        .map(|p| p.full_path)
                }
                Err(_) => None,
            }
        } else {
            None
        }
    };
    let hero_fut = async {
        if let Some(ref url) = meta.steam_hero_url {
            artwork::import_artwork_from_url(url, "hero", &game_id)
                .await
                .ok()
                .map(|p| p.full_path)
        } else {
            None
        }
    };
    let logo_fut = async {
        if let Some(ref url) = meta.steam_logo_url {
            artwork::import_artwork_from_url(url, "logo", &game_id)
                .await
                .ok()
                .map(|p| p.full_path)
        } else {
            None
        }
    };
    let (fresh_poster, fresh_hero, fresh_logo) = tokio::join!(poster_fut, hero_fut, logo_fut);

    let conn = open_default_db()?;
    let mut updated =
        db::get_game(&conn, &game_id)?.ok_or_else(|| "Game not found".to_string())?;
    let fresh_primary_src = updated.sources.as_ref().and_then(|srcs| {
        srcs.iter()
            .find(|s| s.is_default)
            .or_else(|| srcs.first())
    });
    let fresh_platform_label = fresh_primary_src
        .map(|s| s.platform_label.as_str())
        .unwrap_or(&platform_label);
    let fresh_is_rom = updated
        .sources
        .as_ref()
        .map(|srcs| srcs.iter().any(|s| s.launcher_type == "emulator"))
        .unwrap_or(is_rom);

    if let Some(ref d) = meta.description {
        if !d.trim().is_empty() {
            updated.description = Some(d.clone());
        }
    }
    if let Some(ref rd) = meta.release_date {
        updated.release_date = metadata::normalize_release_date_iso(rd).or_else(|| {
            let t = rd.trim();
            if t.is_empty() {
                None
            } else {
                Some(t.to_string())
            }
        });
    }
    if let Some(ref dev) = meta.developer {
        if !dev.trim().is_empty() {
            updated.developer = Some(dev.clone());
        }
    }
    if let Some(ref pub_name) = meta.publisher {
        if !pub_name.trim().is_empty() {
            updated.publisher = Some(pub_name.clone());
        }
    }
    if let Some(ref cs) = meta.controller_support {
        updated.controller_support = normalize_controller_support(Some(cs));
    }
    if let Some(poster_path) = fresh_poster {
        if !poster_path.trim().is_empty() {
            updated.poster_path = Some(poster_path);
        }
    }
    if let Some(hero_path) = fresh_hero {
        if !hero_path.trim().is_empty() {
            updated.hero_path = Some(hero_path);
        }
    }
    if let Some(logo_path) = fresh_logo {
        if !logo_path.trim().is_empty() {
            updated.logo_path = Some(logo_path);
        }
    }
    if !updated.is_generation_manual_override {
        updated.generation_id = compute_game_generation(
            fresh_is_rom,
            fresh_platform_label,
            updated.release_date.as_deref(),
            &generations,
        );
    }
    if meta.source != "none" {
        updated.metadata_json = serde_json::to_string(&meta).ok();
    }

    apply_franchise_and_collection(&conn, &mut updated, meta.franchise_name.as_deref())?;
    emit_library_updated(&app);
    Ok(meta)
}

/// Runs one-time background repair for GOG games whose stale circular icon posters were cleared on migration.
pub async fn run_pending_gog_poster_repair(app: AppHandle) {
    let Ok(mut job_guard) = JobGuard::try_acquire() else {
        return;
    };
    let job_id = job_guard.id();
    let Ok(conn) = open_default_db() else {
        return;
    };
    let Ok(ids) = db::peek_pending_gog_poster_repair(&conn) else {
        return;
    };
    if ids.is_empty() {
        return;
    }
    let settings = match db::get_app_settings(&conn) {
        Ok(s) => s,
        Err(_) => return,
    };
    let routes = if settings.source_metadata_routes.is_empty() {
        default_source_metadata_routes()
    } else {
        settings.source_metadata_routes.clone()
    };
    drop(conn);

    SYNC_CANCEL.store(false, Ordering::SeqCst);
    job_guard.set_emit_target(app.clone(), "gog".to_string());

    let total = ids.len() as i32;
    let _ = enrich_new_games_with_metadata(&app, "gog", &ids, &routes, &settings.generations).await;

    let was_cancelled = is_job_cancelled(job_id) || SYNC_CANCEL.load(Ordering::SeqCst);
    if !was_cancelled {
        if let Ok(conn) = open_default_db() {
            let _ = db::clear_pending_gog_poster_repair(&conn);
        }
    }
    let finished = StoreSyncStatus {
        store: "gog".to_string(),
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
        game_count: total,
        error_message: None,
        detail_message: if was_cancelled {
            Some("Sync cancelled".to_string())
        } else {
            None
        },
    };
    persist_and_emit_sync_status(&app, &finished);
    job_guard.emit_target = None;
    emit_library_updated(&app);
}

#[tauri::command]
pub async fn bulk_update_metadata(
    app: AppHandle,
    target_kind: String,
    target_value: String,
    overwrite_artwork: bool,
) -> Result<StoreSyncStatus, String> {
    let mut job_guard = JobGuard::try_acquire()?;
    let job_id = job_guard.id();
    SYNC_CANCEL.store(false, Ordering::SeqCst);

    let kind_norm = target_kind.trim().to_ascii_lowercase();
    let value_norm = target_value.trim().to_string();
    let status_key = format!("{target_kind}:{target_value}");
    job_guard.set_emit_target(app.clone(), status_key.clone());

    let prep_res = (|| -> Result<_, String> {
        let conn = open_default_db()?;
        let settings = db::get_app_settings(&conn)?;
        let mut games = db::list_games(&conn, true)?;
        let mut sources_by_game: HashMap<String, Vec<GameSource>> = HashMap::new();
        for src in db::list_all_sources(&conn)? {
            sources_by_game
                .entry(src.game_id.clone())
                .or_default()
                .push(src);
        }
        for g in &mut games {
            if let Some(srcs) = sources_by_game.remove(&g.id) {
                g.sources = Some(srcs);
            }
        }
        let matching_ids: Vec<String> = games
            .into_iter()
            .filter(|g| match kind_norm.as_str() {
                "store" => {
                    let is_custom = value_norm.eq_ignore_ascii_case("custom");
                    match g.sources.as_deref() {
                        None | Some([]) => is_custom,
                        Some(srcs) => srcs
                            .iter()
                            .any(|s| s.launcher_type.eq_ignore_ascii_case(&value_norm)),
                    }
                }
                "platform" => g
                    .sources
                    .as_deref()
                    .map(|srcs| {
                        srcs.iter()
                            .any(|s| s.platform_label.eq_ignore_ascii_case(&value_norm))
                    })
                    .unwrap_or(false),
                _ => false,
            })
            .map(|g| g.id)
            .collect();

        let routes = if settings.source_metadata_routes.is_empty() {
            default_source_metadata_routes()
        } else {
            settings.source_metadata_routes.clone()
        };
        Ok((matching_ids, routes, settings.generations))
    })();

    let (matching_ids, routes, generations) = match prep_res {
        Ok(v) => v,
        Err(err) => {
            let failed = StoreSyncStatus {
                store: status_key,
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

    let total = matching_ids.len() as i32;
    if total == 0 {
        let done = StoreSyncStatus {
            store: status_key,
            phase: "complete".to_string(),
            is_running: false,
            progress_current: 0,
            progress_total: 0,
            last_synced_at: Some(Utc::now().to_rfc3339()),
            game_count: 0,
            error_message: None,
            detail_message: Some("No matching games found".to_string()),
        };
        persist_and_emit_sync_status(&app, &done);
        return Ok(done);
    }

    let started = StoreSyncStatus {
        store: status_key.clone(),
        phase: "fetching_metadata".to_string(),
        is_running: true,
        progress_current: 0,
        progress_total: total,
        last_synced_at: None,
        game_count: total,
        error_message: None,
        detail_message: None,
    };
    persist_and_emit_sync_status(&app, &started);

    let semaphore = Arc::new(tokio::sync::Semaphore::new(6));
    let completed = Arc::new(AtomicI32::new(0));
    let failed_writes = Arc::new(AtomicI32::new(0));
    let last_library_emit = Arc::new(std::sync::Mutex::new(std::time::Instant::now()));
    let mut join_set = tokio::task::JoinSet::new();

    for gid in matching_ids {
        if is_job_cancelled(job_id) {
            break;
        }

        let sem = Arc::clone(&semaphore);
        let done_counter = Arc::clone(&completed);
        let fail_counter = Arc::clone(&failed_writes);
        let last_emit = Arc::clone(&last_library_emit);
        let app_handle = app.clone();
        let store = status_key.clone();
        let game_id = gid;
        let routes_map = routes.clone();
        let gen_rules = generations.clone();

        join_set.spawn(async move {
            let Ok(_permit) = sem.acquire_owned().await else {
                return;
            };
            if is_job_cancelled(job_id) {
                return;
            }

            let Some(target) =
                load_game_metadata_target(&game_id, false, "custom", true)
            else {
                emit_missing_metadata_progress(&app_handle, store, &done_counter, total, true);
                return;
            };

            let route = resolve_route_for_launcher(&routes_map, &target.primary_launcher);
            let meta_res = metadata::fetch_game_metadata_with_route(
                &target.title,
                target.release_year,
                target.steam_app_id.as_deref(),
                target.gog_product_id.as_deref(),
                target.is_rom,
                &route,
            )
            .await;

            if is_job_cancelled(job_id) {
                return;
            }

            if let Ok(meta) = meta_res {
                let want_poster = overwrite_artwork || target.missing_poster;
                let want_hero = overwrite_artwork || target.missing_hero;
                let want_logo = overwrite_artwork || target.missing_logo;

                let (poster_path, hero_path, logo_path) = download_metadata_artwork(
                    &game_id,
                    want_poster
                        .then_some(meta.steam_poster_url.as_deref())
                        .flatten(),
                    want_hero
                        .then_some(meta.steam_hero_url.as_deref())
                        .flatten(),
                    want_logo
                        .then_some(meta.steam_logo_url.as_deref())
                        .flatten(),
                )
                .await;

                if is_job_cancelled(job_id) || SYNC_CANCEL.load(Ordering::SeqCst) {
                    return;
                }

                let is_rom = target.is_rom;
                let save_platform = target.platform_label.clone();
                persist_game_metadata_with_guard(
                    &game_id,
                    "bulk metadata",
                    &fail_counter,
                    move |conn, g| {
                        if let Some(ref d) = meta.description {
                            if !d.trim().is_empty() {
                                g.description = Some(d.clone());
                            }
                        }
                        if let Some(ref rd) = meta.release_date {
                            if let Some(normalized) = normalize_release_date(rd) {
                                g.release_date = Some(normalized);
                            }
                        }
                        if let Some(ref dev) = meta.developer {
                            if !dev.trim().is_empty() {
                                g.developer = Some(dev.clone());
                            }
                        }
                        if let Some(ref pub_name) = meta.publisher {
                            if !pub_name.trim().is_empty() {
                                g.publisher = Some(pub_name.clone());
                            }
                        }
                        if let Some(ref cs) = meta.controller_support {
                            g.controller_support = normalize_controller_support(Some(cs));
                        }
                        if (overwrite_artwork || is_blank(&g.poster_path)) && poster_path.is_some()
                        {
                            g.poster_path = poster_path;
                        }
                        if (overwrite_artwork || is_blank(&g.hero_path)) && hero_path.is_some() {
                            g.hero_path = hero_path;
                        }
                        if (overwrite_artwork || is_blank(&g.logo_path)) && logo_path.is_some() {
                            g.logo_path = logo_path;
                        }
                        if !g.is_generation_manual_override {
                            g.generation_id = compute_game_generation(
                                is_rom,
                                &save_platform,
                                g.release_date.as_deref(),
                                &gen_rules,
                            );
                        }
                        if meta.source != "none" {
                            g.metadata_json = serde_json::to_string(&meta).ok();
                        }
                        apply_franchise_and_collection(conn, g, meta.franchise_name.as_deref())
                    },
                )
                .await;
            }

            emit_completed_metadata_progress(
                &app_handle,
                store,
                target.title,
                &done_counter,
                total,
                &last_emit,
                std::time::Duration::from_secs(2),
            );
        });
    }

    while let Some(_res) = join_set.join_next().await {}

    Ok(finalize_bulk_metadata_job(
        &app,
        &mut job_guard,
        job_id,
        status_key,
        &completed,
        &failed_writes,
        total,
    ))
}

// Safeguard: bulk_update_selected_metadata only updates `games` rows matching valid game IDs;
// it never modifies `series` (collection) metadata, poster, hero, logo, or overview fields.
#[tauri::command]
pub async fn bulk_update_selected_metadata(
    app: AppHandle,
    request: BulkSelectedMetadataRequest,
) -> Result<StoreSyncStatus, String> {
    let mut job_guard = JobGuard::try_acquire()?;
    let job_id = job_guard.id();
    SYNC_CANCEL.store(false, Ordering::SeqCst);

    let status_key = "bulk_selected".to_string();
    job_guard.set_emit_target(app.clone(), status_key.clone());
    let source_norm = request.source.trim().to_ascii_lowercase();
    let is_artwork_only = source_norm == "steamgriddb";
    let overwrite_existing = request.overwrite_existing;

    let mut seen_ids = HashSet::new();
    let mut game_ids = Vec::new();
    for raw in &request.game_ids {
        let trimmed = raw.trim();
        if !trimmed.is_empty() && seen_ids.insert(trimmed.to_string()) {
            game_ids.push(trimmed.to_string());
        }
    }

    let fields: HashSet<String> = request
        .fields
        .iter()
        .map(|f| f.trim().to_ascii_lowercase())
        .filter(|f| !f.is_empty())
        .collect();

    if game_ids.is_empty() || fields.is_empty() {
        let done = StoreSyncStatus {
            store: status_key,
            phase: "complete".to_string(),
            is_running: false,
            progress_current: 0,
            progress_total: 0,
            last_synced_at: Some(Utc::now().to_rfc3339()),
            game_count: 0,
            error_message: None,
            detail_message: Some("No matching games or fields selected".to_string()),
        };
        persist_and_emit_sync_status(&app, &done);
        return Ok(done);
    }

    let want_title = !is_artwork_only && fields.contains("title");
    let want_release_date = !is_artwork_only && fields.contains("release_date");
    let want_developer = !is_artwork_only && fields.contains("developer");
    let want_publisher = !is_artwork_only && fields.contains("publisher");
    let want_franchise = !is_artwork_only && fields.contains("franchise");
    let want_controller = !is_artwork_only && fields.contains("controller_support");
    let want_description = !is_artwork_only && fields.contains("description");
    let want_poster = fields.contains("poster");
    let want_hero = fields.contains("hero");
    let want_logo = fields.contains("logo");
    let need_artwork = want_poster || want_hero || want_logo;
    let any_field_wanted = want_title
        || want_release_date
        || want_developer
        || want_publisher
        || want_franchise
        || want_controller
        || want_description
        || need_artwork;

    if !any_field_wanted {
        let done = StoreSyncStatus {
            store: status_key,
            phase: "complete".to_string(),
            is_running: false,
            progress_current: 0,
            progress_total: 0,
            last_synced_at: Some(Utc::now().to_rfc3339()),
            game_count: 0,
            error_message: None,
            detail_message: Some("No compatible fields selected for the chosen source".to_string()),
        };
        persist_and_emit_sync_status(&app, &done);
        job_guard.emit_target = None;
        return Ok(done);
    }

    let prep_res = tokio::task::spawn_blocking(|| -> Result<_, String> {
        let conn = open_default_db()?;
        let settings = db::get_app_settings(&conn)?;
        let routes = if settings.source_metadata_routes.is_empty() {
            default_source_metadata_routes()
        } else {
            settings.source_metadata_routes.clone()
        };
        Ok((routes, settings.generations))
    })
    .await
    .map_err(|e| format!("Failed to join metadata setup task: {e}"))
    .and_then(|r| r);

    let (routes, generations) = match prep_res {
        Ok(v) => v,
        Err(err) => {
            let failed = StoreSyncStatus {
                store: status_key,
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

    let total = game_ids.len() as i32;
    let started = StoreSyncStatus {
        store: status_key.clone(),
        phase: "fetching_metadata".to_string(),
        is_running: true,
        progress_current: 0,
        progress_total: total,
        last_synced_at: None,
        game_count: total,
        error_message: None,
        detail_message: None,
    };
    persist_and_emit_sync_status(&app, &started);

    let semaphore = Arc::new(tokio::sync::Semaphore::new(6));
    let completed = Arc::new(AtomicI32::new(0));
    let failed_writes = Arc::new(AtomicI32::new(0));
    let last_library_emit = Arc::new(std::sync::Mutex::new(std::time::Instant::now()));
    let mut join_set = tokio::task::JoinSet::new();

    for gid in game_ids {
        if is_job_cancelled(job_id) {
            break;
        }

        let sem = Arc::clone(&semaphore);
        let done_counter = Arc::clone(&completed);
        let fail_counter = Arc::clone(&failed_writes);
        let last_emit = Arc::clone(&last_library_emit);
        let app_handle = app.clone();
        let store = status_key.clone();
        let game_id = gid;
        let routes_map = routes.clone();
        let gen_rules = generations.clone();
        let src = source_norm.clone();

        join_set.spawn(async move {
            let Ok(_permit) = sem.acquire_owned().await else {
                return;
            };
            if is_job_cancelled(job_id) {
                return;
            }

            let Some(target) =
                load_game_metadata_target(&game_id, false, "custom", true)
            else {
                emit_missing_metadata_progress(&app_handle, store, &done_counter, total, true);
                return;
            };

            let route = resolve_route_for_launcher(&routes_map, &target.primary_launcher);
            let meta_res = metadata::fetch_selected_source_metadata(
                &src,
                &target.title,
                target.release_year,
                target.steam_app_id.as_deref(),
                target.gog_product_id.as_deref(),
                target.is_rom,
                &route,
                want_controller,
                want_franchise,
                need_artwork,
            )
            .await;

            if is_job_cancelled(job_id) {
                return;
            }

            if let Ok((meta, art)) = meta_res {
                let dl_poster = want_poster && (overwrite_existing || target.missing_poster);
                let dl_hero = want_hero && (overwrite_existing || target.missing_hero);
                let dl_logo = want_logo && (overwrite_existing || target.missing_logo);

                let poster_url = if src == "steamgriddb" {
                    art.posters
                        .first()
                        .map(|c| c.url.as_str())
                        .or(meta.steam_poster_url.as_deref())
                } else {
                    meta.steam_poster_url
                        .as_deref()
                        .or_else(|| art.posters.first().map(|c| c.url.as_str()))
                };
                let hero_url = if src == "steamgriddb" {
                    art.heroes
                        .first()
                        .map(|c| c.url.as_str())
                        .or(meta.steam_hero_url.as_deref())
                } else {
                    meta.steam_hero_url
                        .as_deref()
                        .or_else(|| art.heroes.first().map(|c| c.url.as_str()))
                };
                let logo_url = if src == "steamgriddb" {
                    art.logos
                        .first()
                        .map(|c| c.url.as_str())
                        .or(meta.steam_logo_url.as_deref())
                } else {
                    meta.steam_logo_url
                        .as_deref()
                        .or_else(|| art.logos.first().map(|c| c.url.as_str()))
                };

                let (poster_path, hero_path, logo_path) = download_metadata_artwork(
                    &game_id,
                    dl_poster.then_some(poster_url).flatten(),
                    dl_hero.then_some(hero_url).flatten(),
                    dl_logo.then_some(logo_url).flatten(),
                )
                .await;

                if is_job_cancelled(job_id) || SYNC_CANCEL.load(Ordering::SeqCst) {
                    return;
                }

                let is_rom = target.is_rom;
                let save_platform = target.platform_label.clone();
                persist_game_metadata_with_guard(
                    &game_id,
                    "selected metadata",
                    &fail_counter,
                    move |conn, game| {
                        if want_title {
                            if let Some(ref t) = meta.title {
                                let trimmed = t.trim();
                                if !trimmed.is_empty()
                                    && (overwrite_existing || game.title.trim().is_empty())
                                {
                                    game.title = trimmed.to_string();
                                    game.sort_title = db::make_sort_title(trimmed);
                                }
                            }
                        }

                        if want_release_date {
                            if let Some(ref rd) = meta.release_date {
                                if let Some(normalized) = normalize_release_date(rd) {
                                    if overwrite_existing || is_blank(&game.release_date) {
                                        game.release_date = Some(normalized);
                                        if !game.is_generation_manual_override {
                                            game.generation_id = compute_game_generation(
                                                is_rom,
                                                &save_platform,
                                                game.release_date.as_deref(),
                                                &gen_rules,
                                            );
                                        }
                                    }
                                }
                            }
                        }

                        if want_developer {
                            if let Some(ref dev) = meta.developer {
                                let trimmed = dev.trim();
                                let existing_blank = is_blank(&game.developer);
                                if !trimmed.is_empty() && (overwrite_existing || existing_blank) {
                                    game.developer = Some(trimmed.to_string());
                                }
                            }
                        }

                        if want_publisher {
                            if let Some(ref pub_name) = meta.publisher {
                                let trimmed = pub_name.trim();
                                let existing_blank = is_blank(&game.publisher);
                                if !trimmed.is_empty() && (overwrite_existing || existing_blank) {
                                    game.publisher = Some(trimmed.to_string());
                                }
                            }
                        }

                        if want_description {
                            if let Some(ref desc) = meta.description {
                                let trimmed = desc.trim();
                                let existing_blank = is_blank(&game.description);
                                if !trimmed.is_empty() && (overwrite_existing || existing_blank) {
                                    game.description = Some(trimmed.to_string());
                                }
                            }
                        }

                        if want_controller {
                            if let Some(ref cs) = meta.controller_support {
                                let norm = normalize_controller_support(Some(cs));
                                if overwrite_existing
                                    || (game.controller_support != "controller"
                                        && norm == "controller")
                                {
                                    game.controller_support = norm;
                                }
                            }
                        }

                        if want_poster
                            && (overwrite_existing || is_blank(&game.poster_path))
                            && poster_path.is_some()
                        {
                            game.poster_path = poster_path;
                        }
                        if want_hero
                            && (overwrite_existing || is_blank(&game.hero_path))
                            && hero_path.is_some()
                        {
                            game.hero_path = hero_path;
                        }
                        if want_logo
                            && (overwrite_existing || is_blank(&game.logo_path))
                            && logo_path.is_some()
                        {
                            game.logo_path = logo_path;
                        }

                        let existing_franchise_blank = is_blank(&game.franchise);
                        if want_franchise
                            && !game.is_franchise_locked
                            && (overwrite_existing || existing_franchise_blank)
                        {
                            apply_franchise_and_collection(
                                conn,
                                game,
                                meta.franchise_name.as_deref(),
                            )
                        } else {
                            db::update_game(conn, game)
                        }
                    },
                )
                .await;
            }

            emit_completed_metadata_progress(
                &app_handle,
                store,
                target.title,
                &done_counter,
                total,
                &last_emit,
                std::time::Duration::from_millis(1500),
            );
        });
    }

    while let Some(_res) = join_set.join_next().await {}

    Ok(finalize_bulk_metadata_job(
        &app,
        &mut job_guard,
        job_id,
        status_key,
        &completed,
        &failed_writes,
        total,
    ))
}

#[tauri::command]
pub async fn search_metadata_by_source(
    query: String,
    source: String,
) -> Result<Vec<MetadataSearchResult>, String> {
    metadata::search_metadata_by_source(&query, &source).await
}

#[tauri::command]
pub async fn fetch_steamgriddb_game_artwork(
    steamgriddb_game_id: String,
) -> Result<ArtworkCandidates, String> {
    metadata::fetch_steamgriddb_artwork_by_game_id(&steamgriddb_game_id).await
}

#[tauri::command]
pub async fn enrich_metadata_search_result(
    result: MetadataSearchResult,
) -> Result<MetadataSearchResult, String> {
    let mut enriched = metadata::enrich_search_result_details(&result).await;
    if let Some(ref rd) = enriched.release_date {
        if let Some(normalized) = metadata::normalize_release_date_iso(rd) {
            enriched.release_date = Some(normalized);
        }
    }
    Ok(enriched)
}

#[tauri::command]
pub async fn apply_metadata_search_result(
    app: AppHandle,
    game_id: String,
    result: MetadataSearchResult,
    apply_fields: bool,
    apply_media: bool,
    selected_fields: Option<Vec<String>>,
    skip_enrich: Option<bool>,
) -> Result<ApplyMetadataResult, String> {
    let _meta_guard = GameMetadataGuard::try_acquire(&game_id)?;

    // Verify game exists before downloading any artwork (CONF-05).
    {
        let conn = open_default_db()?;
        if db::get_game(&conn, &game_id)?.is_none() {
            return Err("Game not found".to_string());
        }
    }

    let wants = |key: &str, fallback: bool| -> bool {
        match selected_fields.as_deref() {
            Some(list) => list.iter().any(|k| k == key),
            None => fallback,
        }
    };

    let want_title = wants("title", false);
    let want_release_date = wants("release_date", apply_fields);
    let want_developer = wants("developer", apply_fields);
    let want_publisher = wants("publisher", apply_fields);
    let want_description = wants("description", apply_fields);
    let want_controller = wants("controller_support", apply_fields);
    let want_franchise = match selected_fields.as_deref() {
        Some(list) => list.iter().any(|k| k == "franchise"),
        None => apply_fields,
    };
    let want_poster = wants("poster", apply_media);
    let want_hero = wants("hero", apply_media);
    let want_logo = wants("logo", apply_media);

    let all_requested_present = selected_fields.is_some()
        && (!want_title || !result.title.trim().is_empty())
        && (!want_release_date || !is_blank(&result.release_date))
        && (!want_developer || !is_blank(&result.developer))
        && (!want_publisher || !is_blank(&result.publisher))
        && (!want_description || !is_blank(&result.description))
        && (!want_controller || !is_blank(&result.controller_support))
        && (!want_franchise || !is_blank(&result.franchise_name))
        && (!want_poster || !is_blank(&result.cover_url))
        && (!want_hero || !is_blank(&result.hero_url))
        && (!want_logo || !is_blank(&result.logo_url));

    let enriched = if skip_enrich == Some(true) || all_requested_present {
        result
    } else {
        metadata::enrich_search_result_details(&result).await
    };

    let mut applied_fields: Vec<String> = Vec::new();
    let mut failed_fields: Vec<String> = Vec::new();

    let (poster_path, hero_path, logo_path) = if want_poster || want_hero || want_logo {
        let poster_fut = async {
            if want_poster {
                if let Some(ref url) = enriched.cover_url.as_ref().filter(|u| !u.trim().is_empty()) {
                    match artwork::import_artwork_from_url(url, "poster", &game_id).await {
                        Ok(p) => (Some(p.full_path), false),
                        Err(_) if url.ends_with("library_600x900_2x.jpg") => {
                            let fallback_url =
                                url.replace("library_600x900_2x.jpg", "library_600x900.jpg");
                            match artwork::import_artwork_from_url(&fallback_url, "poster", &game_id)
                                .await
                            {
                                Ok(p) => (Some(p.full_path), false),
                                Err(_) => (None, true),
                            }
                        }
                        Err(_) => (None, true),
                    }
                } else {
                    (None, false)
                }
            } else {
                (None, false)
            }
        };
        let hero_fut = async {
            if want_hero {
                if let Some(ref url) = enriched.hero_url.as_ref().filter(|u| !u.trim().is_empty()) {
                    match artwork::import_artwork_from_url(url, "hero", &game_id).await {
                        Ok(p) => (Some(p.full_path), false),
                        Err(_) => (None, true),
                    }
                } else {
                    (None, false)
                }
            } else {
                (None, false)
            }
        };
        let logo_fut = async {
            if want_logo {
                if let Some(ref url) = enriched.logo_url.as_ref().filter(|u| !u.trim().is_empty()) {
                    match artwork::import_artwork_from_url(url, "logo", &game_id).await {
                        Ok(p) => (Some(p.full_path), false),
                        Err(_) => (None, true),
                    }
                } else {
                    (None, false)
                }
            } else {
                (None, false)
            }
        };
        tokio::join!(poster_fut, hero_fut, logo_fut)
    } else {
        ((None, false), (None, false), (None, false))
    };

    let (poster_path, poster_failed) = poster_path;
    let (hero_path, hero_failed) = hero_path;
    let (logo_path, logo_failed) = logo_path;

    let conn = open_default_db()?;
    let mut game = db::get_game(&conn, &game_id)?.ok_or_else(|| "Game not found".to_string())?;
    let settings = db::get_app_settings(&conn)?;

    let primary_src = game.sources.as_ref().and_then(|srcs| {
        srcs.iter()
            .find(|s| s.is_default)
            .or_else(|| srcs.first())
    });
    let platform_label = primary_src
        .map(|s| s.platform_label.clone())
        .unwrap_or_default();
    let is_rom = game
        .sources
        .as_ref()
        .map(|srcs| srcs.iter().any(|s| s.launcher_type == "emulator"))
        .unwrap_or(false);

    let prev_series_id = game.series_id.clone();

    if want_title {
        let trimmed = enriched.title.trim();
        if !trimmed.is_empty() {
            game.title = trimmed.to_string();
            game.sort_title = db::make_sort_title(trimmed);
            applied_fields.push("title".to_string());
            applied_fields.push("sort_title".to_string());
        }
    }

    if want_release_date {
        if let Some(ref rd) = enriched.release_date {
            if let Some(normalized) = metadata::normalize_release_date_iso(rd).or_else(|| {
                let t = rd.trim();
                if t.is_empty() {
                    None
                } else {
                    Some(t.to_string())
                }
            }) {
                game.release_date = Some(normalized);
                applied_fields.push("release_date".to_string());
            }
        }
        if !game.is_generation_manual_override {
            game.generation_id = compute_game_generation(
                is_rom,
                &platform_label,
                game.release_date.as_deref(),
                &settings.generations,
            );
        }
    }
    if want_developer {
        if let Some(ref dev) = enriched.developer {
            if !dev.trim().is_empty() {
                game.developer = Some(dev.trim().to_string());
                applied_fields.push("developer".to_string());
            }
        }
    }
    if want_publisher {
        if let Some(ref pub_name) = enriched.publisher {
            if !pub_name.trim().is_empty() {
                game.publisher = Some(pub_name.trim().to_string());
                applied_fields.push("publisher".to_string());
            }
        }
    }
    if want_description {
        if let Some(ref desc) = enriched.description {
            if !desc.trim().is_empty() {
                game.description = Some(desc.trim().to_string());
                applied_fields.push("description".to_string());
            }
        }
    }
    if want_controller {
        if let Some(ref cs) = enriched.controller_support {
            game.controller_support = normalize_controller_support(Some(cs));
            applied_fields.push("controller_support".to_string());
        }
    }

    if want_poster {
        if let Some(p) = poster_path {
            game.poster_path = Some(p);
            applied_fields.push("poster".to_string());
        } else if poster_failed {
            failed_fields.push("poster".to_string());
        }
    }
    if want_hero {
        if let Some(h) = hero_path {
            game.hero_path = Some(h);
            applied_fields.push("hero".to_string());
        } else if hero_failed {
            failed_fields.push("hero".to_string());
        }
    }
    if want_logo {
        if let Some(l) = logo_path {
            game.logo_path = Some(l);
            applied_fields.push("logo".to_string());
        } else if logo_failed {
            failed_fields.push("logo".to_string());
        }
    }

    if selected_fields.is_some() {
        if want_franchise && !game.is_franchise_locked {
            if let Some(trimmed_fr) = enriched
                .franchise_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
            {
                game.franchise = Some(trimmed_fr);
                applied_fields.push("franchise".to_string());
            }
            db::update_game(&conn, &game)?;
            if !game.is_series_manual_override {
                if let Some(ref f) = game.franchise {
                    let _ = db::assign_game_to_franchise_collection(&conn, &game.id, f);
                }
            }
        } else {
            db::update_game(&conn, &game)?;
        }
    } else if apply_fields {
        if !game.is_franchise_locked && !is_blank(&enriched.franchise_name) {
            applied_fields.push("franchise".to_string());
        }
        apply_franchise_and_collection(&conn, &mut game, enriched.franchise_name.as_deref())?;
    } else {
        db::update_game(&conn, &game)?;
    }

    let reloaded = db::get_game(&conn, &game_id)?.ok_or_else(|| "Game not found".to_string())?;
    if reloaded.series_id != prev_series_id {
        applied_fields.push("series_id".to_string());
    }
    emit_library_updated(&app);
    Ok(ApplyMetadataResult {
        game: reloaded,
        applied_fields,
        failed_fields,
    })
}

#[tauri::command]
pub fn save_credential(key: String, value: String) -> Result<(), String> {
    credentials::save_secret(&key, &value)
}

#[tauri::command]
pub fn delete_credential(key: String) -> Result<(), String> {
    credentials::delete_secret(&key)
}

#[tauri::command]
pub fn has_credential(key: String) -> bool {
    credentials::has_secret(&key)
}

#[tauri::command]
pub async fn test_igdb_connection() -> Result<bool, String> {
    metadata::test_igdb_connection().await
}

#[tauri::command]
pub async fn test_steamgriddb_connection() -> Result<bool, String> {
    metadata::test_steamgriddb_connection().await
}

