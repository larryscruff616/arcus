//! Direct executable launcher, shortcut parser (`.url`, `.lnk`, `.exe`), and
//! smart custom game folder scanner for standalone PC games.

use crate::launchers::split_args;
use crate::models::GameSource;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use walkdir::WalkDir;

/// Parsed shortcut or discovered custom executable ready for user import confirmation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedShortcutItem {
    pub source_path: String,
    pub title: String,
    pub launch_target: String,
    pub launch_args: String,
    pub working_dir: Option<String>,
    pub source_type: String,
    pub shortcut_kind: String, // "lnk" | "url" | "exe"
    pub store_app_id: Option<String>,
    pub suggested_platform: String,
}

/// Spawns a custom executable directly with optional `install_dir` working
/// directory and `launch_args`. Returns the spawned child PID.
pub fn launch(source: &GameSource, skip_launchers: bool) -> Result<Option<u32>, String> {
    if let Some(uri) = source
        .launch_uri
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        crate::launchers::open_uri(uri)?;
        return Ok(None);
    }

    let exe = source
        .executable_path
        .as_deref()
        .map(|s| s.trim().trim_matches('"').trim())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Custom game source has no executable_path".to_string())?;

    if crate::launchers::is_launch_uri(exe) {
        crate::launchers::open_uri(exe)?;
        return Ok(None);
    }

    let install_dir = source
        .install_dir
        .as_deref()
        .map(|s| s.trim().trim_matches('"').trim())
        .filter(|s| !s.is_empty())
        .map(Path::new);

    let working_dir = install_dir
        .map(Path::to_path_buf)
        .or_else(|| {
            Path::new(exe)
                .parent()
                .filter(|p| !p.as_os_str().is_empty() && p.exists())
                .map(Path::to_path_buf)
        });

    let args = source
        .launch_args
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(split_args)
        .unwrap_or_default();

    let (target_exe, target_dir, target_args) = if skip_launchers {
        let plan = crate::launchers::sublauncher::apply_direct_skip(
            Path::new(exe),
            working_dir.as_deref(),
            install_dir,
            args,
        );
        (plan.exe, plan.working_dir, plan.args)
    } else {
        (Path::new(exe).to_path_buf(), working_dir, args)
    };

    let mut cmd = Command::new(&target_exe);
    if let Some(dir) = &target_dir {
        if dir.is_dir() {
            cmd.current_dir(dir);
        }
    }
    if !target_args.is_empty() {
        cmd.args(&target_args);
    }

    let child = cmd
        .spawn()
        .map_err(|e| format!("Failed to launch executable '{}': {e}", target_exe.display()))?;

    Ok(Some(child.id()))
}

/// Parses a batch of `.url`, `.lnk`, and `.exe` paths into `ParsedShortcutItem` entries.
/// Web bookmarks (`http://`, `https://`) and unreadable/malformed shortcuts are skipped.
pub fn parse_shortcut_files(paths: &[String]) -> Vec<ParsedShortcutItem> {
    let mut out = Vec::new();
    for raw in paths {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let path = Path::new(trimmed);
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();

        let parsed = match ext.as_str() {
            "url" => parse_url_shortcut(path),
            "lnk" => parse_lnk_shortcut(path),
            "exe" => Some(parse_exe_item(path)),
            _ => None,
        };

        if let Some(item) = parsed {
            out.push(item);
        }
    }
    out
}

fn clean_display_name(raw: &str) -> String {
    let s = raw
        .replace('_', " ")
        .replace(['\r', '\n', '\t'], " ");
    let mut out = String::with_capacity(s.len());
    let mut prev_ws = false;
    for ch in s.trim().chars() {
        if ch.is_whitespace() {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            out.push(ch);
            prev_ws = false;
        }
    }
    out.trim().to_string()
}

fn is_generic_exe_stem(stem: &str) -> bool {
    let lower = stem.trim().to_ascii_lowercase();
    if lower.ends_with("-win64-shipping") || lower.ends_with("-win32-shipping") {
        return true;
    }
    matches!(
        lower.as_str(),
        "game"
            | "shipping"
            | "launcher"
            | "start"
            | "play"
            | "client"
            | "app"
            | "main"
            | "run"
            | "boot"
            | "binary"
    )
}

fn is_binaries_wrapper_dir(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "win64" | "win32" | "x64" | "x86" | "binaries" | "bin" | "shipping"
    )
}

/// Derives a smart human-readable game title from an executable path.
/// Climbs past `Binaries/Win64` or `Win32` folders when the exe name is generic
/// (e.g. `game.exe`, `launcher.exe`, `Foo-Win64-Shipping.exe`).
pub fn smart_exe_title(path: &Path) -> String {
    let raw_stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let lower_stem = raw_stem.to_ascii_lowercase();

    let in_binaries_dir = path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .is_some_and(is_binaries_wrapper_dir);

    if is_generic_exe_stem(raw_stem) || in_binaries_dir {
        let mut cur = path.parent();
        while let Some(dir) = cur {
            let Some(name) = dir.file_name().and_then(|n| n.to_str()) else {
                break;
            };
            if is_binaries_wrapper_dir(name) {
                cur = dir.parent();
                continue;
            }
            let cleaned = clean_display_name(name);
            if !cleaned.is_empty() {
                return cleaned;
            }
            break;
        }
    }

    let stripped = if let Some(idx) = lower_stem.find("-win64-shipping") {
        &raw_stem[..idx]
    } else if let Some(idx) = lower_stem.find("-win32-shipping") {
        &raw_stem[..idx]
    } else {
        raw_stem
    };

    let cleaned = clean_display_name(stripped);
    if cleaned.is_empty() {
        raw_stem.to_string()
    } else {
        cleaned
    }
}

fn parse_exe_item(path: &Path) -> ParsedShortcutItem {
    let path_str = path.to_string_lossy().to_string();
    let working_dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.to_string_lossy().to_string());

    ParsedShortcutItem {
        source_path: path_str.clone(),
        title: smart_exe_title(path),
        launch_target: path_str,
        launch_args: String::new(),
        working_dir,
        source_type: "custom".to_string(),
        shortcut_kind: "exe".to_string(),
        store_app_id: None,
        suggested_platform: "PC".to_string(),
    }
}

fn strip_query_and_fragment(s: &str) -> &str {
    s.split(['?', '#']).next().unwrap_or(s).trim()
}

fn parse_url_store_metadata(url: &str) -> Option<(String, Option<String>)> {
    let trimmed = strip_fragment_keep_query(url.trim());
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return None;
    }

    if let Some(rest) = lower
        .strip_prefix("steam://rungameid/")
        .or_else(|| lower.strip_prefix("steam://run/"))
        .or_else(|| lower.strip_prefix("steam://launch/"))
    {
        let id: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        let app_id = if id.is_empty() { None } else { Some(id) };
        return Some(("steam".to_string(), app_id));
    }
    if lower.starts_with("steam://") {
        return Some(("steam".to_string(), None));
    }

    if lower.starts_with("com.epicgames.launcher://") {
        let app_id = trimmed
            .split('/')
            .skip_while(|seg| !seg.eq_ignore_ascii_case("apps"))
            .nth(1)
            .map(strip_query_and_fragment)
            .and_then(|seg| {
                seg.replace("%3A", ":")
                    .replace("%3a", ":")
                    .rsplit(':')
                    .next()
                    .map(|s| s.trim().to_string())
            })
            .filter(|s| !s.is_empty());
        return Some(("epic".to_string(), app_id));
    }

    if let Some(prefix) = ["uplay://launch/", "upc://launch/"]
        .into_iter()
        .find(|p| lower.starts_with(p))
    {
        let rest = &trimmed[prefix.len()..];
        let id: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        let app_id = if id.is_empty() { None } else { Some(id) };
        return Some(("ubisoft".to_string(), app_id));
    }
    if lower.starts_with("uplay://") || lower.starts_with("upc://") {
        return Some(("ubisoft".to_string(), None));
    }

    if lower.starts_with("goggalaxy://") {
        let app_id = trimmed
            .split('/')
            .skip_while(|seg| {
                !seg.eq_ignore_ascii_case("openGameView") && !seg.eq_ignore_ascii_case("launch")
            })
            .nth(1)
            .map(|seg| strip_query_and_fragment(seg).to_string())
            .filter(|s| !s.is_empty());
        return Some(("gog".to_string(), app_id));
    }

    if lower.starts_with("ea://")
        || lower.starts_with("origin2://")
        || lower.starts_with("eadesktop://")
    {
        let app_id = trimmed
            .split_once('?')
            .and_then(|(_, q)| {
                q.split('&').find_map(|pair| {
                    let (k, v) = pair.split_once('=')?;
                    if k.eq_ignore_ascii_case("offerIds") || k.eq_ignore_ascii_case("offerId") {
                        let first = v.split(',').next().unwrap_or(v).trim();
                        (!first.is_empty()).then(|| first.to_string())
                    } else {
                        None
                    }
                })
            });
        return Some(("ea".to_string(), app_id));
    }

    if lower.starts_with("xbox://") || lower.starts_with("ms-windows-store://") {
        let app_id = trimmed.split_once('?').and_then(|(_, q)| {
            q.split('&').find_map(|pair| {
                let (k, v) = pair.split_once('=')?;
                if k.eq_ignore_ascii_case("pfn") || k.eq_ignore_ascii_case("productid") {
                    let val = v.trim();
                    (!val.is_empty()).then(|| val.to_string())
                } else {
                    None
                }
            })
        });
        return Some(("xbox".to_string(), app_id));
    }

    Some(("custom".to_string(), None))
}

fn strip_fragment_keep_query(s: &str) -> &str {
    s.split('#').next().unwrap_or(s).trim()
}

fn decode_shortcut_bytes(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    decode_ansi_cp1252(bytes)
        .trim_start_matches('\u{feff}')
        .to_string()
}

fn parse_url_shortcut(path: &Path) -> Option<ParsedShortcutItem> {
    let bytes = std::fs::read(path).ok()?;
    let content = decode_shortcut_bytes(&bytes);
    let mut in_section = false;
    let mut url: Option<String> = None;
    let mut working_dir: Option<String> = None;

    for raw_line in content.lines() {
        let line = raw_line.trim().trim_start_matches('\u{feff}');
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_section = line.eq_ignore_ascii_case("[InternetShortcut]");
            continue;
        }
        if !in_section {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let key = k.trim();
            let val = v.trim();
            if val.is_empty() {
                continue;
            }
            if key.eq_ignore_ascii_case("URL") {
                url = Some(val.to_string());
            } else if key.eq_ignore_ascii_case("WorkingDirectory") {
                working_dir = Some(val.to_string());
            }
        }
    }

    let launch_target = url?;
    let (source_type, store_app_id) = parse_url_store_metadata(&launch_target)?;
    let title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(clean_display_name)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| launch_target.clone());

    Some(ParsedShortcutItem {
        source_path: path.to_string_lossy().to_string(),
        title,
        launch_target,
        launch_args: String::new(),
        working_dir,
        source_type,
        shortcut_kind: "url".to_string(),
        store_app_id,
        suggested_platform: "PC".to_string(),
    })
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct LnkData {
    target_path: Option<String>,
    relative_path: Option<String>,
    working_dir: Option<String>,
    arguments: Option<String>,
}

fn read_u16_le(bytes: &[u8], offset: usize) -> Option<u16> {
    let end = offset.checked_add(2)?;
    let slice = bytes.get(offset..end)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32_le(bytes: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    let slice = bytes.get(offset..end)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn decode_ansi_cp1252(bytes: &[u8]) -> String {
    // Fast path: valid UTF-8 (covers pure ASCII and UTF-8-encoded shortcuts).
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        let ch = match b {
            0x80 => '\u{20AC}',
            0x82 => '\u{201A}',
            0x83 => '\u{0192}',
            0x84 => '\u{201E}',
            0x85 => '\u{2026}',
            0x86 => '\u{2020}',
            0x87 => '\u{2021}',
            0x88 => '\u{02C6}',
            0x89 => '\u{2030}',
            0x8A => '\u{0160}',
            0x8B => '\u{2039}',
            0x8C => '\u{0152}',
            0x8E => '\u{017D}',
            0x91 => '\u{2018}',
            0x92 => '\u{2019}',
            0x93 => '\u{201C}',
            0x94 => '\u{201D}',
            0x95 => '\u{2022}',
            0x96 => '\u{2013}',
            0x97 => '\u{2014}',
            0x98 => '\u{02DC}',
            0x99 => '\u{2122}',
            0x9A => '\u{0161}',
            0x9B => '\u{203A}',
            0x9C => '\u{0153}',
            0x9E => '\u{017E}',
            0x9F => '\u{0178}',
            other => other as char,
        };
        out.push(ch);
    }
    out
}

fn read_cstr_lossy(bytes: &[u8], offset: usize, limit: usize) -> Option<String> {
    if offset >= limit || limit > bytes.len() {
        return None;
    }
    let slice = &bytes[offset..limit];
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    let s = decode_ansi_cp1252(&slice[..end]).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

fn read_utf16_cstr(bytes: &[u8], offset: usize, limit: usize) -> Option<String> {
    if offset >= limit || limit > bytes.len() {
        return None;
    }
    let mut u16s = Vec::new();
    let mut cur = offset;
    while let Some(end) = cur.checked_add(2) {
        if end > limit {
            break;
        }
        let code = u16::from_le_bytes([bytes[cur], bytes[cur + 1]]);
        if code == 0 {
            break;
        }
        u16s.push(code);
        cur = end;
    }
    let s = String::from_utf16_lossy(&u16s).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

fn read_string_data(bytes: &[u8], cursor: &mut usize, is_unicode: bool) -> Option<Option<String>> {
    let count = read_u16_le(bytes, *cursor)? as usize;
    *cursor = cursor.checked_add(2)?;
    let byte_len = if is_unicode {
        count.checked_mul(2)?
    } else {
        count
    };
    let end = cursor.checked_add(byte_len)?;
    if end > bytes.len() {
        return None;
    }
    let slice = &bytes[*cursor..end];
    *cursor = end;
    let s = if is_unicode {
        let mut u16s = Vec::with_capacity(count);
        for chunk in slice.chunks_exact(2) {
            u16s.push(u16::from_le_bytes([chunk[0], chunk[1]]));
        }
        String::from_utf16_lossy(&u16s).trim().to_string()
    } else {
        decode_ansi_cp1252(slice).trim().to_string()
    };
    if s.is_empty() {
        Some(None)
    } else {
        Some(Some(s))
    }
}

/// Pure-Rust bounds-checked MS-SHLLINK (`.lnk`) parser.
/// Reads `LinkInfo/LocalBasePath` (+ `CommonPathSuffix`) and `StringData`
/// (relative path, working dir, args). Never panics on truncated or malformed input.
fn parse_ms_shllink(bytes: &[u8]) -> Option<LnkData> {
    const HEADER_SIZE: u32 = 0x4C;
    const SHELL_LINK_CLSID: [u8; 16] = [
        0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x46,
    ];
    const HAS_LINK_TARGET_ID_LIST: u32 = 0x0000_0001;
    const HAS_LINK_INFO: u32 = 0x0000_0002;
    const HAS_NAME: u32 = 0x0000_0004;
    const HAS_RELATIVE_PATH: u32 = 0x0000_0008;
    const HAS_WORKING_DIR: u32 = 0x0000_0010;
    const HAS_ARGUMENTS: u32 = 0x0000_0020;
    const IS_UNICODE: u32 = 0x0000_0080;

    if bytes.len() < HEADER_SIZE as usize {
        return None;
    }
    if read_u32_le(bytes, 0)? != HEADER_SIZE {
        return None;
    }
    if bytes.get(4..20)? != SHELL_LINK_CLSID {
        return None;
    }

    let flags = read_u32_le(bytes, 0x14)?;
    let is_unicode = (flags & IS_UNICODE) != 0;
    let mut cursor = HEADER_SIZE as usize;
    let mut data = LnkData::default();

    if (flags & HAS_LINK_TARGET_ID_LIST) != 0 {
        let id_list_size = read_u16_le(bytes, cursor)? as usize;
        cursor = cursor.checked_add(2)?.checked_add(id_list_size)?;
        if cursor > bytes.len() {
            return None;
        }
    }

    if (flags & HAS_LINK_INFO) != 0 {
        let info_start = cursor;
        let info_size = read_u32_le(bytes, info_start)? as usize;
        let info_header_size = read_u32_le(bytes, info_start.checked_add(4)?)? as usize;
        let info_flags = read_u32_le(bytes, info_start.checked_add(8)?)?;
        let info_end = info_start.checked_add(info_size)?;
        if info_size < 0x1C || info_end > bytes.len() {
            return None;
        }

        let has_unicode_offsets =
            info_header_size >= 0x24 && info_size >= 0x24 && info_header_size <= info_size;

        // VolumeIDAndLocalBasePath flag = 0x01
        if (info_flags & 0x01) != 0 {
            if has_unicode_offsets {
                if let Some(uni_off) = read_u32_le(bytes, info_start.checked_add(0x1C)?) {
                    if uni_off > 0 {
                        if let Some(abs_off) = info_start.checked_add(uni_off as usize) {
                            data.target_path = read_utf16_cstr(bytes, abs_off, info_end);
                        }
                    }
                }
            }
            if data.target_path.is_none() {
                if let Some(base_off) = read_u32_le(bytes, info_start.checked_add(0x10)?) {
                    if base_off > 0 {
                        if let Some(abs_off) = info_start.checked_add(base_off as usize) {
                            data.target_path = read_cstr_lossy(bytes, abs_off, info_end);
                        }
                    }
                }
            }

            if let Some(ref mut base_path) = data.target_path {
                let mut suffix: Option<String> = None;
                if has_unicode_offsets {
                    if let Some(suf_uni_off) = read_u32_le(bytes, info_start.checked_add(0x20)?) {
                        if suf_uni_off > 0 {
                            if let Some(abs_off) = info_start.checked_add(suf_uni_off as usize) {
                                suffix = read_utf16_cstr(bytes, abs_off, info_end);
                            }
                        }
                    }
                }
                if suffix.is_none() {
                    if let Some(suf_off) = read_u32_le(bytes, info_start.checked_add(0x18)?) {
                        if suf_off > 0 {
                            if let Some(abs_off) = info_start.checked_add(suf_off as usize) {
                                suffix = read_cstr_lossy(bytes, abs_off, info_end);
                            }
                        }
                    }
                }
                if let Some(suf) = suffix {
                    let base_has_sep = base_path.ends_with('\\') || base_path.ends_with('/');
                    let suf_has_sep = suf.starts_with('\\') || suf.starts_with('/');
                    if base_has_sep && suf_has_sep {
                        base_path.push_str(&suf[1..]);
                    } else if !base_has_sep && !suf_has_sep {
                        base_path.push('\\');
                        base_path.push_str(&suf);
                    } else {
                        base_path.push_str(&suf);
                    }
                }
            }
        }

        cursor = info_end;
    }

    if (flags & HAS_NAME) != 0 {
        let _ = read_string_data(bytes, &mut cursor, is_unicode)?;
    }
    if (flags & HAS_RELATIVE_PATH) != 0 {
        data.relative_path = read_string_data(bytes, &mut cursor, is_unicode)?;
    }
    if (flags & HAS_WORKING_DIR) != 0 {
        data.working_dir = read_string_data(bytes, &mut cursor, is_unicode)?;
    }
    if (flags & HAS_ARGUMENTS) != 0 {
        data.arguments = read_string_data(bytes, &mut cursor, is_unicode)?;
    }

    Some(data)
}

#[cfg(target_os = "windows")]
fn read_lnk_com_overrides(path: &Path, data: &mut LnkData) {
    use windows::core::{Interface, PCWSTR};
    use windows::Win32::Foundation::{RPC_E_CHANGED_MODE, S_FALSE, S_OK};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED, STGM_READ,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

    struct ComGuard {
        should_uninit: bool,
    }
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.should_uninit {
                unsafe { CoUninitialize() };
            }
        }
    }

    fn to_wide_null(s: &str) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        std::ffi::OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn wide_buf_to_string(buf: &[u16]) -> Option<String> {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..end]).trim().to_string();
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }

    unsafe {
        let init_hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _guard = if init_hr == S_OK || init_hr == S_FALSE {
            ComGuard {
                should_uninit: true,
            }
        } else if init_hr == RPC_E_CHANGED_MODE {
            ComGuard {
                should_uninit: false,
            }
        } else {
            return;
        };

        let Ok(link) = CoCreateInstance::<_, IShellLinkW>(&ShellLink, None, CLSCTX_INPROC_SERVER)
        else {
            return;
        };
        let Ok(persist) = link.cast::<IPersistFile>() else {
            return;
        };
        let path_w = to_wide_null(&path.to_string_lossy());
        if persist.Load(PCWSTR(path_w.as_ptr()), STGM_READ).is_err() {
            return;
        }

        for cap in [1024usize, 4096, 32768] {
            let mut path_buf = vec![0u16; cap];
            if link.GetPath(&mut path_buf, std::ptr::null_mut(), 0).is_ok() {
                let used = path_buf.iter().position(|&c| c == 0).unwrap_or(path_buf.len());
                if used + 1 >= cap && cap < 32768 {
                    continue;
                }
                if let Some(s) = wide_buf_to_string(&path_buf) {
                    data.target_path = Some(s);
                }
                break;
            }
            break;
        }

        for cap in [4096usize, 32768] {
            let mut args_buf = vec![0u16; cap];
            if link.GetArguments(&mut args_buf).is_ok() {
                let used = args_buf.iter().position(|&c| c == 0).unwrap_or(args_buf.len());
                if used + 1 >= cap && cap < 32768 {
                    continue;
                }
                if let Some(s) = wide_buf_to_string(&args_buf) {
                    data.arguments = Some(s);
                }
                break;
            }
            break;
        }

        for cap in [1024usize, 4096, 32768] {
            let mut wd_buf = vec![0u16; cap];
            if link.GetWorkingDirectory(&mut wd_buf).is_ok() {
                let used = wd_buf.iter().position(|&c| c == 0).unwrap_or(wd_buf.len());
                if used + 1 >= cap && cap < 32768 {
                    continue;
                }
                if let Some(s) = wide_buf_to_string(&wd_buf) {
                    data.working_dir = Some(s);
                }
                break;
            }
            break;
        }
    }
}

fn parse_lnk_shortcut(path: &Path) -> Option<ParsedShortcutItem> {
    let bytes = std::fs::read(path).ok()?;
    #[cfg_attr(not(target_os = "windows"), allow(unused_mut))]
    let mut data = parse_ms_shllink(&bytes).unwrap_or_default();

    #[cfg(target_os = "windows")]
    read_lnk_com_overrides(path, &mut data);

    let launch_target = data
        .target_path
        .or_else(|| {
            data.relative_path.map(|rel| {
                path.parent()
                    .map(|p| p.join(&rel).to_string_lossy().to_string())
                    .unwrap_or(rel)
            })
        })?;

    if launch_target.trim().is_empty() {
        return None;
    }

    let working_dir = data.working_dir.or_else(|| {
        Path::new(&launch_target)
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| p.to_string_lossy().to_string())
    });

    let title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(clean_display_name)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| smart_exe_title(Path::new(&launch_target)));

    Some(ParsedShortcutItem {
        source_path: path.to_string_lossy().to_string(),
        title,
        launch_target,
        launch_args: data.arguments.unwrap_or_default(),
        working_dir,
        source_type: "custom".to_string(),
        shortcut_kind: "lnk".to_string(),
        store_app_id: None,
        suggested_platform: "PC".to_string(),
    })
}

fn normalize_path_cmp(raw: &str) -> String {
    let mut s = raw.trim().replace('\\', "/");
    if let Some(rest) = s.strip_prefix("//?/") {
        s = rest.to_string();
    }
    let trimmed = s.trim_end_matches('/');
    trimmed.to_ascii_lowercase()
}

fn is_junk_dir_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "_commonredist"
            | "redist"
            | "directx"
            | "support"
            | "installer"
            | "__installer"
            | "crashreport"
            | "crashreports"
            | "easyanticheat"
            | "battleye"
            | "engine"
            | "mono"
            | "vcredist"
            | "prereq"
            | "prerequisites"
            | "extras"
            | "bonus"
            | "soundtrack"
            | "ost"
            | "artbook"
            | "manual"
            | "docs"
            | "documentation"
            | "sdk"
            | "tools"
            | "mods"
            | "saves"
            | "logs"
            | "temp"
            | "tmp"
            | "shader"
            | "shaders"
            | "shadercache"
            | "patches"
            | "update"
            | "updates"
            | ".git"
            | "node_modules"
    )
}

fn is_junk_exe_name(file_name: &str) -> bool {
    let lower = file_name.trim().to_ascii_lowercase();
    if !lower.ends_with(".exe") {
        return true;
    }
    const JUNK_PREFIXES: &[&str] = &[
        "unins",
        "setup",
        "vc_redist",
        "vcredist",
        "dxsetup",
        "dotnet",
        "crashreport",
        "crashhandler",
        "crashpad",
        "crash_",
        "reportcrash",
        "reporter",
        "reporttool",
        "unitycrashhandler",
        "ue4prereq",
        "ue5prereq",
        "easyanticheat",
        "battleye",
        "updater",
        "activation",
        "benchmark",
        "config",
        "notification",
        "cefprocess",
        "webhelper",
        "createdump",
        "eac_",
        "beclient",
        "beservice",
        "qtwebengineprocess",
        "bugsplat",
    ];
    if JUNK_PREFIXES.iter().any(|p| lower.starts_with(p)) {
        return true;
    }
    const JUNK_SUBSTRINGS: &[&str] = &[
        "uninstall",
        "crashhandler",
        "crashreport",
        "crash_report",
        "prereq",
        "redist",
        "updater",
        "webhelper",
        "cefprocess",
    ];
    JUNK_SUBSTRINGS.iter().any(|s| lower.contains(s))
}

fn normalize_match_token(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn score_exe_candidate(game_dir: &Path, exe_path: &Path) -> i64 {
    let rel = exe_path.strip_prefix(game_dir).unwrap_or(exe_path);
    let depth = rel.components().count();
    let rel_lower = rel.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
    let stem = exe_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let stem_lower = stem.to_ascii_lowercase();
    let dir_name = game_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();

    let mut score = 0i64;

    if depth == 1 {
        score += 20;
    } else if rel_lower.contains("binaries/win64/") {
        score += 25;
    } else if rel_lower.contains("binaries/win32/") {
        score += 18;
    } else if depth == 2 {
        score += 10;
    } else {
        score -= (depth as i64) * 3;
    }

    if stem_lower.ends_with("-win64-shipping") {
        score += 30;
    } else if stem_lower.ends_with("-win32-shipping") {
        score += 20;
    }

    let stem_tok = normalize_match_token(stem);
    let dir_tok = normalize_match_token(dir_name);
    if !stem_tok.is_empty() && !dir_tok.is_empty() {
        if stem_tok == dir_tok {
            score += 40;
        } else if stem_tok.contains(&dir_tok) || dir_tok.contains(&stem_tok) {
            score += 25;
        }
    }

    if stem_lower.contains("launcher") {
        score -= 10;
    }

    if let Ok(meta) = std::fs::metadata(exe_path) {
        let size = meta.len();
        if size >= 20 * 1024 * 1024 {
            score += 25;
        } else if size >= 5 * 1024 * 1024 {
            score += 18;
        } else if size >= 1024 * 1024 {
            score += 10;
        } else if size >= 256 * 1024 {
            score += 4;
        }
    }

    score
}

fn find_best_exe_in_game_dir(game_dir: &Path) -> Option<PathBuf> {
    let mut best: Option<(i64, u64, PathBuf)> = None;

    for entry in WalkDir::new(game_dir)
        .max_depth(4)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            if e.depth() == 0 {
                return true;
            }
            if e.file_type().is_dir() {
                let name = e.file_name().to_str().unwrap_or_default();
                return !is_junk_dir_name(name);
            }
            true
        })
        .filter_map(|e| e.ok())
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if is_junk_exe_name(file_name) {
            continue;
        }
        let score = score_exe_candidate(game_dir, path);
        let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let replace = match &best {
            None => true,
            Some((best_score, best_size, best_path)) => {
                (score, size, path) > (*best_score, *best_size, best_path.as_path())
            }
        };
        if replace {
            best = Some((score, size, path.to_path_buf()));
        }
    }

    best.map(|(_, _, p)| p)
}

/// Scans a folder for standalone PC game executables.
/// Supports both a library root containing multiple game subfolders and a single game folder.
/// Skips junk directories/executables, picks the single best exe per game directory,
/// and skips any path already present in `existing_paths`.
pub fn scan_custom_games_folder(
    folder: &Path,
    existing_paths: &[String],
) -> Result<Vec<ParsedShortcutItem>, String> {
    if !folder.exists() || !folder.is_dir() {
        return Err(format!(
            "Custom games folder does not exist or is not a directory: '{}'",
            folder.display()
        ));
    }

    let existing_set: HashSet<String> = existing_paths
        .iter()
        .map(|p| normalize_path_cmp(p))
        .collect();

    let mut game_dirs: Vec<PathBuf> = Vec::new();
    let mut root_exes: Vec<PathBuf> = Vec::new();
    let mut has_root_bin_dir = false;

    let read = std::fs::read_dir(folder)
        .map_err(|e| format!("Failed to read folder '{}': {e}", folder.display()))?;

    for entry in read.filter_map(|e| e.ok()) {
        let path = entry.path();
        if path.is_file() {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                if !is_junk_exe_name(name) {
                    root_exes.push(path);
                }
            }
        } else if path.is_dir() {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                if is_binaries_wrapper_dir(name) {
                    has_root_bin_dir = true;
                } else if !is_junk_dir_name(name) {
                    game_dirs.push(path);
                }
            }
        }
    }

    let treat_as_single_game = has_root_bin_dir
        || (!root_exes.is_empty()
            && (game_dirs.is_empty()
                || game_dirs.iter().all(|d| find_best_exe_in_game_dir(d).is_none())));

    let mut results = Vec::new();
    let mut seen_targets = HashSet::new();

    if treat_as_single_game {
        if let Some(best_exe) = find_best_exe_in_game_dir(folder) {
            let exe_str = best_exe.to_string_lossy().to_string();
            let norm = normalize_path_cmp(&exe_str);
            if !existing_set.contains(&norm) && seen_targets.insert(norm) {
                let dir_title = folder
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(clean_display_name)
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| smart_exe_title(&best_exe));

                results.push(ParsedShortcutItem {
                    source_path: exe_str.clone(),
                    title: dir_title,
                    launch_target: exe_str,
                    launch_args: String::new(),
                    working_dir: Some(folder.to_string_lossy().to_string()),
                    source_type: "custom".to_string(),
                    shortcut_kind: "exe".to_string(),
                    store_app_id: None,
                    suggested_platform: "PC".to_string(),
                });
            }
        }
    } else {
        for dir in game_dirs {
            let Some(best_exe) = find_best_exe_in_game_dir(&dir) else {
                continue;
            };
            let exe_str = best_exe.to_string_lossy().to_string();
            let norm = normalize_path_cmp(&exe_str);
            if existing_set.contains(&norm) || !seen_targets.insert(norm) {
                continue;
            }
            let dir_title = dir
                .file_name()
                .and_then(|n| n.to_str())
                .map(clean_display_name)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| smart_exe_title(&best_exe));

            results.push(ParsedShortcutItem {
                source_path: exe_str.clone(),
                title: dir_title,
                launch_target: exe_str,
                launch_args: String::new(),
                working_dir: Some(dir.to_string_lossy().to_string()),
                source_type: "custom".to_string(),
                shortcut_kind: "exe".to_string(),
                store_app_id: None,
                suggested_platform: "PC".to_string(),
            });
        }

        for exe_path in root_exes {
            let exe_str = exe_path.to_string_lossy().to_string();
            let norm = normalize_path_cmp(&exe_str);
            if existing_set.contains(&norm) || !seen_targets.insert(norm) {
                continue;
            }
            results.push(ParsedShortcutItem {
                source_path: exe_str.clone(),
                title: smart_exe_title(&exe_path),
                launch_target: exe_str,
                launch_args: String::new(),
                working_dir: Some(folder.to_string_lossy().to_string()),
                source_type: "custom".to_string(),
                shortcut_kind: "exe".to_string(),
                store_app_id: None,
                suggested_platform: "PC".to_string(),
            });
        }
    }

    results.sort_by_key(|a| a.title.to_lowercase());
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_url_shortcuts_and_skips_web_bookmarks() {
        let tmp = std::env::temp_dir().join(format!("arcus_url_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();

        let steam_url = tmp.join("Hades.url");
        std::fs::write(
            &steam_url,
            "[InternetShortcut]\r\nURL=steam://rungameid/1145360\r\n",
        )
        .unwrap();

        let epic_url = tmp.join("Alan Wake 2.url");
        std::fs::write(
            &epic_url,
            "[InternetShortcut]\nURL=com.epicgames.launcher://apps/fn%3A4fe75bbc5a674f4f9b356b5c90567da5%3AFortnite?action=launch&silent=true\n",
        )
        .unwrap();

        let uplay_url = tmp.join("Assassin's Creed.url");
        std::fs::write(
            &uplay_url,
            "[InternetShortcut]\nURL=uplay://launch/5092/0\n",
        )
        .unwrap();

        let gog_url = tmp.join("Cyberpunk 2077.url");
        std::fs::write(
            &gog_url,
            "[InternetShortcut]\nURL=goggalaxy://openGameView/1423049311\nWorkingDirectory=C:\\Games\\CP2077\n",
        )
        .unwrap();

        let http_url = tmp.join("Docs.url");
        std::fs::write(&http_url, "[InternetShortcut]\nURL=http://example.com\n").unwrap();

        let https_url = tmp.join("Wiki.url");
        std::fs::write(&https_url, "[InternetShortcut]\nURL=https://example.com/wiki\n").unwrap();

        let paths = vec![
            steam_url.to_string_lossy().to_string(),
            epic_url.to_string_lossy().to_string(),
            uplay_url.to_string_lossy().to_string(),
            gog_url.to_string_lossy().to_string(),
            http_url.to_string_lossy().to_string(),
            https_url.to_string_lossy().to_string(),
        ];

        let items = parse_shortcut_files(&paths);
        let _ = std::fs::remove_dir_all(&tmp);

        assert_eq!(items.len(), 4);
        assert_eq!(items[0].source_type, "steam");
        assert_eq!(items[0].store_app_id.as_deref(), Some("1145360"));
        assert_eq!(items[0].shortcut_kind, "url");

        assert_eq!(items[1].source_type, "epic");
        assert_eq!(items[1].store_app_id.as_deref(), Some("Fortnite"));

        assert_eq!(items[2].source_type, "ubisoft");
        assert_eq!(items[2].store_app_id.as_deref(), Some("5092"));

        assert_eq!(items[3].source_type, "gog");
        assert_eq!(items[3].store_app_id.as_deref(), Some("1423049311"));
        assert_eq!(items[3].working_dir.as_deref(), Some(r"C:\Games\CP2077"));
    }

    fn build_synthetic_lnk(target: &str, working_dir: &str, args: &str) -> Vec<u8> {
        let mut out = vec![0u8; 0x4C];
        out[0..4].copy_from_slice(&0x4Cu32.to_le_bytes());
        let clsid: [u8; 16] = [
            0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x46,
        ];
        out[4..20].copy_from_slice(&clsid);
        // HAS_LINK_INFO (0x02) | HAS_WORKING_DIR (0x10) | HAS_ARGUMENTS (0x20) | IS_UNICODE (0x80)
        let flags: u32 = 0x02 | 0x10 | 0x20 | 0x80;
        out[0x14..0x18].copy_from_slice(&flags.to_le_bytes());

        // LinkInfo structure (header size 0x1C, VolumeIDAndLocalBasePath = 0x01)
        let mut target_bytes = target.as_bytes().to_vec();
        target_bytes.push(0);
        let link_info_header_size = 0x1Cu32;
        let local_base_path_offset = link_info_header_size;
        let link_info_size = link_info_header_size + target_bytes.len() as u32;

        out.extend_from_slice(&link_info_size.to_le_bytes());
        out.extend_from_slice(&link_info_header_size.to_le_bytes());
        out.extend_from_slice(&1u32.to_le_bytes()); // VolumeIDAndLocalBasePath
        out.extend_from_slice(&0u32.to_le_bytes()); // VolumeIDOffset
        out.extend_from_slice(&local_base_path_offset.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes()); // CommonNetworkRelativeLinkOffset
        out.extend_from_slice(&0u32.to_le_bytes()); // CommonPathSuffixOffset
        out.extend_from_slice(&target_bytes);

        let push_unicode_string = |buf: &mut Vec<u8>, s: &str| {
            let units: Vec<u16> = s.encode_utf16().collect();
            buf.extend_from_slice(&(units.len() as u16).to_le_bytes());
            for u in units {
                buf.extend_from_slice(&u.to_le_bytes());
            }
        };

        push_unicode_string(&mut out, working_dir);
        push_unicode_string(&mut out, args);
        out
    }

    #[test]
    fn parses_ms_shllink_and_rejects_truncated_input() {
        let bytes = build_synthetic_lnk(
            r"C:\Games\Baldur's Gate 3\bin\bg3.exe",
            r"C:\Games\Baldur's Gate 3\bin",
            "--skip-launcher",
        );
        let parsed = parse_ms_shllink(&bytes).expect("should parse valid synthetic lnk");
        assert_eq!(
            parsed.target_path.as_deref(),
            Some(r"C:\Games\Baldur's Gate 3\bin\bg3.exe")
        );
        assert_eq!(
            parsed.working_dir.as_deref(),
            Some(r"C:\Games\Baldur's Gate 3\bin")
        );
        assert_eq!(parsed.arguments.as_deref(), Some("--skip-launcher"));

        // Truncated inputs must return None without panicking.
        assert_eq!(parse_ms_shllink(&[]), None);
        assert_eq!(parse_ms_shllink(&bytes[..20]), None);
        assert_eq!(parse_ms_shllink(&bytes[..0x50]), None);
    }

    #[test]
    fn smart_exe_title_handles_generic_and_unreal_shipping_layouts() {
        assert_eq!(
            smart_exe_title(Path::new("/Games/Hollow Knight/hollow_knight.exe")),
            "hollow knight"
        );
        assert_eq!(
            smart_exe_title(Path::new("/Games/Elden Ring/Game/game.exe")),
            "Game"
        );
        assert_eq!(
            smart_exe_title(Path::new(
                "/Games/Lies of P/Binaries/Win64/LOP-Win64-Shipping.exe"
            )),
            "Lies of P"
        );
        assert_eq!(
            smart_exe_title(Path::new("/Games/Celeste/launcher.exe")),
            "Celeste"
        );
    }

    #[test]
    fn scan_custom_games_folder_filters_junk_picks_best_exe_and_skips_existing() {
        let tmp = std::env::temp_dir().join(format!("arcus_custom_scan_{}", uuid::Uuid::new_v4()));

        // Game 1: Hades (has junk + launcher + real game exe)
        let g1 = tmp.join("Hades");
        std::fs::create_dir_all(g1.join("_CommonRedist")).unwrap();
        std::fs::write(g1.join("_CommonRedist").join("vc_redist.x64.exe"), vec![0u8; 4096]).unwrap();
        std::fs::write(g1.join("unins000.exe"), vec![0u8; 2048]).unwrap();
        std::fs::write(g1.join("HadesLauncher.exe"), vec![0u8; 100]).unwrap();
        let g1_real = g1.join("Hades.exe");
        std::fs::write(&g1_real, vec![0u8; 512]).unwrap();

        // Game 2: Unreal layout (Binaries/Win64/*-Win64-Shipping.exe)
        let g2 = tmp.join("Cool Game");
        std::fs::create_dir_all(g2.join("Binaries").join("Win64")).unwrap();
        std::fs::create_dir_all(g2.join("Engine")).unwrap();
        std::fs::write(g2.join("Engine").join("UE4PrereqSetup_x64.exe"), vec![0u8; 1024]).unwrap();
        std::fs::write(g2.join("CoolGame.exe"), vec![0u8; 64]).unwrap();
        let g2_shipping = g2
            .join("Binaries")
            .join("Win64")
            .join("CoolGame-Win64-Shipping.exe");
        std::fs::write(&g2_shipping, vec![0u8; 2048]).unwrap();

        // Game 3: Already in existing_paths (should be skipped, case-insensitive)
        let g3 = tmp.join("Already Added");
        std::fs::create_dir_all(&g3).unwrap();
        let g3_exe = g3.join("AlreadyAdded.exe");
        std::fs::write(&g3_exe, vec![0u8; 256]).unwrap();

        // Junk dir at library root
        std::fs::create_dir_all(tmp.join("DirectX")).unwrap();
        std::fs::write(tmp.join("DirectX").join("DXSETUP.exe"), vec![0u8; 256]).unwrap();

        let existing = vec![g3_exe.to_string_lossy().replace('/', "\\").to_uppercase()];
        let found = scan_custom_games_folder(&tmp, &existing).unwrap();
        let _ = std::fs::remove_dir_all(&tmp);

        assert_eq!(found.len(), 2);
        assert_eq!(found[0].title, "Cool Game");
        assert_eq!(found[0].launch_target, g2_shipping.to_string_lossy());
        assert_eq!(found[1].title, "Hades");
        assert_eq!(found[1].launch_target, g1_real.to_string_lossy());
    }

    #[test]
    fn parses_ms_shllink_with_empty_name_and_common_path_suffix() {
        let mut out = vec![0u8; 0x4C];
        out[0..4].copy_from_slice(&0x4Cu32.to_le_bytes());
        let clsid: [u8; 16] = [
            0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x46,
        ];
        out[4..20].copy_from_slice(&clsid);
        // HAS_LINK_INFO (0x02) | HAS_NAME (0x04) | HAS_WORKING_DIR (0x10) | HAS_ARGUMENTS (0x20) | IS_UNICODE (0x80)
        let flags: u32 = 0x02 | 0x04 | 0x10 | 0x20 | 0x80;
        out[0x14..0x18].copy_from_slice(&flags.to_le_bytes());

        let mut base = br"C:\Games\".to_vec();
        base.push(0);
        let mut suffix = br"CrashBandicoot\Crash.exe".to_vec();
        suffix.push(0);

        let header_size = 0x1Cu32;
        let base_off = header_size;
        let suffix_off = base_off + base.len() as u32;
        let link_info_size = suffix_off + suffix.len() as u32;

        out.extend_from_slice(&link_info_size.to_le_bytes());
        out.extend_from_slice(&header_size.to_le_bytes());
        out.extend_from_slice(&1u32.to_le_bytes()); // VolumeIDAndLocalBasePath
        out.extend_from_slice(&0u32.to_le_bytes()); // VolumeIDOffset
        out.extend_from_slice(&base_off.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes()); // CommonNetworkRelativeLinkOffset
        out.extend_from_slice(&suffix_off.to_le_bytes());
        out.extend_from_slice(&base);
        out.extend_from_slice(&suffix);

        let push_unicode_string = |buf: &mut Vec<u8>, s: &str| {
            let units: Vec<u16> = s.encode_utf16().collect();
            buf.extend_from_slice(&(units.len() as u16).to_le_bytes());
            for u in units {
                buf.extend_from_slice(&u.to_le_bytes());
            }
        };

        // Empty HAS_NAME must advance cleanly without aborting.
        push_unicode_string(&mut out, "");
        push_unicode_string(&mut out, r"C:\Games\CrashBandicoot");
        push_unicode_string(&mut out, "-fullscreen");

        let parsed = parse_ms_shllink(&out).expect("should parse lnk with empty HAS_NAME and suffix");
        assert_eq!(
            parsed.target_path.as_deref(),
            Some(r"C:\Games\CrashBandicoot\Crash.exe")
        );
        assert_eq!(
            parsed.working_dir.as_deref(),
            Some(r"C:\Games\CrashBandicoot")
        );
        assert_eq!(parsed.arguments.as_deref(), Some("-fullscreen"));
    }

    #[test]
    fn allows_crash_bandicoot_and_scans_root_exe_alongside_game_subdirs() {
        assert!(!is_junk_exe_name("CrashBandicoot4.exe"));
        assert!(!is_junk_exe_name("Crash.exe"));
        assert!(is_junk_exe_name("CrashReport.exe"));
        assert!(is_junk_exe_name("CrashHandler.exe"));
        assert!(is_junk_exe_name("crashpad_handler.exe"));
        assert!(is_junk_exe_name("crash_reporter.exe"));

        let tmp = std::env::temp_dir().join(format!("arcus_custom_mixed_{}", uuid::Uuid::new_v4()));
        let sub_game = tmp.join("Crash Bandicoot");
        std::fs::create_dir_all(&sub_game).unwrap();
        let sub_exe = sub_game.join("CrashBandicootNSaneTrilogy.exe");
        std::fs::write(&sub_exe, vec![0u8; 512]).unwrap();

        let root_exe = tmp.join("StandaloneGame.exe");
        std::fs::write(&root_exe, vec![0u8; 512]).unwrap();

        let found = scan_custom_games_folder(&tmp, &[]).unwrap();
        let _ = std::fs::remove_dir_all(&tmp);

        let titles: Vec<&str> = found.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(titles, vec!["Crash Bandicoot", "StandaloneGame"]);
        assert_eq!(found[0].launch_target, sub_exe.to_string_lossy());
        assert_eq!(found[1].launch_target, root_exe.to_string_lossy());
    }

    #[test]
    fn parses_additional_store_url_schemes_and_strips_fragments() {
        assert_eq!(
            parse_url_store_metadata("ea://launch?offerIds=Origin.OFR.123#frag"),
            Some(("ea".to_string(), Some("Origin.OFR.123".to_string())))
        );
        assert_eq!(
            parse_url_store_metadata("origin2://game/launch?offerIds=OFR.456,OFR.789#top"),
            Some(("ea".to_string(), Some("OFR.456".to_string())))
        );
        assert_eq!(
            parse_url_store_metadata("eadesktop://launch?offerId=OFR.999"),
            Some(("ea".to_string(), Some("OFR.999".to_string())))
        );
        assert_eq!(
            parse_url_store_metadata("upc://launch/5092/0#x"),
            Some(("ubisoft".to_string(), Some("5092".to_string())))
        );
        assert_eq!(
            parse_url_store_metadata("xbox://launch?pfn=Microsoft.Halo_8wekyb3d8bbwe#play"),
            Some((
                "xbox".to_string(),
                Some("Microsoft.Halo_8wekyb3d8bbwe".to_string())
            ))
        );
        assert_eq!(
            parse_url_store_metadata("ms-windows-store://pdp/?productid=9N94NCGM1Q2N#details"),
            Some(("xbox".to_string(), Some("9N94NCGM1Q2N".to_string())))
        );
        assert_eq!(
            parse_url_store_metadata("goggalaxy://openGameView/1423049311#tab"),
            Some(("gog".to_string(), Some("1423049311".to_string())))
        );
        assert_eq!(
            parse_url_store_metadata(
                "com.epicgames.launcher://apps/ns%3Acat%3AAppName#section"
            ),
            Some(("epic".to_string(), Some("AppName".to_string())))
        );
        assert_eq!(
            normalize_path_cmp(r"\\?\C:\Games\Hades\"),
            "c:/games/hades"
        );
        assert_eq!(decode_ansi_cp1252(&[b'C', b'a', b'f', 0xE9]), "Café");
        assert!(!is_junk_exe_name("ReportGame.exe"));
        assert!(is_junk_exe_name("Reporter.exe"));
        assert!(is_junk_exe_name("ReportCrash.exe"));
        assert!(!is_binaries_wrapper_dir("Release"));
    }

    #[test]
    fn emu03_single_game_with_binaries_and_content_or_root_exe_and_data() {
        let tmp = std::env::temp_dir().join(format!("arcus_emu03_ue_{}", uuid::Uuid::new_v4()));
        let bin_dir = tmp.join("MyUEGame").join("Binaries").join("Win64");
        let content_dir = tmp.join("MyUEGame").join("Content").join("Paks");
        std::fs::create_dir_all(&bin_dir).unwrap();
        std::fs::create_dir_all(&content_dir).unwrap();
        let shipping = bin_dir.join("MyUEGame-Win64-Shipping.exe");
        std::fs::write(&shipping, vec![0u8; 1024]).unwrap();

        let found = scan_custom_games_folder(&tmp.join("MyUEGame"), &[]).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].title, "MyUEGame");
        assert_eq!(found[0].launch_target, shipping.to_string_lossy());
        let _ = std::fs::remove_dir_all(&tmp);

        let tmp2 = std::env::temp_dir().join(format!("arcus_emu03_data_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(tmp2.join("Data")).unwrap();
        let game_exe = tmp2.join("IndieGame.exe");
        std::fs::write(&game_exe, vec![0u8; 1024]).unwrap();
        let found2 = scan_custom_games_folder(&tmp2, &[]).unwrap();
        let _ = std::fs::remove_dir_all(&tmp2);
        assert_eq!(found2.len(), 1);
        assert_eq!(found2[0].launch_target, game_exe.to_string_lossy());
    }

    #[test]
    fn emu28_emu29_utf16_url_steam_run_launch_and_lnk_separator() {
        let tmp = std::env::temp_dir().join(format!("arcus_emu28_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();

        let text = "[InternetShortcut]\r\nURL=steam://run/620\r\n";
        let mut utf16le = vec![0xFF, 0xFE];
        for u in text.encode_utf16() {
            utf16le.extend_from_slice(&u.to_le_bytes());
        }
        let u16le_path = tmp.join("Portal2.url");
        std::fs::write(&u16le_path, utf16le).unwrap();

        let text_be = "[InternetShortcut]\r\nURL=steam://launch/440\r\n";
        let mut utf16be = vec![0xFE, 0xFF];
        for u in text_be.encode_utf16() {
            utf16be.extend_from_slice(&u.to_be_bytes());
        }
        let u16be_path = tmp.join("TF2.url");
        std::fs::write(&u16be_path, utf16be).unwrap();

        let cp1252_path = tmp.join("Cafe.url");
        std::fs::write(
            &cp1252_path,
            b"[InternetShortcut]\r\nURL=battlenet://launch/Hero\r\nWorkingDirectory=C:\\Caf\xE9\r\n",
        )
        .unwrap();

        let items = parse_shortcut_files(&[
            u16le_path.to_string_lossy().to_string(),
            u16be_path.to_string_lossy().to_string(),
            cp1252_path.to_string_lossy().to_string(),
        ]);
        let _ = std::fs::remove_dir_all(&tmp);

        assert_eq!(items.len(), 3);
        assert_eq!(items[0].source_type, "steam");
        assert_eq!(items[0].store_app_id.as_deref(), Some("620"));
        assert_eq!(items[1].source_type, "steam");
        assert_eq!(items[1].store_app_id.as_deref(), Some("440"));
        assert_eq!(items[2].source_type, "custom");
        assert_eq!(items[2].launch_target, "battlenet://launch/Hero");
        assert_eq!(items[2].working_dir.as_deref(), Some(r"C:\Café"));

        // EMU-29: missing boundary slash between LocalBasePath and CommonPathSuffix.
        let mut lnk = vec![0u8; 0x4C];
        lnk[0..4].copy_from_slice(&0x4Cu32.to_le_bytes());
        lnk[4..20].copy_from_slice(&[
            0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x46,
        ]);
        lnk[0x14..0x18].copy_from_slice(&0x02u32.to_le_bytes()); // HAS_LINK_INFO
        let base = b"C:\\Games\0";
        let suf = b"Sub\\game.exe\0";
        let hdr = 0x1Cu32;
        let base_off = hdr;
        let suf_off = base_off + base.len() as u32;
        let total = suf_off + suf.len() as u32;
        lnk.extend_from_slice(&total.to_le_bytes());
        lnk.extend_from_slice(&hdr.to_le_bytes());
        lnk.extend_from_slice(&1u32.to_le_bytes());
        lnk.extend_from_slice(&0u32.to_le_bytes());
        lnk.extend_from_slice(&base_off.to_le_bytes());
        lnk.extend_from_slice(&0u32.to_le_bytes());
        lnk.extend_from_slice(&suf_off.to_le_bytes());
        lnk.extend_from_slice(base);
        lnk.extend_from_slice(suf);
        let parsed = parse_ms_shllink(&lnk).unwrap();
        assert_eq!(parsed.target_path.as_deref(), Some(r"C:\Games\Sub\game.exe"));
    }

    #[test]
    fn store21_ubisoft_launch_preserves_id_case() {
        assert_eq!(
            parse_url_store_metadata("uplay://launch/AbC-123_xY/0"),
            Some(("ubisoft".to_string(), Some("AbC-123_xY".to_string())))
        );
        assert_eq!(
            parse_url_store_metadata("UPC://LAUNCH/FooBar_99/0"),
            Some(("ubisoft".to_string(), Some("FooBar_99".to_string())))
        );
    }

    #[test]
    fn emu07_parse_ms_shllink_rejects_out_of_bounds_unicode_offsets() {
        let mut lnk = vec![0u8; 0x4C];
        lnk[0..4].copy_from_slice(&0x4Cu32.to_le_bytes());
        lnk[4..20].copy_from_slice(&[
            0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x46,
        ]);
        lnk[0x14..0x18].copy_from_slice(&0x02u32.to_le_bytes()); // HAS_LINK_INFO
        // Malformed header claims info_header_size=0x24 while info_size is smaller than 0x24.
        // Trailing bytes after info_end hold fake UTF-16 offset values that must NOT be read.
        let base = b"C:\\a\0";
        let info_header_size = 0x24u32;
        let base_off = 0x1Cu32;
        let info_size = base_off + base.len() as u32; // 0x21 < 0x24
        lnk.extend_from_slice(&info_size.to_le_bytes()); // 0x00
        lnk.extend_from_slice(&info_header_size.to_le_bytes()); // 0x04
        lnk.extend_from_slice(&1u32.to_le_bytes()); // 0x08 flags
        lnk.extend_from_slice(&0u32.to_le_bytes()); // 0x0C volume_id_offset
        lnk.extend_from_slice(&base_off.to_le_bytes()); // 0x10 local_base_path_offset
        lnk.extend_from_slice(&0u32.to_le_bytes()); // 0x14 common_net_rel_offset
        lnk.extend_from_slice(&0u32.to_le_bytes()); // 0x18 common_path_suffix_offset
        lnk.extend_from_slice(base); // 0x1C..0x21
        // Append extra bytes past info_end that would look like uni_off/suf_uni_off if read.
        lnk.extend_from_slice(&0x24u32.to_le_bytes());
        lnk.extend_from_slice(&0x24u32.to_le_bytes());
        for ch in "BAD".encode_utf16().chain(std::iter::once(0)) {
            lnk.extend_from_slice(&ch.to_le_bytes());
        }
        let parsed = parse_ms_shllink(&lnk).unwrap();
        assert_eq!(parsed.target_path.as_deref(), Some(r"C:\a"));
    }
}
