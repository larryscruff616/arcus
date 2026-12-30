use super::roms::{normalize_ext, normalize_path_key, simple_glob_match};
use crate::models::{DiscoveredGame, Emulator};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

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
        if key_offset >= bytes.len()
            || (data_table_offset > key_table_offset && key_offset >= data_table_offset)
        {
            return None;
        }
        let key_search_end = if data_table_offset > key_table_offset {
            data_table_offset
        } else {
            bytes.len()
        };
        let key_end_rel = bytes[key_offset..key_search_end]
            .iter()
            .position(|&b| b == 0)?;
        let key_end = key_offset.checked_add(key_end_rel)?;
        let key = match std::str::from_utf8(&bytes[key_offset..key_end]) {
            Ok(k) => k,
            Err(_) => continue,
        };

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
pub(super) enum DigitalGameEmulator {
    Rpcs3,
    Vita3k,
    ShadPs4,
}

pub(super) fn detect_digital_emulator(emulator: &Emulator) -> Option<DigitalGameEmulator> {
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

pub(super) fn fallback_dir_title(dir: &Path, _stop_root: &Path) -> String {
    let name = dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    if name.eq_ignore_ascii_case("PS3_GAME") {
        if let Some(parent) = dir.parent() {
            if let Some(pn) = parent.file_name().and_then(|n| n.to_str()) {
                if !pn.trim().is_empty() {
                    return pn.to_string();
                }
            }
        }
    }
    name.to_string()
}

fn compute_dir_size_capped(dir: &Path, max_entries: usize) -> Option<i64> {
    let mut total: u64 = 0;
    let mut count: usize = 0;
    for entry in WalkDir::new(dir)
        .follow_links(false)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        count += 1;
        if count > max_entries {
            return None;
        }
        if entry.file_type().is_file() {
            if let Ok(meta) = entry.metadata() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    if total == 0 {
        None
    } else {
        i64::try_from(total).ok()
    }
}

pub(super) fn scan_digital_games(
    kind: DigitalGameEmulator,
    folders: &[String],
    excludes: &[String],
    scan_subfolders: bool,
    configured_exts: &HashSet<String>,
    emulator_id: &str,
    platform_id: &str,
    platform_name: &str,
) -> (Vec<DiscoveredGame>, Vec<PathBuf>) {
    const MAX_SIZE_WALK_ENTRIES: usize = 10_000;
    let mut digital_games = Vec::new();
    let mut extra_rom_files = Vec::new();
    let mut rpcs3_by_dir: HashMap<PathBuf, DiscoveredGame> = HashMap::new();
    let mut seen_game_dirs: HashSet<PathBuf> = HashSet::new();

    for folder in folders {
        let root = PathBuf::from(folder.trim());
        if !root.exists() {
            continue;
        }
        let walker = if scan_subfolders {
            WalkDir::new(&root)
        } else {
            let depth = match kind {
                DigitalGameEmulator::Rpcs3 => 4,
                DigitalGameEmulator::Vita3k | DigitalGameEmulator::ShadPs4 => 3,
            };
            WalkDir::new(&root).max_depth(depth)
        };
        for entry in walker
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
            let file_ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(normalize_ext)
                .unwrap_or_default();

            match kind {
                DigitalGameEmulator::Rpcs3 => {
                    if file_ext == ".iso" {
                        extra_rom_files.push(path.to_path_buf());
                        continue;
                    }
                    // Skip standalone ISO.BIN.EDAT; require bootable EBOOT.BIN.
                    if !is_eboot {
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
                    if rpcs3_by_dir.contains_key(&dir_key) {
                        continue;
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
                    let install_size_bytes = compute_dir_size_capped(game_dir, MAX_SIZE_WALK_ENTRIES);

                    rpcs3_by_dir.insert(
                        dir_key,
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
                    );
                }
                DigitalGameEmulator::Vita3k | DigitalGameEmulator::ShadPs4 => {
                    let is_package = match kind {
                        DigitalGameEmulator::Vita3k => {
                            matches!(file_ext.as_str(), ".vpk" | ".zip")
                                && configured_exts.contains(&file_ext)
                        }
                        DigitalGameEmulator::ShadPs4 => {
                            file_ext == ".pkg" && configured_exts.contains(&file_ext)
                        }
                        DigitalGameEmulator::Rpcs3 => false,
                    };
                    if is_package {
                        extra_rom_files.push(path.to_path_buf());
                        continue;
                    }
                    // Require bootable EBOOT.BIN for both Vita3K and ShadPS4.
                    if !is_eboot {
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
                    if kind == DigitalGameEmulator::ShadPs4 {
                        if rpcs3_by_dir.contains_key(&dir_key) {
                            continue;
                        }
                    } else if !seen_game_dirs.insert(dir_key.clone()) {
                        continue;
                    }
                    let title = info
                        .title
                        .filter(|t| !t.trim().is_empty())
                        .unwrap_or_else(|| fallback_dir_title(game_dir, &root));
                    let rom_path_str = path.to_string_lossy().to_string();
                    let install_size_bytes = compute_dir_size_capped(game_dir, MAX_SIZE_WALK_ENTRIES);

                    let discovered = DiscoveredGame {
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
                    };
                    if kind == DigitalGameEmulator::ShadPs4 {
                        rpcs3_by_dir.insert(dir_key, discovered);
                    } else {
                        digital_games.push(discovered);
                    }
                }
            }
        }
    }

    for game in rpcs3_by_dir.into_values() {
        digital_games.push(game);
    }

    (digital_games, extra_rom_files)
}
