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
    let before_nul = raw.split('\0').next().unwrap_or("");
    let cleaned = before_nul.split_whitespace().collect::<Vec<_>>().join(" ");
    (!cleaned.is_empty()).then_some(cleaned)
}

fn le_u16(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}

fn le_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

/// Pure-Rust bounds-checked parser for Sony `PARAM.SFO` binary files.
/// Extracts `TITLE`, `TITLE_ID`, and `CATEGORY`. Returns `None` on invalid magic,
/// truncation, malformed offsets, or integer overflow. Never panics.
pub fn parse_param_sfo(bytes: &[u8]) -> Option<ParamSfoInfo> {
    const INDEX_TABLE_OFFSET: usize = 0x14;
    const INDEX_ROW_LEN: usize = 0x10;

    if bytes.len() < INDEX_TABLE_OFFSET || &bytes[0..4] != b"\0PSF" {
        return None;
    }

    let key_table_offset = le_u32(bytes, 0x08) as usize;
    let data_table_offset = le_u32(bytes, 0x0C) as usize;
    let entry_count = le_u32(bytes, 0x10) as usize;
    let index_table_end = INDEX_TABLE_OFFSET.checked_add(entry_count.checked_mul(INDEX_ROW_LEN)?)?;
    if index_table_end > key_table_offset
        || key_table_offset > bytes.len()
        || data_table_offset > bytes.len()
    {
        return None;
    }

    let (mut title, mut title_id, mut category) = (None, None, None);
    for i in 0..entry_count {
        let entry_offset = INDEX_TABLE_OFFSET.checked_add(i.checked_mul(INDEX_ROW_LEN)?)?;
        if entry_offset.checked_add(INDEX_ROW_LEN)? > bytes.len() {
            return None;
        }
        let rel_key_offset = le_u16(bytes, entry_offset) as usize;
        let data_format = le_u16(bytes, entry_offset + 2);
        let data_len = le_u32(bytes, entry_offset + 4) as usize;
        let rel_data_offset = le_u32(bytes, entry_offset + 12) as usize;

        let key_offset = key_table_offset.checked_add(rel_key_offset)?;
        let key_search_end = if data_table_offset > key_table_offset { data_table_offset } else { bytes.len() };
        if key_offset >= key_search_end {
            return None;
        }
        let key_end = key_offset.checked_add(bytes[key_offset..key_search_end].iter().position(|&b| b == 0)?)?;
        let Ok(key) = std::str::from_utf8(&bytes[key_offset..key_end]) else { continue };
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
        let cleaned = clean_sfo_text(&String::from_utf8_lossy(&bytes[data_offset..data_end]));
        match key {
            "TITLE" => title = cleaned,
            "TITLE_ID" => title_id = cleaned,
            "CATEGORY" => category = cleaned,
            _ => {}
        }
    }

    Some(ParamSfoInfo { title, title_id, category })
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
    [
        emulator.preset_id.as_deref(),
        Some(emulator.id.as_str()),
        Some(emulator.name.as_str()),
    ]
    .into_iter()
    .flatten()
    .find_map(|raw| {
        let lower = raw.trim().to_ascii_lowercase();
        if lower.contains("rpcs3") {
            Some(DigitalGameEmulator::Rpcs3)
        } else if lower.contains("vita3k") {
            Some(DigitalGameEmulator::Vita3k)
        } else if lower.contains("shadps4") {
            Some(DigitalGameEmulator::ShadPs4)
        } else {
            None
        }
    })
}

fn find_child_case_insensitive(dir: &Path, target_name: &str) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .find(|e| e.file_name().to_str().is_some_and(|n| n.eq_ignore_ascii_case(target_name)))
        .map(|e| e.path())
}

fn find_sce_sys_param_sfo(game_dir: &Path) -> Option<PathBuf> {
    let sce_sys = find_child_case_insensitive(game_dir, "sce_sys")?;
    sce_sys.is_dir().then(|| find_child_case_insensitive(&sce_sys, "param.sfo")).flatten().filter(|p| p.is_file())
}

pub(super) fn fallback_dir_title(dir: &Path, _stop_root: &Path) -> String {
    let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    if name.eq_ignore_ascii_case("PS3_GAME") {
        if let Some(pn) = dir.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()).filter(|s| !s.trim().is_empty()) {
            return pn.to_string();
        }
    }
    name.to_string()
}

fn compute_dir_size_capped(dir: &Path, max_entries: usize) -> Option<i64> {
    let (mut total, mut count) = (0u64, 0usize);
    for entry in WalkDir::new(dir).follow_links(false).into_iter().filter_map(Result::ok) {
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
    (total > 0).then(|| i64::try_from(total).ok()).flatten()
}

fn build_sfo_game(
    kind: DigitalGameEmulator,
    sfo_path: &Path,
    eboot_path: &Path,
    game_dir: &Path,
    root: &Path,
    emulator_id: &str,
    platform_id: &str,
    platform_name: &str,
    max_entries: usize,
) -> Option<DiscoveredGame> {
    let info = parse_param_sfo(&std::fs::read(sfo_path).ok()?)?;
    if !info.category.as_deref().is_some_and(|c| is_playable_sfo_category(kind, c)) {
        return None;
    }
    let rom_path_str = eboot_path.to_string_lossy().to_string();
    Some(DiscoveredGame {
        title: info.title.filter(|t| !t.trim().is_empty()).unwrap_or_else(|| fallback_dir_title(game_dir, root)),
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
        install_size_bytes: compute_dir_size_capped(game_dir, max_entries),
        release_date: None,
        controller_support: Some("controller".to_string()),
        multi_disc_group_key: None,
    })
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
    let (mut digital_games, mut extra_rom_files) = (Vec::new(), Vec::new());
    let mut by_dir: HashMap<PathBuf, DiscoveredGame> = HashMap::new();
    let mut seen_game_dirs: HashSet<PathBuf> = HashSet::new();

    for folder in folders {
        let root = PathBuf::from(folder.trim());
        if !root.exists() {
            continue;
        }
        let walker = if scan_subfolders {
            WalkDir::new(&root)
        } else {
            let depth = if kind == DigitalGameEmulator::Rpcs3 { 4 } else { 3 };
            WalkDir::new(&root).max_depth(depth)
        };
        for entry in walker.follow_links(false).into_iter().filter_map(Result::ok) {
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else { continue };
            let path_str = path.to_string_lossy();
            if excludes.iter().any(|p| simple_glob_match(p, file_name) || simple_glob_match(p, &path_str)) {
                continue;
            }
            let file_ext = path.extension().and_then(|e| e.to_str()).map(normalize_ext).unwrap_or_default();
            let is_extra = match kind {
                DigitalGameEmulator::Rpcs3 => file_ext == ".iso",
                DigitalGameEmulator::Vita3k => matches!(file_ext.as_str(), ".vpk" | ".zip") && configured_exts.contains(&file_ext),
                DigitalGameEmulator::ShadPs4 => file_ext == ".pkg" && configured_exts.contains(&file_ext),
            };
            if is_extra {
                extra_rom_files.push(path.to_path_buf());
                continue;
            }
            if !file_name.eq_ignore_ascii_case("EBOOT.BIN") {
                continue;
            }

            let (game_dir, sfo_path) = match kind {
                DigitalGameEmulator::Rpcs3 => {
                    let Some(usrdir) = path.parent().filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case("USRDIR"))) else { continue };
                    let Some(gd) = usrdir.parent() else { continue };
                    let Some(sfo) = find_child_case_insensitive(gd, "PARAM.SFO").filter(|p| p.is_file()) else { continue };
                    (gd, sfo)
                }
                DigitalGameEmulator::Vita3k | DigitalGameEmulator::ShadPs4 => {
                    let Some(gd) = path.parent() else { continue };
                    let Some(sfo) = find_sce_sys_param_sfo(gd) else { continue };
                    (gd, sfo)
                }
            };

            let dir_key = normalize_path_key(game_dir);
            if kind == DigitalGameEmulator::Vita3k {
                if !seen_game_dirs.insert(dir_key.clone()) {
                    continue;
                }
            } else if by_dir.contains_key(&dir_key) {
                continue;
            }

            let Some(discovered) = build_sfo_game(
                kind, &sfo_path, path, game_dir, &root, emulator_id, platform_id, platform_name, MAX_SIZE_WALK_ENTRIES,
            ) else { continue };

            if kind == DigitalGameEmulator::Vita3k {
                digital_games.push(discovered);
            } else {
                by_dir.insert(dir_key, discovered);
            }
        }
    }

    digital_games.extend(by_dir.into_values());
    (digital_games, extra_rom_files)
}
