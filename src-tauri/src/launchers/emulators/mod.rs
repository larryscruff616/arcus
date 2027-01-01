//! Emulator auto-detection, ROM folder scanning (with `.bin`/`.cue` exclusion
//! and multi-disc grouping), and ROM launching.

mod detect;
mod retroarch;
mod roms;
mod sfo;

pub use detect::detect_emulators;
pub use retroarch::{list_retroarch_cores, resolve_emulator_launch_template};
pub use roms::{
    clean_rom_title, expand_rom_args, expand_rom_args_with_context, expand_rom_args_with_dir,
    extract_disc_label, filter_and_group_roms, filter_and_group_roms_with_profile, has_disc_marker,
    infer_platform_from_rom_path, peek_zip_entry_extensions, simple_glob_match,
};
pub use sfo::{parse_param_sfo, ParamSfoInfo};

use crate::launchers::split_args;
use crate::models::{DiscoveredGame, Emulator, GameSource};
use roms::normalize_ext;
use sfo::{detect_digital_emulator, scan_digital_games};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use walkdir::WalkDir;

fn parse_string_list(raw: &str, ctx: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(raw).unwrap_or_else(|e| {
        eprintln!("[arcus] Warning: invalid {ctx}: {e}");
        Vec::new()
    })
}

/// Scans all configured platform ROM folders for an emulator profile.
pub fn scan_emulator_roms(emulator: &Emulator) -> Result<Vec<DiscoveredGame>, String> {
    let default_allowed_exts: HashSet<String> = parse_string_list(
        &emulator.file_extensions_json,
        &format!("file_extensions_json for emulator '{}'", emulator.name),
    )
    .into_iter()
    .map(|e| normalize_ext(&e))
    .collect();

    let Some(ref platforms) = emulator.platforms else {
        return Ok(Vec::new());
    };
    let digital_kind = detect_digital_emulator(emulator);
    let mut all_games = Vec::new();

    for platform in platforms {
        let pctx = format!("for emulator '{}' platform '{}'", emulator.name, platform.platform_name);
        let folders = parse_string_list(&platform.rom_folders_json, &format!("rom_folders_json {pctx}"));
        let excludes = parse_string_list(&platform.exclude_patterns_json, &format!("exclude_patterns_json {pctx}"));
        let platform_exts: HashSet<String> = platform
            .file_extensions_json
            .as_deref()
            .map(|raw| {
                parse_string_list(raw, &format!("platform file_extensions_json {pctx}"))
                    .into_iter()
                    .map(|e| normalize_ext(&e))
                    .collect::<HashSet<String>>()
            })
            .filter(|set| !set.is_empty())
            .unwrap_or_else(|| default_allowed_exts.clone());

        if let Some(kind) = digital_kind {
            let (digital_games, extra_rom_files) = scan_digital_games(
                kind,
                &folders,
                &excludes,
                platform.scan_subfolders,
                &platform_exts,
                &emulator.id,
                &platform.id,
                &platform.platform_name,
            );
            all_games.extend(digital_games);
            if !extra_rom_files.is_empty() {
                let extra_games = filter_and_group_roms_with_profile(
                    &extra_rom_files,
                    &emulator.id,
                    Some(platform.id.as_str()),
                    &platform.platform_name,
                    platform.group_multi_disc,
                );
                all_games.extend(extra_games);
            }
            continue;
        }

        if platform_exts.is_empty() {
            return Err(format!(
                "No file extensions configured for emulator '{}' platform '{}'. Add allowed extensions before scanning.",
                emulator.name, platform.platform_name
            ));
        }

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

                if !platform_exts.contains(&ext) {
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

/// Spawns an emulator with the ROM path placeholders expanded.
pub fn launch_rom(source: &GameSource, emulator: Option<&Emulator>) -> Result<Option<u32>, String> {
    let emu = emulator.ok_or_else(|| {
        format!(
            "No emulator profile found for source '{}' (emulator_id: {:?})",
            source.id, source.emulator_id
        )
    })?;

    let exe_path = emu.executable_path.trim();
    if exe_path.is_empty() || !Path::new(exe_path).exists() {
        return Err(format!(
            "Emulator executable not found: '{}'",
            emu.executable_path
        ));
    }

    let rom_path = source
        .rom_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("Emulator source '{}' has no rom_path", source.id))?;

    if !Path::new(rom_path).exists() {
        return Err(format!("ROM file not found: '{rom_path}'"));
    }

    let template = resolve_emulator_launch_template(source, emu);

    let emulator_dir = Path::new(exe_path)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .and_then(|p| p.to_str())
        .or_else(|| {
            emu.working_dir
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        });

    let expanded = expand_rom_args_with_context(
        template,
        rom_path,
        emulator_dir,
        source.external_app_id.as_deref(),
    );

    let mut cmd = Command::new(exe_path);
    let wd = resolve_working_dir(emu.working_dir.as_deref(), exe_path);
    if let Some(dir) = wd {
        cmd.current_dir(dir);
    }

    let is_retroarch = emu.preset_id.as_deref() == Some("retroarch")
        || emu.name.to_ascii_lowercase().contains("retroarch")
        || exe_path.to_ascii_lowercase().ends_with("retroarch.exe");
    let args = normalize_launch_args_for_os(split_args(&expanded), cfg!(windows));
    if is_retroarch || args.iter().any(|a| a == "--libretro" || a.starts_with("--libretro=")) {
        validate_libretro_core_path(&args, wd)?;
    }
    cmd.args(args);

    let child = cmd
        .spawn()
        .map_err(|e| format!("Failed to launch emulator '{}': {e}", emu.executable_path))?;
    Ok(Some(child.id()))
}

/// Validates that any explicit RetroArch libretro core path argument (`-L <path>`,
/// `--libretro <path>`, `--libretro=<path>`) exists before spawning. Bare core names
/// without path separators or library extensions are left for RetroArch to resolve.
pub(super) fn validate_libretro_core_path(
    args: &[String],
    working_dir: Option<&Path>,
) -> Result<(), String> {
    let mut check_next = false;
    for arg in args {
        let raw = if check_next {
            check_next = false;
            arg.as_str()
        } else if arg == "-L" || arg == "--libretro" {
            check_next = true;
            continue;
        } else if let Some(rest) = arg.strip_prefix("--libretro=") {
            rest
        } else {
            continue;
        };

        if !looks_like_core_path(raw) {
            continue;
        }

        let is_abs = Path::new(raw).is_absolute()
            || raw.starts_with(r"\\")
            || matches!(raw.as_bytes(), [drive, b':', sep, ..] if drive.is_ascii_alphabetic() && (*sep == b'\\' || *sep == b'/'));
        let resolved = if is_abs {
            PathBuf::from(raw)
        } else if let Some(dir) = working_dir {
            dir.join(raw)
        } else {
            PathBuf::from(raw)
        };

        if !resolved.is_file() {
            return Err(format!(
                "RetroArch core not found: '{raw}'. Download it in RetroArch's Online Updater or choose an installed core in Settings → Emulators."
            ));
        }
    }
    Ok(())
}

fn looks_like_core_path(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    raw.contains('/')
        || raw.contains('\\')
        || lower.ends_with(".dll")
        || lower.ends_with(".so")
        || lower.ends_with(".dylib")
}

/// Normalizes RetroArch libretro core path arguments (`-L <path>`, `--libretro <path>`,
/// `--libretro=<path>`) to use Windows backslashes when `is_windows` is true.
/// Leaves all other arguments and non-Windows invocations untouched.
pub(super) fn normalize_launch_args_for_os(mut args: Vec<String>, is_windows: bool) -> Vec<String> {
    if !is_windows {
        return args;
    }
    let mut normalize_next = false;
    for arg in &mut args {
        if normalize_next {
            *arg = arg.replace('/', "\\");
            normalize_next = false;
        } else if arg == "-L" || arg == "--libretro" {
            normalize_next = true;
        } else if let Some(rest) = arg.strip_prefix("--libretro=") {
            *arg = format!("--libretro={}", rest.replace('/', "\\"));
        }
    }
    args
}

fn resolve_working_dir<'a>(working_dir: Option<&'a str>, exe_path: &'a str) -> Option<&'a Path> {
    working_dir
        .map(str::trim)
        .filter(|s| !s.is_empty() && Path::new(s).is_dir())
        .map(Path::new)
        .or_else(|| {
            Path::new(exe_path)
                .parent()
                .filter(|p| !p.as_os_str().is_empty() && p.is_dir())
        })
}

#[cfg(test)]
mod tests;
