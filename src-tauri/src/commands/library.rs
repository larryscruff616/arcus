//! Library, games CRUD, series, and blacklist commands.

use super::{
    emit_library_updated, open_default_db, populate_credential_flags, resolve_resource_path,
    schedule_shell_refresh,
};
use crate::{artwork, db};
use crate::models::{
    compute_game_generation, BlacklistGameEntry, BlacklistedItem, BulkUpdateGamesRequest,
    CreateManualGameRequest, Game, GameSource, GameSourcePatch, LibraryPayload, Series,
};
use std::collections::HashMap;
use tauri::AppHandle;

fn build_file_dialog(title: &str, extensions: &[String]) -> rfd::FileDialog {
    let mut dialog = rfd::FileDialog::new().set_title(title);
    let ext_refs: Vec<&str> = extensions.iter().map(|e| e.trim_start_matches('.')).filter(|e| !e.is_empty()).collect();
    if !ext_refs.is_empty() {
        dialog = dialog.add_filter("Supported Files", &ext_refs);
    }
    dialog
}

#[tauri::command]
pub async fn pick_file(title: String, extensions: Vec<String>) -> Result<Option<String>, String> {
    tokio::task::spawn_blocking(move || build_file_dialog(&title, &extensions).pick_file().map(|p| p.to_string_lossy().to_string()))
        .await
        .map_err(|e| format!("Failed to join file dialog task: {e}"))
}

#[tauri::command]
pub async fn pick_files(title: String, extensions: Vec<String>) -> Result<Vec<String>, String> {
    tokio::task::spawn_blocking(move || {
        build_file_dialog(&title, &extensions)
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
    tokio::task::spawn_blocking(move || rfd::FileDialog::new().set_title(&title).pick_folder().map(|p| p.to_string_lossy().to_string()))
        .await
        .map_err(|e| format!("Failed to join folder dialog task: {e}"))
}

#[tauri::command]
pub fn load_library(app: AppHandle) -> Result<LibraryPayload, String> {
    let conn = open_default_db()?;
    let mut payload = db::load_library_payload(&conn)?;
    populate_credential_flags(&mut payload.settings);
    payload.banner_summary = artwork::load_banner_summary(&resolve_resource_path(&app, "resources/banners/manifest.json"));
    Ok(payload)
}

#[tauri::command]
pub fn create_manual_game(request: CreateManualGameRequest) -> Result<Game, String> {
    db::create_manual_game(&open_default_db()?, &request)
}

#[tauri::command]
pub fn update_game(app: AppHandle, game: Game) -> Result<(), String> {
    let conn = open_default_db()?;
    let prev = db::get_game(&conn, &game.id).ok().flatten();
    db::update_game(&conn, &game)?;
    if !game.is_series_manual_override {
        if let Some(f) = game.franchise.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            if let Err(e) = db::assign_game_to_franchise_collection(&conn, &game.id, f) {
                eprintln!("[arcus] Failed to assign franchise collection for {}: {e}", game.id);
            }
        }
    }
    if prev.as_ref().is_none_or(|p| p.title != game.title || p.is_hidden != game.is_hidden) {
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
                    let primary = g.sources.as_ref().and_then(|s| s.iter().find(|x| x.is_default).or_else(|| s.first()));
                    let is_rom = primary.is_some_and(|s| s.launcher_type == "emulator");
                    let platform = primary.map(|s| s.platform_label.as_str()).unwrap_or("");
                    let recomputed = compute_game_generation(is_rom, platform, g.release_date.as_deref(), &settings.generations);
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
                            if let Err(e) = db::assign_game_to_franchise_collection(&conn, gid, trimmed) {
                                eprintln!("[arcus] Failed to assign franchise collection for {gid}: {e}");
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

/// Safe batch removal: deletes multiple DB entries in a single transaction.
#[tauri::command]
pub fn remove_games_batch(app: AppHandle, game_ids: Vec<String>) -> Result<(), String> {
    db::delete_games_batch(&open_default_db()?, &game_ids)?;
    schedule_shell_refresh(app);
    Ok(())
}

#[tauri::command]
pub fn move_games_to_series_batch(game_ids: Vec<String>, series_id: Option<String>, lock_manual_override: Option<bool>) -> Result<(), String> {
    db::move_games_to_series_batch(&open_default_db()?, &game_ids, series_id.as_deref(), lock_manual_override.unwrap_or(true))
}

#[tauri::command]
pub fn reorder_games_in_series(ordered_game_ids: Vec<String>) -> Result<(), String> {
    db::reorder_games_in_series(&open_default_db()?, &ordered_game_ids)
}

#[tauri::command]
pub fn reorder_sub_series(ordered_series_ids: Vec<String>) -> Result<(), String> {
    db::reorder_sub_series(&open_default_db()?, &ordered_series_ids)
}

#[tauri::command]
pub fn set_games_hidden(app: AppHandle, game_ids: Vec<String>, is_hidden: bool) -> Result<(), String> {
    db::set_games_hidden(&open_default_db()?, &game_ids, is_hidden)?;
    schedule_shell_refresh(app);
    Ok(())
}

#[tauri::command]
pub fn set_games_completion_status(game_ids: Vec<String>, status: String) -> Result<(), String> {
    db::set_games_completion_status(&open_default_db()?, &game_ids, &status)
}

#[tauri::command]
pub fn unlink_game_source(source_id: String) -> Result<(), String> {
    db::unlink_game_source(&open_default_db()?, &source_id)
}

#[tauri::command]
pub fn patch_game_source(source_id: String, patch: GameSourcePatch) -> Result<GameSource, String> {
    db::patch_game_source(&open_default_db()?, &source_id, &patch)
}

#[tauri::command]
pub fn merge_games(
    app: AppHandle,
    primary_game_id: String,
    secondary_game_ids: Vec<String>,
    source_labels: Option<HashMap<String, String>>,
) -> Result<(), String> {
    db::merge_games(&open_default_db()?, &primary_game_id, &secondary_game_ids, source_labels.as_ref())?;
    emit_library_updated(&app);
    schedule_shell_refresh(app);
    Ok(())
}

#[tauri::command]
pub fn split_game_source(app: AppHandle, source_id: String) -> Result<String, String> {
    let new_game_id = db::split_game_source(&open_default_db()?, &source_id)?;
    emit_library_updated(&app);
    Ok(new_game_id)
}

#[tauri::command]
pub fn create_series(
    name: String,
    parent_series_id: Option<String>,
    display_mode: Option<String>,
    sort_mode: Option<String>,
) -> Result<Series, String> {
    db::create_series(&open_default_db()?, &name, parent_series_id.as_deref(), display_mode.as_deref(), sort_mode.as_deref(), true)
}

#[tauri::command]
pub fn update_series(series: Series) -> Result<(), String> {
    db::update_series(&open_default_db()?, &series)
}

#[tauri::command]
pub fn unmerge_sub_series(series_id: String) -> Result<(), String> {
    db::unmerge_sub_series(&open_default_db()?, &series_id)
}

#[tauri::command]
pub fn delete_series(series_id: String) -> Result<(), String> {
    db::delete_series(&open_default_db()?, &series_id)
}

#[tauri::command]
pub fn delete_unused_series(app: AppHandle) -> Result<usize, String> {
    let deleted = db::delete_unused_series(&open_default_db()?)?;
    emit_library_updated(&app);
    Ok(deleted)
}

#[tauri::command]
pub fn blacklist_games_batch(app: AppHandle, items: Vec<BlacklistGameEntry>) -> Result<Vec<BlacklistedItem>, String> {
    let created = db::blacklist_games_batch(&open_default_db()?, &items)?;
    schedule_shell_refresh(app);
    Ok(created)
}

#[tauri::command]
pub fn remove_blacklisted_item(id: String) -> Result<(), String> {
    db::remove_blacklisted_item(&open_default_db()?, &id)
}

#[tauri::command]
pub fn clear_blacklist() -> Result<usize, String> {
    db::clear_blacklist(&open_default_db()?)
}
