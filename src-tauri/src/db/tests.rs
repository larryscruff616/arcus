use super::*;
use crate::models::*;
use rusqlite::params;
use uuid::Uuid;

#[test]
fn schema_fts_and_crud_roundtrip() {
    let conn = open_in_memory().unwrap();

    let series = create_series(&conn, "Final Fantasy", None, None, None, false).unwrap();
    let sub = create_series(
        &conn,
        "Spin-offs & Subtitled Titles",
        Some(&series.id),
        None,
        None,
        false,
    )
    .unwrap();

    let g1 = create_manual_game(
        &conn,
        &CreateManualGameRequest {
            title: "Final Fantasy VII".into(),
            executable_path: "/games/ff7.exe".into(),
            launch_args: None,
            working_dir: None,
            platform_label: Some("PC".into()),
            series_id: Some(series.id.clone()),
            launcher_type: None,
            external_app_id: None,
        },
    )
    .unwrap();

    // FTS5 search
    let hits = search_games_fts(&conn, "Fantasy").unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, g1.id);

    // Unmerge sub-series promotes to top-level
    unmerge_sub_series(&conn, &sub.id).unwrap();
    let all_series = list_series(&conn).unwrap();
    let promoted = all_series.iter().find(|s| s.id == sub.id).unwrap();
    assert!(promoted.parent_series_id.is_none());
    assert!(promoted.is_manual_override);

    // Manual override blocks automatic franchise collection assignment
    move_game_to_series(&conn, &g1.id, Some(&sub.id), Some(0), true).unwrap();
    let assigned = assign_game_to_franchise_collection(&conn, &g1.id, "Wrong Series").unwrap();
    assert!(assigned.is_none());
    let refreshed = get_game(&conn, &g1.id).unwrap().unwrap();
    assert_eq!(refreshed.series_id.as_deref(), Some(sub.id.as_str()));

    // Blacklist prevents future upsert
    add_blacklisted_item(&conn, "steam", "12345", "Blocked Game").unwrap();
    let blocked = DiscoveredGame {
        title: "Blocked Game".into(),
        launcher_type: "steam".into(),
        external_app_id: Some("12345".into()),
        edition_label: None,
        platform_label: "PC".into(),
        emulator_id: None,
        emulator_profile_id: None,
        multi_disc_group_key: None,
        rom_path: None,
        install_dir: None,
        executable_path: None,
        launch_uri: Some("steam://rungameid/12345".into()),
        install_uri: None,
        launch_args: None,
        is_installed: false,
        install_size_bytes: None,
        release_date: None,
        controller_support: Some("full".into()),
    };
    assert_eq!(upsert_discovered_game(&conn, &blocked).unwrap(), None);
}

#[test]
fn bulk_update_and_controller_normalization_and_standalone_json() {
    let conn = open_in_memory().unwrap();
    let series = create_series(&conn, "Test Series", None, None, None, true).unwrap();
    let cat1 = create_category(&conn, "Favorites", false, None, false).unwrap();
    let cat2 = create_category(&conn, "Co-op", false, None, false).unwrap();

    let g1 = create_manual_game(
        &conn,
        &CreateManualGameRequest {
            title: "Game One".into(),
            executable_path: "/g1.exe".into(),
            launch_args: None,
            working_dir: None,
            platform_label: Some("PC".into()),
            series_id: Some(series.id.clone()),
            launcher_type: None,
            external_app_id: None,
        },
    )
    .unwrap();
    let mut g1_edit = g1.clone();
    g1_edit.poster_path = Some("/poster1.webp".into());
    update_game(&conn, &g1_edit).unwrap();

    let g2 = create_manual_game(
        &conn,
        &CreateManualGameRequest {
            title: "Game Two".into(),
            executable_path: "/g2.exe".into(),
            launch_args: None,
            working_dir: None,
            platform_label: Some("PC".into()),
            series_id: Some(series.id.clone()),
            launcher_type: None,
            external_app_id: None,
        },
    )
    .unwrap();

    // Parse JSON with explicit `series_id: null` -> Some(None) -> move to Standalone
    let req_json = serde_json::json!({
        "game_ids": [g1.id, g2.id],
        "series_id": null,
        "developer": "Studio X",
        "publisher": "Pub Y",
        "controller_support": "partial",
        "completion_status": "completed",
        "category_ids_set": [cat1.id],
        "category_ids_add": [cat2.id],
    });
    let req: BulkUpdateGamesRequest = serde_json::from_value(req_json).unwrap();
    assert_eq!(req.series_id, Some(None));
    bulk_update_games(&conn, &req).unwrap();

    let updated1 = get_game(&conn, &g1.id).unwrap().unwrap();
    assert_eq!(updated1.title, "Game One"); // title never touched
    assert_eq!(updated1.poster_path.as_deref(), Some("/poster1.webp")); // artwork never touched
    assert!(updated1.series_id.is_none()); // moved to Standalone
    assert!(updated1.is_series_manual_override);
    assert_eq!(updated1.developer.as_deref(), Some("Studio X"));
    assert_eq!(updated1.publisher.as_deref(), Some("Pub Y"));
    assert_eq!(updated1.controller_support, "controller"); // partial -> controller
    assert_eq!(updated1.completion_status, "completed");

    let cats = list_all_category_items(&conn).unwrap();
    let g1_cats: Vec<_> = cats.iter().filter(|c| c.game_id == g1.id).collect();
    assert_eq!(g1_cats.len(), 2);

    // Omitted series_id leaves series_id untouched
    let req2: BulkUpdateGamesRequest = serde_json::from_value(serde_json::json!({
        "game_ids": [g2.id],
        "controller_support": "unknown_value"
    }))
    .unwrap();
    assert_eq!(req2.series_id, None);
    bulk_update_games(&conn, &req2).unwrap();
    let updated2 = get_game(&conn, &g2.id).unwrap().unwrap();
    assert_eq!(updated2.controller_support, "km_only");
}

#[test]
fn opens_v010_db_with_legacy_columns_and_normalizes() {
    let conn = Connection::open_in_memory().unwrap();
    configure_connection(&conn).unwrap();
    conn.execute_batch(
        "CREATE TABLE games (
            id TEXT PRIMARY KEY,
            series_id TEXT NULL,
            series_position INTEGER NOT NULL DEFAULT 0,
            title TEXT NOT NULL,
            sort_title TEXT NOT NULL,
            description TEXT NULL,
            release_date TEXT NULL,
            developer TEXT NULL,
            publisher TEXT NULL,
            controller_support TEXT NOT NULL DEFAULT 'full',
            completion_status TEXT NOT NULL DEFAULT 'unplayed',
            is_favorite INTEGER NOT NULL DEFAULT 0,
            is_hidden INTEGER NOT NULL DEFAULT 0,
            total_playtime_sec INTEGER NOT NULL DEFAULT 0,
            last_played_at TEXT NULL,
            poster_path TEXT NULL,
            hero_path TEXT NULL,
            logo_path TEXT NULL,
            metadata_json TEXT NULL,
            added_at TEXT NOT NULL,
            is_series_manual_override INTEGER NOT NULL DEFAULT 0
        );
        INSERT INTO games (id, title, sort_title, controller_support, total_playtime_sec, added_at)
        VALUES ('legacy1', 'Legacy Game', 'Legacy Game', 'partial', 9999, '2026-01-01T00:00:00Z');",
    )
    .unwrap();
    init_schema(&conn).unwrap();

    let g = get_game(&conn, "legacy1").unwrap().unwrap();
    assert_eq!(g.title, "Legacy Game");
    assert_eq!(g.controller_support, "controller");
}

#[test]
fn reconciles_uninstalled_store_games() {
    let conn = open_in_memory().unwrap();
    let d1 = DiscoveredGame {
        title: "Installed Game".into(),
        launcher_type: "steam".into(),
        external_app_id: Some("100".into()),
        edition_label: None,
        platform_label: "PC".into(),
        emulator_id: None,
        emulator_profile_id: None,
        multi_disc_group_key: None,
        rom_path: None,
        install_dir: Some("C:/Games/100".into()),
        executable_path: None,
        launch_uri: Some("steam://rungameid/100".into()),
        install_uri: None,
        launch_args: None,
        is_installed: true,
        install_size_bytes: None,
        release_date: None,
        controller_support: Some("full".into()),
    };
    let d2 = DiscoveredGame {
        title: "Uninstalled Later".into(),
        external_app_id: Some("200".into()),
        ..d1.clone()
    };
    upsert_discovered_game(&conn, &d1).unwrap();
    upsert_discovered_game(&conn, &d2).unwrap();

    let unmarked = reconcile_store_installed_state(&conn, "steam", &["100".to_string()]).unwrap();
    assert_eq!(unmarked, 1);

    let all = list_all_sources(&conn).unwrap();
    let s100 = all.iter().find(|s| s.external_app_id.as_deref() == Some("100")).unwrap();
    let s200 = all.iter().find(|s| s.external_app_id.as_deref() == Some("200")).unwrap();
    assert!(s100.is_installed);
    assert!(!s200.is_installed);
}

#[test]
fn resets_polluted_v010_store_state() {
    for s in ["steam", "epic", "gog", "ea", "xbox", "ubisoft"] {
        crate::credentials::clear_store_credentials(s);
    }

    let conn = Connection::open_in_memory().unwrap();
    configure_connection(&conn).unwrap();
    conn.execute_batch(
        "CREATE TABLE app_settings (key TEXT PRIMARY KEY, value_json TEXT NOT NULL);
         CREATE TABLE sync_state (store TEXT PRIMARY KEY, status_json TEXT NOT NULL);
         CREATE TABLE game_sources (
            id TEXT PRIMARY KEY,
            game_id TEXT NOT NULL,
            launcher_type TEXT NOT NULL,
            external_app_id TEXT NULL,
            rom_path TEXT NULL
         );",
    )
    .unwrap();

    let polluted = serde_json::json!({
        "stores": {
            "steam": { "enabled": true, "connected": true, "last_synced_at": "2026-01-01T00:00:00Z", "last_game_count": 412 },
            "gog": { "enabled": true, "connected": true, "last_synced_at": "2026-01-01T00:00:00Z", "last_game_count": 88 },
            "epic": { "enabled": false, "connected": true, "last_synced_at": "2026-01-01T00:00:00Z", "last_game_count": 55 }
        }
    });
    conn.execute(
        "INSERT INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
        params![polluted.to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO sync_state (store, status_json) VALUES ('steam', '{}')",
        [],
    )
    .unwrap();

    init_schema(&conn).unwrap();

    let settings = get_app_settings(&conn).unwrap();
    for s in ["steam", "epic", "gog", "ea", "xbox", "ubisoft"] {
        let cfg = settings.stores.get(s).expect("store entry present");
        assert!(!cfg.connected, "{s} should be disconnected");
        assert_eq!(cfg.last_game_count, 0, "{s} should have 0 games");
        assert!(cfg.last_synced_at.is_none(), "{s} should have no last_synced_at");
        assert!(!cfg.enabled, "{s} should be disabled with 0 games and no creds");
    }
    let sync_count: i32 = conn
        .query_row("SELECT COUNT(*) FROM sync_state", [], |r| r.get(0))
        .unwrap();
    assert_eq!(sync_count, 0);
}

#[test]
fn v040_batch_upsert_dedup_and_blacklist_and_generations() {
    let conn = open_in_memory().unwrap();
    let rules = crate::models::default_generations();
    add_blacklisted_item(&conn, "gog", "blocked-gog-1", "Blocked GOG").unwrap();

    let items = vec![
        DiscoveredGame {
            title: "Fallout: New Vegas".into(),
            launcher_type: "steam".into(),
            external_app_id: Some("22380".into()),
            edition_label: None,
            platform_label: "PC".into(),
            emulator_id: None,
        emulator_profile_id: None,
        multi_disc_group_key: None,
            rom_path: None,
            install_dir: None,
            executable_path: None,
            launch_uri: Some("steam://rungameid/22380".into()),
            install_uri: None,
            launch_args: None,
            is_installed: true,
            install_size_bytes: None,
            release_date: Some("2010-10-19".into()),
            controller_support: Some("full".into()),
        },
        // Same game from GOG must remain a separate standalone game (no cross-store merge)
        DiscoveredGame {
            title: "Fallout: New Vegas".into(),
            launcher_type: "gog".into(),
            external_app_id: Some("1454587428".into()),
            edition_label: Some("Ultimate Edition".into()),
            platform_label: "PC".into(),
            emulator_id: None,
        emulator_profile_id: None,
        multi_disc_group_key: None,
            rom_path: None,
            install_dir: None,
            executable_path: None,
            launch_uri: Some("goggalaxy://openGameView/1454587428".into()),
            install_uri: None,
            launch_args: None,
            is_installed: false,
            install_size_bytes: None,
            release_date: None,
            controller_support: None,
        },
        // Blacklisted item must be skipped
        DiscoveredGame {
            title: "Blocked GOG".into(),
            launcher_type: "gog".into(),
            external_app_id: Some("blocked-gog-1".into()),
            edition_label: None,
            platform_label: "PC".into(),
            emulator_id: None,
        emulator_profile_id: None,
        multi_disc_group_key: None,
            rom_path: None,
            install_dir: None,
            executable_path: None,
            launch_uri: None,
            install_uri: None,
            launch_args: None,
            is_installed: false,
            install_size_bytes: None,
            release_date: None,
            controller_support: None,
        },
    ];

    let (upserted, created) = upsert_discovered_games_batch(&conn, &items, &rules).unwrap();
    assert_eq!(upserted, 2);
    assert_eq!(created.len(), 2);
    assert_ne!(created[0], created[1]);

    let games = list_games(&conn, true).unwrap();
    assert_eq!(games.len(), 2);

    let steam_game = get_game(&conn, &created[0]).unwrap().unwrap();
    assert_eq!(steam_game.generation_id.as_deref(), Some("gen-7")); // 2010-10-19 -> Gen 7
    assert_eq!(list_sources_for_game(&conn, &steam_game.id).unwrap().len(), 1);

    let gog_game = get_game(&conn, &created[1]).unwrap().unwrap();
    assert_eq!(list_sources_for_game(&conn, &gog_game.id).unwrap().len(), 1);

    // Clear blacklist
    assert_eq!(clear_blacklist(&conn).unwrap(), 1);
    assert!(!is_blacklisted(&conn, "gog", "blocked-gog-1").unwrap());
}

#[test]
fn v040_reset_stale_sync_states_and_recently_played_and_recompute() {
    let conn = open_in_memory().unwrap();
    let rules = crate::models::default_generations();

    save_store_sync_status(
        &conn,
        &StoreSyncStatus {
            store: "gog".into(),
            phase: "fetching_metadata".into(),
            is_running: true,
            progress_current: 5,
            progress_total: 10,
            last_synced_at: None,
            game_count: 10,
            error_message: None,
            detail_message: Some("Working...".into()),
        },
    )
    .unwrap();
    save_store_sync_status(
        &conn,
        &StoreSyncStatus {
            store: "steam".into(),
            phase: "complete".into(),
            is_running: false,
            progress_current: 20,
            progress_total: 20,
            last_synced_at: Some("2026-12-01T00:00:00Z".into()),
            game_count: 20,
            error_message: None,
            detail_message: None,
        },
    )
    .unwrap();

    assert_eq!(reset_stale_sync_states(&conn).unwrap(), 1);
    let status = get_sync_status(&conn).unwrap();
    assert!(!status.is_syncing);
    assert_eq!(status.stores["gog"].phase, "idle");
    assert!(!status.stores["gog"].is_running);
    assert_eq!(status.stores["steam"].phase, "complete");

    let g1 = create_manual_game(
        &conn,
        &CreateManualGameRequest {
            title: "Recent Game 1".into(),
            executable_path: "/r1.exe".into(),
            launch_args: None,
            working_dir: None,
            platform_label: Some("PC".into()),
            series_id: None,
            launcher_type: None,
            external_app_id: None,
        },
    )
    .unwrap();
    let mut g1_edit = g1.clone();
    g1_edit.release_date = Some("2020-11-10".into());
    update_game(&conn, &g1_edit).unwrap();

    let g2 = create_manual_game(
        &conn,
        &CreateManualGameRequest {
            title: "Locked Game 2".into(),
            executable_path: "/r2.exe".into(),
            launch_args: None,
            working_dir: None,
            platform_label: Some("PC".into()),
            series_id: None,
            launcher_type: None,
            external_app_id: None,
        },
    )
    .unwrap();
    let mut g2_edit = g2.clone();
    g2_edit.release_date = Some("2020-11-10".into());
    g2_edit.generation_id = Some("gen-4".into());
    g2_edit.is_generation_manual_override = true;
    update_game(&conn, &g2_edit).unwrap();

    assert_eq!(recompute_all_generations(&conn, &rules).unwrap(), 1);
    assert_eq!(get_game(&conn, &g1.id).unwrap().unwrap().generation_id.as_deref(), Some("gen-9"));
    assert_eq!(get_game(&conn, &g2.id).unwrap().unwrap().generation_id.as_deref(), Some("gen-4"));

    record_game_launched(&conn, &g1.id).unwrap();
    // Verify update_game with stale None last_played_at preserves recorded timestamp
    let mut stale = get_game(&conn, &g1.id).unwrap().unwrap();
    assert!(stale.last_played_at.is_some());
    stale.last_played_at = None;
    stale.developer = Some("Dev".into());
    update_game(&conn, &stale).unwrap();
    assert!(get_game(&conn, &g1.id).unwrap().unwrap().last_played_at.is_some());

    let recent = list_recently_played_games(&conn, 5).unwrap();
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].id, g1.id);
}

#[test]
fn v040_cleanup_removes_xbox360_backward_compat_once() {
    let conn = Connection::open_in_memory().unwrap();
    configure_connection(&conn).unwrap();
    conn.execute_batch(
        "CREATE TABLE app_settings (key TEXT PRIMARY KEY, value_json TEXT NOT NULL);
         CREATE TABLE games (
            id TEXT PRIMARY KEY,
            series_id TEXT NULL,
            series_position INTEGER NOT NULL DEFAULT 0,
            title TEXT NOT NULL,
            sort_title TEXT NOT NULL,
            description TEXT NULL,
            release_date TEXT NULL,
            developer TEXT NULL,
            publisher TEXT NULL,
            controller_support TEXT NOT NULL DEFAULT 'km_only',
            completion_status TEXT NOT NULL DEFAULT 'unplayed',
            is_favorite INTEGER NOT NULL DEFAULT 0,
            is_hidden INTEGER NOT NULL DEFAULT 0,
            poster_path TEXT NULL,
            hero_path TEXT NULL,
            logo_path TEXT NULL,
            metadata_json TEXT NULL,
            added_at TEXT NOT NULL,
            is_series_manual_override INTEGER NOT NULL DEFAULT 0
         );
         CREATE TABLE game_sources (
            id TEXT PRIMARY KEY,
            game_id TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE,
            launcher_type TEXT NOT NULL,
            external_app_id TEXT NULL,
            rom_path TEXT NULL
         );
         INSERT INTO games (id, title, sort_title, added_at) VALUES
            ('bad1', 'Xbox360BackwardCompat_Foo', 'Xbox360BackwardCompat_Foo', '2026-01-01T00:00:00Z'),
            ('bad2', 'Some Hidden Package', 'Some Hidden Package', '2026-01-01T00:00:00Z'),
            ('good1', 'Halo Infinite', 'Halo Infinite', '2026-01-01T00:00:00Z');
         INSERT INTO game_sources (id, game_id, launcher_type, external_app_id) VALUES
            ('s1', 'bad2', 'xbox', 'Microsoft.Xbox360BackwardCompat.123'),
            ('s2', 'good1', 'xbox', 'Microsoft.254428597CFE2');",
    )
    .unwrap();

    init_schema(&conn).unwrap();
    // Idempotent second call
    init_schema(&conn).unwrap();

    let games = list_games(&conn, true).unwrap();
    assert_eq!(games.len(), 1);
    assert_eq!(games[0].id, "good1");
}

#[test]
fn batch_delete_move_and_blacklist_transactions() {
    let conn = open_in_memory().unwrap();
    let series = create_series(&conn, "Halo", None, None, None, false).unwrap();

    let make_req = |title: &str| CreateManualGameRequest {
        title: title.to_string(),
        executable_path: "C:/Games/game.exe".to_string(),
        launch_args: None,
        working_dir: None,
        platform_label: Some("PC".to_string()),
        series_id: None,
        launcher_type: None,
        external_app_id: None,
    };
    let g1 = create_manual_game(&conn, &make_req("Halo CE")).unwrap();
    let g2 = create_manual_game(&conn, &make_req("Halo 2")).unwrap();
    let g3 = create_manual_game(&conn, &make_req("Halo 3")).unwrap();

    move_games_to_series_batch(&conn, &[g1.id.clone(), g2.id.clone()], Some(&series.id), true)
        .unwrap();
    let g1_after = get_game(&conn, &g1.id).unwrap().unwrap();
    let g2_after = get_game(&conn, &g2.id).unwrap().unwrap();
    assert_eq!(g1_after.series_id.as_deref(), Some(series.id.as_str()));
    assert_eq!(g2_after.series_id.as_deref(), Some(series.id.as_str()));
    assert!(g1_after.is_series_manual_override);
    assert_eq!(g1_after.series_position, 0);
    assert_eq!(g2_after.series_position, 1);

    let bl = blacklist_games_batch(
        &conn,
        &[crate::models::BlacklistGameEntry {
            game_id: g1.id.clone(),
            source_type: "steam".to_string(),
            identifier: "976730".to_string(),
            title: "Halo CE".to_string(),
        }],
    )
    .unwrap();
    assert_eq!(bl.len(), 1);
    assert!(is_blacklisted(&conn, "steam", "976730").unwrap());
    assert!(get_game(&conn, &g1.id).unwrap().is_none());

    delete_games_batch(&conn, &[g2.id.clone(), g3.id.clone()]).unwrap();
    assert!(list_games(&conn, true).unwrap().is_empty());
}

#[test]
fn v050_migration_renames_generations_and_flattens_auto_subgroups_once() {
    let conn = open_in_memory().unwrap();
    // Reset migration guard to simulate upgrading from v0.4.0
    conn.execute(
        "DELETE FROM app_settings WHERE key = 'migrated_v0_5_updates'",
        [],
    )
    .unwrap();

    let legacy_settings = serde_json::json!({
        "generations": [
            { "id": "gen-1", "name": "Gen 1", "sort_order": 0, "platforms": [], "year_start": 1972, "year_end": 1982 },
            { "id": "gen-5", "name": "Gen 5", "sort_order": 4, "platforms": [], "year_start": 1993, "year_end": 1999 },
            { "id": "gen-custom", "name": "Gen 1", "sort_order": 9, "platforms": [], "year_start": 2000, "year_end": 2005 }
        ]
    });
    conn.execute(
        "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
        params![legacy_settings.to_string()],
    )
    .unwrap();

    let parent = create_series(&conn, "Final Fantasy", None, None, None, false).unwrap();
    conn.execute(
        "INSERT INTO series (id, parent_series_id, name, sort_title, is_manual_override) VALUES
            ('sub-auto', ?1, 'Spin-offs & Subtitled Titles', 'Spin-offs & Subtitled Titles', 0),
            ('sub-manual', ?1, 'Spin-offs & Subtitled Titles', 'Spin-offs & Subtitled Titles', 1),
            ('sub-renamed', ?1, 'My Tactics Shelf', 'My Tactics Shelf', 0)",
        params![parent.id],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO games (id, series_id, title, sort_title, added_at) VALUES
            ('g-auto', 'sub-auto', 'Final Fantasy Tactics', 'Final Fantasy Tactics', '2026-01-01T00:00:00Z'),
            ('g-manual', 'sub-manual', 'Final Fantasy X-2', 'Final Fantasy X-2', '2026-01-01T00:00:00Z'),
            ('g-renamed', 'sub-renamed', 'Final Fantasy Tactics Advance', 'Final Fantasy Tactics Advance', '2026-01-01T00:00:00Z')",
        [],
    )
    .unwrap();

    migrate_v0_5_updates(&conn).unwrap();
    // Idempotent second call
    migrate_v0_5_updates(&conn).unwrap();

    // Check generation names renamed only for gen-1..=gen-9
    let raw: String = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'app_settings'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let val: serde_json::Value = serde_json::from_str(&raw).unwrap();
    let gens = val["generations"].as_array().unwrap();
    assert_eq!(gens[0]["name"], "Generation 1");
    assert_eq!(gens[1]["name"], "Generation 5");
    assert_eq!(gens[2]["name"], "Gen 1");

    // Auto sub-group flattened & deleted; manual and renamed preserved
    let series_list = list_series(&conn).unwrap();
    assert!(!series_list.iter().any(|s| s.id == "sub-auto"));
    assert!(series_list.iter().any(|s| s.id == "sub-manual"));
    assert!(series_list.iter().any(|s| s.id == "sub-renamed"));

    assert_eq!(
        get_game(&conn, "g-auto").unwrap().unwrap().series_id.as_deref(),
        Some(parent.id.as_str())
    );
    assert_eq!(
        get_game(&conn, "g-manual").unwrap().unwrap().series_id.as_deref(),
        Some("sub-manual")
    );
    assert_eq!(
        get_game(&conn, "g-renamed").unwrap().unwrap().series_id.as_deref(),
        Some("sub-renamed")
    );
}

#[test]
fn list_series_sorts_alphabetically_case_insensitive() {
    let conn = open_in_memory().unwrap();
    create_series(&conn, "Zelda", None, None, None, false).unwrap();
    create_series(&conn, "alan Wake", None, None, None, false).unwrap();
    create_series(&conn, "BioShock", None, None, None, false).unwrap();

    let names: Vec<String> = list_series(&conn).unwrap().into_iter().map(|s| s.name).collect();
    assert_eq!(
        names,
        vec!["alan Wake Collection", "BioShock Collection", "Zelda Collection"]
    );
}

#[test]
fn v060_icon_path_roundtrip() {
    let conn = open_in_memory().unwrap();
    let mut g = create_manual_game(
        &conn,
        &CreateManualGameRequest {
            title: "Icon Test Game".into(),
            executable_path: "/games/icon.exe".into(),
            launch_args: None,
            working_dir: None,
            platform_label: Some("PC".into()),
            series_id: None,
            launcher_type: None,
            external_app_id: None,
        },
    )
    .unwrap();
    assert!(g.icon_path.is_none());

    g.icon_path = Some("/cache/icons/icon-test.webp".into());
    update_game(&conn, &g).unwrap();

    let reloaded = get_game(&conn, &g.id).unwrap().unwrap();
    assert_eq!(reloaded.icon_path.as_deref(), Some("/cache/icons/icon-test.webp"));

    let fts_hits = search_games_fts(&conn, "Icon").unwrap();
    assert_eq!(fts_hits.len(), 1);
    assert_eq!(fts_hits[0].icon_path.as_deref(), Some("/cache/icons/icon-test.webp"));
}

#[test]
fn v060_emulator_defaults_to_installed_and_migration_repairs_gog_icons() {
    let conn = open_in_memory().unwrap();

    // Upsert an emulator ROM with is_installed = false -> must become true
    let rom = DiscoveredGame {
        title: "Chrono Trigger".into(),
        launcher_type: "emulator".into(),
        external_app_id: None,
        edition_label: None,
        platform_label: "SNES".into(),
        emulator_id: None,
        emulator_profile_id: None,
        multi_disc_group_key: None,
        rom_path: Some("/roms/snes/chrono.sfc".into()),
        install_dir: None,
        executable_path: None,
        launch_uri: None,
        install_uri: None,
        launch_args: None,
        is_installed: false,
        install_size_bytes: None,
        release_date: None,
        controller_support: None,
    };
    let rom_game_id = upsert_discovered_game(&conn, &rom).unwrap().unwrap();
    let rom_sources = list_sources_for_game(&conn, &rom_game_id).unwrap();
    assert!(rom_sources[0].is_installed);

    // Simulate pre-v0.6 state: emulator marked uninstalled + GOG game with stale _sbicon metadata
    conn.execute(
        "UPDATE game_sources SET is_installed = 0 WHERE game_id = ?1",
        params![rom_game_id],
    )
    .unwrap();
    conn.execute(
        "DELETE FROM app_settings WHERE key = 'migrated_v0_6_updates'",
        [],
    )
    .unwrap();

    let gog_bad = DiscoveredGame {
        title: "Baldur's Gate".into(),
        launcher_type: "gog".into(),
        external_app_id: Some("1207658886".into()),
        edition_label: None,
        platform_label: "PC".into(),
        emulator_id: None,
        emulator_profile_id: None,
        multi_disc_group_key: None,
        rom_path: None,
        install_dir: None,
        executable_path: None,
        launch_uri: Some("goggalaxy://openGameView/1207658886".into()),
        install_uri: None,
        launch_args: None,
        is_installed: false,
        install_size_bytes: None,
        release_date: None,
        controller_support: None,
    };
    let gog_bad_id = upsert_discovered_game(&conn, &gog_bad).unwrap().unwrap();
    conn.execute(
        "UPDATE games SET poster_path = '/nonexistent/bad.webp', metadata_json = ?2 WHERE id = ?1",
        params![
            gog_bad_id,
            r#"{"steam_poster_url":"https://images.gog-statics.com/foo_sbicon.png"}"#
        ],
    )
    .unwrap();

    let gog_good = DiscoveredGame {
        title: "Hollow Knight".into(),
        external_app_id: Some("1308320804".into()),
        launch_uri: Some("goggalaxy://openGameView/1308320804".into()),
        ..gog_bad.clone()
    };
    let gog_good_id = upsert_discovered_game(&conn, &gog_good).unwrap().unwrap();
    conn.execute(
        "UPDATE games SET poster_path = '/nonexistent/good.webp', metadata_json = ?2 WHERE id = ?1",
        params![
            gog_good_id,
            r#"{"steam_poster_url":"https://images.gog-statics.com/boxart.jpg"}"#
        ],
    )
    .unwrap();

    migrate_v0_6_updates(&conn).unwrap();
    // Idempotent second call
    migrate_v0_6_updates(&conn).unwrap();

    let rom_sources_after = list_sources_for_game(&conn, &rom_game_id).unwrap();
    assert!(rom_sources_after[0].is_installed);

    let gog_bad_after = get_game(&conn, &gog_bad_id).unwrap().unwrap();
    assert!(gog_bad_after.poster_path.is_none());

    let gog_good_after = get_game(&conn, &gog_good_id).unwrap().unwrap();
    assert_eq!(gog_good_after.poster_path.as_deref(), Some("/nonexistent/good.webp"));

    let missing = list_store_game_ids_missing_poster(&conn, "gog").unwrap();
    assert_eq!(missing, vec![gog_bad_id.clone()]);

    let pending = take_pending_gog_poster_repair(&conn).unwrap();
    assert_eq!(pending, vec![gog_bad_id]);
    // Second call returns empty after clearing
    assert!(take_pending_gog_poster_repair(&conn).unwrap().is_empty());
}

#[test]
fn v070_new_game_columns_roundtrip() {
    let conn = open_in_memory().unwrap();
    let mut g = create_manual_game(
        &conn,
        &CreateManualGameRequest {
            title: "Resident Evil 2".into(),
            executable_path: "/games/re2.exe".into(),
            launch_args: None,
            working_dir: None,
            platform_label: Some("PC".into()),
            series_id: None,
            launcher_type: None,
            external_app_id: None,
        },
    )
    .unwrap();
    assert!(g.franchise.is_none());
    assert!(!g.is_franchise_locked);
    assert!(g.extra_generation_ids.is_empty());
    assert!(g.edition_tag.is_none());

    g.franchise = Some("  Resident Evil  ".into());
    g.is_franchise_locked = true;
    g.extra_generation_ids = vec!["gen-8".into(), "gen-9".into(), " gen-8 ".into(), "".into()];
    g.edition_tag = Some("Remake".into());
    update_game(&conn, &g).unwrap();

    let reloaded = get_game(&conn, &g.id).unwrap().unwrap();
    assert_eq!(reloaded.franchise.as_deref(), Some("Resident Evil"));
    assert!(reloaded.is_franchise_locked);
    assert_eq!(reloaded.extra_generation_ids, vec!["gen-8", "gen-9"]);
    assert_eq!(reloaded.edition_tag.as_deref(), Some("remake"));

    let fts_hits = search_games_fts(&conn, "Resident").unwrap();
    assert_eq!(fts_hits.len(), 1);
    assert_eq!(fts_hits[0].franchise.as_deref(), Some("Resident Evil"));
    assert_eq!(fts_hits[0].edition_tag.as_deref(), Some("remake"));

    // Invalid JSON in extra_generation_ids falls back to empty Vec
    conn.execute(
        "UPDATE games SET extra_generation_ids = '{not-json' WHERE id = ?1",
        params![g.id],
    )
    .unwrap();
    let bad_json = get_game(&conn, &g.id).unwrap().unwrap();
    assert!(bad_json.extra_generation_ids.is_empty());
}

#[test]
fn v070_bulk_update_franchise_lock_extra_gens_and_edition_tag() {
    let conn = open_in_memory().unwrap();
    let g = create_manual_game(
        &conn,
        &CreateManualGameRequest {
            title: "Metroid Prime Remastered".into(),
            executable_path: "/games/mpr.exe".into(),
            launch_args: None,
            working_dir: None,
            platform_label: Some("PC".into()),
            series_id: None,
            launcher_type: None,
            external_app_id: None,
        },
    )
    .unwrap();

    // Setting franchise auto-locks; extra_generation_ids deduplicates & trims; edition_tag sets
    let req: BulkUpdateGamesRequest = serde_json::from_value(serde_json::json!({
        "game_ids": [g.id],
        "franchise": "  Metroid  ",
        "extra_generation_ids": ["gen-6", "gen-8", "gen-6", "  "],
        "edition_tag": "remaster"
    }))
    .unwrap();
    assert_eq!(req.franchise, Some(Some("  Metroid  ".into())));
    assert_eq!(req.edition_tag, Some(Some("remaster".into())));
    bulk_update_games(&conn, &req).unwrap();

    let after1 = get_game(&conn, &g.id).unwrap().unwrap();
    assert_eq!(after1.franchise.as_deref(), Some("Metroid"));
    assert!(after1.is_franchise_locked);
    assert_eq!(after1.extra_generation_ids, vec!["gen-6", "gen-8"]);
    assert_eq!(after1.edition_tag.as_deref(), Some("remaster"));

    // Explicit unlock without changing franchise
    let req_unlock: BulkUpdateGamesRequest = serde_json::from_value(serde_json::json!({
        "game_ids": [g.id],
        "lock_franchise": false
    }))
    .unwrap();
    assert_eq!(req_unlock.franchise, None);
    bulk_update_games(&conn, &req_unlock).unwrap();

    let after2 = get_game(&conn, &g.id).unwrap().unwrap();
    assert_eq!(after2.franchise.as_deref(), Some("Metroid"));
    assert!(!after2.is_franchise_locked);

    // Explicit null clears franchise (auto-locking unless lock_franchise: false), clears edition_tag, empty extra_gens -> NULL
    let req_clear: BulkUpdateGamesRequest = serde_json::from_value(serde_json::json!({
        "game_ids": [g.id],
        "franchise": null,
        "lock_franchise": false,
        "extra_generation_ids": [],
        "edition_tag": null
    }))
    .unwrap();
    assert_eq!(req_clear.franchise, Some(None));
    assert_eq!(req_clear.edition_tag, Some(None));
    bulk_update_games(&conn, &req_clear).unwrap();

    let after3 = get_game(&conn, &g.id).unwrap().unwrap();
    assert!(after3.franchise.is_none());
    assert!(!after3.is_franchise_locked);
    assert!(after3.extra_generation_ids.is_empty());
    assert!(after3.edition_tag.is_none());
}

#[test]
fn v070_assign_game_to_franchise_collection_respects_manual_override() {
    let conn = open_in_memory().unwrap();
    let mut g1 = create_manual_game(
        &conn,
        &CreateManualGameRequest {
            title: "BioShock".into(),
            executable_path: "/games/bs.exe".into(),
            launch_args: None,
            working_dir: None,
            platform_label: Some("PC".into()),
            series_id: None,
            launcher_type: None,
            external_app_id: None,
        },
    )
    .unwrap();

    // Blank name does nothing
    assert!(assign_game_to_franchise_collection(&conn, &g1.id, "   ").unwrap().is_none());

    // 1st single game stores franchise WITHOUT creating a series row
    g1.franchise = Some("BioShock".into());
    update_game(&conn, &g1).unwrap();
    assert!(assign_game_to_franchise_collection(&conn, &g1.id, "  BioShock  ")
        .unwrap()
        .is_none());
    assert!(list_series(&conn).unwrap().is_empty());
    assert!(get_game(&conn, &g1.id).unwrap().unwrap().series_id.is_none());

    // 2nd game with same franchise triggers top-level Collection creation and pulls BOTH unlocked games
    let g2 = create_manual_game(
        &conn,
        &CreateManualGameRequest {
            title: "BioShock 2".into(),
            executable_path: "/games/bs2.exe".into(),
            launch_args: None,
            working_dir: None,
            platform_label: Some("PC".into()),
            series_id: None,
            launcher_type: None,
            external_app_id: None,
        },
    )
    .unwrap();
    let sid = assign_game_to_franchise_collection(&conn, &g2.id, "bioshock")
        .unwrap()
        .expect("2nd game should create collection and assign both");
    let after1 = get_game(&conn, &g1.id).unwrap().unwrap();
    let after2 = get_game(&conn, &g2.id).unwrap().unwrap();
    assert_eq!(after1.series_id.as_deref(), Some(sid.as_str()));
    assert_eq!(after2.series_id.as_deref(), Some(sid.as_str()));
    assert!(!after1.is_series_manual_override);
    assert!(!after2.is_series_manual_override);
    assert_eq!(list_series(&conn).unwrap().len(), 1);

    // 3rd game with is_series_manual_override = 1 is skipped even when matching franchise
    let custom = create_series(&conn, "Favorites Shelf", None, None, None, true).unwrap();
    let mut g3 = create_manual_game(
        &conn,
        &CreateManualGameRequest {
            title: "BioShock Infinite".into(),
            executable_path: "/games/bsi.exe".into(),
            launch_args: None,
            working_dir: None,
            platform_label: Some("PC".into()),
            series_id: Some(custom.id.clone()),
            launcher_type: None,
            external_app_id: None,
        },
    )
    .unwrap();
    g3.franchise = Some("BioShock".into());
    update_game(&conn, &g3).unwrap();
    let blocked = assign_game_to_franchise_collection(&conn, &g3.id, "BioShock").unwrap();
    assert!(blocked.is_none());
    assert_eq!(
        get_game(&conn, &g3.id).unwrap().unwrap().series_id.as_deref(),
        Some(custom.id.as_str())
    );
}

#[test]
fn v070_migrate_updates_idempotent() {
    let conn = open_in_memory().unwrap();
    // Fresh DB already ran migrate_v0_7_updates during open_in_memory:
    let initial_cats = list_categories(&conn).unwrap();
    assert_eq!(initial_cats.len(), 14);
    assert!(initial_cats.iter().all(|c| c.is_smart_filter));

    // Reset guard & simulate pre-v0.7 state
    conn.execute(
        "DELETE FROM app_settings WHERE key = 'migrated_v0_7_updates'",
        [],
    )
    .unwrap();
    conn.execute("DELETE FROM categories WHERE name = 'Remasters'", [])
        .unwrap();
    let existing_remakes = list_categories(&conn)
        .unwrap()
        .into_iter()
        .find(|c| c.name == "Remakes")
        .unwrap();
    let g = create_manual_game(
        &conn,
        &CreateManualGameRequest {
            title: "Halo CE".into(),
            executable_path: "/games/halo.exe".into(),
            launch_args: None,
            working_dir: None,
            platform_label: Some("PC".into()),
            series_id: None,
            launcher_type: None,
            external_app_id: None,
        },
    )
    .unwrap();
    conn.execute(
        "UPDATE games SET franchise = NULL, metadata_json = ?2 WHERE id = ?1",
        params![g.id, r#"{"franchise_name":"Halo"}"#],
    )
    .unwrap();

    let custom_settings = serde_json::json!({
        "generations": [
            { "id": "gen-4", "name": "Generation 4", "start_date": "1988-10-29", "platforms": ["SNES"], "is_custom": false }
        ]
    });
    conn.execute(
        "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
        params![custom_settings.to_string()],
    )
    .unwrap();

    migrate_v0_7_updates(&conn).unwrap();
    // Idempotent second call
    migrate_v0_7_updates(&conn).unwrap();

    // 1. Franchise backfilled from metadata_json
    assert_eq!(
        get_game(&conn, &g.id).unwrap().unwrap().franchise.as_deref(),
        Some("Halo")
    );

    // 2. gen-4 updated with Neo Geo CD & SNK Neo Geo CD without overwriting start_date
    let raw: String = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'app_settings'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let val: serde_json::Value = serde_json::from_str(&raw).unwrap();
    let gen4 = &val["generations"][0];
    assert_eq!(gen4["start_date"], "1988-10-29");
    let plats: Vec<&str> = gen4["platforms"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert_eq!(plats, vec!["SNES", "Neo Geo CD", "SNK Neo Geo CD"]);

    // 3. Seeded Smart Categories skipped existing Remakes (preserving ID) and re-added missing Remasters
    let cats_after = list_categories(&conn).unwrap();
    assert_eq!(cats_after.len(), 14);
    let remakes_after = cats_after.iter().find(|c| c.name == "Remakes").unwrap();
    assert_eq!(remakes_after.id, existing_remakes.id);
}

#[test]
fn v080_make_sort_title_keeps_leading_articles() {
    assert_eq!(make_sort_title("The Witcher 3"), "The Witcher 3");
    assert_eq!(make_sort_title("  A Hat in Time  "), "A Hat in Time");
    assert_eq!(make_sort_title("An Elder Scrolls Legend"), "An Elder Scrolls Legend");
    assert_eq!(make_sort_title("Halo"), "Halo");
}

#[test]
fn v080_ensure_collection_suffix_cases() {
    assert_eq!(ensure_collection_suffix(""), "");
    assert_eq!(ensure_collection_suffix("   "), "");
    assert_eq!(ensure_collection_suffix("Anno"), "Anno Collection");
    assert_eq!(ensure_collection_suffix("Anno Collection"), "Anno Collection");
    assert_eq!(
        ensure_collection_suffix("BioShock: The Collection"),
        "BioShock: The Collection"
    );
    assert_eq!(ensure_collection_suffix("Collection"), "Collection");
    assert_eq!(ensure_collection_suffix("collection"), "collection");
    assert_eq!(ensure_collection_suffix("Recollection"), "Recollection Collection");
    assert_eq!(ensure_collection_suffix("My_Collection"), "My_Collection Collection");
    assert_eq!(ensure_collection_suffix("Sci-Fi-Collection"), "Sci-Fi-Collection");

    let conn = open_in_memory().unwrap();
    let top = create_series(&conn, "Anno", None, None, None, false).unwrap();
    assert_eq!(top.name, "Anno Collection");
    assert_eq!(top.sort_title, "Anno Collection");

    let sub = create_series(&conn, "Modern Era", Some(&top.id), None, None, false).unwrap();
    assert_eq!(sub.name, "Modern Era");
    assert_eq!(sub.sort_title, "Modern Era");

    // assign_game_to_franchise_collection matches existing "Anno Collection" for franchise "Anno"
    let mut g1 = create_manual_game(
        &conn,
        &CreateManualGameRequest {
            title: "Anno 1800".into(),
            executable_path: "/games/anno1800.exe".into(),
            launch_args: None,
            working_dir: None,
            platform_label: Some("PC".into()),
            series_id: None,
            launcher_type: None,
            external_app_id: None,
        },
    )
    .unwrap();
    g1.franchise = Some("Anno".into());
    update_game(&conn, &g1).unwrap();
    let matched = assign_game_to_franchise_collection(&conn, &g1.id, "Anno").unwrap();
    assert_eq!(matched.as_deref(), Some(top.id.as_str()));
    assert_eq!(
        get_game(&conn, &g1.id).unwrap().unwrap().franchise.as_deref(),
        Some("Anno")
    );
}

#[test]
fn v080_delete_unused_series_cleans_up_correctly() {
    let conn = open_in_memory().unwrap();

    // Top-level with 0 games -> deleted
    let empty_top = create_series(&conn, "Empty", None, None, None, false).unwrap();
    // Top-level with 1 game -> deleted (game's series_id cleared, franchise kept)
    let single_top = create_series(&conn, "Single", None, None, None, false).unwrap();
    let mut g_single = create_manual_game(
        &conn,
        &CreateManualGameRequest {
            title: "Only One".into(),
            executable_path: "/games/only.exe".into(),
            launch_args: None,
            working_dir: None,
            platform_label: Some("PC".into()),
            series_id: Some(single_top.id.clone()),
            launcher_type: None,
            external_app_id: None,
        },
    )
    .unwrap();
    g_single.franchise = Some("Single".into());
    update_game(&conn, &g_single).unwrap();

    // Top-level with 1 game in child sub-collection -> both parent and child deleted
    let single_with_sub = create_series(&conn, "SingleSub", None, None, None, false).unwrap();
    let single_child =
        create_series(&conn, "Child", Some(&single_with_sub.id), None, None, false).unwrap();
    let g_sub = create_manual_game(
        &conn,
        &CreateManualGameRequest {
            title: "Sub Game".into(),
            executable_path: "/games/sub.exe".into(),
            launch_args: None,
            working_dir: None,
            platform_label: Some("PC".into()),
            series_id: Some(single_child.id.clone()),
            launcher_type: None,
            external_app_id: None,
        },
    )
    .unwrap();

    // Retained top-level with 2 games across parent + non-empty child, plus 1 empty child
    let kept_top = create_series(&conn, "Kept", None, None, None, false).unwrap();
    let kept_child =
        create_series(&conn, "Kept Sub", Some(&kept_top.id), None, None, false).unwrap();
    let empty_child =
        create_series(&conn, "Empty Sub", Some(&kept_top.id), None, None, false).unwrap();
    let _gk1 = create_manual_game(
        &conn,
        &CreateManualGameRequest {
            title: "Kept 1".into(),
            executable_path: "/games/k1.exe".into(),
            launch_args: None,
            working_dir: None,
            platform_label: Some("PC".into()),
            series_id: Some(kept_top.id.clone()),
            launcher_type: None,
            external_app_id: None,
        },
    )
    .unwrap();
    let _gk2 = create_manual_game(
        &conn,
        &CreateManualGameRequest {
            title: "Kept 2".into(),
            executable_path: "/games/k2.exe".into(),
            launch_args: None,
            working_dir: None,
            platform_label: Some("PC".into()),
            series_id: Some(kept_child.id.clone()),
            launcher_type: None,
            external_app_id: None,
        },
    )
    .unwrap();

    // Deleted: empty_top, single_top, single_with_sub, single_child, empty_child = 5
    let deleted = delete_unused_series(&conn).unwrap();
    assert_eq!(deleted, 5);

    let remaining_ids: Vec<String> = list_series(&conn).unwrap().into_iter().map(|s| s.id).collect();
    assert!(!remaining_ids.contains(&empty_top.id));
    assert!(!remaining_ids.contains(&single_top.id));
    assert!(!remaining_ids.contains(&single_with_sub.id));
    assert!(!remaining_ids.contains(&single_child.id));
    assert!(!remaining_ids.contains(&empty_child.id));
    assert!(remaining_ids.contains(&kept_top.id));
    assert!(remaining_ids.contains(&kept_child.id));

    let g_single_after = get_game(&conn, &g_single.id).unwrap().unwrap();
    assert!(g_single_after.series_id.is_none());
    assert_eq!(g_single_after.franchise.as_deref(), Some("Single"));

    let g_sub_after = get_game(&conn, &g_sub.id).unwrap().unwrap();
    assert!(g_sub_after.series_id.is_none());
}

#[test]
fn v080_migrate_updates_idempotent() {
    let conn = open_in_memory().unwrap();
    conn.execute(
        "DELETE FROM app_settings WHERE key = 'migrated_v0_8_updates'",
        [],
    )
    .unwrap();

    // Games: one with stripped leading article, one with custom manual sort_title
    conn.execute(
        "INSERT INTO games (id, title, sort_title, added_at) VALUES
            ('g-art', 'The Witcher 3', 'Witcher 3', '2026-01-01T00:00:00Z'),
            ('g-custom', 'The Elder Scrolls V', 'TES5 Custom', '2026-01-01T00:00:00Z')",
        [],
    )
    .unwrap();

    // Series:
    // - s-art: stripped article + needs Collection suffix
    // - s-already: already ends with Collection
    // - s-dup & s-dup-existing: conflict check skips renaming s-dup
    // - s-sub: sub-collection must NOT get Collection suffix (but gets sort_title restored)
    conn.execute(
        "INSERT INTO series (id, parent_series_id, name, sort_title, is_manual_override) VALUES
            ('s-art', NULL, 'The Witcher', 'Witcher', 0),
            ('s-already', NULL, 'BioShock: The Collection', 'BioShock: The Collection', 0),
            ('s-dup', NULL, 'Anno', 'Anno', 0),
            ('s-dup-existing', NULL, 'Anno Collection', 'Anno Collection', 0),
            ('s-sub', 's-art', 'A Sub Shelf', 'Sub Shelf', 0)",
        [],
    )
    .unwrap();

    migrate_v0_8_updates(&conn).unwrap();
    // Idempotent second call
    migrate_v0_8_updates(&conn).unwrap();

    assert_eq!(
        get_game(&conn, "g-art").unwrap().unwrap().sort_title,
        "The Witcher 3"
    );
    assert_eq!(
        get_game(&conn, "g-custom").unwrap().unwrap().sort_title,
        "TES5 Custom"
    );

    let all = list_series(&conn).unwrap();
    let s_art = all.iter().find(|s| s.id == "s-art").unwrap();
    assert_eq!(s_art.name, "The Witcher Collection");
    assert_eq!(s_art.sort_title, "The Witcher Collection");

    let s_already = all.iter().find(|s| s.id == "s-already").unwrap();
    assert_eq!(s_already.name, "BioShock: The Collection");

    let s_dup = all.iter().find(|s| s.id == "s-dup").unwrap();
    assert_eq!(s_dup.name, "Anno");

    let s_sub = all.iter().find(|s| s.id == "s-sub").unwrap();
    assert_eq!(s_sub.name, "A Sub Shelf");
    assert_eq!(s_sub.sort_title, "A Sub Shelf");
}

#[test]
fn re2_original_and_remake_stay_separate_single_and_batch() {
    let re2_gog = DiscoveredGame {
        title: "Resident Evil 2".into(),
        launcher_type: "gog".into(),
        external_app_id: Some("1859238923".into()),
        edition_label: Some("Original 1998".into()),
        platform_label: "PC".into(),
        emulator_id: None,
        emulator_profile_id: None,
        multi_disc_group_key: None,
        rom_path: None,
        install_dir: None,
        executable_path: None,
        launch_uri: Some("goggalaxy://openGameView/1859238923".into()),
        install_uri: None,
        launch_args: None,
        is_installed: true,
        install_size_bytes: None,
        release_date: Some("1998-01-21".into()),
        controller_support: None,
    };
    let re2_steam = DiscoveredGame {
        title: "Resident Evil 2".into(),
        launcher_type: "steam".into(),
        external_app_id: Some("883710".into()),
        edition_label: None,
        platform_label: "PC".into(),
        emulator_id: None,
        emulator_profile_id: None,
        multi_disc_group_key: None,
        rom_path: None,
        install_dir: None,
        executable_path: None,
        launch_uri: Some("steam://rungameid/883710".into()),
        install_uri: None,
        launch_args: None,
        is_installed: true,
        install_size_bytes: None,
        release_date: Some("2019-01-25".into()),
        controller_support: Some("full".into()),
    };

    // Single upsert path
    let conn_single = open_in_memory().unwrap();
    let id_gog = upsert_discovered_game(&conn_single, &re2_gog)
        .unwrap()
        .unwrap();
    let id_steam = upsert_discovered_game(&conn_single, &re2_steam)
        .unwrap()
        .unwrap();
    assert_ne!(id_gog, id_steam);
    assert_eq!(list_games(&conn_single, true).unwrap().len(), 2);

    // Batch upsert path
    let conn_batch = open_in_memory().unwrap();
    let rules = crate::models::default_generations();
    let (upserted, created) =
        upsert_discovered_games_batch(&conn_batch, &[re2_gog, re2_steam], &rules).unwrap();
    assert_eq!(upserted, 2);
    assert_eq!(created.len(), 2);
    assert_ne!(created[0], created[1]);
    assert_eq!(list_games(&conn_batch, true).unwrap().len(), 2);
}

#[test]
fn migrate_split_cross_source_games_v1_splits_idempotently() {
    let conn = open_in_memory().unwrap();
    // Reset flag so we can test the migration on a pre-merged multi-source game
    conn.execute(
        "DELETE FROM app_settings WHERE key = 'migrated_split_cross_source_games_v1'",
        [],
    )
    .unwrap();

    conn.execute(
        "INSERT INTO games (
            id, title, sort_title, description, release_date,
            controller_support, completion_status, is_favorite, is_hidden,
            poster_path, hero_path, logo_path, icon_path,
            added_at, is_series_manual_override, is_generation_manual_override
         ) VALUES (
            'g-merged', 'Resident Evil 2', 'Resident Evil 2', 'Classic 1998 RE2', '1998-01-21',
            'full', 'completed', 1, 0,
            '/posters/re2_1998.png', '/heroes/re2_1998.png', '/logos/re2_1998.png', '/icons/re2_1998.png',
            '2026-01-01T00:00:00Z', 0, 0
         )",
        [],
    )
    .unwrap();

    conn.execute(
        "INSERT INTO game_sources (
            id, game_id, launcher_type, external_app_id, platform_label, is_installed, is_default
         ) VALUES
            ('src-gog', 'g-merged', 'gog', '1859238923', 'PC', 1, 1),
            ('src-steam', 'g-merged', 'steam', '883710', 'PC', 1, 0)",
        [],
    )
    .unwrap();

    migrate_split_cross_source_games_v1(&conn).unwrap();
    // Idempotent second call must not split further
    migrate_split_cross_source_games_v1(&conn).unwrap();

    let games = list_games(&conn, true).unwrap();
    assert_eq!(games.len(), 2);

    let orig = get_game(&conn, "g-merged").unwrap().unwrap();
    assert_eq!(orig.poster_path.as_deref(), Some("/posters/re2_1998.png"));
    assert_eq!(orig.release_date.as_deref(), Some("1998-01-21"));
    let orig_sources = list_sources_for_game(&conn, "g-merged").unwrap();
    assert_eq!(orig_sources.len(), 1);
    assert_eq!(orig_sources[0].id, "src-gog");
    assert!(orig_sources[0].is_default);

    let split_src = get_game_source(&conn, "src-steam").unwrap().unwrap();
    assert_ne!(split_src.game_id, "g-merged");
    assert!(split_src.is_default);

    let split_game = get_game(&conn, &split_src.game_id).unwrap().unwrap();
    assert_eq!(split_game.title, "Resident Evil 2");
    assert!(split_game.poster_path.is_none());
    assert!(split_game.hero_path.is_none());
    assert!(split_game.logo_path.is_none());
    assert!(split_game.icon_path.is_none());
    assert!(split_game.release_date.is_none());
    assert!(split_game.description.is_none());
}

#[test]
fn skip_launcher_override_round_trip() {
    let conn = open_in_memory().unwrap();
    let game = create_manual_game(
        &conn,
        &CreateManualGameRequest {
            title: "Test Game".into(),
            executable_path: "/games/test.exe".into(),
            working_dir: None,
            launch_args: None,
            platform_label: Some("PC".into()),
            series_id: None,
            launcher_type: None,
            external_app_id: None,
        },
    )
    .unwrap();

    let mut src = list_sources_for_game(&conn, &game.id)
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    assert_eq!(src.skip_launcher_override, None);

    src.skip_launcher_override = Some(true);
    update_game_source(&conn, &src).unwrap();
    assert_eq!(
        get_game_source(&conn, &src.id)
            .unwrap()
            .unwrap()
            .skip_launcher_override,
        Some(true)
    );

    src.skip_launcher_override = Some(false);
    update_game_source(&conn, &src).unwrap();
    assert_eq!(
        get_game_source(&conn, &src.id)
            .unwrap()
            .unwrap()
            .skip_launcher_override,
        Some(false)
    );

    src.skip_launcher_override = None;
    update_game_source(&conn, &src).unwrap();
    assert_eq!(
        get_game_source(&conn, &src.id)
            .unwrap()
            .unwrap()
            .skip_launcher_override,
        None
    );
}

#[test]
fn update_source_install_state_detects_changes() {
    let conn = open_in_memory().unwrap();
    let d = DiscoveredGame {
        title: "State Test".into(),
        launcher_type: "gog".into(),
        external_app_id: Some("999".into()),
        edition_label: None,
        platform_label: "PC".into(),
        emulator_id: None,
        emulator_profile_id: None,
        multi_disc_group_key: None,
        rom_path: None,
        install_dir: None,
        executable_path: None,
        launch_uri: Some("goggalaxy://openGameView/999".into()),
        install_uri: None,
        launch_args: None,
        is_installed: false,
        install_size_bytes: None,
        release_date: None,
        controller_support: None,
    };
    let gid = upsert_discovered_game(&conn, &d).unwrap().unwrap();
    let sid = list_sources_for_game(&conn, &gid).unwrap()[0].id.clone();

    // Unknown source returns false
    assert!(!update_source_install_state(&conn, "missing", true, None, None, None).unwrap());

    // Already uninstalled with NULL paths -> false
    assert!(!update_source_install_state(&conn, &sid, false, None, None, None).unwrap());

    // Transition to installed -> true
    assert!(update_source_install_state(
        &conn,
        &sid,
        true,
        Some("/games/state"),
        Some("/games/state/game.exe"),
        Some("-windowed"),
    )
    .unwrap());

    // Identical installed state -> false
    assert!(!update_source_install_state(
        &conn,
        &sid,
        true,
        Some("/games/state"),
        Some("/games/state/game.exe"),
        Some("-windowed"),
    )
    .unwrap());

    // Passing None preserves existing paths -> false
    assert!(!update_source_install_state(&conn, &sid, true, None, None, None).unwrap());

    // Transition to uninstalled clears paths -> true
    assert!(update_source_install_state(&conn, &sid, false, None, None, None).unwrap());
    let after = get_game_source(&conn, &sid).unwrap().unwrap();
    assert!(!after.is_installed);
    assert!(after.install_dir.is_none());
    assert!(after.executable_path.is_none());

    // Calling uninstall again -> false
    assert!(!update_source_install_state(&conn, &sid, false, None, None, None).unwrap());
}

#[test]
fn reorder_sub_series_persists_sort_position() {
    let conn = open_in_memory().unwrap();
    let parent = create_series(&conn, "Resident Evil", None, None, None, true).unwrap();
    assert_eq!(parent.display_mode, "sections");
    assert!(!parent.custom_sub_order);
    let original_sort_mode = parent.sort_mode.clone();

    let sub_a = create_series(&conn, "Revelations", Some(&parent.id), None, None, true).unwrap();
    let sub_b = create_series(&conn, "Outbreak", Some(&parent.id), None, None, true).unwrap();
    let sub_c = create_series(&conn, "Chronicles", Some(&parent.id), None, None, true).unwrap();

    reorder_sub_series(
        &conn,
        &[sub_b.id.clone(), sub_c.id.clone(), sub_a.id.clone()],
    )
    .unwrap();

    let all = list_series(&conn).unwrap();
    let pos_of = |id: &str| all.iter().find(|s| s.id == id).unwrap().sort_position;
    assert_eq!(pos_of(&sub_b.id), 0);
    assert_eq!(pos_of(&sub_c.id), 1);
    assert_eq!(pos_of(&sub_a.id), 2);

    let updated_parent = all.iter().find(|s| s.id == parent.id).unwrap();
    assert!(updated_parent.custom_sub_order);
    assert_eq!(updated_parent.sort_mode, original_sort_mode);
}

#[test]
fn migrates_v090_series_table_missing_custom_sub_order() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE series (
            id TEXT PRIMARY KEY,
            parent_series_id TEXT NULL,
            name TEXT NOT NULL,
            sort_title TEXT NOT NULL,
            overview TEXT NULL,
            display_mode TEXT NOT NULL DEFAULT 'sections',
            sort_mode TEXT NOT NULL DEFAULT 'release_date',
            sort_position INTEGER NOT NULL DEFAULT 0,
            poster_path TEXT NULL,
            hero_path TEXT NULL,
            logo_path TEXT NULL,
            external_franchise_id TEXT NULL,
            is_manual_override INTEGER NOT NULL DEFAULT 0,
            collapse_in_library INTEGER NOT NULL DEFAULT 1
        );
        CREATE TABLE app_settings (
            key TEXT PRIMARY KEY,
            value_json TEXT NOT NULL
        );
        INSERT INTO app_settings (key, value_json) VALUES ('migrated_v0_7_0', 'true');
        INSERT INTO series (id, name, sort_title) VALUES ('s1', 'BioShock Collection', 'bioshock collection');",
    )
    .unwrap();

    init_schema(&conn).unwrap();
    let all = list_series(&conn).unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].id, "s1");
    assert!(!all[0].custom_sub_order);
}

#[test]
fn migrate_v0_11_emulator_igdb_default_upgrades_and_is_idempotent() {
    let conn = open_in_memory().unwrap();
    // Reset the migration flag so we can test upgrading a legacy DB with launchbox primary.
    conn.execute(
        "DELETE FROM app_settings WHERE key = 'migrated_v0_11_emulator_igdb_default'",
        [],
    )
    .unwrap();
    let legacy_json = serde_json::json!({
        "source_metadata_routes": {
            "emulator": {
                "primary": "launchbox",
                "fallback": "igdb",
                "artwork": "same"
            },
            "steam": {
                "primary": "steam",
                "fallback": "igdb",
                "artwork": "same"
            }
        }
    });
    conn.execute(
        "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
        params![legacy_json.to_string()],
    )
    .unwrap();

    migrate_v0_11_emulator_igdb_default(&conn).unwrap();
    let settings = get_app_settings(&conn).unwrap();
    assert_eq!(settings.source_metadata_routes["emulator"].primary, "igdb");
    assert_eq!(
        settings.source_metadata_routes["emulator"].fallback.as_deref(),
        Some("launchbox")
    );
    assert_eq!(settings.source_metadata_routes["emulator"].artwork, "same");

    // User explicitly switches back to launchbox after migration; re-running must be a no-op.
    let mut custom = settings.clone();
    if let Some(emu) = custom.source_metadata_routes.get_mut("emulator") {
        emu.primary = "launchbox".to_string();
        emu.fallback = Some("igdb".to_string());
    }
    save_app_settings(&conn, &custom).unwrap();
    migrate_v0_11_emulator_igdb_default(&conn).unwrap();
    let after = get_app_settings(&conn).unwrap();
    assert_eq!(after.source_metadata_routes["emulator"].primary, "launchbox");
}

#[test]
fn merge_and_split_games_roundtrip() {
    let conn = open_in_memory().unwrap();
    let now = now_iso();
    conn.execute(
        "INSERT INTO games (id, title, sort_title, controller_support, completion_status, is_favorite, is_hidden, added_at)
         VALUES ('g1', 'Chrono Trigger', 'Chrono Trigger', 'controller', 'playing', 1, 0, ?1)",
        params![now],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO games (id, title, sort_title, controller_support, completion_status, is_favorite, is_hidden, added_at)
         VALUES ('g2', 'Chrono Trigger (SNES)', 'Chrono Trigger (SNES)', 'controller', 'unplayed', 0, 0, ?1)",
        params![now],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO game_sources (id, game_id, launcher_type, platform_label, is_installed, is_default)
         VALUES ('s1', 'g1', 'steam', 'PC', 1, 1)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO game_sources (id, game_id, launcher_type, platform_label, is_installed, is_default)
         VALUES ('s2', 'g2', 'emulator', 'SNES', 1, 1)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO categories (id, name, is_smart_filter, pin_to_home) VALUES ('c1', 'JRPGs', 0, 0)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO category_items (category_id, game_id, position) VALUES ('c1', 'g2', 0)",
        [],
    )
    .unwrap();

    let mut labels = HashMap::new();
    labels.insert("s1".to_string(), "PC Remaster".to_string());

    merge_games(&conn, "g1", &["g2".to_string()], Some(&labels)).unwrap();

    // Secondary game deleted
    assert!(get_game(&conn, "g2").unwrap().is_none());
    // Primary has both sources with preserved/resolved labels
    let g1 = get_game(&conn, "g1").unwrap().unwrap();
    let srcs = g1.sources.unwrap();
    assert_eq!(srcs.len(), 2);
    let s1 = srcs.iter().find(|s| s.id == "s1").unwrap();
    let s2 = srcs.iter().find(|s| s.id == "s2").unwrap();
    assert_eq!(s1.edition_label.as_deref(), Some("PC Remaster"));
    assert_eq!(s2.edition_label.as_deref(), Some("Chrono Trigger (SNES)"));
    assert!(s1.is_default);
    assert!(!s2.is_default);
    // Manual category preserved on primary
    let cat_items = list_all_category_items(&conn).unwrap();
    assert!(cat_items
        .iter()
        .any(|ci| ci.category_id == "c1" && ci.game_id == "g1"));

    // Split s2 back out
    let split_id = split_game_source(&conn, "s2").unwrap();
    let g1_after = get_game(&conn, "g1").unwrap().unwrap();
    let g1_srcs = g1_after.sources.unwrap();
    assert_eq!(g1_srcs.len(), 1);
    assert!(g1_srcs[0].is_default);
    assert_eq!(g1_srcs[0].id, "s1");

    let split_game = get_game(&conn, &split_id).unwrap().unwrap();
    assert_eq!(split_game.title, "Chrono Trigger (SNES)");
    let split_srcs = split_game.sources.unwrap();
    assert_eq!(split_srcs.len(), 1);
    assert_eq!(split_srcs[0].id, "s2");
    assert!(split_srcs[0].is_default);
}

#[test]
fn migrate_v0_11_repairs_corrupted_resident_evil_rom_title() {
    let conn = open_in_memory().unwrap();
    conn.execute(
        "DELETE FROM app_settings WHERE key = 'migrated_v0_11_repair_corrupted_rom_titles'",
        [],
    )
    .unwrap();

    let rom_path = "/roms/ps2/Resident Evil - Code Veronica X (USA).iso";
    let corrupted = clean_rom_title_legacy("Resident Evil - Code Veronica X (USA)");
    assert_eq!(corrupted, "Re t Evil - Code Veronica X");

    let now = now_iso();
    conn.execute(
        "INSERT INTO games (id, title, sort_title, added_at) VALUES ('re-cvx', ?1, ?1, ?2)",
        params![corrupted, now],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO game_sources (id, game_id, launcher_type, platform_label, rom_path, is_installed, is_default)
         VALUES ('src-re', 're-cvx', 'emulator', 'Sony PlayStation 2', ?1, 1, 1)",
        params![rom_path],
    )
    .unwrap();

    // Second game whose title was manually renamed by user — must NOT be overwritten.
    conn.execute(
        "INSERT INTO games (id, title, sort_title, added_at) VALUES ('re-manual', 'My Custom RE Title', 'my custom re title', ?1)",
        params![now],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO game_sources (id, game_id, launcher_type, platform_label, rom_path, is_installed, is_default)
         VALUES ('src-manual', 're-manual', 'emulator', 'Sony PlayStation 2', '/roms/ps2/Resident Evil 4 (USA).iso', 1, 1)",
        [],
    )
    .unwrap();

    migrate_v0_11_repair_corrupted_rom_titles(&conn).unwrap();

    let repaired = get_game(&conn, "re-cvx").unwrap().unwrap();
    assert_eq!(repaired.title, "Resident Evil - Code Veronica X");
    assert_eq!(repaired.sort_title, "Resident Evil - Code Veronica X");

    let manual = get_game(&conn, "re-manual").unwrap().unwrap();
    assert_eq!(manual.title, "My Custom RE Title");

    // Idempotent second run must stay clean.
    migrate_v0_11_repair_corrupted_rom_titles(&conn).unwrap();
    assert_eq!(
        get_game(&conn, "re-cvx").unwrap().unwrap().title,
        "Resident Evil - Code Veronica X"
    );
}

#[test]
fn migrates_v0_11_emulator_and_source_profile_columns() {
    let conn = Connection::open_in_memory().unwrap();
    // Simulate a v0.11.0-shaped DB missing the new profile columns.
    conn.execute_batch(
        "
        CREATE TABLE emulators (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            executable_path TEXT NOT NULL,
            working_dir TEXT NULL,
            launch_args_template TEXT NOT NULL DEFAULT '\"{rom_path}\"',
            file_extensions_json TEXT NOT NULL DEFAULT '[]',
            preset_id TEXT NULL,
            auto_update_enabled INTEGER NOT NULL DEFAULT 1,
            installed_version TEXT NULL
        );
        CREATE TABLE emulator_platforms (
            id TEXT PRIMARY KEY,
            emulator_id TEXT NOT NULL REFERENCES emulators(id) ON DELETE CASCADE,
            platform_name TEXT NOT NULL,
            rom_folders_json TEXT NOT NULL DEFAULT '[]',
            scan_subfolders INTEGER NOT NULL DEFAULT 1,
            group_multi_disc INTEGER NOT NULL DEFAULT 1,
            exclude_patterns_json TEXT NOT NULL DEFAULT '[]'
        );
        CREATE TABLE games (
            id TEXT PRIMARY KEY,
            series_id TEXT NULL,
            series_position INTEGER NOT NULL DEFAULT 0,
            title TEXT NOT NULL,
            sort_title TEXT NOT NULL,
            description TEXT NULL,
            release_date TEXT NULL,
            developer TEXT NULL,
            publisher TEXT NULL,
            controller_support TEXT NOT NULL DEFAULT 'km_only',
            completion_status TEXT NOT NULL DEFAULT 'unplayed',
            is_favorite INTEGER NOT NULL DEFAULT 0,
            is_hidden INTEGER NOT NULL DEFAULT 0,
            poster_path TEXT NULL,
            hero_path TEXT NULL,
            logo_path TEXT NULL,
            icon_path TEXT NULL,
            metadata_json TEXT NULL,
            added_at TEXT NOT NULL,
            is_series_manual_override INTEGER NOT NULL DEFAULT 0,
            last_played_at TEXT NULL,
            generation_id TEXT NULL,
            is_generation_manual_override INTEGER NOT NULL DEFAULT 0,
            franchise TEXT NULL,
            is_franchise_locked INTEGER NOT NULL DEFAULT 0,
            extra_generation_ids TEXT NULL,
            edition_tag TEXT NULL
        );
        CREATE TABLE game_sources (
            id TEXT PRIMARY KEY,
            game_id TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE,
            launcher_type TEXT NOT NULL,
            external_app_id TEXT NULL,
            edition_label TEXT NULL,
            platform_label TEXT NOT NULL DEFAULT 'PC',
            emulator_id TEXT NULL,
            rom_path TEXT NULL,
            install_dir TEXT NULL,
            executable_path TEXT NULL,
            launch_uri TEXT NULL,
            install_uri TEXT NULL,
            launch_args TEXT NULL,
            is_installed INTEGER NOT NULL DEFAULT 0,
            is_default INTEGER NOT NULL DEFAULT 0,
            install_size_bytes INTEGER NULL,
            skip_launcher_override INTEGER NULL
        );
        ",
    )
    .unwrap();

    init_schema(&conn).unwrap();

    let ep_cols: Vec<String> = conn
        .prepare("PRAGMA table_info(emulator_platforms)")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(1))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert!(ep_cols.contains(&"profile_name".to_string()));
    assert!(ep_cols.contains(&"launch_args_template".to_string()));
    assert!(ep_cols.contains(&"file_extensions_json".to_string()));

    let gs_cols: Vec<String> = conn
        .prepare("PRAGMA table_info(game_sources)")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(1))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert!(gs_cols.contains(&"emulator_profile_id".to_string()));

    // Running init_schema a second time must be idempotent.
    init_schema(&conn).unwrap();
}

#[test]
fn migrate_v0_12_cover_defaults_upgrades_defaults_and_preserves_custom() {
    // Case 1: legacy defaults ("3:4", "cover") -> ("igdb", "auto")
    let conn = Connection::open_in_memory().unwrap();
    init_schema(&conn).unwrap();
    conn.execute(
        "DELETE FROM app_settings WHERE key = 'migrated_v0_12_cover_defaults'",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
        params![r#"{"cover_aspect_ratio":"3:4","cover_fit_mode":"cover"}"#],
    )
    .unwrap();

    migrate_v0_12_cover_defaults(&conn).unwrap();
    let settings = get_app_settings(&conn).unwrap();
    assert_eq!(settings.cover_aspect_ratio, "igdb");
    assert_eq!(settings.cover_fit_mode, "auto");

    // Second run must be a no-op even if user switches back to "3:4" / "cover".
    conn.execute(
        "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
        params![r#"{"cover_aspect_ratio":"3:4","cover_fit_mode":"cover"}"#],
    )
    .unwrap();
    migrate_v0_12_cover_defaults(&conn).unwrap();
    let settings_after = get_app_settings(&conn).unwrap();
    assert_eq!(settings_after.cover_aspect_ratio, "3:4");
    assert_eq!(settings_after.cover_fit_mode, "cover");

    // Case 2: explicit custom values ("2:3", "contain") are preserved.
    let conn2 = Connection::open_in_memory().unwrap();
    init_schema(&conn2).unwrap();
    conn2
        .execute(
            "DELETE FROM app_settings WHERE key = 'migrated_v0_12_cover_defaults'",
            [],
        )
        .unwrap();
    conn2
        .execute(
            "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
            params![r#"{"cover_aspect_ratio":"2:3","cover_fit_mode":"contain"}"#],
        )
        .unwrap();
    migrate_v0_12_cover_defaults(&conn2).unwrap();
    let custom = get_app_settings(&conn2).unwrap();
    assert_eq!(custom.cover_aspect_ratio, "2:3");
    assert_eq!(custom.cover_fit_mode, "contain");
}

#[test]
fn emulator_profile_and_source_profile_id_round_trip() {
    let conn = Connection::open_in_memory().unwrap();
    init_schema(&conn).unwrap();

    let emu = Emulator {
        id: "ra-1".to_string(),
        name: "RetroArch".to_string(),
        executable_path: "/emus/retroarch".to_string(),
        working_dir: Some("/emus".to_string()),
        launch_args_template: "\"{rom_path}\"".to_string(),
        file_extensions_json: r#"[".zip",".7z"]"#.to_string(),
        preset_id: Some("retroarch".to_string()),
        auto_update_enabled: true,
        installed_version: None,
        platforms: Some(vec![EmulatorPlatform {
            id: "prof-gba".to_string(),
            emulator_id: "ra-1".to_string(),
            platform_name: "Nintendo Game Boy Advance".to_string(),
            rom_folders_json: r#"["/roms/gba"]"#.to_string(),
            scan_subfolders: false,
            group_multi_disc: false,
            exclude_patterns_json: "[]".to_string(),
            profile_name: Some("mGBA".to_string()),
            launch_args_template: Some(r#"-L ".\cores\mgba_libretro.dll" "{rom_path}""#.to_string()),
            file_extensions_json: Some(r#"[".gba",".zip"]"#.to_string()),
        }]),
    };

    let saved = save_emulator(&conn, &emu).unwrap();
    let plats = saved.platforms.unwrap();
    assert_eq!(plats.len(), 1);
    assert_eq!(plats[0].profile_name.as_deref(), Some("mGBA"));
    assert_eq!(
        plats[0].launch_args_template.as_deref(),
        Some(r#"-L ".\cores\mgba_libretro.dll" "{rom_path}""#)
    );
    assert_eq!(
        plats[0].file_extensions_json.as_deref(),
        Some(r#"[".gba",".zip"]"#)
    );
    assert!(!plats[0].scan_subfolders);

    let disc = DiscoveredGame {
        title: "Metroid Fusion".to_string(),
        launcher_type: "emulator".to_string(),
        external_app_id: Some("/roms/gba/Metroid Fusion.gba".to_string()),
        edition_label: None,
        platform_label: "Nintendo Game Boy Advance".to_string(),
        emulator_id: Some("ra-1".to_string()),
        emulator_profile_id: Some("prof-gba".to_string()),
        rom_path: Some("/roms/gba/Metroid Fusion.gba".to_string()),
        install_dir: Some("/roms/gba".to_string()),
        executable_path: None,
        launch_uri: None,
        install_uri: None,
        launch_args: None,
        is_installed: true,
        install_size_bytes: None,
        release_date: None,
        controller_support: Some("controller".to_string()),
        multi_disc_group_key: None,
    };

    let gid = upsert_discovered_game(&conn, &disc).unwrap().unwrap();
    let sources = list_sources_for_game(&conn, &gid).unwrap();
    assert_eq!(sources.len(), 1);
    assert_eq!(sources[0].emulator_profile_id.as_deref(), Some("prof-gba"));

    // Re-upserting without profile id must preserve existing emulator_profile_id.
    let mut disc_no_profile = disc.clone();
    disc_no_profile.emulator_profile_id = None;
    upsert_discovered_game(&conn, &disc_no_profile).unwrap();
    let sources2 = list_sources_for_game(&conn, &gid).unwrap();
    assert_eq!(sources2[0].emulator_profile_id.as_deref(), Some("prof-gba"));
}

#[test]
fn sanitize_title_and_migrate_v0_12_strip_trademarks() {
    assert_eq!(sanitize_title("BioShock™"), "BioShock");
    assert_eq!(sanitize_title("BioShock® 2"), "BioShock 2");
    assert_eq!(sanitize_title("BioShock® : Infinite"), "BioShock: Infinite");
    assert_eq!(
        sanitize_title("The Elder Scrolls® V: Skyrim™"),
        "The Elder Scrolls V: Skyrim"
    );
    // Preserves leading articles ("The", "A", "An").
    assert_eq!(
        make_sort_title("The Elder Scrolls® V: Skyrim™"),
        "The Elder Scrolls V: Skyrim"
    );

    let conn = Connection::open_in_memory().unwrap();
    init_schema(&conn).unwrap();
    conn.execute(
        "DELETE FROM app_settings WHERE key = 'migrated_v0_12_strip_trademarks'",
        [],
    )
    .unwrap();

    let now = now_iso();
    conn.execute(
        "INSERT INTO games (id, title, sort_title, added_at) VALUES ('g1', 'BioShock™', 'BioShock™', ?1)",
        params![now],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO games (id, title, sort_title, added_at) VALUES ('g2', 'BioShock® 2', 'BioShock® 2', ?1)",
        params![now],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO games (id, title, sort_title, added_at) VALUES ('g3', 'The Elder Scrolls® V: Skyrim™', 'The Elder Scrolls® V: Skyrim™', ?1)",
        params![now],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO series (id, name, sort_title) VALUES ('s1', 'BioShock® Collection', 'BioShock® Collection')",
        [],
    )
    .unwrap();

    migrate_v0_12_strip_trademarks(&conn).unwrap();

    let g1 = get_game(&conn, "g1").unwrap().unwrap();
    assert_eq!(g1.title, "BioShock");
    assert_eq!(g1.sort_title, "BioShock");
    let g2 = get_game(&conn, "g2").unwrap().unwrap();
    assert_eq!(g2.title, "BioShock 2");
    assert_eq!(g2.sort_title, "BioShock 2");
    let g3 = get_game(&conn, "g3").unwrap().unwrap();
    assert_eq!(g3.title, "The Elder Scrolls V: Skyrim");
    assert_eq!(g3.sort_title, "The Elder Scrolls V: Skyrim");

    let (s_name, s_sort): (String, String) = conn
        .query_row(
            "SELECT name, sort_title FROM series WHERE id = 's1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(s_name, "BioShock Collection");
    assert_eq!(s_sort, "BioShock Collection");

    // Idempotent second run.
    migrate_v0_12_strip_trademarks(&conn).unwrap();
}

#[test]
fn upsert_batch_merges_multi_disc_roms_and_backfills_disc_1() {
    let conn = Connection::open_in_memory().unwrap();
    init_schema(&conn).unwrap();
    let rules = crate::models::default_generations();

    let emu = Emulator {
        id: "pcsx2".to_string(),
        name: "PCSX2".to_string(),
        executable_path: "/emus/pcsx2".to_string(),
        working_dir: None,
        launch_args_template: "\"{rom_path}\"".to_string(),
        file_extensions_json: r#"[".chd"]"#.to_string(),
        preset_id: Some("pcsx2".to_string()),
        auto_update_enabled: false,
        installed_version: None,
        platforms: None,
    };
    save_emulator(&conn, &emu).unwrap();

    let gk = "pcsx2::/roms/ps2::devil may cry 2".to_string();
    let d1 = DiscoveredGame {
        title: "Devil May Cry 2".to_string(),
        launcher_type: "emulator".to_string(),
        external_app_id: Some("/roms/ps2/Devil May Cry 2 (Disc 1).chd".to_string()),
        edition_label: Some("Disc 1".to_string()),
        platform_label: "Sony PlayStation 2".to_string(),
        emulator_id: Some("pcsx2".to_string()),
        emulator_profile_id: None,
        rom_path: Some("/roms/ps2/Devil May Cry 2 (Disc 1).chd".to_string()),
        install_dir: Some("/roms/ps2".to_string()),
        executable_path: None,
        launch_uri: None,
        install_uri: None,
        launch_args: None,
        is_installed: true,
        install_size_bytes: None,
        release_date: None,
        controller_support: Some("controller".to_string()),
        multi_disc_group_key: Some(gk.clone()),
    };
    let d2 = DiscoveredGame {
        external_app_id: Some("/roms/ps2/Devil May Cry 2 (Disc 2).chd".to_string()),
        edition_label: Some("Disc 2".to_string()),
        rom_path: Some("/roms/ps2/Devil May Cry 2 (Disc 2).chd".to_string()),
        ..d1.clone()
    };

    // Case 1: Both discs scanned in the same batch -> 1 game with 2 sources.
    let (count, created) = upsert_discovered_games_batch(&conn, &[d1, d2], &rules).unwrap();
    assert_eq!(count, 2);
    assert_eq!(created.len(), 1);
    let sources = list_sources_for_game(&conn, &created[0]).unwrap();
    assert_eq!(sources.len(), 2);
    assert_eq!(sources[0].edition_label.as_deref(), Some("Disc 1"));
    assert!(sources[0].is_default);
    assert_eq!(sources[1].edition_label.as_deref(), Some("Disc 2"));
    assert!(!sources[1].is_default);

    // Case 2: Disc 1 already existed without edition_label, then Disc 2 arrives later.
    let conn2 = Connection::open_in_memory().unwrap();
    init_schema(&conn2).unwrap();
    save_emulator(&conn2, &emu).unwrap();
    let existing_d1 = DiscoveredGame {
        title: "Metal Gear Solid".to_string(),
        launcher_type: "emulator".to_string(),
        external_app_id: Some("/roms/ps1/Metal Gear Solid (Disc 1).chd".to_string()),
        edition_label: None,
        platform_label: "Sony PlayStation".to_string(),
        emulator_id: Some("pcsx2".to_string()),
        emulator_profile_id: None,
        rom_path: Some("/roms/ps1/Metal Gear Solid (Disc 1).chd".to_string()),
        install_dir: Some("/roms/ps1".to_string()),
        executable_path: None,
        launch_uri: None,
        install_uri: None,
        launch_args: None,
        is_installed: true,
        install_size_bytes: None,
        release_date: None,
        controller_support: Some("controller".to_string()),
        multi_disc_group_key: None,
    };
    let mgs_id = upsert_discovered_game(&conn2, &existing_d1).unwrap().unwrap();
    let new_d2 = DiscoveredGame {
        external_app_id: Some("/roms/ps1/Metal Gear Solid (Disc 2).chd".to_string()),
        edition_label: Some("Disc 2".to_string()),
        rom_path: Some("/roms/ps1/Metal Gear Solid (Disc 2).chd".to_string()),
        multi_disc_group_key: Some("pcsx2::/roms/ps1::metal gear solid".to_string()),
        ..existing_d1.clone()
    };
    let (_, created2) = upsert_discovered_games_batch(&conn2, &[new_d2], &rules).unwrap();
    assert_eq!(created2.len(), 0);
    let mgs_sources = list_sources_for_game(&conn2, &mgs_id).unwrap();
    assert_eq!(mgs_sources.len(), 2);
    assert_eq!(mgs_sources[0].edition_label.as_deref(), Some("Disc 1"));
    assert!(mgs_sources[0].is_default);
    assert_eq!(mgs_sources[1].edition_label.as_deref(), Some("Disc 2"));
    assert!(!mgs_sources[1].is_default);
}

#[test]
fn migrate_v0_13_emulator_args_upgrades_defaults_and_preserves_custom() {
    let conn = Connection::open_in_memory().unwrap();
    init_schema(&conn).unwrap();

    // Insert legacy emulators and RetroArch platform profile
    conn.execute(
        "INSERT INTO emulators (id, name, executable_path, launch_args_template, file_extensions_json, preset_id, auto_update_enabled)
         VALUES ('pcsx2-1', 'PCSX2', 'C:\\pcsx2.exe', '\"{rom_path}\" --nogui --fullboot --fullscreen', '[\".iso\"]', 'pcsx2', 0)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO emulators (id, name, executable_path, launch_args_template, file_extensions_json, preset_id, auto_update_enabled)
         VALUES ('xbased-1', 'xbased', 'C:\\xbased.exe', '\"{rom_path}\"', '[\".iso\", \".xiso\"]', 'xbased', 0)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO emulators (id, name, executable_path, launch_args_template, file_extensions_json, preset_id, auto_update_enabled)
         VALUES ('dolphin-custom', 'Dolphin', 'C:\\dolphin.exe', '-b -e \"{rom_path}\" --my-custom-flag', '[\".rvz\"]', 'dolphin', 0)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO emulators (id, name, executable_path, launch_args_template, file_extensions_json, preset_id, auto_update_enabled)
         VALUES ('ra-1', 'RetroArch', 'C:\\retroarch.exe', '-L \".\\cores\\4do_libretro.dll\" \"{rom_path}\"', '[\".zip\"]', 'retroarch', 0)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO emulators (id, name, executable_path, launch_args_template, file_extensions_json, preset_id, auto_update_enabled)
         VALUES ('shadps4-1', 'shadPS4', 'C:\\shadps4.exe', '-g \"{rom_path}\"', '[\".bin\"]', 'shadps4', 0)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO emulators (id, name, executable_path, launch_args_template, file_extensions_json, preset_id, auto_update_enabled)
         VALUES ('azahar-1', 'Azahar', 'C:\\azahar.exe', '\"{rom_path}\"', '[\".3ds\"]', 'azahar', 0)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO emulator_platforms (id, emulator_id, platform_name, rom_folders_json, scan_subfolders, group_multi_disc, exclude_patterns_json, launch_args_template)
         VALUES ('prof-mgba', 'ra-1', 'Nintendo Game Boy Advance', '[]', 1, 0, '[]', '-L \".\\cores\\mgba_libretro.dll\" \"{rom_path}\"')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO emulator_platforms (id, emulator_id, platform_name, rom_folders_json, scan_subfolders, group_multi_disc, exclude_patterns_json, launch_args_template)
         VALUES ('prof-custom', 'ra-1', 'Nintendo SNES', '[]', 1, 0, '[]', '-f -L \".\\cores\\snes9x_libretro.dll\" \"{rom_path}\"')",
        [],
    )
    .unwrap();

    // Clear guard key and re-run migration
    conn.execute(
        "DELETE FROM app_settings WHERE key = 'migrated_v0_13_emulator_args'",
        [],
    )
    .unwrap();
    migrate_v0_13_emulator_args(&conn).unwrap();

    let pcsx2_args: String = conn
        .query_row("SELECT launch_args_template FROM emulators WHERE id = 'pcsx2-1'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(pcsx2_args, r#"-batch -fullscreen -- "{rom_path}""#);

    let (xbased_args, xbased_exts): (String, String) = conn
        .query_row(
            "SELECT launch_args_template, file_extensions_json FROM emulators WHERE id = 'xbased-1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(xbased_args, r#""{rom_path}" fullscreen=1"#);
    assert_eq!(xbased_exts, r#"[".iso",".xiso",".chd",".cci"]"#);

    let dolphin_args: String = conn
        .query_row("SELECT launch_args_template FROM emulators WHERE id = 'dolphin-custom'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(dolphin_args, r#"-b -e "{rom_path}" --my-custom-flag"#);

    let ra_args: String = conn
        .query_row("SELECT launch_args_template FROM emulators WHERE id = 'ra-1'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(ra_args, r#"-f -L ".\cores\4do_libretro.dll" "{rom_path}""#);

    let shadps4_args: String = conn
        .query_row("SELECT launch_args_template FROM emulators WHERE id = 'shadps4-1'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(shadps4_args, r#"-d -g "{rom_path}" --fullscreen true"#);

    let azahar_args: String = conn
        .query_row("SELECT launch_args_template FROM emulators WHERE id = 'azahar-1'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(azahar_args, r#"-f "{rom_path}""#);

    let mgba_plat_args: String = conn
        .query_row("SELECT launch_args_template FROM emulator_platforms WHERE id = 'prof-mgba'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(mgba_plat_args, r#"-f -L ".\cores\mgba_libretro.dll" "{rom_path}""#);

    let snes_plat_args: String = conn
        .query_row("SELECT launch_args_template FROM emulator_platforms WHERE id = 'prof-custom'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(snes_plat_args, r#"-f -L ".\cores\snes9x_libretro.dll" "{rom_path}""#);
}

#[test]
fn migrate_v0_13_repair_multi_platform_rom_labels_updates_platform_and_respects_manual_override() {
    let conn = Connection::open_in_memory().unwrap();
    init_schema(&conn).unwrap();

    let emu = Emulator {
        id: "ra".to_string(),
        name: "RetroArch".to_string(),
        executable_path: "C:\\retroarch.exe".to_string(),
        working_dir: None,
        launch_args_template: r#"-f "{rom_path}""#.to_string(),
        file_extensions_json: r#"[".gb",".gbc",".gba"]"#.to_string(),
        preset_id: Some("retroarch".to_string()),
        auto_update_enabled: false,
        installed_version: None,
        platforms: None,
    };
    save_emulator(&conn, &emu).unwrap();

    let gb = DiscoveredGame {
        title: "Tetris".to_string(),
        launcher_type: "emulator".to_string(),
        external_app_id: Some("/roms/Tetris.gb".to_string()),
        edition_label: None,
        platform_label: "Nintendo Game Boy Advance".to_string(),
        emulator_id: Some("ra".to_string()),
        emulator_profile_id: None,
        rom_path: Some("/roms/Tetris.gb".to_string()),
        install_dir: Some("/roms".to_string()),
        executable_path: None,
        launch_uri: None,
        install_uri: None,
        launch_args: None,
        is_installed: true,
        install_size_bytes: None,
        release_date: None,
        controller_support: Some("controller".to_string()),
        multi_disc_group_key: None,
    };
    let gbc_locked = DiscoveredGame {
        title: "Pokemon Crystal".to_string(),
        external_app_id: Some("/roms/Pokemon Crystal.gbc".to_string()),
        rom_path: Some("/roms/Pokemon Crystal.gbc".to_string()),
        ..gb.clone()
    };

    let gb_id = upsert_discovered_game(&conn, &gb).unwrap().unwrap();
    let gbc_id = upsert_discovered_game(&conn, &gbc_locked).unwrap().unwrap();
    conn.execute(
        "UPDATE games SET generation_id = 'gen-custom', is_generation_manual_override = 1 WHERE id = ?1",
        params![gbc_id],
    )
    .unwrap();

    conn.execute(
        "DELETE FROM app_settings WHERE key = 'migrated_v0_13_repair_multi_platform_rom_labels'",
        [],
    )
    .unwrap();
    migrate_v0_13_repair_multi_platform_rom_labels(&conn).unwrap();

    let gb_platform: String = conn
        .query_row("SELECT platform_label FROM game_sources WHERE game_id = ?1", params![gb_id], |r| r.get(0))
        .unwrap();
    let gb_gen: Option<String> = conn
        .query_row("SELECT generation_id FROM games WHERE id = ?1", params![gb_id], |r| r.get(0))
        .unwrap();
    assert_eq!(gb_platform, "Nintendo Game Boy");
    assert_eq!(gb_gen.as_deref(), Some("gen-4"));

    let gbc_platform: String = conn
        .query_row("SELECT platform_label FROM game_sources WHERE game_id = ?1", params![gbc_id], |r| r.get(0))
        .unwrap();
    let gbc_gen: Option<String> = conn
        .query_row("SELECT generation_id FROM games WHERE id = ?1", params![gbc_id], |r| r.get(0))
        .unwrap();
    assert_eq!(gbc_platform, "Nintendo Game Boy Color");
    assert_eq!(gbc_gen.as_deref(), Some("gen-custom"));
}

#[test]
fn upsert_discovered_games_batch_updates_emulator_platform_and_generation_on_rescan() {
    let conn = Connection::open_in_memory().unwrap();
    init_schema(&conn).unwrap();
    let rules = crate::models::default_generations();

    let emu = Emulator {
        id: "ra".to_string(),
        name: "RetroArch".to_string(),
        executable_path: "C:\\retroarch.exe".to_string(),
        working_dir: None,
        launch_args_template: r#"-f "{rom_path}""#.to_string(),
        file_extensions_json: r#"[".gb",".gbc",".gba"]"#.to_string(),
        preset_id: Some("retroarch".to_string()),
        auto_update_enabled: false,
        installed_version: None,
        platforms: None,
    };
    save_emulator(&conn, &emu).unwrap();

    let initial = DiscoveredGame {
        title: "Pokemon Yellow".to_string(),
        launcher_type: "emulator".to_string(),
        external_app_id: Some("/roms/Pokemon Yellow.gbc".to_string()),
        edition_label: None,
        platform_label: "Nintendo Game Boy Advance".to_string(),
        emulator_id: Some("ra".to_string()),
        emulator_profile_id: None,
        rom_path: Some("/roms/Pokemon Yellow.gbc".to_string()),
        install_dir: Some("/roms".to_string()),
        executable_path: None,
        launch_uri: None,
        install_uri: None,
        launch_args: None,
        is_installed: true,
        install_size_bytes: None,
        release_date: None,
        controller_support: Some("controller".to_string()),
        multi_disc_group_key: None,
    };

    let (_, created) = upsert_discovered_games_batch(&conn, &[initial.clone()], &rules).unwrap();
    let gid = created[0].clone();

    let rescanned = DiscoveredGame {
        platform_label: "Nintendo Game Boy Color".to_string(),
        ..initial
    };
    upsert_discovered_games_batch(&conn, &[rescanned], &rules).unwrap();

    let plat: String = conn
        .query_row("SELECT platform_label FROM game_sources WHERE game_id = ?1", params![gid], |r| r.get(0))
        .unwrap();
    let gen: Option<String> = conn
        .query_row("SELECT generation_id FROM games WHERE id = ?1", params![gid], |r| r.get(0))
        .unwrap();
    assert_eq!(plat, "Nintendo Game Boy Color");
    assert_eq!(gen.as_deref(), Some("gen-5"));
}

#[test]
fn record_game_launched_auto_flips_unplayed_only() {
    let conn = open_in_memory().unwrap();
    for (id, status) in [
        ("g-unplayed", "unplayed"),
        ("g-playing", "playing"),
        ("g-completed", "completed"),
    ] {
        conn.execute(
            "INSERT INTO games (id, title, sort_title, controller_support, completion_status, is_favorite, is_hidden, added_at)
             VALUES (?1, ?1, ?1, 'km_only', ?2, 0, 0, '2026-01-01T00:00:00Z')",
            params![id, status],
        )
        .unwrap();
    }

    record_game_launched(&conn, "g-unplayed").unwrap();
    record_game_launched(&conn, "g-playing").unwrap();
    record_game_launched(&conn, "g-completed").unwrap();

    let status_of = |id: &str| -> String {
        conn.query_row(
            "SELECT completion_status FROM games WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )
        .unwrap()
    };
    let last_played_of = |id: &str| -> Option<String> {
        conn.query_row(
            "SELECT last_played_at FROM games WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )
        .unwrap()
    };

    assert_eq!(status_of("g-unplayed"), "playing");
    assert_eq!(status_of("g-playing"), "playing");
    assert_eq!(status_of("g-completed"), "completed");
    assert!(last_played_of("g-unplayed").is_some());
    assert!(last_played_of("g-playing").is_some());
    assert!(last_played_of("g-completed").is_some());
}

#[test]
fn migrate_v0_14_updates_is_idempotent() {
    let conn = Connection::open_in_memory().unwrap();
    init_schema(&conn).unwrap();

    conn.execute("DELETE FROM app_settings WHERE key = 'migrated_v0_14_updates'", [])
        .unwrap();
    conn.execute(
        "INSERT INTO games (id, title, sort_title, controller_support, completion_status, is_favorite, is_hidden, added_at)
         VALUES ('g1', 'Dropped Game', 'dropped game', 'km_only', 'dropped', 0, 0, '2026-01-01T00:00:00Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
        params![r#"{"cover_aspect_ratio":"3:4","source_metadata_routes":{"steam":{"primary":"steam","fallback":"igdb","artwork":"same"},"gog":{"primary":"gog","fallback":"steam","artwork":"same","logo_artwork":""},"emulator":{"primary":"igdb","fallback":"launchbox","artwork":"same","logo_artwork":"launchbox"}}}"#],
    )
    .unwrap();

    migrate_v0_14_updates(&conn).unwrap();

    let status: String = conn
        .query_row("SELECT completion_status FROM games WHERE id = 'g1'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(status, "unplayed");

    let settings = get_app_settings(&conn).unwrap();
    assert_eq!(settings.cover_aspect_ratio, "igdb");
    assert_eq!(
        settings.source_metadata_routes["steam"].logo_artwork.as_deref(),
        Some("steamgriddb")
    );
    assert_eq!(
        settings.source_metadata_routes["gog"].logo_artwork.as_deref(),
        Some("steamgriddb")
    );
    assert_eq!(
        settings.source_metadata_routes["emulator"].logo_artwork.as_deref(),
        Some("launchbox")
    );

    // Second run must be a no-op because marker key is set.
    conn.execute(
        "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
        params![r#"{"cover_aspect_ratio":"2:3","source_metadata_routes":{"steam":{"primary":"steam","fallback":"igdb","artwork":"same","logo_artwork":""}}}"#],
    )
    .unwrap();
    migrate_v0_14_updates(&conn).unwrap();
    let settings_after = get_app_settings(&conn).unwrap();
    assert_eq!(settings_after.cover_aspect_ratio, "2:3");
    assert_eq!(
        settings_after.source_metadata_routes["steam"].logo_artwork.as_deref(),
        Some("")
    );
}

#[test]
fn list_missing_file_sources_filters_uri_and_existing_paths() {
    let conn = open_in_memory().unwrap();
    let existing_file = std::env::temp_dir().join(format!("arcus_exists_{}.exe", Uuid::new_v4()));
    std::fs::write(&existing_file, b"ok").unwrap();
    let missing_file = std::env::temp_dir().join(format!("arcus_missing_{}.iso", Uuid::new_v4()));
    let _ = std::fs::remove_file(&missing_file);

    for (id, title) in [("g1", "Existing"), ("g2", "Missing ROM"), ("g3", "Steam URI")] {
        conn.execute(
            "INSERT INTO games (id, title, sort_title, controller_support, completion_status, is_favorite, is_hidden, added_at)
             VALUES (?1, ?2, ?2, 'km_only', 'unplayed', 0, 0, '2026-01-01T00:00:00Z')",
            params![id, title],
        )
        .unwrap();
    }
    conn.execute(
        "INSERT INTO game_sources (id, game_id, launcher_type, platform_label, executable_path)
         VALUES ('s1', 'g1', 'custom', 'PC', ?1)",
        params![existing_file.to_string_lossy().to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO game_sources (id, game_id, launcher_type, platform_label, rom_path)
         VALUES ('s2', 'g2', 'emulator', 'PS2', ?1)",
        params![missing_file.to_string_lossy().to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO game_sources (id, game_id, launcher_type, platform_label, executable_path)
         VALUES ('s3', 'g3', 'steam', 'PC', 'steam://rungameid/12345')",
        [],
    )
    .unwrap();

    let missing = list_missing_file_sources(&conn).unwrap();
    let _ = std::fs::remove_file(&existing_file);

    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].source_id, "s2");
    assert_eq!(missing[0].game_id, "g2");
    assert_eq!(missing[0].game_title, "Missing ROM");
    assert_eq!(missing[0].source_type, "emulator");
    assert_eq!(missing[0].platform, "PS2");
    assert_eq!(missing[0].executable_path, missing_file.to_string_lossy().to_string());
}

#[test]
fn daily_auto_backup_creates_dedups_forces_and_prunes() {
    let root = std::env::temp_dir().join(format!("arcus_backup_test_{}", Uuid::new_v4()));
    let db_file = root.join("arcus.db");
    let backup_dir = root.join("backups");
    std::fs::create_dir_all(&backup_dir).unwrap();

    let conn = open_db(&db_file).unwrap();
    conn.execute(
        "INSERT INTO games (id, title, sort_title, controller_support, completion_status, is_favorite, is_hidden, added_at)
         VALUES ('g1', 'Test Game', 'test game', 'km_only', 'unplayed', 0, 0, '2026-01-01T00:00:00Z')",
        [],
    )
    .unwrap();
    drop(conn);

    // Seed 6 older auto-backups so pruning to keep=5 is verified.
    for day in ["2025-01-01", "2025-01-02", "2025-01-03", "2025-01-04", "2025-01-05", "2025-01-06"] {
        std::fs::write(backup_dir.join(format!("arcus-auto-{day}.db")), b"old").unwrap();
    }

    let created = run_daily_auto_backup(&db_file, &backup_dir, 5, false).unwrap();
    assert!(created.is_some());
    let entry = created.unwrap();
    assert!(entry.size_bytes > 0);

    let listed = list_auto_backups(&backup_dir).unwrap();
    assert_eq!(listed.len(), 5);
    assert_eq!(listed[0].file_name, entry.file_name);

    // Dedup same day when force == false.
    let skipped = run_daily_auto_backup(&db_file, &backup_dir, 5, false).unwrap();
    assert!(skipped.is_none());

    // Overwrite when force == true.
    let forced = run_daily_auto_backup(&db_file, &backup_dir, 5, true).unwrap();
    assert!(forced.is_some());
    let listed_after_force = list_auto_backups(&backup_dir).unwrap();
    assert_eq!(listed_after_force.len(), 5);

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn run_daily_auto_backup_keep_zero_returns_none() {
    let root = std::env::temp_dir().join(format!("arcus_autobak_zero_{}", Uuid::new_v4()));
    let db_file = root.join("arcus.db");
    let backup_dir = root.join("backups");
    let conn = open_db(&db_file).unwrap();
    drop(conn);

    let res = run_daily_auto_backup(&db_file, &backup_dir, 0, true).unwrap();
    assert!(res.is_none());
    assert!(list_auto_backups(&backup_dir).unwrap().is_empty());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn wal_backup_and_restore_removes_stale_wal_and_rejects_corrupt() {
    let root = std::env::temp_dir().join(format!("arcus_wal_bak_{}", Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let db_file = root.join("arcus.db");
    let backup_file = root.join("arcus-backup.db");
    let corrupt_file = root.join("corrupt.db");
    let no_games_file = root.join("nogames.db");

    // Create a WAL database with a game written and committed (still potentially in WAL).
    let conn = open_db(&db_file).unwrap();
    conn.execute(
        "INSERT INTO games (id, title, sort_title, added_at) VALUES ('g1', 'Chrono Trigger', 'Chrono Trigger', '2026-01-01T00:00:00Z')",
        [],
    )
    .unwrap();

    // Backup while writer connection is still open in WAL mode.
    let bak_size = backup_database(&db_file, &backup_file).unwrap();
    assert!(bak_size > 0);
    drop(conn);

    // Corrupt source must be rejected.
    std::fs::write(&corrupt_file, b"not a sqlite database").unwrap();
    assert!(restore_database(&corrupt_file, &db_file).is_err());

    // Valid SQLite DB without `games` table must be rejected.
    {
        let ng = Connection::open(&no_games_file).unwrap();
        ng.execute("CREATE TABLE other (id INTEGER)", []).unwrap();
    }
    assert!(restore_database(&no_games_file, &db_file).is_err());

    // Place stale -wal and -shm sidecars and verify restore deletes them and restores data.
    let wal_path = append_path_suffix(&db_file, "-wal");
    let shm_path = append_path_suffix(&db_file, "-shm");
    std::fs::write(&wal_path, b"stale wal").unwrap();
    std::fs::write(&shm_path, b"stale shm").unwrap();

    let restored_size = restore_database(&backup_file, &db_file).unwrap();
    assert!(restored_size > 0);
    assert!(!wal_path.exists(), "stale -wal sidecar must be removed");
    assert!(!shm_path.exists(), "stale -shm sidecar must be removed");

    let conn_after = open_db(&db_file).unwrap();
    let title: String = conn_after
        .query_row("SELECT title FROM games WHERE id = 'g1'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(title, "Chrono Trigger");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn unlink_and_update_game_source_invariants() {
    let conn = open_in_memory().unwrap();
    conn.execute(
        "INSERT INTO games (id, title, sort_title, added_at) VALUES ('g1', 'Hades', 'Hades', '2026-01-01T00:00:00Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO game_sources (id, game_id, launcher_type, platform_label, is_installed, is_default)
         VALUES ('s1', 'g1', 'steam', 'PC', 1, 1)",
        [],
    )
    .unwrap();

    // Sole source cannot be unlinked.
    let err = unlink_game_source(&conn, "s1").unwrap_err();
    assert!(err.contains("only source"), "unexpected error: {err}");

    // Add second source (non-default).
    conn.execute(
        "INSERT INTO game_sources (id, game_id, launcher_type, platform_label, is_installed, is_default)
         VALUES ('s2', 'g1', 'epic', 'PC', 1, 0)",
        [],
    )
    .unwrap();

    // set_default_game_source with invalid ID must NOT clear s1's default flag.
    assert!(set_default_game_source(&conn, "g1", "nonexistent").is_err());
    let s1_def: i32 = conn
        .query_row("SELECT is_default FROM game_sources WHERE id = 's1'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(s1_def, 1);

    // update_game_source setting s2 as default must clear s1.
    let s2 = GameSource {
        id: "s2".into(),
        game_id: "g1".into(),
        launcher_type: "epic".into(),
        external_app_id: None,
        edition_label: None,
        platform_label: "PC".into(),
        emulator_id: None,
        emulator_profile_id: None,
        rom_path: None,
        install_dir: None,
        executable_path: None,
        launch_uri: None,
        install_uri: None,
        launch_args: None,
        is_installed: true,
        is_default: true,
        install_size_bytes: None,
        skip_launcher_override: None,
    };
    update_game_source(&conn, &s2).unwrap();
    let s1_def_after: i32 = conn
        .query_row("SELECT is_default FROM game_sources WHERE id = 's1'", [], |r| r.get(0))
        .unwrap();
    let s2_def_after: i32 = conn
        .query_row("SELECT is_default FROM game_sources WHERE id = 's2'", [], |r| r.get(0))
        .unwrap();
    assert_eq!((s1_def_after, s2_def_after), (0, 1));

    // Unlinking default s2 must promote remaining sibling s1 to default.
    unlink_game_source(&conn, "s2").unwrap();
    let s1_promoted: i32 = conn
        .query_row("SELECT is_default FROM game_sources WHERE id = 's1'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(s1_promoted, 1);
}

#[test]
fn migrate_v0_14_1_updates_is_idempotent() {
    let conn = open_in_memory().unwrap();
    conn.execute(
        "DELETE FROM app_settings WHERE key = 'migrated_v0_14_1_updates'",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO categories (id, name, is_smart_filter, filter_rules_json, pin_to_home)
         VALUES ('cat-dropped', 'Dropped', 1, '{\"completion_statuses\":[\"dropped\"]}', 0)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO categories (id, name, is_smart_filter, filter_rules_json, pin_to_home)
         VALUES ('cat-keep', 'Completed', 1, '{\"completion_statuses\":[\"completed\"]}', 0)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO emulators (id, name, executable_path, launch_args_template, file_extensions_json, preset_id, auto_update_enabled)
         VALUES ('vita3k', 'Vita3K', 'C:/Vita3K/Vita3K.exe', '--fullscreen \"{rom_path}\"', '[\".vpk\"]', 'vita3k', 1)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO emulator_platforms (id, emulator_id, platform_name, rom_folders_json, scan_subfolders, group_multi_disc, exclude_patterns_json, launch_args_template)
         VALUES ('ep-vita', 'vita3k', 'PS Vita', '[]', 1, 0, '[]', '--fullscreen \"{rom_path}\"')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO emulators (id, name, executable_path, launch_args_template, file_extensions_json, preset_id, auto_update_enabled)
         VALUES ('vita3k-custom', 'Vita3K Custom', 'C:/Vita3K/Vita3K.exe', '--custom \"{rom_path}\"', '[\".vpk\"]', 'vita3k', 1)",
        [],
    )
    .unwrap();

    migrate_v0_14_1_updates(&conn).unwrap();

    let dropped_exists: i64 = conn
        .query_row("SELECT COUNT(*) FROM categories WHERE id = 'cat-dropped'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(dropped_exists, 0);
    let keep_exists: i64 = conn
        .query_row("SELECT COUNT(*) FROM categories WHERE id = 'cat-keep'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(keep_exists, 1);

    let vita_args: String = conn
        .query_row("SELECT launch_args_template FROM emulators WHERE id = 'vita3k'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(vita_args, "-r \"{title_id}\"");
    let vita_plat_args: String = conn
        .query_row("SELECT launch_args_template FROM emulator_platforms WHERE id = 'ep-vita'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(vita_plat_args, "-r \"{title_id}\"");
    let custom_args: String = conn
        .query_row("SELECT launch_args_template FROM emulators WHERE id = 'vita3k-custom'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(custom_args, "--custom \"{rom_path}\"");

    // Running again must be a no-op (idempotent).
    migrate_v0_14_1_updates(&conn).unwrap();
    let vita_args_again: String = conn
        .query_row("SELECT launch_args_template FROM emulators WHERE id = 'vita3k'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(vita_args_again, "-r \"{title_id}\"");
}

#[test]
fn multi_disc_unicode_and_group_key_db2_01() {
    let conn = open_in_memory().unwrap();
    conn.execute(
        "INSERT INTO emulators (id, name, executable_path, launch_args_template, file_extensions_json, preset_id, auto_update_enabled)
         VALUES ('pcsx2', 'PCSX2', 'pcsx2.exe', '\"{rom_path}\"', '[\".iso\"]', 'pcsx2', 0)",
        [],
    )
    .unwrap();
    let d1 = DiscoveredGame {
        title: "Ōkami".to_string(),
        launcher_type: "emulator".to_string(),
        external_app_id: Some("C:\\roms\\Ōkami (Disc 1).iso".to_string()),
        edition_label: None,
        platform_label: "PlayStation 2".to_string(),
        emulator_id: Some("pcsx2".to_string()),
        emulator_profile_id: None,
        rom_path: Some("C:\\roms\\Ōkami (Disc 1).iso".to_string()),
        install_dir: Some("C:\\roms".to_string()),
        executable_path: None,
        launch_uri: None,
        install_uri: None,
        launch_args: None,
        is_installed: true,
        install_size_bytes: None,
        release_date: None,
        controller_support: Some("controller".to_string()),
        multi_disc_group_key: Some("pcsx2|ōkami".to_string()),
    };
    let d2 = DiscoveredGame {
        title: "ōkami".to_string(),
        external_app_id: Some("C:\\roms\\Ōkami (Disc 2).iso".to_string()),
        rom_path: Some("C:\\roms\\Ōkami (Disc 2).iso".to_string()),
        edition_label: Some("Disc 2".to_string()),
        ..d1.clone()
    };
    let g1 = upsert_discovered_game(&conn, &d1).unwrap().unwrap();
    let g2 = upsert_discovered_game(&conn, &d2).unwrap().unwrap();
    assert_eq!(g1, g2);
    assert_eq!(list_sources_for_game(&conn, &g1).unwrap().len(), 2);
}

#[test]
fn upsert_case_insensitive_rom_and_blank_id_db2_02() {
    let conn = open_in_memory().unwrap();
    let g1 = DiscoveredGame {
        title: "Halo".to_string(),
        launcher_type: "xbox".to_string(),
        external_app_id: Some("Microsoft.HaloInfinite_8wekyb3d8bbwe".to_string()),
        edition_label: None,
        platform_label: "PC".to_string(),
        emulator_id: None,
        emulator_profile_id: None,
        rom_path: None,
        install_dir: None,
        executable_path: None,
        launch_uri: None,
        install_uri: None,
        launch_args: None,
        is_installed: true,
        install_size_bytes: None,
        release_date: None,
        controller_support: None,
        multi_disc_group_key: None,
    };
    let g1_lower = DiscoveredGame {
        external_app_id: Some("microsoft.haloinfinite_8wekyb3d8bbwe".to_string()),
        ..g1.clone()
    };
    let id1 = upsert_discovered_game(&conn, &g1).unwrap().unwrap();
    let id2 = upsert_discovered_game(&conn, &g1_lower).unwrap().unwrap();
    assert_eq!(id1, id2);

    // Blank external_app_id should not collide with another blank external_app_id game.
    let b1 = DiscoveredGame {
        title: "Game A".to_string(),
        external_app_id: Some("   ".to_string()),
        ..g1.clone()
    };
    let b2 = DiscoveredGame {
        title: "Game B".to_string(),
        external_app_id: Some("".to_string()),
        ..g1
    };
    let bid1 = upsert_discovered_game(&conn, &b1).unwrap().unwrap();
    let bid2 = upsert_discovered_game(&conn, &b2).unwrap().unwrap();
    assert_ne!(bid1, bid2);
}

#[test]
fn backup_database_rejects_same_path_db2_03() {
    let dir = std::env::temp_dir().join(format!("arcus_db2_03_{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let db_file = dir.join("arcus.db");
    let conn = Connection::open(&db_file).unwrap();
    init_schema(&conn).unwrap();
    drop(conn);

    let err = backup_database(&db_file, &db_file).unwrap_err();
    assert!(err.contains("same file"), "unexpected error: {err}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn migrate_v0_13_4do_preserves_core_flag_db2_04() {
    let conn = open_in_memory().unwrap();
    conn.execute(
        "INSERT INTO emulators (id, name, executable_path, launch_args_template, file_extensions_json, preset_id, auto_update_enabled)
         VALUES ('ra-3do', 'RetroArch', 'C:\\retroarch.exe', '-L \".\\cores\\4do_libretro.dll\" \"{rom_path}\"', '[\".iso\"]', 'retroarch', 0)",
        [],
    )
    .unwrap();
    conn.execute(
        "DELETE FROM app_settings WHERE key = 'migrated_v0_13_emulator_args'",
        [],
    )
    .unwrap();
    migrate_v0_13_emulator_args(&conn).unwrap();

    let args: String = conn
        .query_row(
            "SELECT launch_args_template FROM emulators WHERE id = 'ra-3do'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(args.contains("4do_libretro.dll"), "lost -L core flag: {args}");
    assert!(args.starts_with("-f "), "missing -f prefix: {args}");
}

#[test]
fn franchise_assignment_preserves_subcollections_and_sanitizes_tm_db2_07_08() {
    let conn = open_in_memory().unwrap();
    let top = create_series(&conn, "BioShock", None, None, None, false).unwrap();
    let sub = create_series(&conn, "Infinite Era", Some(&top.id), None, None, false).unwrap();

    let g1 = create_manual_game(
        &conn,
        &CreateManualGameRequest {
            title: "BioShock Infinite".into(),
            executable_path: "/g/bsi.exe".into(),
            launch_args: None,
            working_dir: None,
            platform_label: Some("PC".into()),
            series_id: Some(sub.id.clone()),
            launcher_type: None,
            external_app_id: None,
        },
    )
    .unwrap();
    conn.execute(
        "UPDATE games SET franchise = 'BioShock™' WHERE id = ?1",
        params![g1.id],
    )
    .unwrap();

    let g2 = create_manual_game(
        &conn,
        &CreateManualGameRequest {
            title: "BioShock".into(),
            executable_path: "/g/bs1.exe".into(),
            launch_args: None,
            working_dir: None,
            platform_label: Some("PC".into()),
            series_id: None,
            launcher_type: None,
            external_app_id: None,
        },
    )
    .unwrap();
    conn.execute(
        "UPDATE games SET franchise = 'BioShock' WHERE id = ?1",
        params![g2.id],
    )
    .unwrap();

    let assigned = assign_game_to_franchise_collection(&conn, &g2.id, "BioShock™")
        .unwrap()
        .unwrap();
    // Should reuse existing "BioShock Collection", not create a duplicate.
    assert_eq!(assigned, top.id);
    // g1 must remain inside its sub-collection!
    let g1_after = get_game(&conn, &g1.id).unwrap().unwrap();
    assert_eq!(g1_after.series_id.as_deref(), Some(sub.id.as_str()));
    assert_eq!(list_series(&conn).unwrap().len(), 2);
}

#[test]
fn recently_played_excludes_hidden_db2_12() {
    let conn = open_in_memory().unwrap();
    let g_vis = create_manual_game(
        &conn,
        &CreateManualGameRequest {
            title: "Visible".into(),
            executable_path: "/g/vis.exe".into(),
            launch_args: None,
            working_dir: None,
            platform_label: Some("PC".into()),
            series_id: None,
            launcher_type: None,
            external_app_id: None,
        },
    )
    .unwrap();
    let g_hid = create_manual_game(
        &conn,
        &CreateManualGameRequest {
            title: "Hidden".into(),
            executable_path: "/g/hid.exe".into(),
            launch_args: None,
            working_dir: None,
            platform_label: Some("PC".into()),
            series_id: None,
            launcher_type: None,
            external_app_id: None,
        },
    )
    .unwrap();
    record_game_launched(&conn, &g_vis.id).unwrap();
    record_game_launched(&conn, &g_hid.id).unwrap();
    conn.execute("UPDATE games SET is_hidden = 1 WHERE id = ?1", params![g_hid.id])
        .unwrap();

    let recent = list_recently_played_games(&conn, 10).unwrap();
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].id, g_vis.id);
}

#[test]
fn save_emulator_avoids_pk_collision_across_emulators_db2_15() {
    let conn = open_in_memory().unwrap();
    let p = EmulatorPlatform {
        id: "shared-plat-id".into(),
        emulator_id: "emu-a".into(),
        platform_name: "SNES".into(),
        rom_folders_json: "[]".into(),
        scan_subfolders: false,
        group_multi_disc: false,
        exclude_patterns_json: "[]".into(),
        profile_name: None,
        launch_args_template: None,
        file_extensions_json: None,
    };
    let emu_a = Emulator {
        id: "emu-a".into(),
        name: "Emu A".into(),
        executable_path: "a.exe".into(),
        working_dir: None,
        launch_args_template: "\"{rom_path}\"".into(),
        file_extensions_json: "[]".into(),
        preset_id: None,
        auto_update_enabled: false,
        installed_version: None,
        platforms: Some(vec![p.clone()]),
    };
    let emu_b = Emulator {
        id: "emu-b".into(),
        name: "Emu B".into(),
        executable_path: "b.exe".into(),
        platforms: Some(vec![EmulatorPlatform {
            emulator_id: "emu-b".into(),
            ..p
        }]),
        ..emu_a.clone()
    };
    save_emulator(&conn, &emu_a).unwrap();
    let saved_b = save_emulator(&conn, &emu_b).unwrap();
    let b_plats = saved_b.platforms.unwrap();
    assert_eq!(b_plats.len(), 1);
    assert_ne!(b_plats[0].id, "shared-plat-id");
}

#[test]
fn migrate_v0_14_1_strips_dropped_from_combined_smart_category_db2_21() {
    let conn = open_in_memory().unwrap();
    let cat = create_category(
        &conn,
        "Backlog",
        true,
        Some(r#"["unplayed","dropped"]"#),
        false,
    )
    .unwrap();
    conn.execute(
        "DELETE FROM app_settings WHERE key = 'migrated_v0_14_1_updates'",
        [],
    )
    .unwrap();
    migrate_v0_14_1_updates(&conn).unwrap();

    let rules: String = conn
        .query_row(
            "SELECT filter_rules_json FROM categories WHERE id = ?1",
            params![cat.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rules, r#"["unplayed"]"#);
}

#[test]
fn patch_app_settings_preserves_backend_owned_keys_conf_01() {
    let conn = open_in_memory().unwrap();
    let mut s = AppSettings::default();
    s.custom_platform_banners.insert("SNES".into(), "custom.webp".into());
    let st = s.stores.entry("steam".into()).or_default();
    st.enabled = false;
    st.last_synced_at = Some("2026-01-01T00:00:00Z".into());
    save_app_settings(&conn, &s).unwrap();

    let patched = patch_app_settings(
        &conn,
        &serde_json::json!({
            "stores": { "steam": { "enabled": true } }
        }),
    )
    .unwrap();
    assert!(patched.stores["steam"].enabled);
    assert_eq!(
        patched.custom_platform_banners.get("SNES").map(String::as_str),
        Some("custom.webp")
    );
}

#[test]
fn patch_game_source_updates_only_supplied_fields_and_generation_conf_09() {
    let conn = open_in_memory().unwrap();
    conn.execute(
        "INSERT INTO emulators (id, name, executable_path, launch_args_template, file_extensions_json, preset_id, auto_update_enabled)
         VALUES ('emu-1', 'Emu 1', 'e1.exe', '\"{rom_path}\"', '[\".sfc\"]', NULL, 0),
                ('emu-2', 'Emu 2', 'e2.exe', '\"{rom_path}\"', '[\".iso\"]', NULL, 0)",
        [],
    )
    .unwrap();
    let d = DiscoveredGame {
        title: "Chrono Trigger".into(),
        launcher_type: "emulator".into(),
        external_app_id: Some("C:\\roms\\ct.sfc".into()),
        edition_label: Some("USA".into()),
        platform_label: "SNES".into(),
        emulator_id: Some("emu-1".into()),
        emulator_profile_id: None,
        rom_path: Some("C:\\roms\\ct.sfc".into()),
        install_dir: Some("C:\\roms".into()),
        executable_path: Some("C:\\emu\\snes.exe".into()),
        launch_uri: None,
        install_uri: None,
        launch_args: Some("-f".into()),
        is_installed: true,
        install_size_bytes: None,
        release_date: None,
        controller_support: Some("controller".into()),
        multi_disc_group_key: None,
    };
    let gid = upsert_discovered_game(&conn, &d).unwrap().unwrap();
    let src = list_sources_for_game(&conn, &gid).unwrap().remove(0);

    let patch: crate::models::GameSourcePatch = serde_json::from_value(serde_json::json!({
        "emulator_id": "emu-2",
        "platform_label": "PlayStation 2"
    }))
    .unwrap();
    let updated = patch_game_source(&conn, &src.id, &patch).unwrap();
    assert_eq!(updated.emulator_id.as_deref(), Some("emu-2"));
    assert_eq!(updated.platform_label, "PlayStation 2");
    // Untouched fields preserved
    assert_eq!(updated.edition_label.as_deref(), Some("USA"));
    assert_eq!(updated.launch_args.as_deref(), Some("-f"));
    // Generation recomputed from SNES (gen-4) -> PS2 (gen-6)
    let g_after = get_game(&conn, &gid).unwrap().unwrap();
    assert_eq!(g_after.generation_id.as_deref(), Some("gen-6"));
}

#[test]
fn db01_search_games_fts_splits_punctuation() {
    let conn = open_in_memory().unwrap();
    conn.execute(
        "INSERT INTO games (id, title, sort_title, controller_support, completion_status, is_favorite, is_hidden, added_at)
         VALUES ('g1', 'Half-Life 2', 'Half-Life 2', 'km_only', 'unplayed', 0, 0, '2026-01-01T00:00:00Z')",
        [],
    )
    .unwrap();
    let hits = search_games_fts(&conn, "Half-Life").unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, "g1");
}

#[test]
fn db04_init_schema_rebuilds_empty_fts_for_existing_games() {
    let conn = Connection::open_in_memory().unwrap();
    configure_connection(&conn).unwrap();
    conn.execute_batch(
        "CREATE TABLE games (
            id TEXT PRIMARY KEY,
            series_id TEXT NULL,
            series_position INTEGER NOT NULL DEFAULT 0,
            title TEXT NOT NULL,
            sort_title TEXT NOT NULL,
            description TEXT NULL,
            release_date TEXT NULL,
            developer TEXT NULL,
            publisher TEXT NULL,
            controller_support TEXT NOT NULL DEFAULT 'km_only',
            completion_status TEXT NOT NULL DEFAULT 'unplayed',
            is_favorite INTEGER NOT NULL DEFAULT 0,
            is_hidden INTEGER NOT NULL DEFAULT 0,
            poster_path TEXT NULL,
            hero_path TEXT NULL,
            logo_path TEXT NULL,
            metadata_json TEXT NULL,
            added_at TEXT NOT NULL,
            is_series_manual_override INTEGER NOT NULL DEFAULT 0
        );
        INSERT INTO games (id, title, sort_title, added_at)
        VALUES ('legacy-1', 'Chrono Trigger', 'Chrono Trigger', '2024-01-01T00:00:00Z');",
    )
    .unwrap();
    init_schema(&conn).unwrap();
    let hits = search_games_fts(&conn, "Chrono").unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, "legacy-1");
}

#[test]
fn db06_migrate_split_cross_source_skips_multi_disc_same_launcher() {
    let conn = open_in_memory().unwrap();
    conn.execute(
        "DELETE FROM app_settings WHERE key = 'migrated_split_cross_source_games_v1'",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO games (id, title, sort_title, controller_support, completion_status, is_favorite, is_hidden, added_at)
         VALUES ('ff7', 'Final Fantasy VII', 'Final Fantasy VII', 'controller', 'unplayed', 0, 0, '2026-01-01T00:00:00Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO game_sources (id, game_id, launcher_type, platform_label, edition_label, is_installed, is_default)
         VALUES ('s1', 'ff7', 'emulator', 'PlayStation', 'Disc 1', 1, 1),
                ('s2', 'ff7', 'emulator', 'PlayStation', 'Disc 2', 1, 0)",
        [],
    )
    .unwrap();
    migrate_split_cross_source_games_v1(&conn).unwrap();
    let game_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM games", [], |r| r.get(0))
        .unwrap();
    assert_eq!(game_count, 1);
}

#[test]
fn db08_update_series_rejects_self_parent_and_cycle() {
    let conn = open_in_memory().unwrap();
    let a = create_series(&conn, "Series A", None, None, None, false).unwrap();
    let mut b = create_series(&conn, "Series B", Some(&a.id), None, None, false).unwrap();
    let c = create_series(&conn, "Series C", Some(&b.id), None, None, false).unwrap();

    let mut self_parent = a.clone();
    self_parent.parent_series_id = Some(a.id.clone());
    assert!(update_series(&conn, &self_parent).is_err());

    let mut cyclic = a.clone();
    cyclic.parent_series_id = Some(c.id.clone());
    assert!(update_series(&conn, &cyclic).is_err());

    // Valid reparent succeeds
    b.parent_series_id = None;
    assert!(update_series(&conn, &b).is_ok());
}

#[test]
fn db09_migrate_v0_14_1_preserves_manual_dropped_category() {
    let conn = open_in_memory().unwrap();
    conn.execute(
        "DELETE FROM app_settings WHERE key = 'migrated_v0_14_1_updates'",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO categories (id, name, is_smart_filter, filter_rules_json, pin_to_home)
         VALUES ('cat-manual', 'Dropped', 0, NULL, 0),
                ('cat-smart', 'Dropped', 1, '[\"dropped\"]', 0)",
        [],
    )
    .unwrap();
    migrate_v0_14_1_updates(&conn).unwrap();
    let manual_exists: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM categories WHERE id = 'cat-manual')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let smart_exists: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM categories WHERE id = 'cat-smart')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(manual_exists);
    assert!(!smart_exists);
}

#[test]
fn db10_delete_unused_series_counts_deep_descendants() {
    let conn = open_in_memory().unwrap();
    let root = create_series(&conn, "Root", None, None, None, false).unwrap();
    let mid = create_series(&conn, "Mid", Some(&root.id), None, None, false).unwrap();
    let leaf = create_series(&conn, "Leaf", Some(&mid.id), None, None, false).unwrap();
    conn.execute(
        "INSERT INTO games (id, series_id, title, sort_title, controller_support, completion_status, is_favorite, is_hidden, added_at)
         VALUES ('g1', ?1, 'G1', 'G1', 'km_only', 'unplayed', 0, 0, '2026-01-01T00:00:00Z'),
                ('g2', ?1, 'G2', 'G2', 'km_only', 'unplayed', 0, 0, '2026-01-01T00:00:00Z')",
        params![leaf.id],
    )
    .unwrap();
    let deleted = delete_unused_series(&conn).unwrap();
    assert_eq!(deleted, 0);
    let remaining: i64 = conn
        .query_row("SELECT COUNT(*) FROM series", [], |r| r.get(0))
        .unwrap();
    assert_eq!(remaining, 3);
}

#[test]
fn db11_is_auto_backup_filename_strict() {
    assert!(is_auto_backup_filename("arcus-auto-2026-12-30.db"));
    assert!(!is_auto_backup_filename("arcus-auto-2026-02-31.db"));
    assert!(!is_auto_backup_filename("arcus-auto-2026-12-30-extra.db"));
    assert!(!is_auto_backup_filename("arcus-auto-backup.db"));
    assert!(!is_auto_backup_filename("arcus-auto-2026-12-3.db"));
}

#[test]
fn db12_list_missing_file_sources_filters_and_resolves() {
    let conn = open_in_memory().unwrap();
    conn.execute(
        "INSERT INTO games (id, title, sort_title, controller_support, completion_status, is_favorite, is_hidden, added_at)
         VALUES ('g1', 'Uninstalled', 'Uninstalled', 'km_only', 'unplayed', 0, 0, '2026-01-01T00:00:00Z'),
                ('g2', 'Shell App', 'Shell App', 'km_only', 'unplayed', 0, 0, '2026-01-01T00:00:00Z'),
                ('g3', 'Missing Quoted', 'Missing Quoted', 'km_only', 'unplayed', 0, 0, '2026-01-01T00:00:00Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO game_sources (id, game_id, launcher_type, platform_label, executable_path, is_installed, is_default)
         VALUES ('s1', 'g1', 'steam', 'PC', '/nonexistent/uninstalled.exe', 0, 1),
                ('s2', 'g2', 'xbox', 'PC', 'shell:AppsFolder\\Some.App!Game', 1, 1),
                ('s3', 'g3', 'custom', 'PC', '\"/nonexistent/quoted.exe\"', 1, 1)",
        [],
    )
    .unwrap();
    let missing = list_missing_file_sources(&conn).unwrap();
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].source_id, "s3");
    assert_eq!(missing[0].executable_path, "/nonexistent/quoted.exe");
}

#[test]
fn db14_assign_game_to_franchise_collection_excludes_manual_override_from_count() {
    let conn = open_in_memory().unwrap();
    conn.execute(
        "INSERT INTO games (id, title, sort_title, franchise, is_series_manual_override, controller_support, completion_status, is_favorite, is_hidden, added_at)
         VALUES ('g1', 'Halo CE', 'Halo CE', 'Halo', 0, 'km_only', 'unplayed', 0, 0, '2026-01-01T00:00:00Z'),
                ('g2', 'Halo 2', 'Halo 2', 'Halo', 1, 'km_only', 'unplayed', 0, 0, '2026-01-01T00:00:00Z')",
        [],
    )
    .unwrap();
    let created = assign_game_to_franchise_collection(&conn, "g1", "Halo").unwrap();
    assert!(created.is_none());
}

#[test]
fn db24_member_posters_exclude_hidden_and_sort_null_release_last() {
    let conn = open_in_memory().unwrap();
    let s = create_series(&conn, "Test Series", None, None, None, false).unwrap();
    let cat = create_category(&conn, "Test Cat", false, None, false).unwrap();
    conn.execute(
        "INSERT INTO games (id, series_id, series_position, title, sort_title, release_date, poster_path, is_hidden, controller_support, completion_status, is_favorite, added_at)
         VALUES ('g-null', ?1, 0, 'No Date', 'No Date', NULL, 'null.webp', 0, 'km_only', 'unplayed', 0, '2026-01-01T00:00:00Z'),
                ('g-1999', ?1, 1, 'Old', 'Old', '1999-01-01', '1999.webp', 0, 'km_only', 'unplayed', 0, '2026-01-01T00:00:00Z'),
                ('g-hid', ?1, 2, 'Hidden', 'Hidden', '1995-01-01', 'hid.webp', 1, 'km_only', 'unplayed', 0, '2026-01-01T00:00:00Z')",
        params![s.id],
    )
    .unwrap();
    add_games_to_category(&conn, &cat.id, &["g-null".into(), "g-1999".into(), "g-hid".into()])
        .unwrap();
    let sp = get_series_member_posters(&conn, &s.id, 10).unwrap();
    assert_eq!(sp, vec!["1999.webp", "null.webp"]);
    let cp = get_category_member_posters(&conn, &cat.id, 10).unwrap();
    assert_eq!(cp, vec!["null.webp", "1999.webp"]);
}

#[test]
fn db29_save_and_delete_emulator_clear_stale_profile_ids() {
    let conn = open_in_memory().unwrap();
    let emu = Emulator {
        id: "emu-test".into(),
        name: "RetroArch".into(),
        executable_path: "/bin/ra".into(),
        working_dir: None,
        launch_args_template: "\"{rom_path}\"".into(),
        file_extensions_json: "[]".into(),
        preset_id: None,
        auto_update_enabled: false,
        installed_version: None,
        platforms: Some(vec![EmulatorPlatform {
            id: "prof-a".into(),
            emulator_id: "emu-test".into(),
            platform_name: "SNES".into(),
            rom_folders_json: "[]".into(),
            scan_subfolders: false,
            group_multi_disc: true,
            exclude_patterns_json: "[]".into(),
            profile_name: Some("Profile A".into()),
            launch_args_template: None,
            file_extensions_json: None,
        }]),
    };
    save_emulator(&conn, &emu).unwrap();
    conn.execute(
        "INSERT INTO games (id, title, sort_title, controller_support, completion_status, is_favorite, is_hidden, added_at)
         VALUES ('g1', 'SMW', 'SMW', 'controller', 'unplayed', 0, 0, '2026-01-01T00:00:00Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO game_sources (id, game_id, launcher_type, platform_label, emulator_id, emulator_profile_id, is_installed, is_default)
         VALUES ('s1', 'g1', 'emulator', 'SNES', 'emu-test', 'prof-a', 1, 1)",
        [],
    )
    .unwrap();

    // Save emulator with prof-a removed -> emulator_profile_id cleared to NULL
    let mut emu_no_prof = emu.clone();
    emu_no_prof.platforms = Some(vec![]);
    save_emulator(&conn, &emu_no_prof).unwrap();
    let prof_after_save: Option<String> = conn
        .query_row(
            "SELECT emulator_profile_id FROM game_sources WHERE id = 's1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(prof_after_save, None);

    // Re-set prof and delete emulator -> emulator_profile_id cleared to NULL
    conn.execute(
        "UPDATE game_sources SET emulator_profile_id = 'prof-a' WHERE id = 's1'",
        [],
    )
    .unwrap();
    delete_emulator(&conn, "emu-test").unwrap();
    let prof_after_del: Option<String> = conn
        .query_row(
            "SELECT emulator_profile_id FROM game_sources WHERE id = 's1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(prof_after_del, None);
}

#[test]
fn delete_category_prunes_sidebar_layout_hidden_categories() {
    let conn = Connection::open_in_memory().unwrap();
    init_schema(&conn).unwrap();

    conn.execute(
        "INSERT INTO categories (id, name, is_smart_filter) VALUES ('cat-keep', 'Keep', 0)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO categories (id, name, is_smart_filter) VALUES ('cat-del', 'Delete Me', 0)",
        [],
    )
    .unwrap();
    let settings_json = serde_json::json!({
        "sidebar_layout": {
            "hidden_categories": ["cat-keep", "cat-del"],
            "pinned_categories": ["cat-del", "cat-keep"],
            "category_order": ["cat-keep", "cat-del"]
        }
    })
    .to_string();
    conn.execute(
        "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
        params![settings_json],
    )
    .unwrap();

    delete_category(&conn, "cat-del").unwrap();

    let err = delete_category(&conn, "cat-del").unwrap_err();
    assert!(err.contains("Category not found: cat-del"));

    let saved: String = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'app_settings'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let val: serde_json::Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(
        val["sidebar_layout"]["hidden_categories"],
        serde_json::json!(["cat-keep"])
    );
    assert_eq!(
        val["sidebar_layout"]["pinned_categories"],
        serde_json::json!(["cat-keep"])
    );
    assert_eq!(
        val["sidebar_layout"]["category_order"],
        serde_json::json!(["cat-keep"])
    );
}

#[test]
fn migrate_v0_14_4_updates_prunes_and_normalizes_idempotently() {
    let conn = Connection::open_in_memory().unwrap();
    init_schema(&conn).unwrap();

    // Reset migration marker so we can simulate a pre-v0.14.4 database.
    conn.execute(
        "DELETE FROM app_settings WHERE key = 'migrated_v0_14_4_updates'",
        [],
    )
    .unwrap();

    conn.execute(
        "INSERT INTO categories (id, name, is_smart_filter) VALUES ('cat-valid', 'Valid', 0)",
        [],
    )
    .unwrap();
    let settings_json = serde_json::json!({
        "sidebar_layout": {
            "hidden_categories": ["cat-valid", "cat-orphan-uuid"],
            "categories_order": ["cat-valid", "cat-orphan-uuid"],
            "pinned_categories": ["cat-valid", "cat-orphan-uuid"],
            "category_order": ["cat-valid", "cat-orphan-uuid"],
            "nav_order": ["home", "library", "collections"],
            "hidden_nav": ["favorites"],
            "sources_order": ["steam", "gog"],
            "hidden_sources": ["epic"]
        }
    })
    .to_string();
    conn.execute(
        "INSERT OR REPLACE INTO app_settings (key, value_json) VALUES ('app_settings', ?1)",
        params![settings_json],
    )
    .unwrap();

    conn.execute(
        "INSERT INTO games (id, title, sort_title, release_date, controller_support, completion_status, is_favorite, is_hidden, added_at)
         VALUES ('g-dmy', 'Game DMY', 'Game DMY', '3 Aug, 2020', 'none', 'unplayed', 0, 0, '2026-01-01T00:00:00Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO games (id, title, sort_title, release_date, controller_support, completion_status, is_favorite, is_hidden, added_at)
         VALUES ('g-dot', 'Game Dot', 'Game Dot', '2008.04.08', 'none', 'unplayed', 0, 0, '2026-01-01T00:00:00Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO games (id, title, sort_title, release_date, controller_support, completion_status, is_favorite, is_hidden, added_at)
         VALUES ('g-iso', 'Game ISO', 'Game ISO', '2021-11-05', 'none', 'unplayed', 0, 0, '2026-01-01T00:00:00Z')",
        [],
    )
    .unwrap();

    migrate_v0_14_4_updates(&conn).unwrap();

    let saved: String = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'app_settings'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let val: serde_json::Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(
        val["sidebar_layout"]["hidden_categories"],
        serde_json::json!(["cat-valid"])
    );
    assert_eq!(
        val["sidebar_layout"]["categories_order"],
        serde_json::json!(["cat-valid"])
    );
    assert_eq!(
        val["sidebar_layout"]["pinned_categories"],
        serde_json::json!(["cat-valid"])
    );
    assert_eq!(
        val["sidebar_layout"]["category_order"],
        serde_json::json!(["cat-valid"])
    );
    // DB-01: Non-category arrays must survive intact.
    assert_eq!(
        val["sidebar_layout"]["nav_order"],
        serde_json::json!(["home", "library", "collections"])
    );
    assert_eq!(
        val["sidebar_layout"]["hidden_nav"],
        serde_json::json!(["favorites"])
    );
    assert_eq!(
        val["sidebar_layout"]["sources_order"],
        serde_json::json!(["steam", "gog"])
    );
    assert_eq!(
        val["sidebar_layout"]["hidden_sources"],
        serde_json::json!(["epic"])
    );

    let get_rd = |id: &str| -> String {
        conn.query_row(
            "SELECT release_date FROM games WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(get_rd("g-dmy"), "2020-08-03");
    assert_eq!(get_rd("g-dot"), "2008-04-08");
    assert_eq!(get_rd("g-iso"), "2021-11-05");

    let marker: String = conn
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'migrated_v0_14_4_updates'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(marker, "true");

    // Re-running migration must be a no-op (gated by marker).
    conn.execute(
        "UPDATE games SET release_date = '1 Jan, 1999' WHERE id = 'g-iso'",
        [],
    )
    .unwrap();
    migrate_v0_14_4_updates(&conn).unwrap();
    assert_eq!(get_rd("g-iso"), "1 Jan, 1999");
}

#[test]
fn db02_patch_app_settings_rejects_invalid_value_without_resetting() {
    let conn = open_in_memory().unwrap();
    let mut initial = AppSettings::default();
    initial.close_to_tray = false;
    save_app_settings(&conn, &initial).unwrap();

    let bad_null = serde_json::json!({ "close_to_tray": null });
    assert!(patch_app_settings(&conn, &bad_null).is_err());
    assert!(!get_app_settings(&conn).unwrap().close_to_tray);

    let bad_type = serde_json::json!({ "close_to_tray": "not-a-bool" });
    assert!(patch_app_settings(&conn, &bad_type).is_err());
    assert!(!get_app_settings(&conn).unwrap().close_to_tray);
}

#[test]
fn db03_normalize_external_app_id_for_lookup_uses_ascii_lowercase() {
    assert_eq!(
        normalize_external_app_id_for_lookup("emulator", "C:/Roms/Pokémon/É.iso").as_deref(),
        Some("c:\\roms\\pokémon\\É.iso")
    );
    assert_eq!(
        normalize_external_app_id_for_lookup("xbox", "Microsoft.Halo_8WEKYB3D8BBWE!App")
            .as_deref(),
        Some("microsoft.halo_8wekyb3d8bbwe!app")
    );
}

#[test]
fn db04_reconcile_store_installed_state_normalizes_xbox_case() {
    let conn = open_in_memory().unwrap();
    conn.execute(
        "INSERT INTO games (id, title, sort_title, controller_support, completion_status, is_favorite, is_hidden, added_at)
         VALUES ('gx', 'Halo', 'Halo', 'none', 'unplayed', 0, 0, '2026-01-01T00:00:00Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO game_sources (id, game_id, launcher_type, external_app_id, platform_label, install_dir, is_installed, is_default)
         VALUES ('sx', 'gx', 'xbox', 'Microsoft.Halo_8WEKYB3D8BBWE!App', 'PC', 'C:\\XboxGames\\Halo', 1, 1)",
        [],
    )
    .unwrap();

    let unmarked = reconcile_store_installed_state(
        &conn,
        "xbox",
        &["microsoft.halo_8wekyb3d8bbwe!app".to_string()],
    )
    .unwrap();
    assert_eq!(unmarked, 0);

    let (is_installed, install_dir): (i32, Option<String>) = conn
        .query_row(
            "SELECT is_installed, install_dir FROM game_sources WHERE id = 'sx'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(is_installed, 1);
    assert_eq!(install_dir.as_deref(), Some("C:\\XboxGames\\Halo"));
}

#[test]
fn db05_patch_game_source_promotes_sibling_or_keeps_self_default() {
    let conn = open_in_memory().unwrap();
    conn.execute(
        "INSERT INTO games (id, title, sort_title, controller_support, completion_status, is_favorite, is_hidden, added_at)
         VALUES ('g1', 'Solo', 'Solo', 'none', 'unplayed', 0, 0, '2026-01-01T00:00:00Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO game_sources (id, game_id, launcher_type, platform_label, is_installed, is_default)
         VALUES ('s1', 'g1', 'steam', 'PC', 1, 1)",
        [],
    )
    .unwrap();

    let clear_default = crate::models::GameSourcePatch {
        is_default: Some(false),
        ..Default::default()
    };
    let patched = patch_game_source(&conn, "s1", &clear_default).unwrap();
    assert!(patched.is_default, "sole source must stay default");

    // Add a sibling source and clear default on s1 -> s2 must be promoted.
    conn.execute(
        "INSERT INTO game_sources (id, game_id, launcher_type, platform_label, is_installed, is_default)
         VALUES ('s2', 'g1', 'gog', 'PC', 1, 0)",
        [],
    )
    .unwrap();
    patch_game_source(&conn, "s1", &clear_default).unwrap();
    let s1_def: i32 = conn
        .query_row("SELECT is_default FROM game_sources WHERE id = 's1'", [], |r| r.get(0))
        .unwrap();
    let s2_def: i32 = conn
        .query_row("SELECT is_default FROM game_sources WHERE id = 's2'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(s1_def, 0);
    assert_eq!(s2_def, 1);
}

#[test]
fn db12_migrate_v0_14_1_strips_dropped_from_completion_statuses_non_dropped_name() {
    let conn = open_in_memory().unwrap();
    conn.execute(
        "DELETE FROM app_settings WHERE key = 'migrated_v0_14_1_updates'",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO categories (id, name, is_smart_filter, filter_rules_json)
         VALUES ('cat-mix', 'Backlog Mix', 1, '{\"completion_statuses\":[\"unplayed\",\"dropped\"]}')",
        [],
    )
    .unwrap();

    migrate_v0_14_1_updates(&conn).unwrap();

    let updated: String = conn
        .query_row(
            "SELECT filter_rules_json FROM categories WHERE id = 'cat-mix'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let val: serde_json::Value = serde_json::from_str(&updated).unwrap();
    assert_eq!(val["completion_statuses"], serde_json::json!(["unplayed"]));
}

#[test]
fn db15_xbox_blacklist_is_ascii_case_insensitive() {
    let conn = open_in_memory().unwrap();
    add_blacklisted_item(
        &conn,
        "xbox",
        "Microsoft.Halo_8WEKYB3D8BBWE!App",
        "Halo",
    )
    .unwrap();
    assert!(is_blacklisted(&conn, "xbox", "microsoft.halo_8wekyb3d8bbwe!app").unwrap());
    assert!(is_blacklisted(&conn, "XBOX", "MICROSOFT.HALO_8WEKYB3D8BBWE!APP").unwrap());
}

#[test]
fn db16_delete_series_reparents_direct_children_to_grandparent() {
    let conn = open_in_memory().unwrap();
    conn.execute(
        "INSERT INTO series (id, name, sort_title, parent_series_id) VALUES ('sA', 'A', 'A', NULL)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO series (id, name, sort_title, parent_series_id) VALUES ('sB', 'B', 'B', 'sA')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO series (id, name, sort_title, parent_series_id) VALUES ('sC', 'C', 'C', 'sB')",
        [],
    )
    .unwrap();

    delete_series(&conn, "sB").unwrap();

    let c_parent: Option<String> = conn
        .query_row(
            "SELECT parent_series_id FROM series WHERE id = 'sC'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(c_parent.as_deref(), Some("sA"));
}

#[test]
fn core02_get_app_settings_includes_emulator_last_game_count() {
    let conn = open_in_memory().unwrap();
    for (gid, sid) in [("ge1", "se1"), ("ge2", "se2")] {
        conn.execute(
            "INSERT INTO games (id, title, sort_title, controller_support, completion_status, is_favorite, is_hidden, added_at)
             VALUES (?1, ?1, ?1, 'controller', 'unplayed', 0, 0, '2026-01-01T00:00:00Z')",
            params![gid],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO game_sources (id, game_id, launcher_type, platform_label, is_installed, is_default)
             VALUES (?1, ?2, 'emulator', 'PS2', 1, 1)",
            params![sid, gid],
        )
        .unwrap();
    }
    let settings = get_app_settings(&conn).unwrap();
    assert_eq!(
        settings.stores.get("emulator").map(|c| c.last_game_count),
        Some(2)
    );
}

#[test]
fn db10_update_category_clears_items_when_converted_to_smart_filter() {
    let conn = open_in_memory().unwrap();
    conn.execute(
        "INSERT INTO games (id, title, sort_title, controller_support, completion_status, is_favorite, is_hidden, added_at)
         VALUES ('gc1', 'CatGame', 'CatGame', 'none', 'unplayed', 0, 0, '2026-01-01T00:00:00Z')",
        [],
    )
    .unwrap();
    let cat = create_category(&conn, "ManualCat", false, None, false).unwrap();
    conn.execute(
        "INSERT INTO category_items (category_id, game_id) VALUES (?1, 'gc1')",
        params![cat.id],
    )
    .unwrap();
    let updated = Category {
        is_smart_filter: true,
        filter_rules_json: Some("{}".to_string()),
        ..cat.clone()
    };
    update_category(&conn, &updated).unwrap();
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM category_items WHERE category_id = ?1",
            params![cat.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn db11_save_emulator_regenerates_duplicate_platform_ids() {
    let conn = open_in_memory().unwrap();
    let emu = Emulator {
        id: "emu-dup".to_string(),
        name: "DupEmu".to_string(),
        executable_path: "C:\\emu.exe".to_string(),
        working_dir: None,
        launch_args_template: "\"{rom_path}\"".to_string(),
        file_extensions_json: "[\".iso\"]".to_string(),
        preset_id: None,
        auto_update_enabled: false,
        installed_version: None,
        platforms: Some(vec![
            EmulatorPlatform {
                id: "same-pid".to_string(),
                emulator_id: "emu-dup".to_string(),
                platform_name: "PS1".to_string(),
                rom_folders_json: "[]".to_string(),
                scan_subfolders: true,
                group_multi_disc: true,
                exclude_patterns_json: "[]".to_string(),
                profile_name: Some("P1".to_string()),
                launch_args_template: None,
                file_extensions_json: None,
            },
            EmulatorPlatform {
                id: "same-pid".to_string(),
                emulator_id: "emu-dup".to_string(),
                platform_name: "PS2".to_string(),
                rom_folders_json: "[]".to_string(),
                scan_subfolders: true,
                group_multi_disc: true,
                exclude_patterns_json: "[]".to_string(),
                profile_name: Some("P2".to_string()),
                launch_args_template: None,
                file_extensions_json: None,
            },
        ]),
    };
    save_emulator(&conn, &emu).unwrap();
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM emulator_platforms WHERE emulator_id = 'emu-dup'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 2);
}
