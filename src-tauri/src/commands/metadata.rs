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
    ApplyMetadataResult, ArtworkCandidate, ArtworkCandidates, ArtworkPaths, BannerManifest,
    BannerUpdateStatus, BulkSelectedMetadataRequest, FetchedMetadata, Game, GameSource,
    GenerationRule, MetadataSearchResult, SourceMetadataRoute, StoreSyncStatus,
};
use crate::smart_match;
use chrono::Utc;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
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

struct BulkJobState {
    app: AppHandle,
    status_key: String,
    job_id: u64,
    total: i32,
    completed: Arc<AtomicI32>,
    failed_writes: Arc<AtomicI32>,
    last_emit: Arc<Mutex<Instant>>,
    semaphore: Arc<tokio::sync::Semaphore>,
}

impl BulkJobState {
    fn new(app: &AppHandle, status_key: String, job_id: u64, total: i32) -> Self {
        Self {
            app: app.clone(),
            status_key,
            job_id,
            total,
            completed: Arc::new(AtomicI32::new(0)),
            failed_writes: Arc::new(AtomicI32::new(0)),
            last_emit: Arc::new(Mutex::new(Instant::now())),
            semaphore: Arc::new(tokio::sync::Semaphore::new(6)),
        }
    }

    fn emit_progress(&self, detail: Option<String>, persist: bool, emit_interval: Option<Duration>) {
        let done = self.completed.fetch_add(1, Ordering::SeqCst) + 1;
        let status = make_status(
            self.status_key.clone(),
            "fetching_metadata",
            true,
            done,
            self.total,
            self.total,
            None,
            None,
            detail,
        );
        if persist {
            persist_and_emit_sync_status(&self.app, &status);
        } else {
            emit_sync_progress(&self.app, &status);
        }
        if let Some(interval) = emit_interval {
            let should_emit = match self.last_emit.lock() {
                Ok(mut guard) if done % 15 == 0 || guard.elapsed() >= interval => {
                    *guard = Instant::now();
                    true
                }
                Ok(_) => false,
                Err(_) => done % 15 == 0,
            };
            if should_emit {
                emit_library_updated(&self.app);
            }
        }
    }

    fn finalize(&self, job_guard: &mut JobGuard) -> StoreSyncStatus {
        let was_cancelled = is_job_cancelled(self.job_id);
        let fail_count = self.failed_writes.load(Ordering::SeqCst);
        let final_done = if was_cancelled {
            self.completed.load(Ordering::SeqCst)
        } else {
            self.total
        };
        let finished = make_status(
            self.status_key.clone(),
            if was_cancelled { "cancelled" } else { "complete" },
            false,
            final_done,
            self.total,
            self.total,
            (!was_cancelled).then(|| Utc::now().to_rfc3339()),
            None,
            if was_cancelled {
                Some("Metadata update cancelled".to_string())
            } else if fail_count > 0 {
                Some(format!("Completed with {fail_count} failed game write(s)"))
            } else {
                None
            },
        );
        persist_and_emit_sync_status(&self.app, &finished);
        emit_library_updated(&self.app);
        job_guard.emit_target = None;
        finished
    }
}

#[allow(clippy::too_many_arguments)]
fn make_status(
    store: String,
    phase: &str,
    is_running: bool,
    progress_current: i32,
    progress_total: i32,
    game_count: i32,
    last_synced_at: Option<String>,
    error_message: Option<String>,
    detail_message: Option<String>,
) -> StoreSyncStatus {
    StoreSyncStatus {
        store,
        phase: phase.to_string(),
        is_running,
        progress_current,
        progress_total,
        last_synced_at,
        game_count,
        error_message,
        detail_message,
    }
}

fn emit_complete_empty(app: &AppHandle, status_key: String, detail: &str) -> StoreSyncStatus {
    let done = make_status(
        status_key,
        "complete",
        false,
        0,
        0,
        0,
        Some(Utc::now().to_rfc3339()),
        None,
        Some(detail.to_string()),
    );
    persist_and_emit_sync_status(app, &done);
    done
}

fn emit_error_status(app: &AppHandle, status_key: String, err: &str) {
    let failed = make_status(
        status_key,
        "error",
        false,
        0,
        0,
        0,
        None,
        Some(err.to_string()),
        None,
    );
    persist_and_emit_sync_status(app, &failed);
}

fn load_routes_and_generations(
    conn: &rusqlite::Connection,
) -> Result<(HashMap<String, SourceMetadataRoute>, Vec<GenerationRule>), String> {
    let settings = db::get_app_settings(conn)?;
    let routes = if settings.source_metadata_routes.is_empty() {
        default_source_metadata_routes()
    } else {
        settings.source_metadata_routes
    };
    Ok((routes, settings.generations))
}

fn primary_source(game: &Game) -> Option<&GameSource> {
    game.sources
        .as_ref()
        .and_then(|srcs| srcs.iter().find(|s| s.is_default).or_else(|| srcs.first()))
}

fn game_platform_and_is_rom(game: &Game) -> (String, bool) {
    let platform = primary_source(game)
        .map(|s| s.platform_label.clone())
        .unwrap_or_default();
    let is_rom = game
        .sources
        .as_ref()
        .map(|srcs| srcs.iter().any(|s| s.launcher_type == "emulator"))
        .unwrap_or(false);
    (platform, is_rom)
}

fn source_external_id(game: &Game, launcher: &str) -> Option<String> {
    game.sources.as_ref().and_then(|srcs| {
        srcs.iter()
            .find(|s| s.launcher_type == launcher)
            .and_then(|s| s.external_app_id.clone())
            .filter(|s| !s.trim().is_empty())
    })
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
    let steam_app_id = source_external_id(&g, "steam");
    let gog_product_id = source_external_id(&g, "gog");
    let (platform_label, is_rom) = game_platform_and_is_rom(&g);
    let primary_launcher = if force_emulator_launcher && is_rom {
        "emulator".to_string()
    } else {
        primary_source(&g)
            .map(|s| s.launcher_type.clone())
            .unwrap_or_else(|| fallback_launcher.to_string())
    };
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

fn normalize_release_date_or_trim(rd: &str) -> Option<String> {
    metadata::normalize_release_date_iso(rd).or_else(|| {
        let t = rd.trim();
        (!t.is_empty()).then(|| t.to_string())
    })
}

fn assign_opt_str(dst: &mut Option<String>, src: Option<&str>, overwrite: bool) -> bool {
    if !overwrite && !is_blank(dst) {
        return false;
    }
    let Some(trimmed) = src.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    *dst = Some(trimmed.to_string());
    true
}

fn assign_downloaded_path(dst: &mut Option<String>, src: Option<String>, overwrite: bool) -> bool {
    if !overwrite && !is_blank(dst) {
        return false;
    }
    let Some(path) = src.filter(|p| !p.trim().is_empty()) else {
        return false;
    };
    *dst = Some(path);
    true
}

fn apply_generation_if_auto(
    game: &mut Game,
    is_rom: bool,
    platform_label: &str,
    gen_rules: &[GenerationRule],
) {
    if !game.is_generation_manual_override {
        game.generation_id =
            compute_game_generation(is_rom, platform_label, game.release_date.as_deref(), gen_rules);
    }
}

async fn download_one_artwork(
    game_id: &str,
    kind: &str,
    url: Option<&str>,
    auto_poster: bool,
) -> (Option<String>, bool) {
    let Some(url) = url.filter(|u| !u.trim().is_empty()) else {
        return (None, false);
    };
    let res = if auto_poster {
        artwork::import_auto_poster_from_url(url, game_id).await
    } else {
        artwork::import_artwork_from_url(url, kind, game_id).await
    };
    match res {
        Ok(p) => (Some(p.full_path), false),
        Err(_) if kind == "poster" && url.ends_with("library_600x900_2x.jpg") => {
            let fallback_url = url.replace("library_600x900_2x.jpg", "library_600x900.jpg");
            let fb_res = if auto_poster {
                artwork::import_auto_poster_from_url(&fallback_url, game_id).await
            } else {
                artwork::import_artwork_from_url(&fallback_url, "poster", game_id).await
            };
            match fb_res {
                Ok(p) => (Some(p.full_path), false),
                Err(_) => (None, true),
            }
        }
        Err(_) => (None, true),
    }
}

async fn download_metadata_artwork(
    game_id: &str,
    poster_url: Option<&str>,
    hero_url: Option<&str>,
    logo_url: Option<&str>,
) -> (Option<String>, Option<String>, Option<String>) {
    let (poster, hero, logo) = tokio::join!(
        download_one_artwork(game_id, "poster", poster_url, true),
        download_one_artwork(game_id, "hero", hero_url, false),
        download_one_artwork(game_id, "logo", logo_url, false),
    );
    (poster.0, hero.0, logo.0)
}

fn pick_artwork_url<'a>(
    src: &str,
    meta_url: Option<&'a str>,
    candidates: &'a [ArtworkCandidate],
) -> Option<&'a str> {
    if src == "steamgriddb" {
        candidates.first().map(|c| c.url.as_str()).or(meta_url)
    } else {
        meta_url.or_else(|| candidates.first().map(|c| c.url.as_str()))
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_fetched_metadata(
    game: &mut Game,
    meta: &FetchedMetadata,
    poster_path: Option<String>,
    hero_path: Option<String>,
    logo_path: Option<String>,
    overwrite_text: bool,
    overwrite_artwork: bool,
    is_rom: bool,
    platform_label: &str,
    gen_rules: &[GenerationRule],
) {
    assign_opt_str(&mut game.description, meta.description.as_deref(), overwrite_text);
    if overwrite_text || is_blank(&game.release_date) {
        if let Some(rd) = meta.release_date.as_deref().and_then(normalize_release_date_or_trim) {
            game.release_date = Some(rd);
        }
    }
    assign_opt_str(&mut game.developer, meta.developer.as_deref(), overwrite_text);
    assign_opt_str(&mut game.publisher, meta.publisher.as_deref(), overwrite_text);
    if let Some(ref cs) = meta.controller_support {
        let norm = normalize_controller_support(Some(cs));
        if overwrite_text || (game.controller_support != "controller" && norm == "controller") {
            game.controller_support = norm;
        }
    }
    assign_downloaded_path(&mut game.poster_path, poster_path, overwrite_artwork);
    assign_downloaded_path(&mut game.hero_path, hero_path, overwrite_artwork);
    assign_downloaded_path(&mut game.logo_path, logo_path, overwrite_artwork);
    apply_generation_if_auto(game, is_rom, platform_label, gen_rules);
    if meta.source != "none" {
        game.metadata_json = serde_json::to_string(meta).ok();
    }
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

#[allow(clippy::too_many_arguments)]
async fn run_bulk_route_metadata(
    job: &BulkJobState,
    game_ids: Vec<String>,
    routes: &HashMap<String, SourceMetadataRoute>,
    generations: &[GenerationRule],
    skip_if_complete: bool,
    fallback_launcher: &str,
    force_emulator_launcher: bool,
    overwrite_text: bool,
    overwrite_artwork: bool,
    persist_missing: bool,
    context_label: &'static str,
) {
    let mut join_set = tokio::task::JoinSet::new();
    for game_id in game_ids {
        if is_job_cancelled(job.job_id) {
            break;
        }
        let sem = Arc::clone(&job.semaphore);
        let fail_counter = Arc::clone(&job.failed_writes);
        let job_id = job.job_id;
        let app_handle = job.app.clone();
        let status_key = job.status_key.clone();
        let completed = Arc::clone(&job.completed);
        let last_emit = Arc::clone(&job.last_emit);
        let total = job.total;
        let routes_map = routes.clone();
        let gen_rules = generations.to_vec();
        let fallback = fallback_launcher.to_string();

        join_set.spawn(async move {
            let sem_for_state = Arc::clone(&sem);
            let Ok(_permit) = sem.acquire_owned().await else {
                return;
            };
            if is_job_cancelled(job_id) {
                return;
            }
            let state = BulkJobState {
                app: app_handle,
                status_key,
                job_id,
                total,
                completed,
                failed_writes: fail_counter.clone(),
                last_emit,
                semaphore: sem_for_state,
            };
            let load_id = game_id.clone();
            let loaded = tokio::task::spawn_blocking(move || {
                load_game_metadata_target(&load_id, skip_if_complete, &fallback, force_emulator_launcher)
            })
            .await
            .ok()
            .flatten();

            let Some(target) = loaded else {
                state.emit_progress(None, persist_missing, None);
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
                let want_poster = overwrite_artwork || target.missing_poster;
                let want_hero = overwrite_artwork || target.missing_hero;
                let want_logo = overwrite_artwork || target.missing_logo;
                let (poster_path, hero_path, logo_path) = download_metadata_artwork(
                    &game_id,
                    want_poster.then_some(meta.steam_poster_url.as_deref()).flatten(),
                    want_hero.then_some(meta.steam_hero_url.as_deref()).flatten(),
                    want_logo.then_some(meta.steam_logo_url.as_deref()).flatten(),
                )
                .await;

                if is_job_cancelled(job_id) || SYNC_CANCEL.load(Ordering::SeqCst) {
                    return;
                }

                let is_rom = target.is_rom;
                let save_platform = target.platform_label.clone();
                persist_game_metadata_with_guard(&game_id, context_label, &fail_counter, move |conn, g| {
                    apply_fetched_metadata(
                        g,
                        &meta,
                        poster_path,
                        hero_path,
                        logo_path,
                        overwrite_text,
                        overwrite_artwork,
                        is_rom,
                        &save_platform,
                        &gen_rules,
                    );
                    apply_franchise_and_collection(conn, g, meta.franchise_name.as_deref())
                })
                .await;
            }

            state.emit_progress(Some(target.title), true, Some(Duration::from_secs(2)));
        });
    }
    while join_set.join_next().await.is_some() {}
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
    let job = BulkJobState::new(app, store_key.to_string(), job_id, total);
    run_bulk_route_metadata(
        &job,
        new_game_ids.to_vec(),
        routes,
        generations,
        true,
        store_key,
        false,
        false,
        false,
        false,
        "metadata",
    )
    .await;
    Ok(job.failed_writes.load(Ordering::SeqCst))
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

    let (target, route, generations) = {
        let conn = open_default_db()?;
        let game = db::get_game(&conn, &game_id)?.ok_or_else(|| "Game not found".to_string())?;
        let (routes, generations) = load_routes_and_generations(&conn)?;
        let primary_launcher = primary_source(&game)
            .map(|s| s.launcher_type.clone())
            .unwrap_or_else(|| "custom".to_string());
        let route = resolve_route_for_launcher(&routes, &primary_launcher);
        let (platform_label, is_rom) = game_platform_and_is_rom(&game);
        let target = GameMetadataTarget {
            release_year: smart_match::extract_release_year(game.release_date.as_deref())
                .or_else(|| smart_match::extract_paren_year(&game.title)),
            steam_app_id: source_external_id(&game, "steam"),
            gog_product_id: source_external_id(&game, "gog"),
            title: game.title,
            is_rom,
            primary_launcher,
            platform_label,
            missing_poster: true,
            missing_hero: true,
            missing_logo: true,
        };
        (target, route, generations)
    };

    let meta = metadata::fetch_game_metadata_with_route(
        &target.title,
        target.release_year,
        target.steam_app_id.as_deref(),
        target.gog_product_id.as_deref(),
        target.is_rom,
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

    let (fresh_poster, fresh_hero, fresh_logo) = download_metadata_artwork(
        &game_id,
        meta.steam_poster_url.as_deref(),
        meta.steam_hero_url.as_deref(),
        meta.steam_logo_url.as_deref(),
    )
    .await;

    let conn = open_default_db()?;
    let mut updated =
        db::get_game(&conn, &game_id)?.ok_or_else(|| "Game not found".to_string())?;
    let (fresh_platform_label, fresh_is_rom) = game_platform_and_is_rom(&updated);
    apply_fetched_metadata(
        &mut updated,
        &meta,
        fresh_poster,
        fresh_hero,
        fresh_logo,
        true,
        true,
        fresh_is_rom,
        &fresh_platform_label,
        &generations,
    );
    apply_franchise_and_collection(&conn, &mut updated, meta.franchise_name.as_deref())?;
    emit_library_updated(&app);
    Ok(meta)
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
        let (routes, generations) = load_routes_and_generations(&conn)?;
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
        Ok((matching_ids, routes, generations))
    })();

    let (matching_ids, routes, generations) = match prep_res {
        Ok(v) => v,
        Err(err) => {
            emit_error_status(&app, status_key, &err);
            return Err(err);
        }
    };

    let total = matching_ids.len() as i32;
    if total == 0 {
        return Ok(emit_complete_empty(&app, status_key, "No matching games found"));
    }

    let started = make_status(
        status_key.clone(),
        "fetching_metadata",
        true,
        0,
        total,
        total,
        None,
        None,
        None,
    );
    persist_and_emit_sync_status(&app, &started);

    let job = BulkJobState::new(&app, status_key, job_id, total);
    run_bulk_route_metadata(
        &job,
        matching_ids,
        &routes,
        &generations,
        false,
        "custom",
        true,
        true,
        overwrite_artwork,
        true,
        "bulk metadata",
    )
    .await;
    Ok(job.finalize(&mut job_guard))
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
        return Ok(emit_complete_empty(
            &app,
            status_key,
            "No matching games or fields selected",
        ));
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

    if !(want_title
        || want_release_date
        || want_developer
        || want_publisher
        || want_franchise
        || want_controller
        || want_description
        || need_artwork)
    {
        let done = emit_complete_empty(
            &app,
            status_key,
            "No compatible fields selected for the chosen source",
        );
        job_guard.emit_target = None;
        return Ok(done);
    }

    let prep_res = tokio::task::spawn_blocking(|| {
        let conn = open_default_db()?;
        load_routes_and_generations(&conn)
    })
    .await
    .map_err(|e| format!("Failed to join metadata setup task: {e}"))
    .and_then(|r| r);

    let (routes, generations) = match prep_res {
        Ok(v) => v,
        Err(err) => {
            emit_error_status(&app, status_key, &err);
            return Err(err);
        }
    };

    let total = game_ids.len() as i32;
    let started = make_status(
        status_key.clone(),
        "fetching_metadata",
        true,
        0,
        total,
        total,
        None,
        None,
        None,
    );
    persist_and_emit_sync_status(&app, &started);

    let job = BulkJobState::new(&app, status_key, job_id, total);
    let mut join_set = tokio::task::JoinSet::new();

    for game_id in game_ids {
        if is_job_cancelled(job_id) {
            break;
        }
        let sem = Arc::clone(&job.semaphore);
        let done_counter = Arc::clone(&job.completed);
        let fail_counter = Arc::clone(&job.failed_writes);
        let last_emit = Arc::clone(&job.last_emit);
        let app_handle = job.app.clone();
        let store = job.status_key.clone();
        let routes_map = routes.clone();
        let gen_rules = generations.clone();
        let src = source_norm.clone();

        join_set.spawn(async move {
            let sem_for_state = Arc::clone(&sem);
            let Ok(_permit) = sem.acquire_owned().await else {
                return;
            };
            if is_job_cancelled(job_id) {
                return;
            }
            let state = BulkJobState {
                app: app_handle,
                status_key: store,
                job_id,
                total,
                completed: done_counter,
                failed_writes: fail_counter.clone(),
                last_emit,
                semaphore: sem_for_state,
            };

            let load_id = game_id.clone();
            let Some(target) = tokio::task::spawn_blocking(move || {
                load_game_metadata_target(&load_id, false, "custom", true)
            })
            .await
            .ok()
            .flatten()
            else {
                state.emit_progress(None, true, None);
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

                let poster_url = pick_artwork_url(&src, meta.steam_poster_url.as_deref(), &art.posters);
                let hero_url = pick_artwork_url(&src, meta.steam_hero_url.as_deref(), &art.heroes);
                let logo_url = pick_artwork_url(&src, meta.steam_logo_url.as_deref(), &art.logos);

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
                            if let Some(trimmed) = meta
                                .title
                                .as_deref()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                            {
                                if overwrite_existing || game.title.trim().is_empty() {
                                    game.title = trimmed.to_string();
                                    game.sort_title = db::make_sort_title(trimmed);
                                }
                            }
                        }
                        if want_release_date && (overwrite_existing || is_blank(&game.release_date)) {
                            if let Some(normalized) = meta
                                .release_date
                                .as_deref()
                                .and_then(normalize_release_date_or_trim)
                            {
                                game.release_date = Some(normalized);
                                apply_generation_if_auto(game, is_rom, &save_platform, &gen_rules);
                            }
                        }
                        if want_developer {
                            assign_opt_str(&mut game.developer, meta.developer.as_deref(), overwrite_existing);
                        }
                        if want_publisher {
                            assign_opt_str(&mut game.publisher, meta.publisher.as_deref(), overwrite_existing);
                        }
                        if want_description {
                            assign_opt_str(&mut game.description, meta.description.as_deref(), overwrite_existing);
                        }
                        if want_controller {
                            if let Some(ref cs) = meta.controller_support {
                                let norm = normalize_controller_support(Some(cs));
                                if overwrite_existing
                                    || (game.controller_support != "controller" && norm == "controller")
                                {
                                    game.controller_support = norm;
                                }
                            }
                        }
                        if want_poster {
                            assign_downloaded_path(&mut game.poster_path, poster_path, overwrite_existing);
                        }
                        if want_hero {
                            assign_downloaded_path(&mut game.hero_path, hero_path, overwrite_existing);
                        }
                        if want_logo {
                            assign_downloaded_path(&mut game.logo_path, logo_path, overwrite_existing);
                        }
                        if want_franchise
                            && !game.is_franchise_locked
                            && (overwrite_existing || is_blank(&game.franchise))
                        {
                            apply_franchise_and_collection(conn, game, meta.franchise_name.as_deref())
                        } else {
                            db::update_game(conn, game)
                        }
                    },
                )
                .await;
            }

            state.emit_progress(Some(target.title), true, Some(Duration::from_millis(1500)));
        });
    }

    while join_set.join_next().await.is_some() {}
    Ok(job.finalize(&mut job_guard))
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
    let want_franchise = wants("franchise", apply_fields);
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

    let ((poster_path, poster_failed), (hero_path, hero_failed), (logo_path, logo_failed)) =
        if want_poster || want_hero || want_logo {
            tokio::join!(
                download_one_artwork(
                    &game_id,
                    "poster",
                    want_poster.then_some(enriched.cover_url.as_deref()).flatten(),
                    false,
                ),
                download_one_artwork(
                    &game_id,
                    "hero",
                    want_hero.then_some(enriched.hero_url.as_deref()).flatten(),
                    false,
                ),
                download_one_artwork(
                    &game_id,
                    "logo",
                    want_logo.then_some(enriched.logo_url.as_deref()).flatten(),
                    false,
                ),
            )
        } else {
            ((None, false), (None, false), (None, false))
        };

    let conn = open_default_db()?;
    let mut game = db::get_game(&conn, &game_id)?.ok_or_else(|| "Game not found".to_string())?;
    let settings = db::get_app_settings(&conn)?;
    let (platform_label, is_rom) = game_platform_and_is_rom(&game);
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
        if let Some(normalized) = enriched
            .release_date
            .as_deref()
            .and_then(normalize_release_date_or_trim)
        {
            game.release_date = Some(normalized);
            applied_fields.push("release_date".to_string());
        }
        apply_generation_if_auto(&mut game, is_rom, &platform_label, &settings.generations);
    }
    if want_developer && assign_opt_str(&mut game.developer, enriched.developer.as_deref(), true) {
        applied_fields.push("developer".to_string());
    }
    if want_publisher && assign_opt_str(&mut game.publisher, enriched.publisher.as_deref(), true) {
        applied_fields.push("publisher".to_string());
    }
    if want_description && assign_opt_str(&mut game.description, enriched.description.as_deref(), true) {
        applied_fields.push("description".to_string());
    }
    if want_controller {
        if let Some(ref cs) = enriched.controller_support {
            game.controller_support = normalize_controller_support(Some(cs));
            applied_fields.push("controller_support".to_string());
        }
    }
    for (want, name, dst, val, failed) in [
        (want_poster, "poster", &mut game.poster_path, poster_path, poster_failed),
        (want_hero, "hero", &mut game.hero_path, hero_path, hero_failed),
        (want_logo, "logo", &mut game.logo_path, logo_path, logo_failed),
    ] {
        if want {
            if let Some(p) = val {
                *dst = Some(p);
                applied_fields.push(name.to_string());
            } else if failed {
                failed_fields.push(name.to_string());
            }
        }
    }

    if selected_fields.is_some() {
        if want_franchise && !game.is_franchise_locked {
            if assign_opt_str(&mut game.franchise, enriched.franchise_name.as_deref(), true) {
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
pub async fn test_igdb_connection() -> Result<bool, String> {
    metadata::test_igdb_connection().await
}

#[tauri::command]
pub async fn test_steamgriddb_connection() -> Result<bool, String> {
    metadata::test_steamgriddb_connection().await
}
