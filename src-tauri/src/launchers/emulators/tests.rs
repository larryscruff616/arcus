use super::detect::{
    disambiguate_emulator_def, parse_emulator_definitions, parse_steam_library_paths,
    pattern_matches_exe, EmulatorDefinition,
};
use super::retroarch::canonical_platform_alias;
use super::roms::{
    normalize_dedup_path_key, normalize_path_key, trim_trailing_slashes_non_root,
    unambiguous_platform_for_ext,
};
use super::sfo::fallback_dir_title;
use super::*;
use regex::Regex;
use std::path::{Path, PathBuf};

#[test]
fn cleans_rom_titles_properly() {
    assert_eq!(
        clean_rom_title("Final Fantasy VII (USA) (Disc 1) [!]"),
        "Final Fantasy VII"
    );
    assert_eq!(
        clean_rom_title("Metal_Gear_Solid_(Europe)_(Rev 1)_(Disc 2)"),
        "Metal Gear Solid"
    );
    assert_eq!(
        clean_rom_title("Super Mario Sunshine (En,Fr,De,Es,It)"),
        "Super Mario Sunshine"
    );
}

#[test]
fn filters_bin_when_cue_exists_and_groups_multi_disc() {
    let dir = PathBuf::from("/roms/ps1");
    let files = vec![
        dir.join("Final Fantasy VII (USA) (Disc 1).cue"),
        dir.join("Final Fantasy VII (USA) (Disc 1).bin"),
        dir.join("Final Fantasy VII (USA) (Disc 2).cue"),
        dir.join("Final Fantasy VII (USA) (Disc 2).bin"),
        dir.join("Final Fantasy VII (USA) (Disc 3).cue"),
        dir.join("Final Fantasy VII (USA) (Disc 3).bin"),
        dir.join("Spyro the Dragon (USA).cue"),
        dir.join("Spyro the Dragon (USA).bin"),
    ];

    let games = filter_and_group_roms(&files, "duckstation", "PlayStation", true);
    assert_eq!(games.len(), 4);
    let group_key = games[0].multi_disc_group_key.clone().expect("multi_disc_group_key");
    assert_eq!(games[0].title, "Final Fantasy VII");
    assert_eq!(games[0].platform_label, "PlayStation");
    assert_eq!(games[0].controller_support.as_deref(), Some("controller"));
    assert_eq!(games[0].edition_label.as_deref(), Some("Disc 1"));
    assert!(games[0].rom_path.as_deref().unwrap().ends_with("(Disc 1).cue"));
    assert_eq!(games[1].title, "Final Fantasy VII");
    assert_eq!(games[1].multi_disc_group_key.as_deref(), Some(group_key.as_str()));
    assert_eq!(games[1].edition_label.as_deref(), Some("Disc 2"));
    assert!(games[1].rom_path.as_deref().unwrap().ends_with("(Disc 2).cue"));
    assert_eq!(games[2].title, "Final Fantasy VII");
    assert_eq!(games[2].multi_disc_group_key.as_deref(), Some(group_key.as_str()));
    assert_eq!(games[2].edition_label.as_deref(), Some("Disc 3"));
    assert!(games[2].rom_path.as_deref().unwrap().ends_with("(Disc 3).cue"));
    assert_eq!(games[3].title, "Spyro the Dragon");
    assert_eq!(games[3].multi_disc_group_key, None);
    assert_eq!(games[3].edition_label, None);
    assert!(games[3].rom_path.as_deref().unwrap().ends_with("Spyro the Dragon (USA).cue"));
}

#[test]
fn m3u_playlist_suppresses_referenced_disc_files() {
    let tmp = std::env::temp_dir().join(format!("arcus_m3u_test_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tmp).unwrap();

    let d1 = tmp.join("Chrono Cross (Disc 1).chd");
    let d2 = tmp.join("Chrono Cross (Disc 2).chd");
    let m3u = tmp.join("Chrono Cross.m3u");

    std::fs::write(&d1, b"").unwrap();
    std::fs::write(&d2, b"").unwrap();
    std::fs::write(&m3u, b"Chrono Cross (Disc 1).chd\nChrono Cross (Disc 2).chd\n").unwrap();

    let games = filter_and_group_roms(&[d1, d2, m3u.clone()], "duckstation", "PlayStation", true);
    let _ = std::fs::remove_dir_all(&tmp);

    assert_eq!(games.len(), 1);
    assert_eq!(games[0].title, "Chrono Cross");
    assert_eq!(games[0].controller_support.as_deref(), Some("controller"));
    assert_eq!(games[0].rom_path.as_deref(), Some(m3u.to_string_lossy().as_ref()));
}

#[test]
fn glob_match_works() {
    assert!(simple_glob_match("pcsx2-*.exe", "PCSX2-qt.exe"));
    assert!(simple_glob_match("*bios*", "scph1001_bios.bin"));
    assert!(!simple_glob_match("dolphin.exe", "retroarch.exe"));
}

#[test]
fn detects_playnite_wrapped_and_array_schemas_and_skips_junk_exes() {
    let tmp = std::env::temp_dir().join(format!("arcus_emu_detect_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("PCSX2-qt.exe"), b"").unwrap();
    std::fs::write(tmp.join("unins000.exe"), b"").unwrap();
    std::fs::write(tmp.join("CrashReport.exe"), b"").unwrap();
    std::fs::write(tmp.join("pcsx2-updater.exe"), b"").unwrap();
    std::fs::write(tmp.join("Dolphin.exe"), b"").unwrap();

    let wrapped = r#"{
        "emulators": [
            {
                "id": "pcsx2",
                "name": "PCSX2",
                "website": "https://pcsx2.net",
                "exe_patterns": ["^pcsx2(-qt|x64)?\\.exe$"],
                "product_name_hints": ["PCSX2"],
                "default_args": "-batch -fullscreen \"{rom_path}\"",
                "platforms": ["PlayStation 2"],
                "file_extensions": [".iso", ".chd"],
                "update_repo": "PCSX2/pcsx2"
            },
            {
                "id": "dolphin",
                "name": "Dolphin",
                "exe_patterns": ["dolphin*.exe"],
                "default_args": "-b -e \"{rom_path}\"",
                "platforms": ["GameCube", "Wii"],
                "file_extensions": [".rvz", ".iso"]
            }
        ]
    }"#;

    let found = detect_emulators(vec![tmp.to_string_lossy().to_string()], wrapped).unwrap();
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].preset_id, "dolphin");
    assert_eq!(found[1].preset_id, "pcsx2");

    let array_json = r#"[
        {
            "id": "pcsx2",
            "name": "PCSX2",
            "exe_patterns": ["pcsx2-*.exe"],
            "default_args": "\"{rom_path}\"",
            "platforms": ["PlayStation 2"],
            "file_extensions": [".iso"]
        }
    ]"#;
    let found_arr = detect_emulators(vec![tmp.to_string_lossy().to_string()], array_json).unwrap();
    assert_eq!(found_arr.len(), 1);
    assert_eq!(found_arr[0].preset_id, "pcsx2");

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn expands_rom_placeholders() {
    let out = expand_rom_args(
        "--dir \"{rom_dir}\" --name \"{rom_name}\" \"{rom_path}\"",
        "/roms/ps2/Metal Gear Solid 2.iso",
    );
    assert_eq!(
        out,
        "--dir \"/roms/ps2\" --name \"Metal Gear Solid 2\" \"/roms/ps2/Metal Gear Solid 2.iso\""
    );
    assert_eq!(
        expand_rom_args("-fullscreen", "/roms/gba/Metroid.gba"),
        "-fullscreen \"/roms/gba/Metroid.gba\""
    );
}

#[test]
fn expands_playnite_placeholders() {
    let out = expand_rom_args_with_dir(
        "--emu \"{EmulatorDir}\" --file \"{ImageName}\" --stem \"{ImageNameNoExt}\" \"{ImagePath}\"",
        "/roms/ps2/Silent Hill 2.iso",
        Some("/emulators/pcsx2"),
    );
    assert_eq!(
        out,
        "--emu \"/emulators/pcsx2\" --file \"Silent Hill 2.iso\" --stem \"Silent Hill 2\" \"/roms/ps2/Silent Hill 2.iso\""
    );

    let fallback = expand_rom_args(
        "--emu \"{EmulatorDir}\" \"{ImagePath}\"",
        "/roms/ps2/Silent Hill 2.iso",
    );
    assert_eq!(fallback, "--emu \"\" \"/roms/ps2/Silent Hill 2.iso\"");
}

#[test]
fn disc_marker_does_not_corrupt_normal_titles_or_group_distinct_regions() {
    assert_eq!(clean_rom_title("Resident Evil 4 (USA)"), "Resident Evil 4");
    assert_eq!(clean_rom_title("Darksiders (USA)"), "Darksiders");
    assert!(!has_disc_marker("Resident Evil 4 (USA)"));
    assert!(!has_disc_marker("Darksiders (USA)"));
    assert!(!has_disc_marker("Darkside"));
    assert!(!has_disc_marker("Inside"));
    assert!(!has_disc_marker("Outside"));
    assert!(!has_disc_marker("Disco"));
    assert!(!has_disc_marker("Discworld"));
    assert!(has_disc_marker("Final Fantasy VII (USA) (Disc 1)"));
    assert!(has_disc_marker("Metal Gear Solid - Disc 2"));
    assert!(has_disc_marker("Game [CD1]"));
    assert!(has_disc_marker("Game Side A"));

    let dir = PathBuf::from("/roms/ps2");
    let files = vec![
        dir.join("Silent Hill 2 (USA).iso"),
        dir.join("Silent Hill 2 (Europe).iso"),
        dir.join("Final Fantasy VII (USA) (Disc 1).cue"),
        dir.join("Final Fantasy VII (USA) (Disc 2).cue"),
    ];
    let games = filter_and_group_roms(&files, "pcsx2", "PlayStation 2", true);
    assert_eq!(games.len(), 4);
    let paths: Vec<&str> = games
        .iter()
        .filter_map(|g| g.rom_path.as_deref())
        .collect();
    assert!(paths.iter().any(|p| p.ends_with("Silent Hill 2 (USA).iso")));
    assert!(paths.iter().any(|p| p.ends_with("Silent Hill 2 (Europe).iso")));
    assert!(paths
        .iter()
        .any(|p| p.ends_with("Final Fantasy VII (USA) (Disc 1).cue")));
    assert!(paths
        .iter()
        .any(|p| p.ends_with("Final Fantasy VII (USA) (Disc 2).cue")));
}

#[test]
fn extract_disc_label_normalizes_formats() {
    assert_eq!(
        extract_disc_label("Devil May Cry 2 (Disc 1)").as_deref(),
        Some("Disc 1")
    );
    assert_eq!(extract_disc_label("FF7 (USA) [CD2]").as_deref(), Some("CD 2"));
    assert_eq!(extract_disc_label("Game - Disc 2").as_deref(), Some("Disc 2"));
    assert_eq!(extract_disc_label("Game (Side B)").as_deref(), Some("Side B"));
    assert_eq!(extract_disc_label("Game (DVD 2)").as_deref(), Some("DVD 2"));
    assert_eq!(extract_disc_label("Resident Evil 4 (USA)"), None);
}

#[test]
fn devil_may_cry_2_emits_both_discs_grouped() {
    let dir = PathBuf::from("/roms/ps2");
    let files = vec![
        dir.join("Devil May Cry 2 (Disc 10).chd"),
        dir.join("Devil May Cry 2 (Disc 2).chd"),
        dir.join("Devil May Cry 2 (Disc 1).chd"),
    ];
    let games = filter_and_group_roms(&files, "pcsx2", "PlayStation 2", true);
    assert_eq!(games.len(), 3);
    let gk = games[0].multi_disc_group_key.clone().expect("group key");
    assert!(games.iter().all(|g| g.title == "Devil May Cry 2"));
    assert!(games
        .iter()
        .all(|g| g.multi_disc_group_key.as_deref() == Some(gk.as_str())));
    assert_eq!(games[0].edition_label.as_deref(), Some("Disc 1"));
    assert_eq!(games[1].edition_label.as_deref(), Some("Disc 2"));
    assert_eq!(games[2].edition_label.as_deref(), Some("Disc 10"));
}

#[test]
fn scan_emulator_roms_uses_per_platform_extensions_and_profile_id() {
    let tmp = std::env::temp_dir().join(format!("arcus_plat_ext_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("Minish Cap.gba"), b"rom").unwrap();
    std::fs::write(tmp.join("Ignored.txt"), b"nope").unwrap();
    std::fs::write(tmp.join("WrongExt.iso"), b"nope").unwrap();

    let emu = Emulator {
        id: "ra".to_string(),
        name: "RetroArch".to_string(),
        executable_path: "/emus/retroarch".to_string(),
        working_dir: None,
        launch_args_template: "\"{rom_path}\"".to_string(),
        file_extensions_json: r#"[".iso"]"#.to_string(),
        preset_id: Some("retroarch".to_string()),
        auto_update_enabled: false,
        installed_version: None,
        platforms: Some(vec![crate::models::EmulatorPlatform {
            id: "prof-gba".to_string(),
            emulator_id: "ra".to_string(),
            platform_name: "Nintendo Game Boy Advance".to_string(),
            rom_folders_json: serde_json::to_string(&vec![tmp.to_string_lossy().to_string()])
                .unwrap(),
            scan_subfolders: false,
            group_multi_disc: false,
            exclude_patterns_json: "[]".to_string(),
            profile_name: Some("mGBA".to_string()),
            launch_args_template: Some(
                r#"-L ".\cores\mgba_libretro.dll" "{rom_path}""#.to_string(),
            ),
            file_extensions_json: Some(r#"[".gba"]"#.to_string()),
        }]),
    };

    let games = scan_emulator_roms(&emu).unwrap();
    let _ = std::fs::remove_dir_all(&tmp);

    assert_eq!(games.len(), 1);
    assert_eq!(games[0].title, "Minish Cap");
    assert_eq!(games[0].emulator_profile_id.as_deref(), Some("prof-gba"));
}

#[test]
fn resolve_emulator_launch_template_matches_profile_platform_and_alias() {
    let mgba_args = r#"-L ".\cores\mgba_libretro.dll" "{rom_path}""#;
    let snes_args = r#"-L ".\cores\snes9x_libretro.dll" "{rom_path}""#;
    let emu = Emulator {
        id: "ra".to_string(),
        name: "RetroArch".to_string(),
        executable_path: "/emus/retroarch".to_string(),
        working_dir: None,
        launch_args_template: r#""{rom_path}""#.to_string(),
        file_extensions_json: "[]".to_string(),
        preset_id: Some("retroarch".to_string()),
        auto_update_enabled: false,
        installed_version: None,
        platforms: Some(vec![
            crate::models::EmulatorPlatform {
                id: "prof-gba".to_string(),
                emulator_id: "ra".to_string(),
                platform_name: "Nintendo Game Boy Advance".to_string(),
                rom_folders_json: "[]".to_string(),
                scan_subfolders: false,
                group_multi_disc: false,
                exclude_patterns_json: "[]".to_string(),
                profile_name: Some("mGBA".to_string()),
                launch_args_template: Some(mgba_args.to_string()),
                file_extensions_json: None,
            },
            crate::models::EmulatorPlatform {
                id: "prof-snes".to_string(),
                emulator_id: "ra".to_string(),
                platform_name: "Nintendo SNES".to_string(),
                rom_folders_json: "[]".to_string(),
                scan_subfolders: false,
                group_multi_disc: false,
                exclude_patterns_json: "[]".to_string(),
                profile_name: Some("Snes9x".to_string()),
                launch_args_template: Some(snes_args.to_string()),
                file_extensions_json: None,
            },
        ]),
    };

    let make_src = |profile_id: Option<&str>, platform: &str, args: Option<&str>| GameSource {
        id: "s1".to_string(),
        game_id: "g1".to_string(),
        launcher_type: "emulator".to_string(),
        external_app_id: None,
        edition_label: None,
        platform_label: platform.to_string(),
        emulator_id: Some("ra".to_string()),
        emulator_profile_id: profile_id.map(String::from),
        rom_path: Some("/roms/test.rom".to_string()),
        install_dir: None,
        executable_path: None,
        launch_uri: None,
        install_uri: None,
        launch_args: args.map(String::from),
        is_installed: true,
        is_default: true,
        install_size_bytes: None,
        skip_launcher_override: None,
    };

    // 1. Source override wins
    assert_eq!(
        resolve_emulator_launch_template(&make_src(Some("prof-gba"), "GBA", Some("-custom")), &emu),
        "-custom"
    );
    // 2. Exact emulator_profile_id match
    assert_eq!(
        resolve_emulator_launch_template(&make_src(Some("prof-snes"), "Unknown", None), &emu),
        snes_args
    );
    // 3. Exact platform_name match
    assert_eq!(
        resolve_emulator_launch_template(&make_src(None, "Nintendo Game Boy Advance", None), &emu),
        mgba_args
    );
    // 4. Alias match ("GBA" / "Game Boy Advance" -> mGBA core)
    assert_eq!(
        resolve_emulator_launch_template(&make_src(None, "GBA", None), &emu),
        mgba_args
    );
    assert_eq!(
        resolve_emulator_launch_template(&make_src(None, "Game Boy Advance", None), &emu),
        mgba_args
    );
    // 5. Fallback to emulator default
    assert_eq!(
        resolve_emulator_launch_template(&make_src(None, "Atari 2600", None), &emu),
        r#""{rom_path}""#
    );
}

#[test]
fn list_retroarch_cores_detects_known_and_custom_cores() {
    let tmp = std::env::temp_dir().join(format!("arcus_ra_cores_{}", uuid::Uuid::new_v4()));
    let cores_dir = tmp.join("cores");
    std::fs::create_dir_all(&cores_dir).unwrap();
    std::fs::write(cores_dir.join("mgba_libretro.dll"), b"").unwrap();
    std::fs::write(cores_dir.join("custom_test_libretro.so"), b"").unwrap();
    std::fs::write(cores_dir.join("not_a_core.txt"), b"").unwrap();

    let exe = tmp.join("retroarch.exe");
    let cores = list_retroarch_cores(Some(exe.to_str().unwrap()));
    let _ = std::fs::remove_dir_all(&tmp);

    let mgba = cores.iter().find(|c| c.id == "mgba_libretro").unwrap();
    assert!(mgba.installed);
    assert_eq!(mgba.core_file, "mgba_libretro.dll");

    let custom = cores
        .iter()
        .find(|c| c.id == "custom_test_libretro")
        .unwrap();
    assert!(custom.installed);
    assert_eq!(custom.name, "Custom Test");
    assert_eq!(custom.core_file, "custom_test_libretro.so");

    // Installed cores must sort before uninstalled ones.
    assert!(cores[0].installed);
    assert!(cores[1].installed);
    assert!(!cores[2].installed);

    // Both curated and custom cores must launch in fullscreen (-f) with {EmulatorDir}-resolved core paths.
    let sep = if cfg!(windows) { '\\' } else { '/' };
    assert_eq!(
        mgba.default_args,
        format!(r#"-f -L "{{EmulatorDir}}{sep}cores{sep}mgba_libretro.dll" "{{rom_path}}""#)
    );
    assert_eq!(
        custom.default_args,
        format!(r#"-f -L "{{EmulatorDir}}{sep}cores{sep}custom_test_libretro.so" "{{rom_path}}""#)
    );
}

fn build_uncompressed_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut buf = Vec::new();
    let mut cd = Vec::new();

    for (name, data) in entries {
        let name_bytes = name.as_bytes();
        let lfh_offset = buf.len() as u32;
        let size = data.len() as u32;

        // Local File Header
        buf.extend_from_slice(&[0x50, 0x4B, 0x03, 0x04]);
        buf.extend_from_slice(&20u16.to_le_bytes()); // version needed
        buf.extend_from_slice(&0u16.to_le_bytes()); // flags
        buf.extend_from_slice(&0u16.to_le_bytes()); // method (store)
        buf.extend_from_slice(&0u16.to_le_bytes()); // mod time
        buf.extend_from_slice(&0u16.to_le_bytes()); // mod date
        buf.extend_from_slice(&0u32.to_le_bytes()); // crc32
        buf.extend_from_slice(&size.to_le_bytes()); // compressed size
        buf.extend_from_slice(&size.to_le_bytes()); // uncompressed size
        buf.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes()); // extra len
        buf.extend_from_slice(name_bytes);
        buf.extend_from_slice(data);

        // Central Directory File Header
        cd.extend_from_slice(&[0x50, 0x4B, 0x01, 0x02]);
        cd.extend_from_slice(&20u16.to_le_bytes()); // version made by
        cd.extend_from_slice(&20u16.to_le_bytes()); // version needed
        cd.extend_from_slice(&0u16.to_le_bytes()); // flags
        cd.extend_from_slice(&0u16.to_le_bytes()); // method
        cd.extend_from_slice(&0u16.to_le_bytes()); // mod time
        cd.extend_from_slice(&0u16.to_le_bytes()); // mod date
        cd.extend_from_slice(&0u32.to_le_bytes()); // crc32
        cd.extend_from_slice(&size.to_le_bytes()); // compressed size
        cd.extend_from_slice(&size.to_le_bytes()); // uncompressed size
        cd.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes()); // extra len
        cd.extend_from_slice(&0u16.to_le_bytes()); // comment len
        cd.extend_from_slice(&0u16.to_le_bytes()); // disk number
        cd.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        cd.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        cd.extend_from_slice(&lfh_offset.to_le_bytes());
        cd.extend_from_slice(name_bytes);
    }

    let cd_offset = buf.len() as u32;
    let cd_size = cd.len() as u32;
    buf.extend_from_slice(&cd);

    // End of Central Directory
    buf.extend_from_slice(&[0x50, 0x4B, 0x05, 0x06]);
    buf.extend_from_slice(&0u16.to_le_bytes()); // disk number
    buf.extend_from_slice(&0u16.to_le_bytes()); // disk with CD
    buf.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    buf.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    buf.extend_from_slice(&cd_size.to_le_bytes());
    buf.extend_from_slice(&cd_offset.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes()); // comment len
    buf
}

#[test]
fn peek_zip_entry_extensions_handles_valid_truncated_corrupt_and_missing() {
    let tmp = std::env::temp_dir().join(format!("arcus_zip_peek_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tmp).unwrap();

    let valid_zip = tmp.join("game.zip");
    std::fs::write(
        &valid_zip,
        build_uncompressed_zip(&[
            ("roms/", b""),
            ("roms/readme.TXT", b"info"),
            ("roms/Pokemon Crystal.GBC", b"romdata"),
        ]),
    )
    .unwrap();
    assert_eq!(peek_zip_entry_extensions(&valid_zip), vec![".txt", ".gbc"]);

    // Truncated (no EOCD) -> falls back to Local File Headers
    let full = std::fs::read(&valid_zip).unwrap();
    let trunc_zip = tmp.join("trunc.zip");
    std::fs::write(&trunc_zip, &full[..full.len() - 40]).unwrap();
    let trunc_exts = peek_zip_entry_extensions(&trunc_zip);
    assert!(trunc_exts.contains(&".gbc".to_string()));

    // Corrupt bytes -> returns empty safely
    let corrupt = tmp.join("corrupt.zip");
    std::fs::write(&corrupt, b"not a zip file at all 1234567890").unwrap();
    assert!(peek_zip_entry_extensions(&corrupt).is_empty());

    // Missing file -> returns empty safely
    assert!(peek_zip_entry_extensions(&tmp.join("missing.zip")).is_empty());

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn infer_platform_from_rom_path_maps_unambiguous_and_zip_and_keeps_ambiguous_fallback() {
    let fallback = "Nintendo Game Boy Advance";
    let cases = [
        ("Tetris.gb", "Nintendo Game Boy"),
        ("Pokemon Yellow.gbc", "Nintendo Game Boy Color"),
        ("Metroid Fusion.gba", "Nintendo Game Boy Advance"),
        ("Chrono Trigger.sfc", "Nintendo SNES"),
        ("Super Mario Bros.nes", "Nintendo Entertainment System"),
        ("Sonic 2.md", "Sega Genesis"),
        ("Alex Kidd.sms", "Sega Master System"),
        ("Sonic Triple Trouble.gg", "Sega Game Gear"),
        ("Knuckles Chaotix.32x", "Sega 32X"),
        ("Bonk.pce", "NEC TurboGrafx-16"),
        ("Samurai Shodown.ngp", "SNK Neo Geo Pocket"),
        ("SNK vs Capcom.ngc", "SNK Neo Geo Pocket Color"),
        ("Final Fantasy.ws", "Bandai WonderSwan"),
        ("Final Fantasy II.wsc", "Bandai WonderSwan Color"),
        ("Melee.gcm", "Nintendo GameCube"),
        ("Mario Kart Wii.wbfs", "Nintendo Wii"),
        ("Missile Command.a52", "Atari 5200"),
        ("Metal Gear.mx1", "Microsoft MSX"),
        ("Metal Gear 2.mx2", "Microsoft MSX2"),
    ];
    for (file, expected) in cases {
        assert_eq!(
            infer_platform_from_rom_path(Path::new(file), fallback),
            expected,
            "failed for {file}"
        );
    }

    for ambiguous in ["game.chd", "game.bin", "game.iso", "game.7z", "game.rvz", "game.rom"] {
        assert_eq!(
            infer_platform_from_rom_path(Path::new(ambiguous), fallback),
            fallback,
            "ambiguous ext {ambiguous} should keep fallback"
        );
    }

    let tmp = std::env::temp_dir().join(format!("arcus_zip_infer_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tmp).unwrap();
    let zip_path = tmp.join("Link.zip");
    std::fs::write(
        &zip_path,
        build_uncompressed_zip(&[("Legend of Zelda.gb", b"rom")]),
    )
    .unwrap();
    assert_eq!(
        infer_platform_from_rom_path(&zip_path, fallback),
        "Nintendo Game Boy"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

fn build_param_sfo(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut keys = Vec::new();
    let mut data = Vec::new();
    let mut index = Vec::new();

    for (k, v) in entries {
        let rel_key = keys.len() as u16;
        keys.extend_from_slice(k.as_bytes());
        keys.push(0);

        let rel_data = data.len() as u32;
        let mut val_bytes = v.as_bytes().to_vec();
        val_bytes.push(0);
        let data_len = val_bytes.len() as u32;
        // Align max_len to 4 bytes
        let data_max_len = (data_len + 3) & !3;
        val_bytes.resize(data_max_len as usize, 0);
        data.extend_from_slice(&val_bytes);

        index.extend_from_slice(&rel_key.to_le_bytes());
        index.extend_from_slice(&0x0204u16.to_le_bytes()); // UTF-8 string
        index.extend_from_slice(&data_len.to_le_bytes());
        index.extend_from_slice(&data_max_len.to_le_bytes());
        index.extend_from_slice(&rel_data.to_le_bytes());
    }

    let key_table_offset = (0x14 + index.len()) as u32;
    let data_table_offset = key_table_offset + keys.len() as u32;

    let mut out = Vec::new();
    out.extend_from_slice(&[0x00, 0x50, 0x53, 0x46]); // \0PSF
    out.extend_from_slice(&[0x01, 0x01, 0x00, 0x00]); // version 1.1
    out.extend_from_slice(&key_table_offset.to_le_bytes());
    out.extend_from_slice(&data_table_offset.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    out.extend_from_slice(&index);
    out.extend_from_slice(&keys);
    out.extend_from_slice(&data);
    out
}

#[test]
fn retroarch_cores_include_melonds_ds_and_legacy() {
    let cores = list_retroarch_cores(None);
    let modern = cores.iter().find(|c| c.id == "melondsds_libretro").unwrap();
    assert_eq!(modern.name, "melonDS DS");
    assert_eq!(modern.core_file, "melondsds_libretro.dll");
    assert_eq!(modern.platforms, vec!["Nintendo DS"]);
    assert!(modern.file_extensions.contains(&".ids".to_string()));
    assert!(modern.file_extensions.contains(&".nds".to_string()));

    let legacy = cores.iter().find(|c| c.id == "melonds_libretro").unwrap();
    assert_eq!(legacy.name, "melonDS (Legacy)");
    assert_eq!(legacy.core_file, "melonds_libretro.dll");
}

#[test]
fn parse_param_sfo_handles_valid_and_malformed_inputs() {
    let valid = build_param_sfo(&[
        ("CATEGORY", "DG"),
        ("TITLE", "Demon's\nSouls\t  "),
        ("TITLE_ID", "BLUS30443"),
    ]);
    let info = parse_param_sfo(&valid).expect("should parse valid PARAM.SFO");
    assert_eq!(info.category.as_deref(), Some("DG"));
    assert_eq!(info.title.as_deref(), Some("Demon's Souls"));
    assert_eq!(info.title_id.as_deref(), Some("BLUS30443"));

    // Truncated header / body
    assert_eq!(parse_param_sfo(&[]), None);
    assert_eq!(parse_param_sfo(&valid[..10]), None);
    assert_eq!(parse_param_sfo(&valid[..valid.len() - 4]), None);

    // Bad magic
    let mut bad_magic = valid.clone();
    bad_magic[0] = b'X';
    assert_eq!(parse_param_sfo(&bad_magic), None);

    // Integer overflow in entry_count * 0x10
    let mut overflow_entries = valid.clone();
    overflow_entries[0x10..0x14].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(parse_param_sfo(&overflow_entries), None);

    // Out-of-bounds key table offset
    let mut bad_key_off = valid.clone();
    bad_key_off[0x08..0x0C].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
    assert_eq!(parse_param_sfo(&bad_key_off), None);
}

fn make_digital_emulator(id: &str, name: &str, platform: &str, folder: &Path) -> Emulator {
    Emulator {
        id: id.to_string(),
        name: name.to_string(),
        executable_path: format!("/emus/{id}"),
        working_dir: None,
        launch_args_template: "\"{rom_path}\"".to_string(),
        file_extensions_json: "[]".to_string(),
        preset_id: Some(id.to_string()),
        auto_update_enabled: false,
        installed_version: None,
        platforms: Some(vec![crate::models::EmulatorPlatform {
            id: format!("prof-{id}"),
            emulator_id: id.to_string(),
            platform_name: platform.to_string(),
            rom_folders_json: serde_json::to_string(&vec![folder.to_string_lossy().to_string()])
                .unwrap(),
            scan_subfolders: false,
            group_multi_disc: false,
            exclude_patterns_json: "[]".to_string(),
            profile_name: None,
            launch_args_template: None,
            file_extensions_json: Some("[]".to_string()),
        }]),
    }
}

#[test]
fn scan_rpcs3_filters_strictly_by_param_sfo_category_and_keeps_isos() {
    let tmp = std::env::temp_dir().join(format!("arcus_rpcs3_{}", uuid::Uuid::new_v4()));
    // Playable DG game with both EBOOT.BIN and ISO.BIN.EDAT (should dedupe to 1)
    let g1 = tmp.join("NPUB30001");
    std::fs::create_dir_all(g1.join("USRDIR")).unwrap();
    std::fs::write(
        g1.join("PARAM.SFO"),
        build_param_sfo(&[("CATEGORY", "DG"), ("TITLE", "Playable\nDisc"), ("TITLE_ID", "NPUB30001")]),
    ).unwrap();
    std::fs::write(g1.join("USRDIR").join("EBOOT.BIN"), b"bin").unwrap();
    std::fs::write(g1.join("USRDIR").join("ISO.BIN.EDAT"), b"edat").unwrap();
    std::fs::write(g1.join("USRDIR").join("foo.bin"), b"stray").unwrap();

    // Non-playable categories: GD, 2D, PP, SD
    for cat in ["GD", "2D", "PP", "SD"] {
        let d = tmp.join(format!("SKIP_{cat}"));
        std::fs::create_dir_all(d.join("USRDIR")).unwrap();
        std::fs::write(
            d.join("PARAM.SFO"),
            build_param_sfo(&[("CATEGORY", cat), ("TITLE", "Should Skip"), ("TITLE_ID", "BLUS00000")]),
        ).unwrap();
        std::fs::write(d.join("USRDIR").join("EBOOT.BIN"), b"bin").unwrap();
    }

    // Stray update.bin and EBOOT.BIN outside USRDIR
    std::fs::write(tmp.join("update.bin"), b"nope").unwrap();
    std::fs::create_dir_all(tmp.join("NO_USRDIR")).unwrap();
    std::fs::write(
        tmp.join("NO_USRDIR").join("PARAM.SFO"),
        build_param_sfo(&[("CATEGORY", "HG"), ("TITLE", "Wrong Layout"), ("TITLE_ID", "NPUB99999")]),
    ).unwrap();
    std::fs::write(tmp.join("NO_USRDIR").join("EBOOT.BIN"), b"bin").unwrap();

    // Valid .iso disc image
    std::fs::write(tmp.join("Metal Gear Solid 4 (USA).iso"), b"iso").unwrap();

    let emu = make_digital_emulator("rpcs3", "RPCS3", "Sony PlayStation 3", &tmp);
    let games = scan_emulator_roms(&emu).unwrap();
    let _ = std::fs::remove_dir_all(&tmp);

    let titles: Vec<&str> = games.iter().map(|g| g.title.as_str()).collect();
    assert_eq!(titles, vec!["Metal Gear Solid 4", "Playable Disc"]);
    let digital = games.iter().find(|g| g.title == "Playable Disc").unwrap();
    assert!(
        digital
            .rom_path
            .as_deref()
            .unwrap()
            .ends_with("EBOOT.BIN"),
        "RPCS3 must prefer EBOOT.BIN over ISO.BIN.EDAT"
    );
}

#[test]
fn scan_vita3k_and_shadps4_require_sce_sys_param_sfo_and_playable_category() {
    let tmp_vita = std::env::temp_dir().join(format!("arcus_vita_{}", uuid::Uuid::new_v4()));
    let v_ok = tmp_vita.join("PCSE00001");
    std::fs::create_dir_all(v_ok.join("sce_sys")).unwrap();
    std::fs::write(
        v_ok.join("sce_sys").join("param.sfo"),
        build_param_sfo(&[("CATEGORY", "GD"), ("TITLE", "Persona 4 Golden"), ("TITLE_ID", "PCSE00001")]),
    ).unwrap();
    std::fs::write(v_ok.join("eboot.bin"), b"bin").unwrap();
    std::fs::write(tmp_vita.join("stray.bin"), b"nope").unwrap();

    for bad_cat in ["GP", "AC", "GDA", "GDC", "HG"] {
        let v_skip = tmp_vita.join(format!("SKIP_{bad_cat}"));
        std::fs::create_dir_all(v_skip.join("sce_sys")).unwrap();
        std::fs::write(
            v_skip.join("sce_sys").join("param.sfo"),
            build_param_sfo(&[("CATEGORY", bad_cat), ("TITLE", "Skip Me"), ("TITLE_ID", "PCSE00002")]),
        ).unwrap();
        std::fs::write(v_skip.join("eboot.bin"), b"bin").unwrap();
    }

    let vita_games = scan_emulator_roms(&make_digital_emulator(
        "vita3k",
        "Vita3K",
        "Sony PlayStation Vita",
        &tmp_vita,
    ))
    .unwrap();
    let _ = std::fs::remove_dir_all(&tmp_vita);
    assert_eq!(vita_games.len(), 1);
    assert_eq!(vita_games[0].title, "Persona 4 Golden");
    assert_eq!(vita_games[0].external_app_id.as_deref(), Some("PCSE00001"));

    let tmp_ps4 = std::env::temp_dir().join(format!("arcus_ps4_{}", uuid::Uuid::new_v4()));
    let p_ok = tmp_ps4.join("CUSA00900");
    std::fs::create_dir_all(p_ok.join("sce_sys")).unwrap();
    std::fs::write(
        p_ok.join("sce_sys").join("param.sfo"),
        build_param_sfo(&[("CATEGORY", "GD"), ("TITLE", "Bloodborne"), ("TITLE_ID", "CUSA00900")]),
    ).unwrap();
    std::fs::write(p_ok.join("EBOOT.BIN"), b"bin").unwrap();
    std::fs::write(p_ok.join("ISO.BIN.EDAT"), b"edat").unwrap();
    std::fs::write(p_ok.join("random.bin"), b"nope").unwrap();

    for bad_cat in ["GP", "AC", "GDA", "GDC", "PP"] {
        let p_skip = tmp_ps4.join(format!("SKIP_{bad_cat}"));
        std::fs::create_dir_all(p_skip.join("sce_sys")).unwrap();
        std::fs::write(
            p_skip.join("sce_sys").join("param.sfo"),
            build_param_sfo(&[("CATEGORY", bad_cat), ("TITLE", "Ignored App"), ("TITLE_ID", "CUSA00901")]),
        ).unwrap();
        std::fs::write(p_skip.join("EBOOT.BIN"), b"bin").unwrap();
    }

    let ps4_games = scan_emulator_roms(&make_digital_emulator(
        "shadps4",
        "shadPS4",
        "Sony PlayStation 4",
        &tmp_ps4,
    ))
    .unwrap();
    let _ = std::fs::remove_dir_all(&tmp_ps4);
    assert_eq!(ps4_games.len(), 1);
    assert_eq!(ps4_games[0].title, "Bloodborne");
}

#[test]
fn expands_title_id_placeholder_with_stem_fallback() {
    assert_eq!(
        expand_rom_args_with_context(
            "-r \"{title_id}\"",
            "/vita/PCSE00001/eboot.bin",
            None,
            Some("PCSE00001"),
        ),
        "-r \"PCSE00001\""
    );
    assert_eq!(
        expand_rom_args_with_context(
            "-r \"{title_id}\"",
            "/vita/PCSE00001.vpk",
            None,
            None,
        ),
        "-r \"PCSE00001\""
    );
}

#[test]
fn cue_and_gdi_sheets_hide_multitrack_bin_files() {
    let tmp = std::env::temp_dir().join(format!("arcus_cue_multi_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tmp).unwrap();

    let cue = tmp.join("Castlevania - Symphony of the Night (USA).cue");
    let t1 = tmp.join("Castlevania - Symphony of the Night (USA) (Track 1).bin");
    let t2 = tmp.join("Castlevania - Symphony of the Night (USA) (Track 2).bin");
    std::fs::write(
        &cue,
        "FILE \"Castlevania - Symphony of the Night (USA) (Track 1).bin\" BINARY\n  TRACK 01 MODE2/2352\nFILE \"Castlevania - Symphony of the Night (USA) (Track 2).bin\" BINARY\n  TRACK 02 AUDIO\n",
    )
    .unwrap();
    std::fs::write(&t1, b"").unwrap();
    std::fs::write(&t2, b"").unwrap();

    let gdi = tmp.join("Shenmue (USA).gdi");
    let gt1 = tmp.join("track01.bin");
    let gt2 = tmp.join("track02.raw");
    std::fs::write(
        &gdi,
        "2\n1 0 4 2352 track01.bin 0\n2 450 0 2352 track02.raw 0\n",
    )
    .unwrap();
    std::fs::write(&gt1, b"").unwrap();
    std::fs::write(&gt2, b"").unwrap();

    let games = filter_and_group_roms(
        &[cue.clone(), t1, t2, gdi.clone(), gt1, gt2],
        "duckstation",
        "Sony PlayStation",
        true,
    );
    let _ = std::fs::remove_dir_all(&tmp);

    let titles: Vec<&str> = games.iter().map(|g| g.title.as_str()).collect();
    assert_eq!(titles, vec!["Castlevania - Symphony of the Night", "Shenmue"]);
}

#[test]
fn wad_is_ambiguous_and_turbografx_aliases_match() {
    assert_eq!(
        infer_platform_from_rom_path(Path::new("doom2.wad"), "PC (DOS)"),
        "PC (DOS)"
    );
    assert_eq!(
        canonical_platform_alias("NEC TurboGrafx-16"),
        canonical_platform_alias("NEC TurboGrafx 16")
    );
    assert_eq!(canonical_platform_alias("NEC TurboGrafx 16"), "turbografx-16");
}

#[test]
fn expands_rom_name_ext_placeholder() {
    assert_eq!(
        expand_rom_args("--game \"{rom_name_ext}\"", "/roms/scummvm/monkey.scummvm"),
        "--game \"monkey.scummvm\""
    );
    assert_eq!(
        expand_rom_args_with_context(
            "{rom_name_ext}",
            "/roms/dos/doom.dosz",
            None,
            None
        ),
        "doom.dosz"
    );
}

#[test]
fn infer_platform_covers_new_unambiguous_extensions() {
    let fallback = "Unknown";
    let cases = [
        ("Mario64.n64", "Nintendo 64"),
        ("Ocarina.z64", "Nintendo 64"),
        ("GoldenEye.v64", "Nintendo 64"),
        ("HeartGold.nds", "Nintendo DS"),
        ("App.dsi", "Nintendo DS"),
        ("App.ids", "Nintendo DS"),
        ("Zelda.3ds", "Nintendo 3DS"),
        ("Zelda.cci", "Nintendo 3DS"),
        ("Zelda.cxi", "Nintendo 3DS"),
        ("Zelda.cia", "Nintendo 3DS"),
        ("Wario.vb", "Nintendo Virtual Boy"),
        ("Wario.vboy", "Nintendo Virtual Boy"),
        ("Pitfall.a26", "Atari 2600"),
        ("Asteroids.a78", "Atari 7800"),
        ("California.lnx", "Atari Lynx"),
        ("AvP.j64", "Atari Jaguar"),
        ("AvP.jag", "Atari Jaguar"),
        ("DonkeyKong.col", "Coleco ColecoVision"),
        ("DonkeyKong.cv", "Coleco ColecoVision"),
        ("NightStalker.int", "Mattel Intellivision"),
        ("JetSetWilly.tzx", "Sinclair ZX Spectrum"),
        ("Manic.z80", "Sinclair ZX Spectrum"),
        ("Demo.rzx", "Sinclair ZX Spectrum"),
        ("Lemmings.adf", "Commodore Amiga"),
        ("Demo.dms", "Commodore Amiga"),
        ("Game.ipf", "Commodore Amiga"),
        ("WHD.hdf", "Commodore Amiga"),
        ("WHD.lha", "Commodore Amiga"),
        ("LastNinja.d64", "Commodore 64"),
        ("Disk.d71", "Commodore 64"),
        ("Disk.d81", "Commodore 64"),
        ("Tape.t64", "Commodore 64"),
        ("Prog.prg", "Commodore 64"),
        ("Monkey.scummvm", "PC (DOS)"),
        ("Doom.dosz", "PC (DOS)"),
    ];
    for (file, expected) in cases {
        assert_eq!(
            infer_platform_from_rom_path(Path::new(file), fallback),
            expected,
            "failed for {file}"
        );
    }
}

#[test]
fn multi_disc_group_key_separates_platforms_and_omits_single_disc() {
    let dir = PathBuf::from("/roms/shared");
    let ps1 = filter_and_group_roms(
        &[
            dir.join("Resident Evil 2 (Disc 1).chd"),
            dir.join("Resident Evil 2 (Disc 2).chd"),
        ],
        "retroarch",
        "Sony PlayStation",
        true,
    );
    let saturn = filter_and_group_roms(
        &[
            dir.join("Resident Evil 2 (Disc 1).chd"),
            dir.join("Resident Evil 2 (Disc 2).chd"),
        ],
        "retroarch",
        "Sega Saturn",
        true,
    );
    assert_ne!(ps1[0].multi_disc_group_key, saturn[0].multi_disc_group_key);

    let single = filter_and_group_roms(
        &[dir.join("Lonely Game (Disc 1).chd")],
        "duckstation",
        "Sony PlayStation",
        true,
    );
    assert_eq!(single.len(), 1);
    assert_eq!(single[0].edition_label, None);
    assert_eq!(single[0].multi_disc_group_key, None);
}

#[test]
fn windows_1252_cue_and_bom_gdi_hide_referenced_bins() {
    let tmp = std::env::temp_dir().join(format!("arcus_cp1252_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tmp).unwrap();

    // Café in Windows-1252 is 0xE9 ('é')
    let cue = tmp.join("Cafe.cue");
    let track = tmp.join("Caf\u{00E9} (Track 1).bin");
    let mut cue_bytes = b"FILE \"Caf".to_vec();
    cue_bytes.push(0xE9);
    cue_bytes.extend_from_slice(b" (Track 1).bin\" BINARY\r\n  TRACK 01 MODE1/2352\r\n");
    std::fs::write(&cue, cue_bytes).unwrap();
    std::fs::write(&track, b"data").unwrap();

    // .gdi with UTF-8 BOM and leading blank line before track count
    let gdi = tmp.join("Ikaruga.gdi");
    let gt1 = tmp.join("track01.bin");
    let mut gdi_bytes = vec![0xEF, 0xBB, 0xBF];
    gdi_bytes.extend_from_slice(b"\r\n1\r\n1 0 4 2352 track01.bin 0\r\n");
    std::fs::write(&gdi, gdi_bytes).unwrap();
    std::fs::write(&gt1, b"data").unwrap();

    let games = filter_and_group_roms(
        &[cue.clone(), track, gdi.clone(), gt1],
        "flycast",
        "Sega Dreamcast",
        true,
    );
    let _ = std::fs::remove_dir_all(&tmp);

    assert_eq!(games.len(), 2);
    let titles: Vec<&str> = games.iter().map(|g| g.title.as_str()).collect();
    assert_eq!(titles, vec!["Cafe", "Ikaruga"]);
}

#[test]
fn fallback_dir_title_climbs_past_ps3_game_even_at_stop_root() {
    let stop_root = Path::new("/roms/My PS3 Game");
    let ps3_game_dir = stop_root.join("PS3_GAME");
    assert_eq!(fallback_dir_title(&ps3_game_dir, stop_root), "My PS3 Game");
    assert_eq!(fallback_dir_title(Path::new("/PS3_GAME"), Path::new("/")), "PS3_GAME");
}

#[test]
fn shadps4_and_rpcs3_ignore_standalone_iso_bin_edat() {
    let tmp_ps4 = std::env::temp_dir().join(format!("arcus_ps4_edat_{}", uuid::Uuid::new_v4()));
    let game = tmp_ps4.join("CUSA12345");
    std::fs::create_dir_all(game.join("sce_sys")).unwrap();
    std::fs::write(
        game.join("sce_sys").join("param.sfo"),
        build_param_sfo(&[("CATEGORY", "GD"), ("TITLE", "Edat Only"), ("TITLE_ID", "CUSA12345")]),
    ).unwrap();
    std::fs::write(game.join("ISO.BIN.EDAT"), b"edat").unwrap();

    let ps4_games = scan_emulator_roms(&make_digital_emulator(
        "shadps4",
        "shadPS4",
        "Sony PlayStation 4",
        &tmp_ps4,
    )).unwrap();
    let _ = std::fs::remove_dir_all(&tmp_ps4);
    assert!(ps4_games.is_empty(), "ShadPS4 must ignore ISO.BIN.EDAT-only entries");

    let tmp_ps3 = std::env::temp_dir().join(format!("arcus_ps3_edat_{}", uuid::Uuid::new_v4()));
    let g3 = tmp_ps3.join("NPUB12345");
    std::fs::create_dir_all(g3.join("USRDIR")).unwrap();
    std::fs::write(
        g3.join("PARAM.SFO"),
        build_param_sfo(&[("CATEGORY", "DG"), ("TITLE", "Edat Only PS3"), ("TITLE_ID", "NPUB12345")]),
    ).unwrap();
    std::fs::write(g3.join("USRDIR").join("ISO.BIN.EDAT"), b"edat").unwrap();

    let ps3_games = scan_emulator_roms(&make_digital_emulator(
        "rpcs3",
        "RPCS3",
        "Sony PlayStation 3",
        &tmp_ps3,
    )).unwrap();
    let _ = std::fs::remove_dir_all(&tmp_ps3);
    assert!(ps3_games.is_empty(), "RPCS3 must ignore standalone ISO.BIN.EDAT-only entries");
}

#[test]
fn normalize_dedup_path_key_and_steam_vdf_parser_work() {
    assert_eq!(
        normalize_dedup_path_key(Path::new(r"\\?\C:\Emulators\PCSX2\..\PCSX2\pcsx2-qt.exe")),
        "c:/emulators/pcsx2/pcsx2-qt.exe"
    );
    let vdf = r#"
    "libraryfolders"
    {
        "0"
        {
            "path"		"C:\\Program Files (x86)\\Steam"
        }
        "1"
        {
            "path"		"D:\\SteamLibrary"
        }
    }
    "#;
    let libs = parse_steam_library_paths(vdf);
    assert_eq!(libs.len(), 2);
    assert_eq!(libs[0], PathBuf::from(r"C:\Program Files (x86)\Steam"));
    assert_eq!(libs[1], PathBuf::from(r"D:\SteamLibrary"));
}

#[test]
fn emu02_cue_parser_handles_multibyte_utf8_and_bom_without_panicking() {
    let tmp = std::env::temp_dir().join(format!("arcus_emu02_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tmp).unwrap();

    let cue = tmp.join("Game.cue");
    let t1 = tmp.join("Track 1.bin");
    let mut content = String::from("\u{FEFF}REM \u{65E5}\u{672C}\u{8A9E}\n\u{00E9}\u{00E9}\u{00E9}\n");
    content.push_str("\u{FEFF}FILE \"Track 1.bin\" BINARY\n  TRACK 01 MODE1/2352\n");
    std::fs::write(&cue, content.as_bytes()).unwrap();
    std::fs::write(&t1, b"data").unwrap();

    let games = filter_and_group_roms(&[cue, t1], "duckstation", "PlayStation", true);
    let _ = std::fs::remove_dir_all(&tmp);

    assert_eq!(games.len(), 1);
    assert_eq!(games[0].title, "Game");
}

#[test]
fn emu08_canonical_platform_alias_preserves_full_nintendo_names() {
    assert_eq!(canonical_platform_alias("Nintendo Entertainment System"), "nes");
    assert_eq!(canonical_platform_alias("NES"), "nes");
    assert_eq!(canonical_platform_alias("Nintendo 64"), "nintendo 64");
    assert_eq!(canonical_platform_alias("N64"), "nintendo 64");
    assert_eq!(canonical_platform_alias("Super Nintendo Entertainment System"), "snes");
    assert_eq!(canonical_platform_alias("Nintendo DS"), "nintendo ds");
}

#[test]
fn emu09_resolve_working_dir_falls_back_to_exe_parent() {
    let tmp = std::env::temp_dir().join(format!("arcus_emu09_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tmp).unwrap();
    let exe = tmp.join("emu.exe");
    std::fs::write(&exe, b"").unwrap();
    let exe_str = exe.to_string_lossy().to_string();

    assert_eq!(resolve_working_dir(None, &exe_str), Some(tmp.as_path()));
    assert_eq!(resolve_working_dir(Some(""), &exe_str), Some(tmp.as_path()));
    assert_eq!(resolve_working_dir(Some("   "), &exe_str), Some(tmp.as_path()));
    assert_eq!(
        resolve_working_dir(Some("/does/not/exist/anywhere"), &exe_str),
        Some(tmp.as_path())
    );
    // Existing file (not a directory) should also fall back to exe parent.
    assert_eq!(
        resolve_working_dir(Some(&exe_str), &exe_str),
        Some(tmp.as_path())
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn emu10_scan_emulator_roms_errors_when_non_digital_extensions_empty() {
    let tmp = std::env::temp_dir().join(format!("arcus_emu10_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("README.txt"), b"hi").unwrap();

    let emu = Emulator {
        id: "scummvm".to_string(),
        name: "ScummVM".to_string(),
        executable_path: "/emus/scummvm".to_string(),
        working_dir: None,
        launch_args_template: "-f \"{rom_name_ext}\"".to_string(),
        file_extensions_json: "[]".to_string(),
        preset_id: Some("scummvm".to_string()),
        auto_update_enabled: false,
        installed_version: None,
        platforms: Some(vec![crate::models::EmulatorPlatform {
            id: "prof-scumm".to_string(),
            emulator_id: "scummvm".to_string(),
            platform_name: "PC (DOS)".to_string(),
            rom_folders_json: serde_json::to_string(&vec![tmp.to_string_lossy().to_string()])
                .unwrap(),
            scan_subfolders: false,
            group_multi_disc: false,
            exclude_patterns_json: "[]".to_string(),
            profile_name: None,
            launch_args_template: None,
            file_extensions_json: Some("[]".to_string()),
        }]),
    };

    let res = scan_emulator_roms(&emu);
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(res.is_err());
}

#[test]
fn emu12_and_emu24_trim_slashes_escape_root_quote_and_append_rom_path() {
    assert_eq!(trim_trailing_slashes_non_root("/roms/ps2/"), "/roms/ps2");
    assert_eq!(trim_trailing_slashes_non_root(r"D:\ROMs\PS2\"), r"D:\ROMs\PS2");
    assert_eq!(trim_trailing_slashes_non_root(r"D:\"), r"D:\");
    assert_eq!(trim_trailing_slashes_non_root("/"), "/");

    // Windows root trailing backslash doubled before closing quote
    assert_eq!(
        expand_rom_args_with_dir(
            r#"--emu "{EmulatorDir}" "{rom_path}""#,
            "/roms/gba/test.gba",
            Some(r"D:\"),
        ),
        r#"--emu "D:\\" "/roms/gba/test.gba""#
    );

    // EMU-24: {EmulatorDir} alone must still append "{rom_path}"
    assert_eq!(
        expand_rom_args_with_dir(
            r#"-L "{EmulatorDir}/cores/mgba.dll""#,
            "/roms/gba/Minish.gba",
            Some("/emus/ra/"),
        ),
        r#"-L "/emus/ra/cores/mgba.dll" "/roms/gba/Minish.gba""#
    );
}

#[test]
fn emu17_and_emu18_hide_img_and_referenced_non_sheet_files_and_collapse_paths() {
    let tmp = std::env::temp_dir().join(format!("arcus_emu17_{}", uuid::Uuid::new_v4()));
    let sub = tmp.join("sub");
    std::fs::create_dir_all(&sub).unwrap();

    let ccd = tmp.join("Tekken 3.ccd");
    let img = tmp.join("Tekken 3.img");
    let cue = tmp.join("AudioGame.cue");
    let wav = sub.join("track02.wav");
    std::fs::write(&ccd, b"").unwrap();
    std::fs::write(&img, b"").unwrap();
    // Relative path with "./" and "../" that collapses via normalize_path_key
    std::fs::write(&cue, b"\xEF\xBB\xBFFILE \"./sub/../sub/track02.wav\" WAVE\n").unwrap();
    std::fs::write(&wav, b"").unwrap();

    let games = filter_and_group_roms(
        &[ccd, img, cue, wav],
        "duckstation",
        "PlayStation",
        true,
    );
    let _ = std::fs::remove_dir_all(&tmp);

    let titles: Vec<&str> = games.iter().map(|g| g.title.as_str()).collect();
    assert_eq!(titles, vec!["AudioGame", "Tekken 3"]);
    assert_eq!(
        normalize_path_key(Path::new("/roms/ps1/./sub/../track.wav")),
        PathBuf::from("/roms/ps1/track.wav")
    );
}

#[test]
fn emu19_multi_disc_group_key_separates_distinct_regions() {
    let dir = PathBuf::from("/roms/ps1");
    let files = vec![
        dir.join("Xenogears (USA) (Disc 1).chd"),
        dir.join("Xenogears (USA) (Disc 2).chd"),
        dir.join("Xenogears (Japan) (Disc 1).chd"),
        dir.join("Xenogears (Japan) (Disc 2).chd"),
    ];
    let games = filter_and_group_roms(&files, "duckstation", "PlayStation", true);
    assert_eq!(games.len(), 4);
    let jp: Vec<_> = games
        .iter()
        .filter(|g| g.rom_path.as_deref().unwrap().contains("(Japan)"))
        .collect();
    let us: Vec<_> = games
        .iter()
        .filter(|g| g.rom_path.as_deref().unwrap().contains("(USA)"))
        .collect();
    assert_eq!(jp.len(), 2);
    assert_eq!(us.len(), 2);
    assert_eq!(jp[0].multi_disc_group_key, jp[1].multi_disc_group_key);
    assert_eq!(us[0].multi_disc_group_key, us[1].multi_disc_group_key);
    assert_ne!(jp[0].multi_disc_group_key, us[0].multi_disc_group_key);
}

#[test]
fn emu20_clean_rom_title_preserves_subtitles_and_editions() {
    assert_eq!(clean_rom_title("Persona 5 (Deluxe) (USA)"), "Persona 5 (Deluxe)");
    assert_eq!(
        clean_rom_title("Baldur's Gate (Enhanced Edition) (Europe)"),
        "Baldur's Gate (Enhanced Edition)"
    );
    assert_eq!(
        clean_rom_title("Street Fighter II (World Warrior) (Japan)"),
        "Street Fighter II (World Warrior)"
    );
    assert_eq!(clean_rom_title("Shenmue (Pt. 2) (En,Fr,De,Es)"), "Shenmue (Pt. 2)");
    assert_eq!(clean_rom_title("Zelda (USA, Europe) (Rev 1)"), "Zelda");
}

#[test]
fn emu21_peek_zip_handles_zip64_locator_and_data_descriptor_fallback() {
    let tmp = std::env::temp_dir().join(format!("arcus_emu21_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tmp).unwrap();

    // Data-descriptor fallback: no EOCD, flags = 0x0008, comp_size = 0
    let mut dd = Vec::new();
    for (name, data) in [("first.nes", b"abcd".as_slice()), ("second.gba", b"ef".as_slice())] {
        dd.extend_from_slice(&[0x50, 0x4B, 0x03, 0x04]);
        dd.extend_from_slice(&20u16.to_le_bytes());
        dd.extend_from_slice(&0x0008u16.to_le_bytes()); // data descriptor flag
        dd.extend_from_slice(&0u16.to_le_bytes()); // method
        dd.extend_from_slice(&0u16.to_le_bytes()); // mod time
        dd.extend_from_slice(&0u16.to_le_bytes()); // mod date
        dd.extend_from_slice(&0u32.to_le_bytes()); // crc
        dd.extend_from_slice(&0u32.to_le_bytes()); // comp_size = 0
        dd.extend_from_slice(&0u32.to_le_bytes()); // uncomp_size = 0
        dd.extend_from_slice(&(name.len() as u16).to_le_bytes());
        dd.extend_from_slice(&0u16.to_le_bytes()); // extra len
        dd.extend_from_slice(name.as_bytes());
        dd.extend_from_slice(data);
    }
    let dd_path = tmp.join("dd.zip");
    std::fs::write(&dd_path, &dd).unwrap();
    assert_eq!(peek_zip_entry_extensions(&dd_path), vec![".nes", ".gba"]);

    // ZIP64 EOCD Locator pointing to ZIP64 EOCD Record
    let name = b"zelda.sfc";
    let mut cd = Vec::new();
    cd.extend_from_slice(&[0x50, 0x4B, 0x01, 0x02]);
    cd.extend_from_slice(&[0u8; 24]);
    cd.extend_from_slice(&(name.len() as u16).to_le_bytes()); // 28..30
    cd.extend_from_slice(&[0u8; 16]); // 30..46
    cd.extend_from_slice(name);

    let z64_offset = cd.len() as u64;
    let cd_size = cd.len() as u64;
    let mut z64 = Vec::new();
    z64.extend_from_slice(&cd);
    // ZIP64 EOCD record (56 bytes)
    z64.extend_from_slice(&[0x50, 0x4B, 0x06, 0x06]);
    z64.extend_from_slice(&44u64.to_le_bytes()); // size of remaining record
    z64.extend_from_slice(&[0u8; 28]); // offsets 12..40
    z64.extend_from_slice(&cd_size.to_le_bytes()); // 40..48
    z64.extend_from_slice(&0u64.to_le_bytes()); // 48..56 (cd_offset = 0)
    // ZIP64 EOCD locator (20 bytes)
    z64.extend_from_slice(&[0x50, 0x4B, 0x06, 0x07]);
    z64.extend_from_slice(&0u32.to_le_bytes());
    z64.extend_from_slice(&z64_offset.to_le_bytes());
    z64.extend_from_slice(&1u32.to_le_bytes());
    // Standard EOCD with 0xFFFFFFFF placeholders
    z64.extend_from_slice(&[0x50, 0x4B, 0x05, 0x06]);
    z64.extend_from_slice(&[0u8; 8]);
    z64.extend_from_slice(&u32::MAX.to_le_bytes());
    z64.extend_from_slice(&u32::MAX.to_le_bytes());
    z64.extend_from_slice(&0u16.to_le_bytes());

    let z64_path = tmp.join("z64.zip");
    std::fs::write(&z64_path, &z64).unwrap();
    assert_eq!(peek_zip_entry_extensions(&z64_path), vec![".sfc"]);

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn emu23_disambiguates_dosbox_vs_dosbox_staging_by_product_name() {
    let defs = parse_emulator_definitions(include_str!("../../../resources/emulators.json"))
        .expect("valid emulators.json");
    let matches: Vec<&EmulatorDefinition> = defs
        .iter()
        .filter(|d| d.exe_patterns.iter().any(|p| pattern_matches_exe(p, "dosbox.exe")))
        .collect();
    assert!(matches.len() >= 2, "both dosbox and dosbox_staging should match dosbox.exe");
    assert_eq!(
        disambiguate_emulator_def(&matches, Some("DOSBox Staging")).id,
        "dosbox_staging"
    );
    assert_eq!(
        disambiguate_emulator_def(&matches, Some("DOSBox")).id,
        "dosbox"
    );
}

#[test]
fn emu25_gcz_is_ambiguous() {
    assert_eq!(unambiguous_platform_for_ext(".gcz"), None);
    assert_eq!(unambiguous_platform_for_ext(".gcm"), Some("Nintendo GameCube"));
}

#[test]
fn bundled_emulators_json_validates_all_regexes_and_presets() {
    let raw = include_str!("../../../resources/emulators.json");
    let defs = parse_emulator_definitions(raw).expect("valid emulators.json");
    assert_eq!(defs.len(), 96, "expected 96 presets");

    for def in &defs {
        for pat in &def.exe_patterns {
            let p = pat.trim();
            assert!(!p.is_empty(), "empty pattern in {}", def.id);
            let regex_pat = if p.starts_with("(?") {
                p.to_string()
            } else {
                format!("(?i){p}")
            };
            Regex::new(&regex_pat).unwrap_or_else(|e| {
                panic!("invalid regex in {} ({p}): {e}", def.id);
            });
        }
    }

    let by_id = |id: &str| defs.iter().find(|d| d.id == id).expect(id);
    // EMU-01
    assert!(by_id("vita3k").default_args.contains("{title_id}"));
    // EMU-04
    assert!(by_id("scummvm").default_args.contains("\"{rom_name_ext}\""));
    // EMU-05
    assert!(!by_id("ares").default_args.contains("--system"));
    assert!(!by_id("bluemsx").default_args.contains("ColecoVision"));
    assert!(!by_id("jgenesis").default_args.contains("--hardware"));
    assert!(!by_id("ralibretro").default_args.contains("81_libretro"));
    // EMU-26
    assert!(by_id("teknoparrot").default_args.contains("\"{rom_name}.xml\""));
    assert!(by_id("mame").default_args.contains("\"{rom_name}\""));
    assert!(by_id("model2emulator").default_args.contains("\"{rom_name}\""));
    // EMU-27
    let punes_exts = &by_id("punes").file_extensions;
    assert!(punes_exts.contains(&".7z".to_string()) && !punes_exts.contains(&".7zip".to_string()));
    assert!(punes_exts.contains(&".nsfe".to_string()) && !punes_exts.contains(&".nfse".to_string()));
    let m64py_exts = &by_id("m64py").file_extensions;
    assert!(m64py_exts.contains(&".gz".to_string()) && !m64py_exts.contains(&".gzip".to_string()));
    assert!(m64py_exts.contains(&".bz2".to_string()) && !m64py_exts.contains(&".bzip2".to_string()));
    assert!(!by_id("winuae").default_args.contains(" -0 "));
    // EMU-37
    assert_eq!(by_id("gbe+").exe_patterns, vec![r"^gbe_plus_qt.*\.exe$"]);
    assert_eq!(by_id("mgba").exe_patterns, vec![r"^mGBA\.exe$"]);
    assert_eq!(by_id("ralibretro").exe_patterns, vec![r"^RALibretro\.exe$"]);
    // EMU-04 (v0.1.4.4 audit)
    assert_eq!(by_id("pcem").file_extensions, vec![".cfg"]);
    assert_eq!(by_id("scummvm").file_extensions, vec![".scummvm"]);
}

#[test]
fn emu05_expand_rom_args_is_single_pass() {
    let out = expand_rom_args_with_context(
        "--rom \"{rom_name}\" --id \"{title_id}\" --path \"{rom_path}\"",
        "/roms/{rom_dir}/{title_id}.iso",
        Some("/emus/{rom_name}"),
        Some("{ImagePath}"),
    );
    assert_eq!(
        out,
        "--rom \"{title_id}\" --id \"{ImagePath}\" --path \"/roms/{rom_dir}/{title_id}.iso\""
    );
}

#[test]
fn emu06_sheet_stems_use_normalized_parent_key() {
    let files = vec![
        PathBuf::from(r"/ROMS/PS1/./Game.cue"),
        PathBuf::from(r"/roms/ps1/Game.bin"),
    ];
    let games = filter_and_group_roms_with_profile(
        &files,
        "duckstation",
        None,
        "PlayStation",
        true,
    );
    assert_eq!(games.len(), 1);
    assert!(games[0]
        .rom_path
        .as_deref()
        .is_some_and(|p| p.ends_with("Game.cue")));
}

#[test]
fn emu08_multi_disc_parent_key_uses_normalized_path() {
    let files = vec![
        PathBuf::from(r"\\?\C:\Roms\PS1\Game (USA) (Disc 1).chd"),
        PathBuf::from(r"c:/roms/ps1/./sub/../Game (USA) (Disc 2).chd"),
    ];
    let games = filter_and_group_roms_with_profile(
        &files,
        "duckstation",
        None,
        "PlayStation",
        true,
    );
    assert_eq!(games.len(), 2);
    assert!(games[0].multi_disc_group_key.is_some());
    assert_eq!(games[0].multi_disc_group_key, games[1].multi_disc_group_key);
}

#[test]
fn emu09_normalize_dedup_path_key_preserves_unc_paths() {
    assert_eq!(
        normalize_dedup_path_key(Path::new(r"\\?\UNC\Server\Share\Roms\game.iso")),
        "//server/share/roms/game.iso"
    );
    assert_eq!(
        normalize_dedup_path_key(Path::new("//?/unc/SERVER/share/Roms/./a/../game.iso")),
        "//server/share/roms/game.iso"
    );
    assert_eq!(
        normalize_dedup_path_key(Path::new(r"\\Server\Share\Roms\game.iso")),
        "//server/share/roms/game.iso"
    );
    assert_eq!(
        normalize_dedup_path_key(Path::new(r"\\Server\Share\..\..\Roms\game.iso")),
        "//server/share/roms/game.iso"
    );
    assert_eq!(
        normalize_dedup_path_key(Path::new(r"\\?\C:\Roms\game.iso")),
        "c:/roms/game.iso"
    );
}

#[test]
fn emu11_clean_rom_title_preserves_rev_words_and_strips_revisions() {
    assert_eq!(
        clean_rom_title("Shinobi (Revenge) (USA)"),
        "Shinobi (Revenge)"
    );
    assert_eq!(
        clean_rom_title("Dance Dance (Revolution) (Japan)"),
        "Dance Dance (Revolution)"
    );
    assert_eq!(
        clean_rom_title("Quake (Revisited) (Europe)"),
        "Quake (Revisited)"
    );
    assert_eq!(clean_rom_title("Metroid (USA) (Rev 1)"), "Metroid");
    assert_eq!(clean_rom_title("Metroid (USA) (Rev1)"), "Metroid");
    assert_eq!(clean_rom_title("Metroid (USA) (Rev1.2)"), "Metroid");
    assert_eq!(clean_rom_title("Metroid (USA) (RevA)"), "Metroid");
    assert_eq!(clean_rom_title("Metroid (USA) (Rev B)"), "Metroid");
}

#[test]
fn normalize_launch_args_for_os_fixes_libretro_paths_on_windows_only() {
    // `-L` next arg normalization on Windows (mixed separators from saved DB profile)
    let args_l = vec![
        "-f".into(),
        "-L".into(),
        r"C:\RetroArch-Win64/cores/melondsds_libretro.dll".into(),
        r"D:\ROMs\NDS\Mario.nds".into(),
    ];
    assert_eq!(
        normalize_launch_args_for_os(args_l.clone(), true),
        vec![
            "-f",
            "-L",
            r"C:\RetroArch-Win64\cores\melondsds_libretro.dll",
            r"D:\ROMs\NDS\Mario.nds",
        ]
    );
    // Passthrough on Unix
    assert_eq!(normalize_launch_args_for_os(args_l, false)[2], r"C:\RetroArch-Win64/cores/melondsds_libretro.dll");

    // `--libretro` next arg normalization on Windows
    let args_long = vec![
        "--libretro".into(),
        "C:/RetroArch/cores/melondsds_libretro.dll".into(),
        "/roms/game.nds".into(),
    ];
    assert_eq!(
        normalize_launch_args_for_os(args_long.clone(), true),
        vec![
            "--libretro",
            r"C:\RetroArch\cores\melondsds_libretro.dll",
            "/roms/game.nds",
        ]
    );
    assert_eq!(normalize_launch_args_for_os(args_long, false)[1], "C:/RetroArch/cores/melondsds_libretro.dll");

    // `--libretro=<path>` normalization on Windows
    let args_eq = vec![
        "--libretro=C:/RetroArch/cores/mgba_libretro.dll".into(),
        "--config".into(),
        "https://example.com/foo/bar".into(),
    ];
    assert_eq!(
        normalize_launch_args_for_os(args_eq.clone(), true),
        vec![
            r"--libretro=C:\RetroArch\cores\mgba_libretro.dll",
            "--config",
            "https://example.com/foo/bar",
        ]
    );
    assert_eq!(normalize_launch_args_for_os(args_eq, false)[0], "--libretro=C:/RetroArch/cores/mgba_libretro.dll");

    // Non-libretro args left untouched on Windows
    let args_other = vec![
        "-f".into(),
        "--appendconfig".into(),
        "C:/RetroArch/config/override.cfg".into(),
        "http://localhost/api".into(),
    ];
    assert_eq!(normalize_launch_args_for_os(args_other.clone(), true), args_other);
}

#[test]
fn validate_libretro_core_path_guards_missing_cores() {
    let temp = std::env::temp_dir().join(format!(
        "arcus-core-guard-test-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let cores_dir = temp.join("cores");
    std::fs::create_dir_all(&cores_dir).unwrap();
    let existing_core = cores_dir.join("mgba_libretro.dll");
    std::fs::write(&existing_core, b"").unwrap();
    let missing_abs = cores_dir.join("missing_libretro.dll");
    let missing_abs_str = missing_abs.to_string_lossy().into_owned();

    // Missing absolute path returns Err mentioning the path
    let err = validate_libretro_core_path(
        &["-L".into(), missing_abs_str.clone()],
        Some(&temp),
    )
    .unwrap_err();
    assert!(err.contains(&missing_abs_str), "unexpected error: {err}");

    // Missing relative path resolved against working_dir returns Err
    let err = validate_libretro_core_path(
        &["--libretro".into(), "cores/nope_libretro.so".into()],
        Some(&temp),
    )
    .unwrap_err();
    assert!(err.contains("cores/nope_libretro.so"), "unexpected error: {err}");

    // Existing core file returns Ok (both absolute and relative)
    assert!(validate_libretro_core_path(
        &["-L".into(), existing_core.to_string_lossy().into_owned()],
        None,
    )
    .is_ok());
    assert!(validate_libretro_core_path(
        &["-L".into(), "cores/mgba_libretro.dll".into()],
        Some(&temp),
    )
    .is_ok());

    // Bare core name (-L mgba) returns Ok
    assert!(validate_libretro_core_path(&["-L".into(), "mgba".into()], Some(&temp)).is_ok());

    // --libretro=<missing> returns Err
    let err = validate_libretro_core_path(
        &[format!("--libretro={missing_abs_str}")],
        Some(&temp),
    )
    .unwrap_err();
    assert!(err.contains(&missing_abs_str), "unexpected error: {err}");

    let _ = std::fs::remove_dir_all(&temp);
}

