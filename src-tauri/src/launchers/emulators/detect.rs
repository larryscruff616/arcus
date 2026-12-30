use super::roms::{normalize_dedup_path_key, simple_glob_match};
use crate::models::DetectedEmulator;
use regex::Regex;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
#[cfg(target_os = "windows")]
use std::process::Command;
use std::sync::OnceLock;
use walkdir::WalkDir;

#[derive(Debug, Deserialize)]
struct EmulatorDefinitionsFile {
    emulators: Vec<EmulatorDefinition>,
}

#[derive(Debug, Deserialize)]
pub(super) struct EmulatorDefinition {
    pub(super) id: String,
    name: String,
    #[serde(default)]
    #[allow(dead_code)]
    website: Option<String>,
    #[serde(default)]
    pub(super) exe_patterns: Vec<String>,
    #[serde(default)]
    #[allow(dead_code)]
    product_name_hints: Vec<String>,
    #[serde(default)]
    pub(super) default_args: String,
    #[serde(default)]
    platforms: Vec<String>,
    #[serde(default)]
    pub(super) file_extensions: Vec<String>,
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

pub(super) fn parse_emulator_definitions(definitions_json: &str) -> Result<Vec<EmulatorDefinition>, String> {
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

fn get_cached_regex(regex_pat: &str) -> Option<Regex> {
    static REGEX_CACHE: OnceLock<std::sync::Mutex<HashMap<String, Option<Regex>>>> =
        OnceLock::new();
    let cache = REGEX_CACHE.get_or_init(|| std::sync::Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(cached) = guard.get(regex_pat) {
            return cached.clone();
        }
    }
    let compiled = Regex::new(regex_pat).ok();
    if let Ok(mut guard) = cache.lock() {
        guard.insert(regex_pat.to_string(), compiled.clone());
    }
    compiled
}

pub(super) fn pattern_matches_exe(pattern: &str, file_name: &str) -> bool {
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

    get_cached_regex(&regex_pat)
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

    let dirs_to_scan: Vec<(PathBuf, usize)> = if !user_dirs.is_empty() {
        user_dirs
            .into_iter()
            .filter(|p| p.exists())
            .map(|p| (p, 5))
            .collect()
    } else {
        standard_emulator_dirs()
            .into_iter()
            .filter(|(p, _)| p.exists())
            .collect()
    };

    let mut detected = Vec::new();
    let mut seen_paths = HashSet::new();

    for (dir, max_depth) in dirs_to_scan {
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

            let canonical = normalize_dedup_path_key(path);
            if seen_paths.contains(&canonical) {
                continue;
            }

            let matched_defs: Vec<&EmulatorDefinition> = defs
                .iter()
                .filter(|def| {
                    def.exe_patterns
                        .iter()
                        .any(|pat| pattern_matches_exe(pat, file_name))
                })
                .collect();

            if !matched_defs.is_empty() {
                seen_paths.insert(canonical);
                let pe_info = read_pe_version_info(path);
                let def =
                    disambiguate_emulator_def(&matched_defs, pe_info.product_name.as_deref());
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

pub(super) fn disambiguate_emulator_def<'a>(
    matches: &[&'a EmulatorDefinition],
    product_name: Option<&str>,
) -> &'a EmulatorDefinition {
    if matches.len() == 1 {
        return matches[0];
    }
    if let Some(pn) = product_name.map(str::trim).filter(|s| !s.is_empty()) {
        let pn_lower = pn.to_ascii_lowercase();
        // Exact case-insensitive hint match wins immediately.
        if let Some(exact) = matches.iter().find(|def| {
            def.product_name_hints
                .iter()
                .any(|h| h.trim().eq_ignore_ascii_case(pn))
        }) {
            return exact;
        }
        // Otherwise pick the longest matching substring hint (e.g. "DOSBox Staging" over "DOSBox").
        let best_sub = matches
            .iter()
            .filter_map(|def| {
                let longest = def
                    .product_name_hints
                    .iter()
                    .map(|h| h.trim().to_ascii_lowercase())
                    .filter(|h| !h.is_empty() && pn_lower.contains(h))
                    .map(|h| h.len())
                    .max()?;
                Some((longest, *def))
            })
            .max_by_key(|(len, _)| *len);
        if let Some((_, def)) = best_sub {
            return def;
        }
    }
    matches[0]
}

#[cfg(any(target_os = "windows", test))]
pub(super) fn parse_steam_library_paths(vdf_text: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for line in vdf_text.lines() {
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();
        if !lower.starts_with("\"path\"") {
            continue;
        }
        let rest = trimmed["\"path\"".len()..].trim_start();
        if let Some(after_q) = rest.strip_prefix('"') {
            if let Some(end_q) = after_q.find('"') {
                let raw_path = after_q[..end_q].replace(r"\\", r"\");
                if !raw_path.trim().is_empty() {
                    paths.push(PathBuf::from(raw_path));
                }
            }
        }
    }
    paths
}

#[cfg(target_os = "windows")]
fn standard_emulator_dirs() -> Vec<(PathBuf, usize)> {
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    const DRIVE_FIXED: u32 = 3;

    let mut dirs: Vec<(PathBuf, usize)> = vec![
        (PathBuf::from(r"C:\Emulators"), 3),
        (PathBuf::from(r"C:\Program Files"), 3),
        (PathBuf::from(r"C:\Program Files (x86)"), 3),
    ];

    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let local_path = PathBuf::from(&local);
        dirs.push((local_path.join("Programs"), 3));
        dirs.push((local_path.join("Microsoft").join("WinGet").join("Packages"), 4));
        dirs.push((local_path, 3));
    }
    if let Ok(roaming) = std::env::var("APPDATA") {
        dirs.push((PathBuf::from(roaming), 3));
    }
    if let Ok(profile) = std::env::var("USERPROFILE") {
        dirs.push((PathBuf::from(profile).join("scoop").join("apps"), 4));
    }

    // Non-C: fixed drives with an `Emulators` directory.
    for drive in 'D'..='Z' {
        let root_wide: Vec<u16> = format!("{drive}:\\\0").encode_utf16().collect();
        let dtype = unsafe { GetDriveTypeW(root_wide.as_ptr()) };
        if dtype == DRIVE_FIXED {
            let emu_dir = PathBuf::from(format!(r"{drive}:\Emulators"));
            if emu_dir.exists() {
                dirs.push((emu_dir, 3));
            }
        }
    }

    // Steam library folders (depth 4 covers `steamapps/common/RetroArch/retroarch.exe`).
    let steam_roots = [
        PathBuf::from(r"C:\Program Files (x86)\Steam"),
        PathBuf::from(r"C:\Program Files\Steam"),
    ];
    let mut seen_steam = HashSet::new();
    for steam_root in &steam_roots {
        let key = normalize_dedup_path_key(steam_root);
        if seen_steam.insert(key) && steam_root.exists() {
            dirs.push((steam_root.clone(), 4));
        }
        let vdf = steam_root.join("steamapps").join("libraryfolders.vdf");
        if let Ok(text) = std::fs::read_to_string(&vdf) {
            for lib in parse_steam_library_paths(&text) {
                let lib_key = normalize_dedup_path_key(&lib);
                if seen_steam.insert(lib_key) && lib.exists() {
                    dirs.push((lib, 4));
                }
            }
        }
    }

    dirs
}

#[cfg(not(target_os = "windows"))]
fn standard_emulator_dirs() -> Vec<(PathBuf, usize)> {
    Vec::new()
}

#[cfg(target_os = "windows")]
fn read_pe_version_info(exe_path: &Path) -> PeVersionInfo {
    let script = "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; \
         $vi = (Get-Item -LiteralPath $env:ARCUS_EXE_PATH).VersionInfo; \
         [PSCustomObject]@{ \
           FileVersion = $vi.FileVersion; \
           ProductName = $vi.ProductName; \
           OriginalFilename = $vi.OriginalFilename \
         } | ConvertTo-Json -Compress";
    let mut cmd = Command::new("powershell");
    cmd.env("ARCUS_EXE_PATH", exe_path);
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script]);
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
