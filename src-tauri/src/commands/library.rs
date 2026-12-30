//! Library, games CRUD, series, categories, and blacklist commands.

use super::{
    emit_library_updated, has_active_source_watcher, open_default_db, populate_credential_flags,
    resolve_resource_path, schedule_shell_refresh,
};
use crate::artwork;
use crate::db;
use crate::models::{
    compute_game_generation, BlacklistGameEntry, BlacklistedItem, BulkUpdateGamesRequest, Category,
    CreateManualGameRequest, Game, GameSource, GameSourcePatch, LibraryPayload, Series,
};
use std::collections::{HashMap, HashSet};
use tauri::AppHandle;

#[tauri::command]
pub fn health_check() -> &'static str {
    "ok"
}

// ---------------------------------------------------------------------------
// Native File & Folder Dialogs (rfd)
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn pick_file(title: String, extensions: Vec<String>) -> Result<Option<String>, String> {
    tokio::task::spawn_blocking(move || {
        let mut dialog = rfd::FileDialog::new().set_title(&title);
        if !extensions.is_empty() {
            let ext_refs: Vec<&str> = extensions
                .iter()
                .map(|e| e.trim_start_matches('.'))
                .filter(|e| !e.is_empty())
                .collect();
            if !ext_refs.is_empty() {
                dialog = dialog.add_filter("Supported Files", &ext_refs);
            }
        }
        dialog.pick_file().map(|p| p.to_string_lossy().to_string())
    })
    .await
    .map_err(|e| format!("Failed to join file dialog task: {e}"))
}

#[tauri::command]
pub async fn pick_files(title: String, extensions: Vec<String>) -> Result<Vec<String>, String> {
    tokio::task::spawn_blocking(move || {
        let mut dialog = rfd::FileDialog::new().set_title(&title);
        if !extensions.is_empty() {
            let ext_refs: Vec<&str> = extensions
                .iter()
                .map(|e| e.trim_start_matches('.'))
                .filter(|e| !e.is_empty())
                .collect();
            if !ext_refs.is_empty() {
                dialog = dialog.add_filter("Supported Files", &ext_refs);
            }
        }
        dialog
            .pick_files()
            .unwrap_or_default()
            .into_iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect()
    })
    .await
    .map_err(|e| format!("Failed to join files dialog task: {e}"))
}

#[tauri::command]
pub async fn pick_folder(title: String) -> Result<Option<String>, String> {
    tokio::task::spawn_blocking(move || {
        rfd::FileDialog::new()
            .set_title(&title)
            .pick_folder()
            .map(|p| p.to_string_lossy().to_string())
    })
    .await
    .map_err(|e| format!("Failed to join folder dialog task: {e}"))
}

// ---------------------------------------------------------------------------
// Library & Search (Single-IPC instant startup load)
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn load_library(app: AppHandle) -> Result<LibraryPayload, String> {
    let conn = open_default_db()?;
    let mut payload = db::load_library_payload(&conn)?;
    populate_credential_flags(&mut payload.settings);

    let manifest_path = resolve_resource_path(&app, "resources/banners/manifest.json");
    payload.banner_summary = artwork::load_banner_summary(&manifest_path);
    Ok(payload)
}

#[tauri::command]
pub fn search_games(query: String) -> Result<Vec<Game>, String> {
    let conn = open_default_db()?;
    db::search_games_fts(&conn, &query)
}

// ---------------------------------------------------------------------------
// Games CRUD, Free Movement & Bulk Edit
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn get_game(game_id: String) -> Result<Option<Game>, String> {
    let conn = open_default_db()?;
    db::get_game(&conn, &game_id)
}

#[tauri::command]
pub fn create_manual_game(request: CreateManualGameRequest) -> Result<Game, String> {
    let conn = open_default_db()?;
    db::create_manual_game(&conn, &request)
}

#[tauri::command]
pub fn update_game(app: AppHandle, game: Game) -> Result<(), String> {
    let conn = open_default_db()?;
    let prev = db::get_game(&conn, &game.id).ok().flatten();
    db::update_game(&conn, &game)?;
    if !game.is_series_manual_override {
        if let Some(f) = game
            .franchise
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if let Err(e) = db::assign_game_to_franchise_collection(&conn, &game.id, f) {
                eprintln!("[arcus] Failed to assign franchise collection for {}: {e}", game.id);
            }
        }
    }
    let shell_changed = prev
        .as_ref()
        .map(|p| p.title != game.title || p.is_hidden != game.is_hidden)
        .unwrap_or(true);
    if shell_changed {
        schedule_shell_refresh(app);
    }
    Ok(())
}

#[tauri::command]
pub fn bulk_update_games(request: BulkUpdateGamesRequest) -> Result<(), String> {
    let conn = open_default_db()?;
    db::bulk_update_games(&conn, &request)?;
    if matches!(request.generation_id, Some(None)) {
        if let Ok(settings) = db::get_app_settings(&conn) {
            for gid in &request.game_ids {
                if let Ok(Some(g)) = db::get_game(&conn, gid) {
                    let primary_src = g.sources.as_ref().and_then(|srcs| {
                        srcs.iter()
                            .find(|s| s.is_default)
                            .or_else(|| srcs.first())
                    });
                    let is_rom = primary_src
                        .map(|s| s.launcher_type == "emulator")
                        .unwrap_or(false);
                    let platform_label = primary_src
                        .map(|s| s.platform_label.as_str())
                        .unwrap_or("");
                    let recomputed = compute_game_generation(
                        is_rom,
                        platform_label,
                        g.release_date.as_deref(),
                        &settings.generations,
                    );
                    if let Err(e) = conn.execute(
                        "UPDATE games SET generation_id = ?2, is_generation_manual_override = 0 WHERE id = ?1",
                        rusqlite::params![gid, recomputed],
                    ) {
                        eprintln!("[arcus] Failed to recompute generation_id for {gid}: {e}");
                    }
                }
            }
        }
    }
    if request.series_id.is_none() {
        if let Some(Some(ref f)) = request.franchise {
            let trimmed = f.trim();
            if !trimmed.is_empty() {
                for gid in &request.game_ids {
                    if let Ok(Some(g)) = db::get_game(&conn, gid) {
                        if !g.is_series_manual_override {
                            if let Err(e) =
                                db::assign_game_to_franchise_collection(&conn, gid, trimmed)
                            {
                                eprintln!(
                                    "[arcus] Failed to assign franchise collection for {gid}: {e}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

/// Safe removal: deletes the DB entry ONLY and never touches files on disk.
#[tauri::command]
pub fn remove_game(app: AppHandle, game_id: String) -> Result<(), String> {
    let conn = open_default_db()?;
    db::delete_game_from_db(&conn, &game_id)?;
    schedule_shell_refresh(app);
    Ok(())
}

/// Safe batch removal: deletes multiple DB entries in a single transaction.
#[tauri::command]
pub fn remove_games_batch(app: AppHandle, game_ids: Vec<String>) -> Result<(), String> {
    let conn = open_default_db()?;
    db::delete_games_batch(&conn, &game_ids)?;
    schedule_shell_refresh(app);
    Ok(())
}

#[tauri::command]
pub fn move_game_to_series(
    game_id: String,
    series_id: Option<String>,
    position: Option<i32>,
    lock_manual_override: Option<bool>,
) -> Result<(), String> {
    let conn = open_default_db()?;
    db::move_game_to_series(
        &conn,
        &game_id,
        series_id.as_deref(),
        position,
        lock_manual_override.unwrap_or(true),
    )
}

#[tauri::command]
pub fn move_games_to_series_batch(
    game_ids: Vec<String>,
    series_id: Option<String>,
    lock_manual_override: Option<bool>,
) -> Result<(), String> {
    let conn = open_default_db()?;
    db::move_games_to_series_batch(
        &conn,
        &game_ids,
        series_id.as_deref(),
        lock_manual_override.unwrap_or(true),
    )
}

#[tauri::command]
pub fn reorder_games_in_series(ordered_game_ids: Vec<String>) -> Result<(), String> {
    let conn = open_default_db()?;
    db::reorder_games_in_series(&conn, &ordered_game_ids)
}

#[tauri::command]
pub fn reorder_sub_series(ordered_series_ids: Vec<String>) -> Result<(), String> {
    let conn = open_default_db()?;
    db::reorder_sub_series(&conn, &ordered_series_ids)
}

#[tauri::command]
pub fn set_games_hidden(
    app: AppHandle,
    game_ids: Vec<String>,
    is_hidden: bool,
) -> Result<(), String> {
    let conn = open_default_db()?;
    db::set_games_hidden(&conn, &game_ids, is_hidden)?;
    schedule_shell_refresh(app);
    Ok(())
}

#[tauri::command]
pub fn set_games_completion_status(game_ids: Vec<String>, status: String) -> Result<(), String> {
    let conn = open_default_db()?;
    db::set_games_completion_status(&conn, &game_ids, &status)
}

// ---------------------------------------------------------------------------
// Game Sources & Launching (No background playtime tracking)
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn set_default_game_source(game_id: String, source_id: String) -> Result<(), String> {
    let conn = open_default_db()?;
    db::set_default_game_source(&conn, &game_id, &source_id)
}

#[tauri::command]
pub fn unlink_game_source(source_id: String) -> Result<(), String> {
    let conn = open_default_db()?;
    db::unlink_game_source(&conn, &source_id)
}

#[tauri::command]
pub fn update_game_source(source: GameSource) -> Result<(), String> {
    let conn = open_default_db()?;
    db::update_game_source(&conn, &source)
}

#[tauri::command]
pub fn patch_game_source(
    source_id: String,
    patch: GameSourcePatch,
) -> Result<GameSource, String> {
    let conn = open_default_db()?;
    db::patch_game_source(&conn, &source_id, &patch)
}

#[tauri::command]
pub fn merge_games(
    app: AppHandle,
    primary_game_id: String,
    secondary_game_ids: Vec<String>,
    source_labels: Option<HashMap<String, String>>,
) -> Result<(), String> {
    let conn = open_default_db()?;
    db::merge_games(
        &conn,
        &primary_game_id,
        &secondary_game_ids,
        source_labels.as_ref(),
    )?;
    emit_library_updated(&app);
    schedule_shell_refresh(app);
    Ok(())
}

#[tauri::command]
pub fn split_game_source(app: AppHandle, source_id: String) -> Result<String, String> {
    let conn = open_default_db()?;
    let new_game_id = db::split_game_source(&conn, &source_id)?;
    emit_library_updated(&app);
    Ok(new_game_id)
}

// ---------------------------------------------------------------------------
// Series & Sub-Series CRUD
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn create_series(
    name: String,
    parent_series_id: Option<String>,
    display_mode: Option<String>,
    sort_mode: Option<String>,
) -> Result<Series, String> {
    let conn = open_default_db()?;
    db::create_series(
        &conn,
        &name,
        parent_series_id.as_deref(),
        display_mode.as_deref(),
        sort_mode.as_deref(),
        true,
    )
}

#[tauri::command]
pub fn update_series(series: Series) -> Result<(), String> {
    let conn = open_default_db()?;
    db::update_series(&conn, &series)
}

#[tauri::command]
pub fn unmerge_sub_series(series_id: String) -> Result<(), String> {
    let conn = open_default_db()?;
    db::unmerge_sub_series(&conn, &series_id)
}

#[tauri::command]
pub fn delete_series(series_id: String) -> Result<(), String> {
    let conn = open_default_db()?;
    db::delete_series(&conn, &series_id)
}

#[tauri::command]
pub fn delete_unused_series(app: AppHandle) -> Result<usize, String> {
    let conn = open_default_db()?;
    let deleted = db::delete_unused_series(&conn)?;
    emit_library_updated(&app);
    Ok(deleted)
}

// ---------------------------------------------------------------------------
// Categories CRUD
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn list_categories() -> Result<Vec<Category>, String> {
    let conn = open_default_db()?;
    db::list_categories(&conn)
}

#[tauri::command]
pub fn create_category(
    name: String,
    is_smart_filter: bool,
    filter_rules_json: Option<String>,
    pin_to_home: bool,
) -> Result<Category, String> {
    let conn = open_default_db()?;
    db::create_category(
        &conn,
        &name,
        is_smart_filter,
        filter_rules_json.as_deref(),
        pin_to_home,
    )
}

#[tauri::command]
pub fn update_category(category: Category) -> Result<(), String> {
    let conn = open_default_db()?;
    db::update_category(&conn, &category)
}

#[tauri::command]
pub fn delete_category(category_id: String) -> Result<(), String> {
    let conn = open_default_db()?;
    db::delete_category(&conn, &category_id)
}

#[tauri::command]
pub fn add_games_to_category(category_id: String, game_ids: Vec<String>) -> Result<(), String> {
    let conn = open_default_db()?;
    db::add_games_to_category(&conn, &category_id, &game_ids)
}

#[tauri::command]
pub fn remove_game_from_category(category_id: String, game_id: String) -> Result<(), String> {
    let conn = open_default_db()?;
    db::remove_game_from_category(&conn, &category_id, &game_id)
}

#[tauri::command]
pub fn set_game_categories(game_id: String, category_ids: Vec<String>) -> Result<(), String> {
    let conn = open_default_db()?;
    db::set_game_categories(&conn, &game_id, &category_ids)
}


// ---------------------------------------------------------------------------
// Blacklist (NEVER deletes files on disk!)
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn list_blacklisted_items() -> Result<Vec<BlacklistedItem>, String> {
    let conn = open_default_db()?;
    db::list_blacklisted_items(&conn)
}

#[tauri::command]
pub fn blacklist_game(
    app: AppHandle,
    game_id: String,
    source_type: String,
    identifier: String,
    title: String,
) -> Result<BlacklistedItem, String> {
    let conn = open_default_db()?;
    let entry = BlacklistGameEntry {
        game_id,
        source_type,
        identifier,
        title,
    };
    let mut created = db::blacklist_games_batch(&conn, &[entry])?;
    let item = created
        .pop()
        .ok_or_else(|| "Failed to create blacklist entry".to_string())?;
    schedule_shell_refresh(app);
    Ok(item)
}

#[tauri::command]
pub fn blacklist_games_batch(
    app: AppHandle,
    items: Vec<BlacklistGameEntry>,
) -> Result<Vec<BlacklistedItem>, String> {
    let conn = open_default_db()?;
    let created = db::blacklist_games_batch(&conn, &items)?;
    schedule_shell_refresh(app);
    Ok(created)
}

#[tauri::command]
pub fn remove_blacklisted_item(id: String) -> Result<(), String> {
    let conn = open_default_db()?;
    db::remove_blacklisted_item(&conn, &id)
}

#[tauri::command]
pub fn clear_blacklist() -> Result<usize, String> {
    let conn = open_default_db()?;
    db::clear_blacklist(&conn)
}

