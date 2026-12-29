//! Emulator auto-detection, ROM folder scanning (with `.bin`/`.cue` exclusion
//! and multi-disc grouping), ROM launching, and GitHub Releases update checks.

use crate::launchers::split_args;
use crate::models::{
    DetectedEmulator, DiscoveredGame, Emulator, EmulatorUpdateInfo, GameSource, RetroArchCoreInfo,
};
use regex::Regex;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use walkdir::WalkDir;

#[derive(Debug, Deserialize)]
struct EmulatorDefinitionsFile {
    emulators: Vec<EmulatorDefinition>,
}

#[derive(Debug, Deserialize)]
struct EmulatorDefinition {
    id: String,
    name: String,
    #[serde(default)]
    #[allow(dead_code)]
    website: Option<String>,
    #[serde(default)]
    exe_patterns: Vec<String>,
    #[serde(default)]
    #[allow(dead_code)]
    product_name_hints: Vec<String>,
    #[serde(default)]
    default_args: String,
    #[serde(default)]
    platforms: Vec<String>,
    #[serde(default)]
    file_extensions: Vec<String>,
    #[serde(default)]
    update_repo: Option<String>,
}

#[derive(Debug, Default)]
struct PeVersionInfo {
    file_version: Option<String>,
    #[allow(dead_code)]
    product_name: Option<String>,
    #[allow(dead_code)]
    original_filename: Option<String>,
}

fn parse_emulator_definitions(definitions_json: &str) -> Result<Vec<EmulatorDefinition>, String> {
    if let Ok(wrapped) = serde_json::from_str::<EmulatorDefinitionsFile>(definitions_json) {
        return Ok(wrapped.emulators);
    }
    serde_json::from_str::<Vec<EmulatorDefinition>>(definitions_json)
        .map_err(|e| format!("Invalid emulators.json definitions: {e}"))
}

fn is_ignored_exe(file_name: &str) -> bool {
    let lower = file_name.to_ascii_lowercase();
    if lower.starts_with("unins")
        || lower.starts_with("vc_redist")
        || lower.starts_with("dxsetup")
    {
        return true;
    }
    const IGNORED_SUBSTRINGS: &[&str] = &[
        "uninstall",
        "crashpad",
        "crashreport",
        "crash_report",
        "crash-handler",
        "bugsplat",
        "updater",
        "auto-update",
        "autoupdate",
        "redist",
        "vcredist",
        "helper_setup",
        "qtwebengineprocess",
        "createdump",
    ];
    IGNORED_SUBSTRINGS.iter().any(|s| lower.contains(s))
}

fn pattern_matches_exe(pattern: &str, file_name: &str) -> bool {
    let pat = pattern.trim();
    if pat.is_empty() {
        return false;
    }

    // Try simple glob match first for wildcard patterns like `pcsx2-*.exe`.
    if simple_glob_match(pat, file_name) {
        return true;
    }

    // Compile as case-insensitive regex (Playnite `exe_patterns` style).
    // Guard against bare glob `*` at the start which isn't valid regex.
    let regex_pat = if pat.starts_with('*') {
        format!("(?i)^{}$", regex::escape(pat).replace(r"\*", ".*").replace(r"\?", "."))
    } else if pat.starts_with("(?") {
        pat.to_string()
    } else {
        format!("(?i){pat}")
    };

    Regex::new(&regex_pat)
        .map(|re| re.is_match(file_name))
        .unwrap_or(false)
}

/// Auto-detects installed emulators by scanning `search_dirs` (when provided)
/// or standard Windows install locations (when `search_dirs` is empty) against
/// the bundled `emulators.json` definitions.
pub fn detect_emulators(
    search_dirs: Vec<String>,
    definitions_json: &str,
) -> Result<Vec<DetectedEmulator>, String> {
    let defs = parse_emulator_definitions(definitions_json)?;

    let user_dirs: Vec<PathBuf> = search_dirs
        .into_iter()
        .map(|d| d.trim().to_string())
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .collect();

    let (dirs_to_scan, max_depth): (Vec<PathBuf>, usize) = if !user_dirs.is_empty() {
        (
            user_dirs.into_iter().filter(|p| p.exists()).collect(),
            5,
        )
    } else {
        (
            standard_emulator_dirs()
                .into_iter()
                .filter(|p| p.exists())
                .collect(),
            3,
        )
    };

    let mut detected = Vec::new();
    let mut seen_paths = HashSet::new();

    for dir in dirs_to_scan {
        for entry in WalkDir::new(&dir)
            .max_depth(max_depth)
            .follow_links(false)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if !file_name.to_ascii_lowercase().ends_with(".exe") {
                continue;
            }
            if is_ignored_exe(file_name) {
                continue;
            }

            let canonical = path.to_string_lossy().to_ascii_lowercase();
            if seen_paths.contains(&canonical) {
                continue;
            }

            let matched_def = defs.iter().find(|def| {
                def.exe_patterns
                    .iter()
                    .any(|pat| pattern_matches_exe(pat, file_name))
            });

            if let Some(def) = matched_def {
                seen_paths.insert(canonical);
                let pe_info = read_pe_version_info(path);
                let working_dir = path
                    .parent()
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_default();

                detected.push(DetectedEmulator {
                    preset_id: def.id.clone(),
                    name: def.name.clone(),
                    executable_path: path.to_string_lossy().to_string(),
                    working_dir,
                    launch_args_template: def.default_args.clone(),
                    platforms: def.platforms.clone(),
                    file_extensions: def.file_extensions.clone(),
                    installed_version: pe_info.file_version,
                    update_repo: def.update_repo.clone(),
                });
            }
        }
    }

    detected.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(detected)
}

#[cfg(target_os = "windows")]
fn standard_emulator_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![
        PathBuf::from(r"C:\Emulators"),
        PathBuf::from(r"C:\Program Files"),
        PathBuf::from(r"C:\Program Files (x86)"),
    ];
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        dirs.push(PathBuf::from(local).join("Programs"));
    }
    if let Ok(roaming) = std::env::var("APPDATA") {
        dirs.push(PathBuf::from(roaming));
    }
    dirs
}

#[cfg(not(target_os = "windows"))]
fn standard_emulator_dirs() -> Vec<PathBuf> {
    Vec::new()
}

#[cfg(target_os = "windows")]
fn read_pe_version_info(exe_path: &Path) -> PeVersionInfo {
    let escaped = exe_path.to_string_lossy().replace('\'', "''");
    let script = format!(
        "$vi = (Get-Item -LiteralPath '{escaped}').VersionInfo; \
         [PSCustomObject]@{{ \
           FileVersion = $vi.FileVersion; \
           ProductName = $vi.ProductName; \
           OriginalFilename = $vi.OriginalFilename \
         }} | ConvertTo-Json -Compress"
    );
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let Ok(output) = cmd.output() else {
        return PeVersionInfo::default();
    };
    if !output.status.success() {
        return PeVersionInfo::default();
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let Ok(val) = serde_json::from_str::<serde_json::Value>(text.trim()) else {
        return PeVersionInfo::default();
    };
    let clean = |k: &str| {
        val.get(k)
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };
    PeVersionInfo {
        file_version: clean("FileVersion"),
        product_name: clean("ProductName"),
        original_filename: clean("OriginalFilename"),
    }
}

#[cfg(not(target_os = "windows"))]
fn read_pe_version_info(_exe_path: &Path) -> PeVersionInfo {
    PeVersionInfo::default()
}

/// Metadata extracted from a Sony `PARAM.SFO` file (PS3, PS Vita, PS4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParamSfoInfo {
    pub title: Option<String>,
    pub title_id: Option<String>,
    pub category: Option<String>,
}

fn clean_sfo_text(raw: &str) -> Option<String> {
    let trimmed = raw.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    if trimmed.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(trimmed.len());
    let mut prev_ws = false;
    for ch in trimmed.chars() {
        if ch == '\0' {
            break;
        }
        if ch == '\n' || ch == '\r' || ch == '\t' || ch.is_whitespace() {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            out.push(ch);
            prev_ws = false;
        }
    }
    let final_str = out.trim().to_string();
    if final_str.is_empty() {
        None
    } else {
        Some(final_str)
    }
}

/// Pure-Rust bounds-checked parser for Sony `PARAM.SFO` binary files.
/// Extracts `TITLE`, `TITLE_ID`, and `CATEGORY`. Returns `None` on invalid magic,
/// truncation, malformed offsets, or integer overflow. Never panics.
pub fn parse_param_sfo(bytes: &[u8]) -> Option<ParamSfoInfo> {
    if bytes.len() < 0x14 {
        return None;
    }
    // Validate magic "\0PSF"
    if &bytes[0..4] != &[0x00, 0x50, 0x53, 0x46] {
        return None;
    }

    let key_table_offset =
        u32::from_le_bytes([bytes[0x08], bytes[0x09], bytes[0x0A], bytes[0x0B]]) as usize;
    let data_table_offset =
        u32::from_le_bytes([bytes[0x0C], bytes[0x0D], bytes[0x0E], bytes[0x0F]]) as usize;
    let entry_count =
        u32::from_le_bytes([bytes[0x10], bytes[0x11], bytes[0x12], bytes[0x13]]) as usize;

    const INDEX_TABLE_OFFSET: usize = 0x14;
    const INDEX_ROW_LEN: usize = 0x10;

    let index_table_size = entry_count.checked_mul(INDEX_ROW_LEN)?;
    let index_table_end = INDEX_TABLE_OFFSET.checked_add(index_table_size)?;

    if index_table_end > key_table_offset
        || key_table_offset > bytes.len()
        || data_table_offset > bytes.len()
    {
        return None;
    }

    let mut title: Option<String> = None;
    let mut title_id: Option<String> = None;
    let mut category: Option<String> = None;

    for i in 0..entry_count {
        let entry_offset = INDEX_TABLE_OFFSET.checked_add(i.checked_mul(INDEX_ROW_LEN)?)?;
        let entry_end = entry_offset.checked_add(INDEX_ROW_LEN)?;
        if entry_end > bytes.len() {
            return None;
        }

        let rel_key_offset =
            u16::from_le_bytes([bytes[entry_offset], bytes[entry_offset + 1]]) as usize;
        let data_format = u16::from_le_bytes([bytes[entry_offset + 2], bytes[entry_offset + 3]]);
        let data_len = u32::from_le_bytes([
            bytes[entry_offset + 4],
            bytes[entry_offset + 5],
            bytes[entry_offset + 6],
            bytes[entry_offset + 7],
        ]) as usize;
        let rel_data_offset = u32::from_le_bytes([
            bytes[entry_offset + 12],
            bytes[entry_offset + 13],
            bytes[entry_offset + 14],
            bytes[entry_offset + 15],
        ]) as usize;

        let key_offset = key_table_offset.checked_add(rel_key_offset)?;
        if key_offset >= bytes.len() {
            return None;
        }
        let key_end_rel = bytes[key_offset..].iter().position(|&b| b == 0)?;
        let key_end = key_offset.checked_add(key_end_rel)?;
        let key = std::str::from_utf8(&bytes[key_offset..key_end]).ok()?;

        if !matches!(key, "TITLE" | "TITLE_ID" | "CATEGORY") {
            continue;
        }

        let data_offset = data_table_offset.checked_add(rel_data_offset)?;
        let data_end = data_offset.checked_add(data_len)?;
        if data_end > bytes.len() {
            return None;
        }

        // 0x0404 (1028) is uint32; we only care about UTF-8 string fields here.
        if data_format == 0x0404 {
            continue;
        }

        let raw = String::from_utf8_lossy(&bytes[data_offset..data_end]);
        let cleaned = clean_sfo_text(&raw);

        match key {
            "TITLE" => title = cleaned,
            "TITLE_ID" => title_id = cleaned,
            "CATEGORY" => category = cleaned,
            _ => {}
        }
    }

    Some(ParamSfoInfo {
        title,
        title_id,
        category,
    })
}

const RPCS3_PLAYABLE_SFO_CATEGORIES: &[&str] = &["HG", "DG", "2P", "2G", "1P", "PE", "MN"];
const VITA_PS4_PLAYABLE_SFO_CATEGORIES: &[&str] = &["GD"];

fn is_playable_sfo_category(emu: DigitalGameEmulator, category: &str) -> bool {
    let upper = category.trim().to_ascii_uppercase();
    match emu {
        DigitalGameEmulator::Rpcs3 => RPCS3_PLAYABLE_SFO_CATEGORIES.contains(&upper.as_str()),
        DigitalGameEmulator::Vita3k | DigitalGameEmulator::ShadPs4 => {
            VITA_PS4_PLAYABLE_SFO_CATEGORIES.contains(&upper.as_str())
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DigitalGameEmulator {
    Rpcs3,
    Vita3k,
    ShadPs4,
}

fn detect_digital_emulator(emulator: &Emulator) -> Option<DigitalGameEmulator> {
    for candidate in [
        emulator.preset_id.as_deref(),
        Some(emulator.id.as_str()),
        Some(emulator.name.as_str()),
    ] {
        if let Some(raw) = candidate {
            let lower = raw.trim().to_ascii_lowercase();
            if lower.contains("rpcs3") {
                return Some(DigitalGameEmulator::Rpcs3);
            }
            if lower.contains("vita3k") {
                return Some(DigitalGameEmulator::Vita3k);
            }
            if lower.contains("shadps4") {
                return Some(DigitalGameEmulator::ShadPs4);
            }
        }
    }
    None
}

fn find_child_case_insensitive(dir: &Path, target_name: &str) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.filter_map(|e| e.ok()) {
        if let Some(name) = entry.file_name().to_str() {
            if name.eq_ignore_ascii_case(target_name) {
                return Some(entry.path());
            }
        }
    }
    None
}

fn find_sce_sys_param_sfo(game_dir: &Path) -> Option<PathBuf> {
    let sce_sys = find_child_case_insensitive(game_dir, "sce_sys")?;
    if !sce_sys.is_dir() {
        return None;
    }
    let sfo = find_child_case_insensitive(&sce_sys, "param.sfo")?;
    if sfo.is_file() {
        Some(sfo)
    } else {
        None
    }
}

fn fallback_dir_title(dir: &Path, stop_root: &Path) -> String {
    let name = dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    if name.eq_ignore_ascii_case("PS3_GAME") {
        if let Some(parent) = dir.parent() {
            if parent != stop_root {
                if let Some(pn) = parent.file_name().and_then(|n| n.to_str()) {
                    if !pn.trim().is_empty() {
                        return pn.to_string();
                    }
                }
            }
        }
    }
    name.to_string()
}

fn scan_digital_games(
    kind: DigitalGameEmulator,
    folders: &[String],
    excludes: &[String],
    emulator_id: &str,
    platform_id: &str,
    platform_name: &str,
) -> (Vec<DiscoveredGame>, Vec<PathBuf>) {
    let mut digital_games = Vec::new();
    let mut iso_files = Vec::new();
    let mut rpcs3_by_dir: HashMap<PathBuf, (bool, DiscoveredGame)> = HashMap::new();
    let mut seen_game_dirs: HashSet<PathBuf> = HashSet::new();

    for folder in folders {
        let root = PathBuf::from(folder.trim());
        if !root.exists() {
            continue;
        }
        for entry in WalkDir::new(&root)
            .follow_links(false)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let path_str = path.to_string_lossy();
            if excludes
                .iter()
                .any(|pat| simple_glob_match(pat, file_name) || simple_glob_match(pat, &path_str))
            {
                continue;
            }

            let is_eboot = file_name.eq_ignore_ascii_case("EBOOT.BIN");
            let is_edat = file_name.eq_ignore_ascii_case("ISO.BIN.EDAT");
            let is_iso = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("iso"));

            match kind {
                DigitalGameEmulator::Rpcs3 => {
                    if is_iso {
                        iso_files.push(path.to_path_buf());
                        continue;
                    }
                    if !is_eboot && !is_edat {
                        continue;
                    }
                    let Some(usrdir) = path.parent() else {
                        continue;
                    };
                    let usrdir_name = usrdir
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or_default();
                    if !usrdir_name.eq_ignore_ascii_case("USRDIR") {
                        continue;
                    }
                    let Some(game_dir) = usrdir.parent() else {
                        continue;
                    };
                    let dir_key = normalize_path_key(game_dir);
                    if let Some(&(existing_is_eboot, _)) = rpcs3_by_dir.get(&dir_key) {
                        if existing_is_eboot || !is_eboot {
                            continue;
                        }
                    }
                    let Some(sfo_path) = find_child_case_insensitive(game_dir, "PARAM.SFO") else {
                        continue;
                    };
                    if !sfo_path.is_file() {
                        continue;
                    }
                    let Ok(bytes) = std::fs::read(&sfo_path) else {
                        continue;
                    };
                    let Some(info) = parse_param_sfo(&bytes) else {
                        continue;
                    };
                    if !info
                        .category
                        .as_deref()
                        .is_some_and(|c| is_playable_sfo_category(kind, c))
                    {
                        continue;
                    }
                    let title = info
                        .title
                        .filter(|t| !t.trim().is_empty())
                        .unwrap_or_else(|| fallback_dir_title(game_dir, &root));
                    let rom_path_str = path.to_string_lossy().to_string();
                    let install_size_bytes = std::fs::metadata(path).ok().map(|m| m.len() as i64);

                    rpcs3_by_dir.insert(
                        dir_key,
                        (
                            is_eboot,
                            DiscoveredGame {
                                title,
                                launcher_type: "emulator".to_string(),
                                external_app_id: info.title_id.or_else(|| Some(rom_path_str.clone())),
                                edition_label: None,
                                platform_label: platform_name.to_string(),
                                emulator_id: Some(emulator_id.to_string()),
                                emulator_profile_id: Some(platform_id.to_string()),
                                rom_path: Some(rom_path_str),
                                install_dir: Some(game_dir.to_string_lossy().to_string()),
                                executable_path: None,
                                launch_uri: None,
                                install_uri: None,
                                launch_args: None,
                                is_installed: true,
                                install_size_bytes,
                                release_date: None,
                                controller_support: Some("controller".to_string()),
                                multi_disc_group_key: None,
                            },
                        ),
                    );
                }
                DigitalGameEmulator::Vita3k | DigitalGameEmulator::ShadPs4 => {
                    let valid_boot = match kind {
                        DigitalGameEmulator::Vita3k => is_eboot,
                        DigitalGameEmulator::ShadPs4 => is_eboot || is_edat,
                        DigitalGameEmulator::Rpcs3 => false,
                    };
                    if !valid_boot {
                        continue;
                    }
                    let Some(game_dir) = path.parent() else {
                        continue;
                    };
                    let Some(sfo_path) = find_sce_sys_param_sfo(game_dir) else {
                        continue;
                    };
                    let Ok(bytes) = std::fs::read(&sfo_path) else {
                        continue;
                    };
                    let Some(info) = parse_param_sfo(&bytes) else {
                        continue;
                    };
                    if !info
                        .category
                        .as_deref()
                        .is_some_and(|c| is_playable_sfo_category(kind, c))
                    {
                        continue;
                    }
                    let dir_key = normalize_path_key(game_dir);
                    if !seen_game_dirs.insert(dir_key) {
                        continue;
                    }
                    let title = info
                        .title
                        .filter(|t| !t.trim().is_empty())
                        .unwrap_or_else(|| fallback_dir_title(game_dir, &root));
                    let rom_path_str = path.to_string_lossy().to_string();
                    let install_size_bytes = std::fs::metadata(path).ok().map(|m| m.len() as i64);

                    digital_games.push(DiscoveredGame {
                        title,
                        launcher_type: "emulator".to_string(),
                        external_app_id: info.title_id.or_else(|| Some(rom_path_str.clone())),
                        edition_label: None,
                        platform_label: platform_name.to_string(),
                        emulator_id: Some(emulator_id.to_string()),
                        emulator_profile_id: Some(platform_id.to_string()),
                        rom_path: Some(rom_path_str),
                        install_dir: Some(game_dir.to_string_lossy().to_string()),
                        executable_path: None,
                        launch_uri: None,
                        install_uri: None,
                        launch_args: None,
                        is_installed: true,
                        install_size_bytes,
                        release_date: None,
                        controller_support: Some("controller".to_string()),
                        multi_disc_group_key: None,
                    });
                }
            }
        }
    }

    for (_, game) in rpcs3_by_dir.into_values() {
        digital_games.push(game);
    }

    (digital_games, iso_files)
}

/// Scans all configured platform ROM folders for an emulator profile.
pub fn scan_emulator_roms(emulator: &Emulator) -> Result<Vec<DiscoveredGame>, String> {
    let default_allowed_exts: HashSet<String> = serde_json::from_str::<Vec<String>>(
        &emulator.file_extensions_json,
    )
    .unwrap_or_default()
    .into_iter()
    .map(|e| normalize_ext(&e))
    .collect();

    let platforms = match emulator.platforms {
        Some(ref p) => p,
        None => return Ok(Vec::new()),
    };

    let digital_kind = detect_digital_emulator(emulator);
    let mut all_games = Vec::new();

    for platform in platforms {
        let folders: Vec<String> =
            serde_json::from_str(&platform.rom_folders_json).unwrap_or_default();
        let excludes: Vec<String> =
            serde_json::from_str(&platform.exclude_patterns_json).unwrap_or_default();

        if let Some(kind) = digital_kind {
            let (digital_games, iso_files) = scan_digital_games(
                kind,
                &folders,
                &excludes,
                &emulator.id,
                &platform.id,
                &platform.platform_name,
            );
            all_games.extend(digital_games);
            if !iso_files.is_empty() {
                let iso_games = filter_and_group_roms_with_profile(
                    &iso_files,
                    &emulator.id,
                    Some(platform.id.as_str()),
                    &platform.platform_name,
                    platform.group_multi_disc,
                );
                all_games.extend(iso_games);
            }
            continue;
        }

        let platform_exts: HashSet<String> = platform
            .file_extensions_json
            .as_deref()
            .and_then(|raw| serde_json::from_str::<Vec<String>>(raw).ok())
            .map(|list| list.into_iter().map(|e| normalize_ext(&e)).collect())
            .filter(|set: &HashSet<String>| !set.is_empty())
            .unwrap_or_else(|| default_allowed_exts.clone());

        let mut raw_files: Vec<PathBuf> = Vec::new();
        for folder in folders {
            let root = PathBuf::from(folder.trim());
            if !root.exists() {
                continue;
            }
            let walker = if platform.scan_subfolders {
                WalkDir::new(&root)
            } else {
                WalkDir::new(&root).max_depth(1)
            };
            for entry in walker.follow_links(false).into_iter().filter_map(|e| e.ok()) {
                if !entry.file_type().is_file() {
                    continue;
                }
                let path = entry.path();
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| normalize_ext(e))
                    .unwrap_or_default();

                if !platform_exts.is_empty() && !platform_exts.contains(&ext) {
                    continue;
                }

                let file_name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default();
                let path_str = path.to_string_lossy();
                if excludes
                    .iter()
                    .any(|pat| simple_glob_match(pat, file_name) || simple_glob_match(pat, &path_str))
                {
                    continue;
                }

                raw_files.push(path.to_path_buf());
            }
        }

        let platform_games = filter_and_group_roms_with_profile(
            &raw_files,
            &emulator.id,
            Some(platform.id.as_str()),
            &platform.platform_name,
            platform.group_multi_disc,
        );
        all_games.extend(platform_games);
    }

    all_games.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    Ok(all_games)
}

/// Filters `.bin` files superseded by `.cue`/`.gdi`/`.ccd` sheets and groups
/// multi-disc sets (`.m3u` playlists and `(Disc 1)`/`(Disc 2)` naming) into
/// single `DiscoveredGame` entries.
pub fn filter_and_group_roms(
    files: &[PathBuf],
    emulator_id: &str,
    platform_name: &str,
    group_multi_disc: bool,
) -> Vec<DiscoveredGame> {
    filter_and_group_roms_with_profile(files, emulator_id, None, platform_name, group_multi_disc)
}

/// Same as `filter_and_group_roms`, additionally attaching `emulator_profile_id`.
pub fn filter_and_group_roms_with_profile(
    files: &[PathBuf],
    emulator_id: &str,
    emulator_profile_id: Option<&str>,
    platform_name: &str,
    group_multi_disc: bool,
) -> Vec<DiscoveredGame> {
    // 1. Track cue/gdi/ccd stems per directory AND explicit FILE/track references inside
    // .cue/.gdi sheets so Redump multi-track .bin files are hidden.
    let mut sheet_stems: HashSet<(PathBuf, String)> = HashSet::new();
    let mut sheet_referenced: HashSet<PathBuf> = HashSet::new();
    let mut m3u_referenced: HashSet<PathBuf> = HashSet::new();
    let mut m3u_files: Vec<PathBuf> = Vec::new();

    for path in files {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(normalize_ext)
            .unwrap_or_default();
        let parent = path.parent().unwrap_or_else(|| Path::new("")).to_path_buf();
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();

        if matches!(ext.as_str(), ".cue" | ".gdi" | ".ccd") {
            sheet_stems.insert((parent.clone(), stem));
            if ext == ".cue" {
                if let Ok(content) = std::fs::read_to_string(path) {
                    for line in content.lines() {
                        let trimmed = line.trim();
                        if trimmed.len() < 5 || !trimmed[..4].eq_ignore_ascii_case("FILE") {
                            continue;
                        }
                        if !trimmed.as_bytes()[4].is_ascii_whitespace() {
                            continue;
                        }
                        let rest = trimmed[4..].trim_start();
                        let referenced = if let Some(after_quote) = rest.strip_prefix('"') {
                            after_quote.split('"').next().unwrap_or("")
                        } else {
                            rest.split_whitespace().next().unwrap_or("")
                        };
                        let ref_trim = referenced.trim();
                        if !ref_trim.is_empty() {
                            sheet_referenced.insert(normalize_path_key(&parent.join(ref_trim)));
                        }
                    }
                }
            } else if ext == ".gdi" {
                if let Ok(content) = std::fs::read_to_string(path) {
                    for line in content.lines().skip(1) {
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        let referenced = if let Some(start_q) = trimmed.find('"') {
                            let after = &trimmed[start_q + 1..];
                            after.split('"').next().unwrap_or("")
                        } else {
                            trimmed.split_whitespace().nth(4).unwrap_or("")
                        };
                        let ref_trim = referenced.trim();
                        if !ref_trim.is_empty() {
                            sheet_referenced.insert(normalize_path_key(&parent.join(ref_trim)));
                        }
                    }
                }
            }
        } else if ext == ".m3u" {
            m3u_files.push(path.clone());
            if let Ok(content) = std::fs::read_to_string(path) {
                for line in content.lines() {
                    let trimmed = line.trim();
                    if trimmed.is_empty() || trimmed.starts_with('#') {
                        continue;
                    }
                    let target = parent.join(trimmed);
                    m3u_referenced.insert(normalize_path_key(&target));
                }
            }
        }
    }

    // 2. Filter out .bin/.raw files superseded by a .cue/.gdi/.ccd sheet and files owned by an .m3u.
    let mut candidates: Vec<PathBuf> = Vec::new();
    for path in files {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(normalize_ext)
            .unwrap_or_default();
        let parent = path.parent().unwrap_or_else(|| Path::new("")).to_path_buf();
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let path_key = normalize_path_key(path);

        if ext == ".bin" && sheet_stems.contains(&(parent.clone(), stem)) {
            continue;
        }
        if matches!(ext.as_str(), ".bin" | ".raw") && sheet_referenced.contains(&path_key) {
            continue;
        }
        if group_multi_disc && ext != ".m3u" && m3u_referenced.contains(&path_key) {
            continue;
        }
        candidates.push(path.clone());
    }

    // 3. Sort deterministically so `(Disc 1)` is always chosen as the primary file.
    candidates.sort_by(|a, b| {
        a.to_string_lossy()
            .to_ascii_lowercase()
            .cmp(&b.to_string_lossy().to_ascii_lowercase())
    });

    // 4. Emit discovered games, keeping every disc in a `(Disc N)` group linked
    // via `multi_disc_group_key` so `db.rs` merges them into one game with multiple sources.
    let mut grouped: HashMap<String, Vec<PathBuf>> = HashMap::new();
    let mut group_is_multi: HashMap<String, bool> = HashMap::new();
    let mut order: Vec<String> = Vec::new();

    for path in candidates {
        let raw_stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let clean_title = clean_rom_title(raw_stem);
        let is_disc = group_multi_disc && has_disc_marker(raw_stem);
        let group_key = if is_disc {
            let parent_key = path
                .parent()
                .map(|p| p.to_string_lossy().replace('\\', "/").to_ascii_lowercase())
                .unwrap_or_default();
            format!(
                "{emulator_id}::{parent_key}::{}",
                clean_title.to_ascii_lowercase()
            )
        } else {
            normalize_path_key(&path).to_string_lossy().to_string()
        };

        if !grouped.contains_key(&group_key) {
            order.push(group_key.clone());
            group_is_multi.insert(group_key.clone(), is_disc);
        }
        grouped.entry(group_key).or_default().push(path);
    }

    let mut out = Vec::new();
    for key in order {
        let mut paths = grouped.remove(&key).unwrap_or_default();
        let is_disc_group = group_is_multi.get(&key).copied().unwrap_or(false);
        paths.sort_by_key(|p| disc_sort_key(p));

        let is_multi_in_batch = paths.len() >= 2;
        let mut seen_labels: HashMap<String, usize> = HashMap::new();
        let computed_labels: Vec<Option<String>> = if is_multi_in_batch {
            let raw_labels: Vec<String> = paths
                .iter()
                .map(|p| {
                    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
                    extract_disc_label(stem).unwrap_or_else(|| stem.to_string())
                })
                .collect();
            for lbl in &raw_labels {
                *seen_labels.entry(lbl.to_ascii_lowercase()).or_insert(0) += 1;
            }
            paths
                .iter()
                .zip(raw_labels)
                .map(|(p, lbl)| {
                    if seen_labels
                        .get(&lbl.to_ascii_lowercase())
                        .copied()
                        .unwrap_or(0)
                        > 1
                    {
                        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
                        Some(stem.to_string())
                    } else {
                        Some(lbl)
                    }
                })
                .collect()
        } else {
            vec![None; paths.len()]
        };

        for (path, edition_label) in paths.iter().zip(computed_labels) {
            let raw_stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default();
            let title = clean_rom_title(raw_stem);
            let rom_path_str = path.to_string_lossy().to_string();
            let install_size_bytes = std::fs::metadata(path).ok().map(|m| m.len() as i64);
            let inferred_platform = infer_platform_from_rom_path(path, platform_name);

            out.push(DiscoveredGame {
                title,
                launcher_type: "emulator".to_string(),
                external_app_id: Some(rom_path_str.clone()),
                edition_label,
                platform_label: inferred_platform,
                emulator_id: Some(emulator_id.to_string()),
                emulator_profile_id: emulator_profile_id.map(String::from),
                rom_path: Some(rom_path_str),
                install_dir: path.parent().map(|p| p.to_string_lossy().to_string()),
                executable_path: None,
                launch_uri: None,
                install_uri: None,
                launch_args: None,
                is_installed: true,
                install_size_bytes,
                release_date: None,
                controller_support: Some("controller".to_string()),
                multi_disc_group_key: if is_multi_in_batch || is_disc_group {
                    Some(key.clone())
                } else {
                    None
                },
            });
        }
    }

    let _ = m3u_files;
    out
}

fn disc_label_capture_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\b(disc|disk|cd|dvd|side)\s*(\d+|[a-d])\b").unwrap()
    })
}

/// Extracts a normalized disc/side label from a ROM filename stem, e.g.:
/// - `"Devil May Cry 2 (Disc 1)"` -> `Some("Disc 1")`
/// - `"FF7 (USA) [CD2]"` -> `Some("CD 2")`
/// - `"Game - Disc 2"` -> `Some("Disc 2")`
/// - `"Game (Side B)"` -> `Some("Side B")`
/// - `"Game (DVD 2)"` -> `Some("DVD 2")`
pub fn extract_disc_label(stem: &str) -> Option<String> {
    let s = stem.replace('_', " ");
    let caps = disc_paren_re()
        .find(&s)
        .and_then(|m| disc_label_capture_re().captures(m.as_str()))
        .or_else(|| {
            disc_delimited_re()
                .find(&s)
                .and_then(|m| disc_label_capture_re().captures(m.as_str()))
        })?;
    let kind_raw = caps.get(1)?.as_str().to_ascii_lowercase();
    let val_raw = caps.get(2)?.as_str();
    let kind = match kind_raw.as_str() {
        "disc" | "disk" => "Disc",
        "cd" => "CD",
        "dvd" => "DVD",
        "side" => "Side",
        _ => "Disc",
    };
    let val = if val_raw.bytes().all(|b| b.is_ascii_digit()) {
        val_raw.parse::<u32>().map(|n| n.to_string()).unwrap_or_else(|_| val_raw.to_string())
    } else {
        val_raw.to_ascii_uppercase()
    };
    Some(format!("{kind} {val}"))
}

fn disc_sort_key(path: &Path) -> (u32, String) {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
    let num = extract_disc_label(stem)
        .and_then(|lbl| lbl.split_whitespace().nth(1).map(String::from))
        .and_then(|tok| {
            if let Ok(n) = tok.parse::<u32>() {
                Some(n)
            } else if tok.len() == 1 {
                let ch = tok.bytes().next()?;
                if ch.is_ascii_uppercase() {
                    Some((ch - b'A' + 1) as u32)
                } else {
                    None
                }
            } else {
                None
            }
        })
        .unwrap_or(u32::MAX);
    (num, path.to_string_lossy().to_ascii_lowercase())
}

fn disc_paren_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\s*[\(\[]\s*(?:disc|disk|cd|dvd|side)\s*(?:\d+|[a-d])\b[^\)\]]*[\)\]]")
            .unwrap()
    })
}

fn disc_delimited_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:\s*[-–—_,]\s*|\s+)\b(?:(?:disc|disk|cd|dvd)\s*\d+|side\s+[a-d])\b")
            .unwrap()
    })
}

/// Returns `true` when a ROM filename stem contains a genuine multi-disc tag
/// (e.g. `(Disc 1)`, `[CD2]`, `- Disc 2`, `Side A`), without matching substrings
/// inside words such as `Resident Evil`, `Darksiders`, `Inside`, or `Discworld`.
pub fn has_disc_marker(stem: &str) -> bool {
    let s = stem.replace('_', " ");
    disc_paren_re().is_match(&s) || disc_delimited_re().is_match(&s)
}

/// Cleans a ROM filename stem by stripping region/revision/dump tags and
/// multi-disc indicators (e.g., `(USA)`, `[!]`, `(Rev 1)`, `(Disc 1)`).
pub fn clean_rom_title(stem: &str) -> String {
    static BRACKET_TAG_RE: OnceLock<Regex> = OnceLock::new();
    static PAREN_META_RE: OnceLock<Regex> = OnceLock::new();
    static MULTI_SPACE_RE: OnceLock<Regex> = OnceLock::new();

    let bracket_re = BRACKET_TAG_RE.get_or_init(|| Regex::new(r"\[[^\]]*\]").unwrap());
    let paren_meta_re = PAREN_META_RE.get_or_init(|| {
        Regex::new(concat!(
            r"(?i)\s*\(",
            r"(?:usa|europe|japan|world|pal|ntsc(?:-[ju])?|en|fr|de|es|it|pt|nl|sv|ja|",
            r"en,[a-z,]+|rev\s*[\da-z.]+|v\d+[\d.]*|beta|proto|demo|sample|unl|",
            r"alt|track\s*\d+|greatest\s*hits|platinum|player's\s*choice)",
            r"[^)]*\)"
        ))
        .unwrap()
    });
    let multi_space_re = MULTI_SPACE_RE.get_or_init(|| Regex::new(r"\s{2,}").unwrap());

    let mut s = stem.replace('_', " ");
    s = disc_paren_re().replace_all(&s, " ").to_string();
    s = bracket_re.replace_all(&s, " ").to_string();
    s = paren_meta_re.replace_all(&s, " ").to_string();
    s = disc_delimited_re().replace_all(&s, " ").to_string();
    s = multi_space_re.replace_all(&s, " ").to_string();
    let cleaned = s
        .trim()
        .trim_end_matches(|c: char| c == '-' || c == ':' || c == ',')
        .trim()
        .to_string();
    if cleaned.is_empty() {
        stem.replace('_', " ").trim().to_string()
    } else {
        cleaned
    }
}

/// Expands Arcus placeholders (`{rom_path}`, `{rom_dir}`, `{rom_name}`, `{title_id}`) and
/// Playnite placeholders (`{ImagePath}`, `{ImageName}`, `{ImageNameNoExt}`,
/// `{EmulatorDir}`) in an emulator launch argument template.
pub fn expand_rom_args(template: &str, rom_path: &str) -> String {
    expand_rom_args_with_context(template, rom_path, None, None)
}

/// Expands Arcus and Playnite placeholders in an emulator launch argument
/// template, resolving `{EmulatorDir}` from `emulator_dir` when provided.
pub fn expand_rom_args_with_dir(
    template: &str,
    rom_path: &str,
    emulator_dir: Option<&str>,
) -> String {
    expand_rom_args_with_context(template, rom_path, emulator_dir, None)
}

/// Expands Arcus and Playnite placeholders in an emulator launch argument
/// template, resolving `{EmulatorDir}` and `{title_id}` (falling back to the
/// ROM filename stem when `title_id` is absent or blank).
pub fn expand_rom_args_with_context(
    template: &str,
    rom_path: &str,
    emulator_dir: Option<&str>,
    title_id: Option<&str>,
) -> String {
    let trimmed = template.trim();
    if trimmed.is_empty() {
        return format!("\"{rom_path}\"");
    }

    let path = Path::new(rom_path);
    let rom_dir = path
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    let rom_name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();
    let image_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();
    let emu_dir = emulator_dir.unwrap_or("").trim();
    let resolved_title_id = title_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&rom_name);

    let has_placeholder = trimmed.contains("{rom_path}")
        || trimmed.contains("{rom_dir}")
        || trimmed.contains("{rom_name}")
        || trimmed.contains("{title_id}")
        || trimmed.contains("{ImagePath}")
        || trimmed.contains("{ImageName}")
        || trimmed.contains("{ImageNameNoExt}")
        || trimmed.contains("{EmulatorDir}");

    let mut expanded = trimmed
        .replace("{rom_path}", rom_path)
        .replace("{rom_dir}", &rom_dir)
        .replace("{rom_name}", &rom_name)
        .replace("{title_id}", resolved_title_id)
        .replace("{ImagePath}", rom_path)
        .replace("{ImageName}", &image_name)
        .replace("{ImageNameNoExt}", &rom_name)
        .replace("{EmulatorDir}", emu_dir);

    if !has_placeholder {
        expanded.push_str(&format!(" \"{rom_path}\""));
    }
    expanded
}

fn strip_vendor_prefix(s: &str) -> &str {
    for prefix in [
        "nintendo ",
        "sony ",
        "sega ",
        "microsoft ",
        "nec ",
        "snk ",
        "atari ",
        "bandai ",
    ] {
        if let Some(rest) = s.strip_prefix(prefix) {
            return rest.trim();
        }
    }
    s
}

fn canonical_platform_alias(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    let stripped = strip_vendor_prefix(&lower);
    match stripped {
        "gba" | "game boy advance" => "game boy advance".to_string(),
        "gb" | "game boy" => "game boy".to_string(),
        "gbc" | "game boy color" => "game boy color".to_string(),
        "snes" | "super nintendo entertainment system" | "super nintendo" => "snes".to_string(),
        "nes" | "nintendo entertainment system" => "nes".to_string(),
        "ps1" | "psx" | "playstation" => "playstation".to_string(),
        "ps2" | "playstation 2" => "playstation 2".to_string(),
        "psp" | "playstation portable" => "playstation portable".to_string(),
        "n64" | "nintendo 64" => "nintendo 64".to_string(),
        "nds" | "ds" | "nintendo ds" => "nintendo ds".to_string(),
        "gc" | "gamecube" => "gamecube".to_string(),
        "md" | "mega drive" | "genesis" => "genesis".to_string(),
        "turbografx-16" | "turbografx 16" | "tg16" | "tg-16" | "pc engine" => {
            "turbografx-16".to_string()
        }
        other => other.to_string(),
    }
}

/// Resolves the effective launch arguments template for an emulator source:
/// 1. `source.launch_args` if non-empty.
/// 2. Matching profile in `emu.platforms` (exact `id` vs `source.emulator_profile_id`,
///    then case-insensitive/aliased `platform_name` vs `source.platform_label`) if its
///    `launch_args_template` is non-empty.
/// 3. Fallback to `emu.launch_args_template`.
pub fn resolve_emulator_launch_template<'a>(source: &'a GameSource, emu: &'a Emulator) -> &'a str {
    if let Some(args) = source
        .launch_args
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return args;
    }

    if let Some(ref platforms) = emu.platforms {
        if let Some(profile_id) = source
            .emulator_profile_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if let Some(tmpl) = platforms
                .iter()
                .find(|p| p.id == profile_id)
                .and_then(|p| p.launch_args_template.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return tmpl;
            }
        }

        let target_raw = source.platform_label.trim().to_ascii_lowercase();
        let target_canon = canonical_platform_alias(&target_raw);

        // Exact case-insensitive platform_name match first
        if !target_raw.is_empty() {
            if let Some(tmpl) = platforms
                .iter()
                .find(|p| p.platform_name.trim().to_ascii_lowercase() == target_raw)
                .and_then(|p| p.launch_args_template.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return tmpl;
            }

            // Vendor-prefix stripped / alias match
            if let Some(tmpl) = platforms
                .iter()
                .find(|p| canonical_platform_alias(&p.platform_name) == target_canon)
                .and_then(|p| p.launch_args_template.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return tmpl;
            }
        }
    }

    emu.launch_args_template.as_str()
}

struct RetroArchCoreDef {
    id: &'static str,
    name: &'static str,
    core_file: &'static str,
    platforms: &'static [&'static str],
    file_extensions: &'static [&'static str],
}

const RETROARCH_CORES: &[RetroArchCoreDef] = &[
    // Nintendo
    RetroArchCoreDef {
        id: "mgba_libretro",
        name: "mGBA",
        core_file: "mgba_libretro.dll",
        platforms: &[
            "Nintendo Game Boy Advance",
            "Nintendo Game Boy",
            "Nintendo Game Boy Color",
        ],
        file_extensions: &[".gba", ".gb", ".gbc", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "vbam_libretro",
        name: "VBA-M",
        core_file: "vbam_libretro.dll",
        platforms: &[
            "Nintendo Game Boy Advance",
            "Nintendo Game Boy",
            "Nintendo Game Boy Color",
        ],
        file_extensions: &[".gba", ".gb", ".gbc", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "gambatte_libretro",
        name: "Gambatte",
        core_file: "gambatte_libretro.dll",
        platforms: &["Nintendo Game Boy", "Nintendo Game Boy Color"],
        file_extensions: &[".gb", ".gbc", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "sameboy_libretro",
        name: "SameBoy",
        core_file: "sameboy_libretro.dll",
        platforms: &["Nintendo Game Boy", "Nintendo Game Boy Color"],
        file_extensions: &[".gb", ".gbc", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "snes9x_libretro",
        name: "Snes9x",
        core_file: "snes9x_libretro.dll",
        platforms: &["Nintendo SNES"],
        file_extensions: &[".sfc", ".smc", ".swc", ".fig", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "bsnes_libretro",
        name: "bsnes",
        core_file: "bsnes_libretro.dll",
        platforms: &["Nintendo SNES"],
        file_extensions: &[".sfc", ".smc", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "mesen-s_libretro",
        name: "Mesen-S",
        core_file: "mesen-s_libretro.dll",
        platforms: &[
            "Nintendo SNES",
            "Nintendo Game Boy",
            "Nintendo Game Boy Color",
        ],
        file_extensions: &[".sfc", ".smc", ".gb", ".gbc", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "mesen_libretro",
        name: "Mesen",
        core_file: "mesen_libretro.dll",
        platforms: &[
            "Nintendo Entertainment System",
            "Nintendo Family Computer Disk System",
        ],
        file_extensions: &[".nes", ".fds", ".unf", ".unif", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "fceumm_libretro",
        name: "FCEUmm",
        core_file: "fceumm_libretro.dll",
        platforms: &[
            "Nintendo Entertainment System",
            "Nintendo Family Computer Disk System",
        ],
        file_extensions: &[".nes", ".fds", ".unf", ".unif", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "nestopia_libretro",
        name: "Nestopia UE",
        core_file: "nestopia_libretro.dll",
        platforms: &[
            "Nintendo Entertainment System",
            "Nintendo Family Computer Disk System",
        ],
        file_extensions: &[".nes", ".fds", ".unf", ".unif", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "mupen64plus_next_libretro",
        name: "Mupen64Plus-Next",
        core_file: "mupen64plus_next_libretro.dll",
        platforms: &["Nintendo 64"],
        file_extensions: &[".n64", ".z64", ".v64", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "parallel_n64_libretro",
        name: "ParaLLEl N64",
        core_file: "parallel_n64_libretro.dll",
        platforms: &["Nintendo 64"],
        file_extensions: &[".n64", ".z64", ".v64", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "melondsds_libretro",
        name: "melonDS DS",
        core_file: "melondsds_libretro.dll",
        platforms: &["Nintendo DS"],
        file_extensions: &[".nds", ".dsi", ".ids", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "melonds_libretro",
        name: "melonDS (Legacy)",
        core_file: "melonds_libretro.dll",
        platforms: &["Nintendo DS"],
        file_extensions: &[".nds", ".dsi", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "desmume_libretro",
        name: "DeSmuME",
        core_file: "desmume_libretro.dll",
        platforms: &["Nintendo DS"],
        file_extensions: &[".nds", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "citra_libretro",
        name: "Citra",
        core_file: "citra_libretro.dll",
        platforms: &["Nintendo 3DS"],
        file_extensions: &[".3ds", ".cci", ".cxi", ".cia", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "dolphin_libretro",
        name: "Dolphin",
        core_file: "dolphin_libretro.dll",
        platforms: &["Nintendo GameCube", "Nintendo Wii"],
        file_extensions: &[".iso", ".gcm", ".gcz", ".rvz", ".wbfs", ".ciso", ".m3u"],
    },
    RetroArchCoreDef {
        id: "mednafen_vb_libretro",
        name: "Beetle VB",
        core_file: "mednafen_vb_libretro.dll",
        platforms: &["Nintendo Virtual Boy"],
        file_extensions: &[".vb", ".vboy", ".zip", ".7z"],
    },
    // Sony
    RetroArchCoreDef {
        id: "swanstation_libretro",
        name: "SwanStation",
        core_file: "swanstation_libretro.dll",
        platforms: &["Sony PlayStation"],
        file_extensions: &[".chd", ".cue", ".bin", ".iso", ".pbp", ".m3u"],
    },
    RetroArchCoreDef {
        id: "mednafen_psx_hw_libretro",
        name: "Beetle PSX HW",
        core_file: "mednafen_psx_hw_libretro.dll",
        platforms: &["Sony PlayStation"],
        file_extensions: &[".chd", ".cue", ".bin", ".pbp", ".m3u"],
    },
    RetroArchCoreDef {
        id: "pcsx_rearmed_libretro",
        name: "PCSX ReARMed",
        core_file: "pcsx_rearmed_libretro.dll",
        platforms: &["Sony PlayStation"],
        file_extensions: &[".chd", ".cue", ".bin", ".iso", ".pbp", ".m3u"],
    },
    RetroArchCoreDef {
        id: "pcsx2_libretro",
        name: "LRPS2 / PCSX2",
        core_file: "pcsx2_libretro.dll",
        platforms: &["Sony PlayStation 2"],
        file_extensions: &[".iso", ".chd", ".cso", ".gz", ".bin", ".cue", ".m3u"],
    },
    RetroArchCoreDef {
        id: "ppsspp_libretro",
        name: "PPSSPP",
        core_file: "ppsspp_libretro.dll",
        platforms: &["Sony PlayStation Portable"],
        file_extensions: &[".iso", ".cso", ".chd", ".pbp", ".elf"],
    },
    // Sega
    RetroArchCoreDef {
        id: "genesis_plus_gx_libretro",
        name: "Genesis Plus GX",
        core_file: "genesis_plus_gx_libretro.dll",
        platforms: &[
            "Sega Genesis",
            "Sega Master System",
            "Sega Game Gear",
            "Sega CD",
            "Sega SG-1000",
        ],
        file_extensions: &[
            ".md", ".gen", ".smd", ".sms", ".gg", ".sg", ".chd", ".cue", ".bin", ".m3u", ".zip",
            ".7z",
        ],
    },
    RetroArchCoreDef {
        id: "picodrive_libretro",
        name: "PicoDrive",
        core_file: "picodrive_libretro.dll",
        platforms: &[
            "Sega Genesis",
            "Sega 32X",
            "Sega CD",
            "Sega Master System",
        ],
        file_extensions: &[
            ".md", ".gen", ".smd", ".32x", ".sms", ".chd", ".cue", ".bin", ".m3u", ".zip", ".7z",
        ],
    },
    RetroArchCoreDef {
        id: "mednafen_saturn_libretro",
        name: "Beetle Saturn",
        core_file: "mednafen_saturn_libretro.dll",
        platforms: &["Sega Saturn"],
        file_extensions: &[".chd", ".cue", ".bin", ".ccd", ".m3u"],
    },
    RetroArchCoreDef {
        id: "kronos_libretro",
        name: "Kronos",
        core_file: "kronos_libretro.dll",
        platforms: &["Sega Saturn"],
        file_extensions: &[".chd", ".cue", ".bin", ".iso", ".ccd", ".m3u"],
    },
    RetroArchCoreDef {
        id: "flycast_libretro",
        name: "Flycast",
        core_file: "flycast_libretro.dll",
        platforms: &["Sega Dreamcast"],
        file_extensions: &[".chd", ".cdi", ".gdi", ".cue", ".m3u"],
    },
    // NEC / SNK / Bandai / Atari / Misc / Computer / Arcade
    RetroArchCoreDef {
        id: "mednafen_pce_libretro",
        name: "Beetle PCE",
        core_file: "mednafen_pce_libretro.dll",
        platforms: &[
            "NEC TurboGrafx-16",
            "NEC TurboGrafx-CD",
            "NEC SuperGrafx",
        ],
        file_extensions: &[".pce", ".sgx", ".chd", ".cue", ".ccd", ".m3u", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "mednafen_pce_fast_libretro",
        name: "Beetle PCE Fast",
        core_file: "mednafen_pce_fast_libretro.dll",
        platforms: &["NEC TurboGrafx-16", "NEC TurboGrafx-CD"],
        file_extensions: &[".pce", ".chd", ".cue", ".ccd", ".m3u", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "mednafen_pcfx_libretro",
        name: "Beetle PC-FX",
        core_file: "mednafen_pcfx_libretro.dll",
        platforms: &["NEC PC-FX"],
        file_extensions: &[".chd", ".cue", ".ccd", ".m3u"],
    },
    RetroArchCoreDef {
        id: "mednafen_ngp_libretro",
        name: "Beetle NeoPop",
        core_file: "mednafen_ngp_libretro.dll",
        platforms: &["SNK Neo Geo Pocket", "SNK Neo Geo Pocket Color"],
        file_extensions: &[".ngp", ".ngc", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "mednafen_wswan_libretro",
        name: "Beetle WonderSwan",
        core_file: "mednafen_wswan_libretro.dll",
        platforms: &["Bandai WonderSwan", "Bandai WonderSwan Color"],
        file_extensions: &[".ws", ".wsc", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "fbneo_libretro",
        name: "FinalBurn Neo",
        core_file: "fbneo_libretro.dll",
        platforms: &["Arcade", "SNK Neo Geo AES"],
        file_extensions: &[".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "mame_libretro",
        name: "MAME",
        core_file: "mame_libretro.dll",
        platforms: &["Arcade"],
        file_extensions: &[".zip", ".7z", ".chd"],
    },
    RetroArchCoreDef {
        id: "stella_libretro",
        name: "Stella",
        core_file: "stella_libretro.dll",
        platforms: &["Atari 2600"],
        file_extensions: &[".a26", ".bin", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "atari800_libretro",
        name: "Atari800",
        core_file: "atari800_libretro.dll",
        platforms: &["Atari 5200", "Atari 8-bit"],
        file_extensions: &[".a52", ".atr", ".xex", ".xfd", ".bin", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "prosystem_libretro",
        name: "ProSystem",
        core_file: "prosystem_libretro.dll",
        platforms: &["Atari 7800"],
        file_extensions: &[".a78", ".bin", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "mednafen_lynx_libretro",
        name: "Beetle Lynx",
        core_file: "mednafen_lynx_libretro.dll",
        platforms: &["Atari Lynx"],
        file_extensions: &[".lnx", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "handy_libretro",
        name: "Handy",
        core_file: "handy_libretro.dll",
        platforms: &["Atari Lynx"],
        file_extensions: &[".lnx", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "virtualjaguar_libretro",
        name: "Virtual Jaguar",
        core_file: "virtualjaguar_libretro.dll",
        platforms: &["Atari Jaguar"],
        file_extensions: &[".j64", ".jag", ".abs", ".cof", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "opera_libretro",
        name: "Opera",
        core_file: "opera_libretro.dll",
        platforms: &["3DO Interactive Multiplayer"],
        file_extensions: &[".chd", ".cue", ".iso", ".bin", ".m3u"],
    },
    RetroArchCoreDef {
        id: "dosbox_pure_libretro",
        name: "DOSBox Pure",
        core_file: "dosbox_pure_libretro.dll",
        platforms: &["PC (DOS)"],
        file_extensions: &[".zip", ".dosz", ".exe", ".com", ".bat", ".iso", ".cue"],
    },
    RetroArchCoreDef {
        id: "vice_x64_libretro",
        name: "VICE x64",
        core_file: "vice_x64_libretro.dll",
        platforms: &["Commodore 64"],
        file_extensions: &[".d64", ".d71", ".d81", ".t64", ".prg", ".tap", ".crt", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "puae_libretro",
        name: "PUAE",
        core_file: "puae_libretro.dll",
        platforms: &["Commodore Amiga"],
        file_extensions: &[".adf", ".dms", ".ipf", ".lha", ".hdf", ".m3u", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "bluemsx_libretro",
        name: "blueMSX",
        core_file: "bluemsx_libretro.dll",
        platforms: &["Microsoft MSX", "Microsoft MSX2"],
        file_extensions: &[".rom", ".mx1", ".mx2", ".dsk", ".cas", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "gearcoleco_libretro",
        name: "Gearcoleco",
        core_file: "gearcoleco_libretro.dll",
        platforms: &["Coleco ColecoVision"],
        file_extensions: &[".col", ".cv", ".bin", ".rom", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "freeintv_libretro",
        name: "FreeIntv",
        core_file: "freeintv_libretro.dll",
        platforms: &["Mattel Intellivision"],
        file_extensions: &[".int", ".bin", ".rom", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "fuse_libretro",
        name: "Fuse",
        core_file: "fuse_libretro.dll",
        platforms: &["Sinclair ZX Spectrum"],
        file_extensions: &[".tzx", ".tap", ".z80", ".rzx", ".scl", ".trd", ".zip", ".7z"],
    },
    RetroArchCoreDef {
        id: "scummvm_libretro",
        name: "ScummVM",
        core_file: "scummvm_libretro.dll",
        platforms: &["PC (DOS)", "PC (Windows)"],
        file_extensions: &[".scummvm", ".zip", ".7z"],
    },
];

fn retroarch_core_args(core_file: &str) -> String {
    format!(r#"-f -L ".\cores\{core_file}" "{{rom_path}}""#)
}

fn clean_core_display_name(stem: &str) -> String {
    let base = stem
        .strip_suffix("_libretro")
        .or_else(|| stem.strip_suffix("_LIBRETRO"))
        .unwrap_or(stem);
    base.split('_')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Lists curated RetroArch Libretro cores, marking those present under
/// `<parent_of_exe>/cores` as `installed = true` and appending any unknown
/// installed `*_libretro.*` cores found on disk.
pub fn list_retroarch_cores(executable_path: Option<&str>) -> Vec<RetroArchCoreInfo> {
    let mut installed_map: HashMap<String, String> = HashMap::new();

    if let Some(exe) = executable_path.map(str::trim).filter(|s| !s.is_empty()) {
        let cores_dir = Path::new(exe)
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| p.join("cores"));

        if let Some(dir) = cores_dir {
            if dir.is_dir() {
                if let Ok(entries) = std::fs::read_dir(&dir) {
                    for entry in entries.filter_map(|e| e.ok()) {
                        let path = entry.path();
                        if !path.is_file() {
                            continue;
                        }
                        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
                            continue;
                        };
                        let lower = file_name.to_ascii_lowercase();
                        let ext_ok = lower.ends_with(".dll")
                            || lower.ends_with(".so")
                            || lower.ends_with(".dylib");
                        if !ext_ok {
                            continue;
                        }
                        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                            continue;
                        };
                        let stem_lower = stem.to_ascii_lowercase();
                        if stem_lower.ends_with("_libretro") {
                            installed_map.insert(stem_lower, file_name.to_string());
                        }
                    }
                }
            }
        }
    }

    let mut matched_stems: HashSet<String> = HashSet::new();
    let mut out: Vec<RetroArchCoreInfo> = RETROARCH_CORES
        .iter()
        .map(|def| {
            let key = def.id.to_ascii_lowercase();
            let found_file = installed_map.get(&key);
            let installed = found_file.is_some();
            if installed {
                matched_stems.insert(key);
            }
            let core_file = found_file
                .cloned()
                .unwrap_or_else(|| def.core_file.to_string());
            RetroArchCoreInfo {
                id: def.id.to_string(),
                name: def.name.to_string(),
                default_args: retroarch_core_args(&core_file),
                core_file,
                platforms: def.platforms.iter().map(|s| (*s).to_string()).collect(),
                file_extensions: def
                    .file_extensions
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect(),
                installed,
            }
        })
        .collect();

    for (stem_lower, file_name) in installed_map {
        if matched_stems.contains(&stem_lower) {
            continue;
        }
        let stem = Path::new(&file_name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&stem_lower);
        out.push(RetroArchCoreInfo {
            id: stem.to_string(),
            name: clean_core_display_name(stem),
            default_args: retroarch_core_args(&file_name),
            core_file: file_name,
            platforms: Vec::new(),
            file_extensions: vec![".zip".to_string(), ".7z".to_string()],
            installed: true,
        });
    }

    out.sort_by(|a, b| {
        b.installed
            .cmp(&a.installed)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    out
}

/// Spawns an emulator with the ROM path placeholders expanded.
pub fn launch_rom(source: &GameSource, emulator: Option<&Emulator>) -> Result<Option<u32>, String> {
    let emu = emulator.ok_or_else(|| {
        format!(
            "No emulator profile found for source '{}' (emulator_id: {:?})",
            source.id, source.emulator_id
        )
    })?;

    let rom_path = source
        .rom_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("Emulator source '{}' has no rom_path", source.id))?;

    let template = resolve_emulator_launch_template(source, emu);

    let emulator_dir = emu
        .working_dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| Path::new(&emu.executable_path).parent().and_then(|p| p.to_str()));

    let expanded = expand_rom_args_with_dir(template, rom_path, emulator_dir);

    let mut cmd = Command::new(&emu.executable_path);
    if let Some(ref wd) = emu.working_dir {
        if !wd.trim().is_empty() && Path::new(wd.trim()).exists() {
            cmd.current_dir(wd.trim());
        }
    } else if let Some(parent) = Path::new(&emu.executable_path).parent() {
        if !parent.as_os_str().is_empty() && parent.exists() {
            cmd.current_dir(parent);
        }
    }

    cmd.args(split_args(&expanded));

    let child = cmd
        .spawn()
        .map_err(|e| format!("Failed to launch emulator '{}': {e}", emu.executable_path))?;
    Ok(Some(child.id()))
}

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: Option<String>,
    body: Option<String>,
    html_url: Option<String>,
    assets: Option<Vec<GithubAsset>>,
}

#[derive(Deserialize)]
struct GithubAsset {
    name: Option<String>,
    browser_download_url: Option<String>,
}

/// Checks GitHub Releases API for the latest version of `update_repo`.
pub async fn check_emulator_update(
    update_repo: &str,
    installed_version: Option<&str>,
) -> Result<EmulatorUpdateInfo, String> {
    let repo = update_repo.trim().trim_matches('/');
    if repo.is_empty() || !repo.contains('/') {
        return Err(format!("Invalid GitHub repository '{update_repo}'"));
    }

    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .user_agent("Arcus-Launcher/0.1")
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {e}"))?;

    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("GitHub release check failed for '{repo}': {e}"))?;

    if !resp.status().is_success() {
        return Err(format!(
            "GitHub API returned HTTP {} for '{repo}'",
            resp.status()
        ));
    }

    let release: GithubRelease = resp
        .json()
        .await
        .map_err(|e| format!("Failed to parse GitHub release JSON: {e}"))?;

    let latest_version = release.tag_name.map(|t| t.trim().to_string());
    let update_available = match (installed_version, latest_version.as_deref()) {
        (Some(cur), Some(lat)) if !cur.trim().is_empty() => {
            normalize_version(cur) != normalize_version(lat)
        }
        (None, Some(_)) => true,
        _ => false,
    };

    let download_url = release
        .assets
        .as_deref()
        .and_then(|assets| {
            assets.iter().find(|a| {
                let name = a.name.as_deref().unwrap_or("").to_ascii_lowercase();
                (name.contains("win") || name.contains("x64"))
                    && (name.ends_with(".zip") || name.ends_with(".7z") || name.ends_with(".exe"))
            })
        })
        .and_then(|a| a.browser_download_url.clone())
        .or(release.html_url);

    Ok(EmulatorUpdateInfo {
        update_repo: repo.to_string(),
        installed_version: installed_version.map(String::from),
        latest_version,
        update_available,
        download_url,
        release_notes: release.body,
    })
}

fn normalize_version(v: &str) -> String {
    v.trim()
        .trim_start_matches(['v', 'V'])
        .to_ascii_lowercase()
}

fn normalize_ext(ext: &str) -> String {
    let e = ext.trim().to_ascii_lowercase();
    if e.starts_with('.') {
        e
    } else {
        format!(".{e}")
    }
}

/// Maps an unambiguous lowercase ROM file extension (with leading dot) to Arcus's
/// canonical platform name. Ambiguous extensions (`.bin`, `.iso`, `.chd`, `.cue`,
/// `.img`, `.7z`, `.rar`, `.rom`, `.cso`, `.rvz`, `.m3u`, etc.) return `None`.
fn unambiguous_platform_for_ext(ext: &str) -> Option<&'static str> {
    match ext {
        ".gb" | ".sgb" => Some("Nintendo Game Boy"),
        ".gbc" | ".cgb" => Some("Nintendo Game Boy Color"),
        ".gba" | ".agb" => Some("Nintendo Game Boy Advance"),
        ".sfc" | ".smc" | ".bs" | ".fig" => Some("Nintendo SNES"),
        ".nes" | ".unf" | ".unif" => Some("Nintendo Entertainment System"),
        ".fds" => Some("Nintendo Family Computer Disk System"),
        ".md" | ".gen" | ".smd" => Some("Sega Genesis"),
        ".sms" => Some("Sega Master System"),
        ".gg" => Some("Sega Game Gear"),
        ".sg" => Some("Sega SG-1000"),
        ".32x" => Some("Sega 32X"),
        ".pce" => Some("NEC TurboGrafx-16"),
        ".sgx" => Some("NEC SuperGrafx"),
        ".ngp" => Some("SNK Neo Geo Pocket"),
        ".ngc" => Some("SNK Neo Geo Pocket Color"),
        ".ws" => Some("Bandai WonderSwan"),
        ".wsc" => Some("Bandai WonderSwan Color"),
        ".gcm" | ".gcz" => Some("Nintendo GameCube"),
        ".wbfs" => Some("Nintendo Wii"),
        ".a52" => Some("Atari 5200"),
        ".mx1" => Some("Microsoft MSX"),
        ".mx2" => Some("Microsoft MSX2"),
        _ => None,
    }
}

fn push_entry_ext(out: &mut Vec<String>, name_bytes: &[u8]) {
    let name = String::from_utf8_lossy(name_bytes);
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.ends_with('/') || trimmed.ends_with('\\') {
        return;
    }
    if let Some(ext) = Path::new(trimmed).extension().and_then(|e| e.to_str()) {
        let lower = normalize_ext(ext);
        if lower.len() > 1 {
            out.push(lower);
        }
    }
}

/// Peeks inside a ZIP archive (without external crates) and returns lowercased
/// `.ext` strings for up to 64 file entries, ignoring directories.
/// Reads the End of Central Directory (last up to 65,557 bytes) and parses
/// Central Directory File Headers (`PK\x01\x02`), falling back to a bounded
/// scan of Local File Headers (`PK\x03\x04`). Never panics or OOMs on corrupt,
/// truncated, huge, or missing files.
pub fn peek_zip_entry_extensions(path: &Path) -> Vec<String> {
    use std::io::{Read, Seek, SeekFrom};

    const MAX_ENTRIES: usize = 64;
    const MAX_EOCD_SCAN: u64 = 65_557; // 22-byte EOCD + max 65,535-byte comment
    const MAX_CD_BYTES: usize = 512 * 1024;
    const MAX_LOCAL_SCAN_BYTES: usize = 64 * 1024;
    const EOCD_SIG: [u8; 4] = [0x50, 0x4B, 0x05, 0x06];
    const CD_SIG: [u8; 4] = [0x50, 0x4B, 0x01, 0x02];
    const LFH_SIG: [u8; 4] = [0x50, 0x4B, 0x03, 0x04];

    let Ok(mut file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let Ok(file_len) = file.metadata().map(|m| m.len()) else {
        return Vec::new();
    };
    if file_len < 22 {
        return Vec::new();
    }

    let mut exts = Vec::new();

    // 1. Try End of Central Directory + Central Directory File Headers.
    let tail_len = file_len.min(MAX_EOCD_SCAN);
    let tail_start = file_len - tail_len;
    if file.seek(SeekFrom::Start(tail_start)).is_ok() {
        let mut tail = vec![0u8; tail_len as usize];
        if file.read_exact(&mut tail).is_ok() && tail.len() >= 22 {
            let mut eocd_pos: Option<usize> = None;
            let mut idx = tail.len() - 22;
            loop {
                if tail[idx..idx + 4] == EOCD_SIG {
                    let comment_len = u16::from_le_bytes([tail[idx + 20], tail[idx + 21]]) as usize;
                    if idx.checked_add(22).and_then(|v| v.checked_add(comment_len))
                        == Some(tail.len())
                    {
                        eocd_pos = Some(idx);
                        break;
                    }
                }
                if idx == 0 {
                    break;
                }
                idx -= 1;
            }

            if let Some(pos) = eocd_pos {
                let cd_size = u32::from_le_bytes([
                    tail[pos + 12],
                    tail[pos + 13],
                    tail[pos + 14],
                    tail[pos + 15],
                ]) as u64;
                let cd_offset = u32::from_le_bytes([
                    tail[pos + 16],
                    tail[pos + 17],
                    tail[pos + 18],
                    tail[pos + 19],
                ]) as u64;

                if cd_size > 0
                    && cd_offset < file_len
                    && file.seek(SeekFrom::Start(cd_offset)).is_ok()
                {
                    let read_len = cd_size.min(file_len - cd_offset).min(MAX_CD_BYTES as u64) as usize;
                    let mut cd_buf = vec![0u8; read_len];
                    if file.read_exact(&mut cd_buf).is_ok() {
                        let mut cur = 0usize;
                        while exts.len() < MAX_ENTRIES {
                            let Some(header_end) = cur.checked_add(46) else {
                                break;
                            };
                            if header_end > cd_buf.len() || cd_buf[cur..cur + 4] != CD_SIG {
                                break;
                            }
                            let name_len =
                                u16::from_le_bytes([cd_buf[cur + 28], cd_buf[cur + 29]]) as usize;
                            let extra_len =
                                u16::from_le_bytes([cd_buf[cur + 30], cd_buf[cur + 31]]) as usize;
                            let comment_len =
                                u16::from_le_bytes([cd_buf[cur + 32], cd_buf[cur + 33]]) as usize;
                            let Some(name_end) = header_end.checked_add(name_len) else {
                                break;
                            };
                            if name_end > cd_buf.len() {
                                break;
                            }
                            push_entry_ext(&mut exts, &cd_buf[header_end..name_end]);
                            let Some(next) = name_end
                                .checked_add(extra_len)
                                .and_then(|v| v.checked_add(comment_len))
                            else {
                                break;
                            };
                            cur = next;
                        }
                    }
                }
            }
        }
    }

    if !exts.is_empty() {
        return exts;
    }

    // 2. Fallback: bounded scan of Local File Headers from start of file.
    if file.seek(SeekFrom::Start(0)).is_ok() {
        let scan_len = file_len.min(MAX_LOCAL_SCAN_BYTES as u64) as usize;
        let mut buf = vec![0u8; scan_len];
        if file.read_exact(&mut buf).is_ok() {
            let mut cur = 0usize;
            while exts.len() < MAX_ENTRIES {
                let Some(header_end) = cur.checked_add(30) else {
                    break;
                };
                if header_end > buf.len() || buf[cur..cur + 4] != LFH_SIG {
                    break;
                }
                let comp_size = u32::from_le_bytes([
                    buf[cur + 18],
                    buf[cur + 19],
                    buf[cur + 20],
                    buf[cur + 21],
                ]) as usize;
                let name_len = u16::from_le_bytes([buf[cur + 26], buf[cur + 27]]) as usize;
                let extra_len = u16::from_le_bytes([buf[cur + 28], buf[cur + 29]]) as usize;
                let Some(name_end) = header_end.checked_add(name_len) else {
                    break;
                };
                if name_end > buf.len() {
                    break;
                }
                push_entry_ext(&mut exts, &buf[header_end..name_end]);
                let Some(next) = name_end
                    .checked_add(extra_len)
                    .and_then(|v| v.checked_add(comp_size))
                else {
                    break;
                };
                cur = next;
            }
        }
    }

    exts
}

/// Infers the canonical Arcus platform name for a ROM path based on its extension
/// (or the first matching entry extension inside a `.zip` archive).
/// Falls back to `fallback_platform` for ambiguous or unknown extensions.
pub fn infer_platform_from_rom_path(path: &Path, fallback_platform: &str) -> String {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(normalize_ext)
        .unwrap_or_default();

    if let Some(platform) = unambiguous_platform_for_ext(&ext) {
        return platform.to_string();
    }

    if ext == ".zip" {
        for inner_ext in peek_zip_entry_extensions(path) {
            if let Some(platform) = unambiguous_platform_for_ext(&inner_ext) {
                return platform.to_string();
            }
        }
    }

    fallback_platform.to_string()
}

fn normalize_path_key(path: &Path) -> PathBuf {
    PathBuf::from(
        path.to_string_lossy()
            .replace('\\', "/")
            .to_ascii_lowercase(),
    )
}

/// Case-insensitive glob matcher supporting `*` and `?` wildcards.
pub fn simple_glob_match(pattern: &str, text: &str) -> bool {
    let pat: Vec<char> = pattern.to_ascii_lowercase().chars().collect();
    let txt: Vec<char> = text.to_ascii_lowercase().chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star_idx, mut match_idx) = (None, 0usize);

    while ti < txt.len() {
        if pi < pat.len() && (pat[pi] == '?' || pat[pi] == txt[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < pat.len() && pat[pi] == '*' {
            star_idx = Some(pi);
            match_idx = ti;
            pi += 1;
        } else if let Some(s) = star_idx {
            pi = s + 1;
            match_idx += 1;
            ti = match_idx;
        } else {
            return false;
        }
    }

    while pi < pat.len() && pat[pi] == '*' {
        pi += 1;
    }

    pi == pat.len()
}

#[cfg(test)]
mod tests {
    use super::*;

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

        // Both curated and custom cores must launch in fullscreen (-f).
        assert_eq!(mgba.default_args, r#"-f -L ".\cores\mgba_libretro.dll" "{rom_path}""#);
        assert_eq!(
            custom.default_args,
            r#"-f -L ".\cores\custom_test_libretro.so" "{rom_path}""#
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
}
