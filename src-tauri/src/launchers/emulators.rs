//! Emulator auto-detection, ROM folder scanning (with `.bin`/`.cue` exclusion
//! and multi-disc grouping), ROM launching, and GitHub Releases update checks.

use crate::launchers::split_args;
use crate::models::{DetectedEmulator, DiscoveredGame, Emulator, EmulatorUpdateInfo, GameSource};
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

/// Scans all configured platform ROM folders for an emulator profile.
pub fn scan_emulator_roms(emulator: &Emulator) -> Result<Vec<DiscoveredGame>, String> {
    let allowed_exts: HashSet<String> = serde_json::from_str::<Vec<String>>(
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

    let mut all_games = Vec::new();

    for platform in platforms {
        let folders: Vec<String> =
            serde_json::from_str(&platform.rom_folders_json).unwrap_or_default();
        let excludes: Vec<String> =
            serde_json::from_str(&platform.exclude_patterns_json).unwrap_or_default();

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

                if !allowed_exts.is_empty() && !allowed_exts.contains(&ext) {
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

        let platform_games = filter_and_group_roms(
            &raw_files,
            &emulator.id,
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
    // 1. Track cue/gdi/ccd stems per directory so matching .bin files are hidden.
    let mut sheet_stems: HashSet<(PathBuf, String)> = HashSet::new();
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
            sheet_stems.insert((parent, stem));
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

    // 2. Filter out .bin files with a matching .cue/.gdi/.ccd and files owned by an .m3u.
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

        if ext == ".bin" && sheet_stems.contains(&(parent.clone(), stem)) {
            continue;
        }
        if group_multi_disc && ext != ".m3u" && m3u_referenced.contains(&normalize_path_key(path)) {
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

    // 4. Emit discovered games, optionally collapsing `(Disc N)` sets.
    let mut grouped: HashMap<String, PathBuf> = HashMap::new();
    let mut order: Vec<String> = Vec::new();

    for path in candidates {
        let raw_stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let clean_title = clean_rom_title(raw_stem);
        let group_key = if group_multi_disc && has_disc_marker(raw_stem) {
            let parent_key = path
                .parent()
                .map(|p| p.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            format!("{parent_key}::{}", clean_title.to_ascii_lowercase())
        } else {
            normalize_path_key(&path).to_string_lossy().to_string()
        };

        if !grouped.contains_key(&group_key) {
            grouped.insert(group_key.clone(), path);
            order.push(group_key);
        }
    }

    let mut out = Vec::new();
    for key in order {
        let path = &grouped[&key];
        let raw_stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let title = clean_rom_title(raw_stem);
        let rom_path_str = path.to_string_lossy().to_string();
        let install_size_bytes = std::fs::metadata(path).ok().map(|m| m.len() as i64);

        out.push(DiscoveredGame {
            title,
            launcher_type: "emulator".to_string(),
            external_app_id: Some(rom_path_str.clone()),
            edition_label: None,
            platform_label: platform_name.to_string(),
            emulator_id: Some(emulator_id.to_string()),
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
        });
    }

    let _ = m3u_files;
    out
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

/// Expands Arcus placeholders (`{rom_path}`, `{rom_dir}`, `{rom_name}`) and
/// Playnite placeholders (`{ImagePath}`, `{ImageName}`, `{ImageNameNoExt}`,
/// `{EmulatorDir}`) in an emulator launch argument template.
pub fn expand_rom_args(template: &str, rom_path: &str) -> String {
    expand_rom_args_with_dir(template, rom_path, None)
}

/// Expands Arcus and Playnite placeholders in an emulator launch argument
/// template, resolving `{EmulatorDir}` from `emulator_dir` when provided.
pub fn expand_rom_args_with_dir(
    template: &str,
    rom_path: &str,
    emulator_dir: Option<&str>,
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

    let has_placeholder = trimmed.contains("{rom_path}")
        || trimmed.contains("{rom_dir}")
        || trimmed.contains("{rom_name}")
        || trimmed.contains("{ImagePath}")
        || trimmed.contains("{ImageName}")
        || trimmed.contains("{ImageNameNoExt}")
        || trimmed.contains("{EmulatorDir}");

    let mut expanded = trimmed
        .replace("{rom_path}", rom_path)
        .replace("{rom_dir}", &rom_dir)
        .replace("{rom_name}", &rom_name)
        .replace("{ImagePath}", rom_path)
        .replace("{ImageName}", &image_name)
        .replace("{ImageNameNoExt}", &rom_name)
        .replace("{EmulatorDir}", emu_dir);

    if !has_placeholder {
        expanded.push_str(&format!(" \"{rom_path}\""));
    }
    expanded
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

    let template = source
        .launch_args
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(emu.launch_args_template.as_str());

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
        assert_eq!(games.len(), 2);
        assert_eq!(games[0].title, "Final Fantasy VII");
        assert_eq!(games[0].platform_label, "PlayStation");
        assert_eq!(games[0].controller_support.as_deref(), Some("controller"));
        assert!(games[0].rom_path.as_deref().unwrap().ends_with("(Disc 1).cue"));
        assert_eq!(games[1].title, "Spyro the Dragon");
        assert!(games[1].rom_path.as_deref().unwrap().ends_with("Spyro the Dragon (USA).cue"));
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
        assert_eq!(games.len(), 3);
        let paths: Vec<&str> = games
            .iter()
            .filter_map(|g| g.rom_path.as_deref())
            .collect();
        assert!(paths.iter().any(|p| p.ends_with("Silent Hill 2 (USA).iso")));
        assert!(paths.iter().any(|p| p.ends_with("Silent Hill 2 (Europe).iso")));
        assert!(paths
            .iter()
            .any(|p| p.ends_with("Final Fantasy VII (USA) (Disc 1).cue")));
    }
}
