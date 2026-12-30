use crate::models::DiscoveredGame;
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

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

fn decode_windows_1252(bytes: &[u8]) -> String {
    const CP1252_80_9F: [char; 32] = [
        '\u{20AC}', '\u{FFFD}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}',
        '\u{2021}', '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{FFFD}',
        '\u{017D}', '\u{FFFD}', '\u{FFFD}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}',
        '\u{2022}', '\u{2013}', '\u{2014}', '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}',
        '\u{0153}', '\u{FFFD}', '\u{017E}', '\u{0178}',
    ];
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        if (0x80..=0x9F).contains(&b) {
            out.push(CP1252_80_9F[(b - 0x80) as usize]);
        } else {
            out.push(b as char);
        }
    }
    out
}

fn read_sheet_text(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let body = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
    match std::str::from_utf8(body) {
        Ok(s) => Some(s.to_string()),
        Err(_) => Some(decode_windows_1252(body)),
    }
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
            sheet_stems.insert((normalize_path_key(&parent), stem));
            if ext == ".cue" {
                if let Some(content) = read_sheet_text(path) {
                    for line in content.lines() {
                        let trimmed = line.trim().trim_start_matches('\u{FEFF}');
                        let bytes = trimmed.as_bytes();
                        if bytes.len() < 5 || !bytes[..4].eq_ignore_ascii_case(b"FILE") {
                            continue;
                        }
                        if !bytes[4].is_ascii_whitespace() {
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
                if let Some(content) = read_sheet_text(path) {
                    let mut skipped_count_line = false;
                    for line in content.lines() {
                        let trimmed = line.trim().trim_start_matches('\u{FEFF}');
                        if trimmed.is_empty() {
                            continue;
                        }
                        if !skipped_count_line {
                            skipped_count_line = true;
                            if trimmed.parse::<usize>().is_ok() {
                                continue;
                            }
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
            if let Some(content) = read_sheet_text(path) {
                for line in content.lines() {
                    let trimmed = line.trim().trim_start_matches('\u{FEFF}');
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

        if matches!(ext.as_str(), ".bin" | ".img")
            && sheet_stems.contains(&(normalize_path_key(&parent), stem))
        {
            continue;
        }
        if !matches!(ext.as_str(), ".cue" | ".gdi" | ".ccd" | ".m3u")
            && sheet_referenced.contains(&path_key)
        {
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
    let mut order: Vec<String> = Vec::new();
    let platform_key = platform_name.trim().to_ascii_lowercase();

    for path in candidates {
        let norm_full = normalize_dedup_path_key(&path);
        let (parent_key, norm_file_name) = norm_full
            .rsplit_once('/')
            .unwrap_or(("", norm_full.as_str()));
        let raw_stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.contains('\\') && !s.contains('/'))
            .unwrap_or_else(|| {
                norm_file_name
                    .rsplit_once('.')
                    .map(|(stem, _)| stem)
                    .unwrap_or(norm_file_name)
            });
        let is_disc = group_multi_disc && has_disc_marker(raw_stem);
        let group_key = if is_disc {
            // Keep non-disc metadata tags (e.g. "(USA)" vs "(Japan)") so distinct regions never collide.
            let disc_group_stem = strip_disc_markers_only(raw_stem);
            format!("{emulator_id}::{platform_key}::{parent_key}::{disc_group_stem}")
        } else {
            norm_full
        };

        if !grouped.contains_key(&group_key) {
            order.push(group_key.clone());
        }
        grouped.entry(group_key).or_default().push(path);
    }

    let mut out = Vec::new();
    for key in order {
        let mut paths = grouped.remove(&key).unwrap_or_default();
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
                multi_disc_group_key: if is_multi_in_batch {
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

fn strip_disc_markers_only(stem: &str) -> String {
    static MULTI_SPACE_RE: OnceLock<Regex> = OnceLock::new();
    let multi_space_re = MULTI_SPACE_RE.get_or_init(|| Regex::new(r"\s{2,}").unwrap());
    let mut s = stem.replace('_', " ");
    s = disc_paren_re().replace_all(&s, " ").to_string();
    s = disc_delimited_re().replace_all(&s, " ").to_string();
    s = multi_space_re.replace_all(&s, " ").to_string();
    s.trim()
        .trim_end_matches(|c: char| c == '-' || c == ':' || c == ',')
        .trim()
        .to_ascii_lowercase()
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
            r"(?:",
            r"(?:usa|europe|japan|world|pal|ntsc(?:-[ju])?)(?:\s*,\s*(?:usa|europe|japan|world|pal|ntsc(?:-[ju])?))*",
            r"|(?:en|fr|de|es|it|pt|nl|sv|ja|zh|ko|ru|pl|da|fi|no)(?:\s*,\s*(?:en|fr|de|es|it|pt|nl|sv|ja|zh|ko|ru|pl|da|fi|no))*",
            r"|rev(?:\s+[\da-z.]+|\d+(?:\.\d+)*|[a-d]\b)",
            r"|v\d+(?:\.\d+)*",
            r"|beta(?:\s*\d+)?|proto(?:\s*\d+)?|demo(?:\s*\d+)?|sample(?:\s*\d+)?|unl",
            r"|alt(?:\s*\d+)?|track\s*\d+",
            r"|greatest\s*hits|platinum|player's\s*choice",
            r")\s*\)"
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

/// Expands Arcus placeholders (`{rom_path}`, `{rom_dir}`, `{rom_name}`, `{rom_name_ext}`, `{title_id}`) and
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

pub(super) fn trim_trailing_slashes_non_root(dir: &str) -> String {
    let trimmed = dir.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let bytes = trimmed.as_bytes();
    // Preserve POSIX root "/" and Windows drive root "C:\" / "C:/".
    if trimmed == "/"
        || (bytes.len() == 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes[2] == b'\\' || bytes[2] == b'/'))
    {
        return trimmed.to_string();
    }
    let stripped = trimmed.trim_end_matches(|c| c == '/' || c == '\\');
    if stripped.is_empty() {
        return "/".to_string();
    }
    // If trimming reduced "C:\" to "C:", restore the trailing separator.
    let sb = stripped.as_bytes();
    if sb.len() == 2 && sb[0].is_ascii_alphabetic() && sb[1] == b':' {
        return trimmed[..3].to_string();
    }
    stripped.to_string()
}

/// Appends `value` to `out`. When `quote_aware` is true and `after` starts with
/// a double quote (`"`), doubles any trailing backslashes in `value` so Windows
/// `CommandLineToArgvW` doesn't treat `\"` as an escaped quote.
fn push_placeholder_value(out: &mut String, value: &str, after: &str, quote_aware: bool) {
    out.push_str(value);
    if quote_aware && after.starts_with('"') {
        let trailing_bs = value.bytes().rev().take_while(|&b| b == b'\\').count();
        for _ in 0..trailing_bs {
            out.push('\\');
        }
    }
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
    let raw_rom_dir = path
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    let rom_dir = trim_trailing_slashes_non_root(&raw_rom_dir);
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
    let emu_dir = trim_trailing_slashes_non_root(emulator_dir.unwrap_or(""));
    let resolved_title_id = title_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&rom_name);

    // Note: `{EmulatorDir}` alone does not supply a ROM path, so we still append `"{rom_path}"`.
    let placeholders: [(&str, &str, bool, bool); 9] = [
        ("{rom_path}", rom_path, true, true),
        ("{rom_dir}", &rom_dir, true, true),
        ("{rom_name}", &rom_name, false, true),
        ("{rom_name_ext}", &image_name, false, true),
        ("{title_id}", resolved_title_id, false, true),
        ("{ImagePath}", rom_path, true, true),
        ("{ImageName}", &image_name, false, true),
        ("{ImageNameNoExt}", &rom_name, false, true),
        ("{EmulatorDir}", &emu_dir, true, false),
    ];

    let mut expanded = String::with_capacity(trimmed.len() + rom_path.len());
    let mut has_placeholder = false;
    let mut rest = trimmed;
    while let Some(brace_pos) = rest.find('{') {
        expanded.push_str(&rest[..brace_pos]);
        let at_brace = &rest[brace_pos..];
        if let Some((token, value, quote_aware, counts_as_rom)) = placeholders
            .iter()
            .find(|(token, _, _, _)| at_brace.starts_with(token))
        {
            let after = &at_brace[token.len()..];
            push_placeholder_value(&mut expanded, value, after, *quote_aware);
            if *counts_as_rom {
                has_placeholder = true;
            }
            rest = after;
        } else {
            expanded.push('{');
            rest = &at_brace[1..];
        }
    }
    expanded.push_str(rest);

    if !has_placeholder {
        expanded.push_str(&format!(" \"{rom_path}\""));
    }
    expanded
}

pub(super) fn normalize_ext(ext: &str) -> String {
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
pub(super) fn unambiguous_platform_for_ext(ext: &str) -> Option<&'static str> {
    match ext {
        ".gb" | ".sgb" => Some("Nintendo Game Boy"),
        ".gbc" | ".cgb" => Some("Nintendo Game Boy Color"),
        ".gba" | ".agb" => Some("Nintendo Game Boy Advance"),
        ".sfc" | ".smc" | ".bs" | ".fig" => Some("Nintendo SNES"),
        ".nes" | ".unf" | ".unif" => Some("Nintendo Entertainment System"),
        ".fds" => Some("Nintendo Family Computer Disk System"),
        ".n64" | ".z64" | ".v64" => Some("Nintendo 64"),
        ".nds" | ".dsi" | ".ids" => Some("Nintendo DS"),
        ".3ds" | ".cci" | ".cxi" | ".cia" => Some("Nintendo 3DS"),
        ".vb" | ".vboy" => Some("Nintendo Virtual Boy"),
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
        ".gcm" => Some("Nintendo GameCube"),
        ".wbfs" => Some("Nintendo Wii"),
        ".a26" => Some("Atari 2600"),
        ".a52" => Some("Atari 5200"),
        ".a78" => Some("Atari 7800"),
        ".lnx" => Some("Atari Lynx"),
        ".j64" | ".jag" => Some("Atari Jaguar"),
        ".col" | ".cv" => Some("Coleco ColecoVision"),
        ".int" => Some("Mattel Intellivision"),
        ".tzx" | ".z80" | ".rzx" => Some("Sinclair ZX Spectrum"),
        ".adf" | ".dms" | ".ipf" | ".hdf" | ".lha" => Some("Commodore Amiga"),
        ".d64" | ".d71" | ".d81" | ".t64" | ".prg" => Some("Commodore 64"),
        ".mx1" => Some("Microsoft MSX"),
        ".mx2" => Some("Microsoft MSX2"),
        ".scummvm" | ".dosz" => Some("PC (DOS)"),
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
    const ZIP64_LOCATOR_SIG: [u8; 4] = [0x50, 0x4B, 0x06, 0x07];
    const ZIP64_EOCD_SIG: [u8; 4] = [0x50, 0x4B, 0x06, 0x06];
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

    // 1. Try End of Central Directory (and ZIP64 EOCD Locator if present) + Central Directory File Headers.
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
                let mut cd_size = u32::from_le_bytes([
                    tail[pos + 12],
                    tail[pos + 13],
                    tail[pos + 14],
                    tail[pos + 15],
                ]) as u64;
                let mut cd_offset = u32::from_le_bytes([
                    tail[pos + 16],
                    tail[pos + 17],
                    tail[pos + 18],
                    tail[pos + 19],
                ]) as u64;

                // Check for ZIP64 End of Central Directory Locator (20 bytes immediately before EOCD).
                if pos >= 20 && tail[pos - 20..pos - 16] == ZIP64_LOCATOR_SIG {
                    let loc = pos - 20;
                    let zip64_eocd_offset = u64::from_le_bytes([
                        tail[loc + 8],
                        tail[loc + 9],
                        tail[loc + 10],
                        tail[loc + 11],
                        tail[loc + 12],
                        tail[loc + 13],
                        tail[loc + 14],
                        tail[loc + 15],
                    ]);
                    if zip64_eocd_offset.checked_add(56).is_some_and(|end| end <= file_len)
                        && file.seek(SeekFrom::Start(zip64_eocd_offset)).is_ok()
                    {
                        let mut z64 = [0u8; 56];
                        if file.read_exact(&mut z64).is_ok() && z64[0..4] == ZIP64_EOCD_SIG {
                            cd_size = u64::from_le_bytes([
                                z64[40], z64[41], z64[42], z64[43], z64[44], z64[45], z64[46],
                                z64[47],
                            ]);
                            cd_offset = u64::from_le_bytes([
                                z64[48], z64[49], z64[50], z64[51], z64[52], z64[53], z64[54],
                                z64[55],
                            ]);
                        }
                    }
                }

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
                let flags = u16::from_le_bytes([buf[cur + 6], buf[cur + 7]]);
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
                let Some(data_start) = name_end.checked_add(extra_len) else {
                    break;
                };
                if (flags & 0x0008) != 0 && comp_size == 0 {
                    // Data descriptor mode: scan forward for the next Local File Header signature.
                    match buf
                        .get(data_start..)
                        .and_then(|rest| rest.windows(4).position(|w| w == LFH_SIG))
                    {
                        Some(rel) => cur = data_start + rel,
                        None => break,
                    }
                } else {
                    let Some(next) = data_start.checked_add(comp_size) else {
                        break;
                    };
                    cur = next;
                }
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

pub(super) fn normalize_path_key(path: &Path) -> PathBuf {
    PathBuf::from(normalize_dedup_path_key(path))
}

pub(super) fn normalize_dedup_path_key(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let stripped = raw
        .strip_prefix(r"\\?\")
        .or_else(|| raw.strip_prefix("//?/"))
        .unwrap_or(&raw);
    let unified = stripped.replace('\\', "/");
    let (is_unc, body) = if stripped.len() != raw.len()
        && unified.len() >= 4
        && unified[..4].eq_ignore_ascii_case("unc/")
    {
        (true, &unified[4..])
    } else if unified.starts_with("//") && !unified.starts_with("///") {
        (true, &unified[2..])
    } else {
        (false, unified.as_str())
    };
    let mut parts: Vec<&str> = Vec::new();
    for seg in body.split('/') {
        match seg {
            "" | "." => continue,
            ".." => {
                // Preserve UNC server/share or drive letter prefix like "c:" at root
                let min_len = if is_unc {
                    2
                } else if parts.first().is_some_and(|p| p.ends_with(':')) {
                    1
                } else {
                    0
                };
                if parts.len() > min_len {
                    parts.pop();
                }
            }
            other => parts.push(other),
        }
    }
    let joined = parts.join("/");
    let prefix = if is_unc {
        "//"
    } else if unified.starts_with('/') {
        "/"
    } else {
        ""
    };
    format!("{prefix}{joined}").to_ascii_lowercase()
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
