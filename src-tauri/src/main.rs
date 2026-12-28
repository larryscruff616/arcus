// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(pos) = args.iter().position(|a| a == "--launch-game") {
        if let Some(game_id) = args.get(pos + 1) {
            if let Ok(conn) = arcus_lib::db::open_db(&arcus_lib::db::default_db_path()) {
                if let Ok(sources) = arcus_lib::db::list_sources_for_game(&conn, game_id) {
                    if let Some(source) =
                        sources.iter().find(|s| s.is_default).or(sources.first())
                    {
                        let emulator = source.emulator_id.as_deref().and_then(|eid| {
                            arcus_lib::db::get_emulator(&conn, eid).ok().flatten()
                        });
                        let settings = arcus_lib::db::get_app_settings(&conn).unwrap_or_default();
                        let launch_opts = arcus_lib::launchers::LaunchOptions {
                            gog_launch_via_galaxy: settings.gog_launch_via_galaxy,
                            skip_game_launchers: settings.skip_game_launchers,
                        };
                        if arcus_lib::launchers::launch_source(
                            source,
                            emulator.as_ref(),
                            &launch_opts,
                        )
                        .is_ok()
                        {
                            let _ = arcus_lib::db::record_game_launched(&conn, game_id);
                            let _ = arcus_lib::jump_list::update_jump_list(&conn);
                        }
                    }
                }
            }
            return;
        }
    }

    #[cfg(feature = "gui")]
    arcus_lib::run()
}
