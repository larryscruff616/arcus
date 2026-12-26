// Arcus Core Library

pub mod models;
pub mod db;
pub mod smart_match;
pub mod artwork;
pub mod credentials;
pub mod metadata;
pub mod process_tracker;
pub mod launchers;
#[cfg(feature = "gui")]
pub mod commands;

#[cfg(feature = "gui")]
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Ensure local SQLite schema is initialized quickly without blocking on any network/store scans
    let _ = db::open_db(&db::default_db_path());

    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            commands::health_check,
            commands::load_library,
            commands::search_games,
            commands::get_game,
            commands::create_manual_game,
            commands::update_game,
            commands::remove_game,
            commands::move_game_to_series,
            commands::reorder_games_in_series,
            commands::set_games_hidden,
            commands::set_games_completion_status,
            commands::list_play_sessions,
            commands::set_default_game_source,
            commands::unlink_game_source,
            commands::update_game_source,
            commands::launch_game,
            commands::install_game,
            commands::open_install_folder,
            commands::create_series,
            commands::update_series,
            commands::unmerge_sub_series,
            commands::delete_series,
            commands::list_categories,
            commands::create_category,
            commands::update_category,
            commands::delete_category,
            commands::add_games_to_category,
            commands::remove_game_from_category,
            commands::list_emulators,
            commands::save_emulator,
            commands::delete_emulator,
            commands::detect_emulators,
            commands::scan_emulator_roms,
            commands::check_emulator_update,
            commands::get_sync_status,
            commands::sync_store,
            commands::sync_all_stores,
            commands::run_smart_match,
            commands::import_artwork_local,
            commands::import_artwork_url,
            commands::generate_series_collage,
            commands::generate_category_collage,
            commands::fetch_artwork_candidates,
            commands::load_banner_manifest,
            commands::check_banner_updates,
            commands::upload_custom_banner,
            commands::refetch_game_metadata,
            commands::save_credential,
            commands::delete_credential,
            commands::has_credential,
            commands::test_igdb_connection,
            commands::test_steamgriddb_connection,
            commands::list_blacklisted_items,
            commands::blacklist_game,
            commands::remove_blacklisted_item,
            commands::get_app_settings,
            commands::save_app_settings,
            commands::backup_library,
            commands::restore_library,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Arcus");
}
