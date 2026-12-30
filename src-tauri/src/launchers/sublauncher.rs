//! Direct sub-launcher bypass helpers for skipping redundant third-party
//! game launchers (CDPR REDlauncher, Larian Launcher, Paradox Dowser,
//! 2K Launcher, and Bethesda wrapper launchers).

use std::fs;
use std::path::{Path, PathBuf};

/// Resolved executable, working directory, and arguments after attempting
/// to bypass a known sub-launcher wrapper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectLaunchPlan {
    pub exe: PathBuf,
    pub working_dir: Option<PathBuf>,
    pub args: Vec<String>,
}

const CDPR_BINARIES: &[&str] = &[
    "bin/x64/Cyberpunk2077.exe",
    "bin/x64_dx12/witcher3.exe",
    "bin/x64/witcher3.exe",
];

const LARIAN_BINARIES: &[&str] = &[
    "bin/bg3_dx11.exe",
    "bin/bg3.exe",
    "DefEd/bin/EoCApp.exe",
    "bin/EoCApp.exe",
    "Shipping/EoCApp.exe",
];

const TWO_K_BINARIES: &[&str] = &[
    "Base/Binaries/Win64/CivilizationVI_DX12.exe",
    "Base/Binaries/Win64/CivilizationVI.exe",
    "XCom2-WarOfTheChosen/Binaries/Win64/XCom2.exe",
    "Binaries/Win64/XCom2.exe",
    "Builds/Release/BioShockHD.exe",
    "Builds/Release/BioShock2HD.exe",
    "Binaries/Win32/BioShockInfinite.exe",
    "mafiadefinitiveedition.exe",
    "MidnightSuns/Binaries/Win64/MidnightSuns-Win64-Shipping.exe",
    "TheQuarry/Binaries/Win64/TheQuarry-Win64-Shipping.exe",
];

const BETHESDA_WRAPPERS: &[(&str, &str)] = &[
    ("fallout4launcher.exe", "Fallout4.exe"),
    ("fallout4vrlauncher.exe", "Fallout4VR.exe"),
    ("skyrimselauncher.exe", "SkyrimSE.exe"),
    ("skyrimvrlauncher.exe", "SkyrimVR.exe"),
    ("skyrimlauncher.exe", "TESV.exe"),
    ("oblivionlauncher.exe", "Oblivion.exe"),
    ("falloutnvlauncher.exe", "FalloutNV.exe"),
    ("fallout3launcher.exe", "Fallout3.exe"),
    ("morrowind launcher.exe", "Morrowind.exe"),
    ("starfieldlauncher.exe", "Starfield.exe"),
];

fn normalize_separators(raw: &str) -> String {
    raw.replace('\\', "/")
}

fn join_normalized(root: &Path, rel: &str) -> PathBuf {
    let normalized = normalize_separators(rel);
    let mut path = root.to_path_buf();
    for part in normalized.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            path.pop();
        } else {
            path.push(part);
        }
    }
    path
}

fn search_roots(exe: &Path, install_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let mut push_unique = |p: &Path| {
        if !p.as_os_str().is_empty() && !roots.iter().any(|existing: &PathBuf| existing == p) {
            roots.push(p.to_path_buf());
        }
    };

    if let Some(dir) = install_dir {
        push_unique(dir);
    }
    if let Some(parent) = exe.parent() {
        push_unique(parent);
        if let Some(grandparent) = parent.parent() {
            push_unique(grandparent);
        }
    }
    roots
}

fn find_relative_file(roots: &[PathBuf], rel: &str) -> Option<PathBuf> {
    for root in roots {
        let candidate = join_normalized(root, rel);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn find_sibling_ci(dir: &Path, target_name: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let name = file_name.to_string_lossy();
        if name.eq_ignore_ascii_case(target_name) {
            let path = entry.path();
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

fn has_arg_ci(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a.eq_ignore_ascii_case(flag))
}

fn is_abs_any_os(raw: &str) -> bool {
    let trimmed = raw.trim();
    if Path::new(trimmed).is_absolute() || trimmed.starts_with(r"\\") {
        return true;
    }
    #[cfg(not(target_os = "windows"))]
    if trimmed.starts_with('/') {
        return true;
    }
    let bytes = trimmed.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
}

fn resolve_paradox_exe(exe: &Path, install_dir: Option<&Path>) -> Option<(PathBuf, Vec<String>)> {
    let mut dirs = Vec::new();
    if let Some(parent) = exe.parent() {
        if !parent.as_os_str().is_empty() {
            dirs.push(parent);
        }
    }
    if let Some(dir) = install_dir {
        if !dir.as_os_str().is_empty() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }

    for dir in dirs {
        let Some(settings_path) = find_sibling_ci(dir, "launcher-settings.json") else {
            continue;
        };
        let Ok(contents) = fs::read_to_string(&settings_path) else {
            continue;
        };
        let clean_contents = contents.trim_start_matches('\u{feff}');
        let Ok(json) = serde_json::from_str::<serde_json::Value>(clean_contents) else {
            continue;
        };
        let Some(exe_path_raw) = json.get("exePath").and_then(|v| v.as_str()) else {
            continue;
        };
        let exe_path_raw = exe_path_raw.trim();
        if exe_path_raw.is_empty() {
            continue;
        }
        let base_dir = settings_path.parent().unwrap_or(dir);
        let candidate = if is_abs_any_os(exe_path_raw) {
            PathBuf::from(exe_path_raw)
        } else {
            join_normalized(base_dir, exe_path_raw)
        };
        if candidate.is_file() {
            let exe_args = json
                .get("exeArgs")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|item| item.as_str().map(str::trim))
                        .filter(|s| !s.is_empty())
                        .map(String::from)
                        .collect()
                })
                .unwrap_or_default();
            return Some((candidate, exe_args));
        }
    }
    None
}

/// Attempts to replace a known sub-launcher executable with the underlying
/// game binary or inject its skip-launcher flag.
pub fn apply_direct_skip(
    exe: &Path,
    working_dir: Option<&Path>,
    install_dir: Option<&Path>,
    mut args: Vec<String>,
) -> DirectLaunchPlan {
    let file_name_lower = exe
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let full_path_lower = normalize_separators(&exe.to_string_lossy()).to_ascii_lowercase();
    let roots = search_roots(exe, install_dir);

    // 1. CDPR REDlauncher
    if matches!(
        file_name_lower.as_str(),
        "redprelauncher.exe" | "redlauncher.exe"
    ) {
        for rel in CDPR_BINARIES {
            if let Some(target) = find_relative_file(&roots, rel) {
                let target_dir = target.parent().map(Path::to_path_buf);
                return DirectLaunchPlan {
                    exe: target,
                    working_dir: target_dir,
                    args,
                };
            }
        }
        if !has_arg_ci(&args, "--launcher-skip") {
            args.push("--launcher-skip".to_string());
        }
        return DirectLaunchPlan {
            exe: exe.to_path_buf(),
            working_dir: working_dir.map(Path::to_path_buf),
            args,
        };
    }

    // 2. Larian Launcher
    if file_name_lower == "larilauncher.exe" {
        for rel in LARIAN_BINARIES {
            if let Some(target) = find_relative_file(&roots, rel) {
                let target_dir = target.parent().map(Path::to_path_buf);
                return DirectLaunchPlan {
                    exe: target,
                    working_dir: target_dir,
                    args,
                };
            }
        }
        if !has_arg_ci(&args, "--skip-launcher") {
            args.push("--skip-launcher".to_string());
        }
        return DirectLaunchPlan {
            exe: exe.to_path_buf(),
            working_dir: working_dir.map(Path::to_path_buf),
            args,
        };
    }

    // 3. Paradox Launcher (dowser.exe)
    if file_name_lower == "dowser.exe" {
        if let Some((target, exe_args)) = resolve_paradox_exe(exe, install_dir) {
            let target_dir = target.parent().map(Path::to_path_buf);
            let mut merged_args = exe_args;
            for a in args {
                if !has_arg_ci(&merged_args, &a) {
                    merged_args.push(a);
                }
            }
            return DirectLaunchPlan {
                exe: target,
                working_dir: target_dir,
                args: merged_args,
            };
        }
    }

    // 4. 2K Launcher
    if (file_name_lower == "launcherpatcher.exe" && full_path_lower.contains("2k"))
        || full_path_lower.contains("2klauncher")
    {
        for rel in TWO_K_BINARIES {
            if let Some(target) = find_relative_file(&roots, rel) {
                let target_dir = target.parent().map(Path::to_path_buf);
                return DirectLaunchPlan {
                    exe: target,
                    working_dir: target_dir,
                    args,
                };
            }
        }
    }

    // 5. Bethesda / Creation / Classic Wrapper Launchers
    if let Some((_, target_name)) = BETHESDA_WRAPPERS
        .iter()
        .find(|(launcher, _)| *launcher == file_name_lower.as_str())
    {
        if let Some(parent) = exe.parent() {
            if let Some(target) = find_sibling_ci(parent, target_name) {
                let resolved_dir = working_dir
                    .filter(|d| !d.as_os_str().is_empty())
                    .map(Path::to_path_buf)
                    .or_else(|| Some(parent.to_path_buf()));
                return DirectLaunchPlan {
                    exe: target,
                    working_dir: resolved_dir,
                    args,
                };
            }
        }
    }

    DirectLaunchPlan {
        exe: exe.to_path_buf(),
        working_dir: working_dir.map(Path::to_path_buf),
        args,
    }
}

fn dir_has_larian_launcher(install_dir: &Path) -> bool {
    let launcher_dir = find_dir_ci(install_dir, "Launcher");
    if let Some(dir) = launcher_dir {
        if find_sibling_ci(&dir, "LariLauncher.exe").is_some() {
            return true;
        }
    }
    join_normalized(install_dir, "Launcher/LariLauncher.exe").is_file()
}

fn find_dir_ci(parent: &Path, target_name: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(parent).ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().eq_ignore_ascii_case(target_name) {
            let path = entry.path();
            if path.is_dir() {
                return Some(path);
            }
        }
    }
    None
}

/// Returns extra skip-launcher CLI arguments for a Steam game that are not
/// already present (case-insensitively) in `existing_args`.
pub fn steam_skip_args(
    app_id: &str,
    install_dir: Option<&Path>,
    existing_args: &[String],
) -> Vec<String> {
    let candidate_flags: &[&str] = if matches!(app_id, "1091500" | "292030")
        || install_dir
            .map(|d| find_sibling_ci(d, "REDprelauncher.exe").is_some())
            .unwrap_or(false)
    {
        &["--launcher-skip"]
    } else if matches!(app_id, "1086940" | "435150" | "373420")
        || install_dir.map(dir_has_larian_launcher).unwrap_or(false)
    {
        &["--skip-launcher"]
    } else if matches!(app_id, "409710" | "409720" | "8870") {
        &["-nolauncher"]
    } else {
        return Vec::new();
    };

    candidate_flags
        .iter()
        .filter(|flag| !has_arg_ci(existing_args, flag))
        .map(|flag| (*flag).to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(prefix: &str) -> Self {
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "arcus_sublauncher_{}_{}_{}",
                prefix,
                std::process::id(),
                id
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).expect("create temp dir");
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }

        fn touch(&self, rel: &str) -> PathBuf {
            let full = join_normalized(&self.0, rel);
            if let Some(parent) = full.parent() {
                fs::create_dir_all(parent).expect("create parent dirs");
            }
            fs::write(&full, b"").expect("write dummy file");
            full
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn redlauncher_swaps_to_cyberpunk_binary() {
        let tmp = TempDir::new("cdpr_swap");
        let launcher = tmp.touch("REDprelauncher.exe");
        let real_exe = tmp.touch("bin/x64/Cyberpunk2077.exe");

        let plan = apply_direct_skip(&launcher, Some(tmp.path()), Some(tmp.path()), vec![]);
        assert_eq!(plan.exe, real_exe);
        assert_eq!(plan.working_dir, real_exe.parent().map(Path::to_path_buf));
        assert!(plan.args.is_empty());
    }

    #[test]
    fn redlauncher_falls_back_to_skip_flag() {
        let tmp = TempDir::new("cdpr_flag");
        let launcher = tmp.touch("REDprelauncher.exe");

        let plan = apply_direct_skip(&launcher, Some(tmp.path()), Some(tmp.path()), vec![]);
        assert_eq!(plan.exe, launcher);
        assert_eq!(plan.args, vec!["--launcher-skip"]);

        let plan_dedup = apply_direct_skip(
            &launcher,
            Some(tmp.path()),
            Some(tmp.path()),
            vec!["--LAUNCHER-SKIP".to_string()],
        );
        assert_eq!(plan_dedup.args, vec!["--LAUNCHER-SKIP"]);
    }

    #[test]
    fn larian_swaps_to_bg3_binary() {
        let tmp = TempDir::new("larian_swap");
        let launcher = tmp.touch("Launcher/LariLauncher.exe");
        let real_exe = tmp.touch("bin/bg3_dx11.exe");

        let plan = apply_direct_skip(&launcher, launcher.parent(), Some(tmp.path()), vec![]);
        assert_eq!(plan.exe, real_exe);
        assert_eq!(plan.working_dir, real_exe.parent().map(Path::to_path_buf));
        assert!(plan.args.is_empty());
    }

    #[test]
    fn larian_falls_back_to_skip_flag() {
        let tmp = TempDir::new("larian_flag");
        let launcher = tmp.touch("Launcher/LariLauncher.exe");

        let plan = apply_direct_skip(&launcher, launcher.parent(), Some(tmp.path()), vec![]);
        assert_eq!(plan.exe, launcher);
        assert_eq!(plan.args, vec!["--skip-launcher"]);

        let plan_dedup = apply_direct_skip(
            &launcher,
            launcher.parent(),
            Some(tmp.path()),
            vec!["--Skip-Launcher".to_string()],
        );
        assert_eq!(plan_dedup.args, vec!["--Skip-Launcher"]);
    }

    #[test]
    fn paradox_dowser_reads_launcher_settings_json() {
        let tmp = TempDir::new("paradox");
        let launcher = tmp.touch("launcher/dowser.exe");
        let real_exe = tmp.touch("launcher/binaries/stellaris.exe");
        let settings = tmp.path().join("launcher/launcher-settings.json");
        fs::write(&settings, r#"{"exePath": "binaries\\stellaris.exe"}"#).expect("write json");

        let plan = apply_direct_skip(&launcher, launcher.parent(), Some(tmp.path()), vec![]);
        assert_eq!(plan.exe, real_exe);
        assert_eq!(plan.working_dir, real_exe.parent().map(Path::to_path_buf));
    }

    #[test]
    fn two_k_launcher_swaps_to_civ_vi() {
        let tmp = TempDir::new("2k_civ6");
        let launcher = tmp.touch("2KLauncher/LauncherPatcher.exe");
        let real_exe = tmp.touch("Base/Binaries/Win64/CivilizationVI_DX12.exe");

        let plan = apply_direct_skip(&launcher, launcher.parent(), Some(tmp.path()), vec![]);
        assert_eq!(plan.exe, real_exe);
        assert_eq!(plan.working_dir, real_exe.parent().map(Path::to_path_buf));
    }

    #[test]
    fn bethesda_launcher_swaps_case_insensitively() {
        let tmp = TempDir::new("bethesda");
        let launcher = tmp.touch("SkyrimSELauncher.exe");
        let real_exe = tmp.touch("skyrimse.exe");

        let plan = apply_direct_skip(&launcher, None, Some(tmp.path()), vec![]);
        assert_eq!(plan.exe, real_exe);
        assert_eq!(plan.working_dir, tmp.path().to_path_buf().into());
    }

    #[test]
    fn steam_skip_args_matches_and_deduplicates() {
        assert_eq!(
            steam_skip_args("1091500", None, &[]),
            vec!["--launcher-skip"]
        );
        assert!(steam_skip_args("1091500", None, &["--LAUNCHER-SKIP".to_string()]).is_empty());

        assert_eq!(steam_skip_args("1086940", None, &[]), vec!["--skip-launcher"]);
        assert!(steam_skip_args("1086940", None, &["--skip-launcher".to_string()]).is_empty());

        assert_eq!(steam_skip_args("409710", None, &[]), vec!["-nolauncher"]);
        assert!(steam_skip_args("409710", None, &["-NoLauncher".to_string()]).is_empty());

        assert!(steam_skip_args("570", None, &[]).is_empty());

        let tmp = TempDir::new("steam_detect");
        tmp.touch("REDprelauncher.exe");
        assert_eq!(
            steam_skip_args("9999999", Some(tmp.path()), &[]),
            vec!["--launcher-skip"]
        );

        let tmp_larian = TempDir::new("steam_detect_larian");
        tmp_larian.touch("launcher/larilauncher.exe");
        assert_eq!(
            steam_skip_args("9999998", Some(tmp_larian.path()), &[]),
            vec!["--skip-launcher"]
        );
    }

    #[test]
    fn join_normalized_collapses_parent_segments() {
        let base = Path::new("/games/stellaris/launcher");
        assert_eq!(
            join_normalized(base, r"..\binaries\stellaris.exe"),
            PathBuf::from("/games/stellaris/binaries/stellaris.exe")
        );
        assert_eq!(
            join_normalized(base, "./a/b/../c.exe"),
            PathBuf::from("/games/stellaris/launcher/a/c.exe")
        );
    }

    #[test]
    fn paradox_dowser_honors_exe_args_and_vr_wrappers_swap() {
        let tmp = TempDir::new("paradox_args");
        let launcher = tmp.touch("launcher/dowser.exe");
        let real_exe = tmp.touch("binaries/stellaris.exe");
        let settings = tmp.path().join("launcher/launcher-settings.json");
        fs::write(
            &settings,
            r#"{"exePath": "..\\binaries\\stellaris.exe", "exeArgs": ["-gdpr-compliant", "--dx11"]}"#,
        )
        .expect("write json");

        let plan = apply_direct_skip(
            &launcher,
            launcher.parent(),
            Some(tmp.path()),
            vec!["--dx11".to_string(), "-custom".to_string()],
        );
        assert_eq!(plan.exe, real_exe);
        assert_eq!(plan.args, vec!["-gdpr-compliant", "--dx11", "-custom"]);

        let vr_tmp = TempDir::new("bethesda_vr");
        let f4_launcher = vr_tmp.touch("Fallout4VRLauncher.exe");
        let f4_real = vr_tmp.touch("Fallout4VR.exe");
        assert_eq!(
            apply_direct_skip(&f4_launcher, None, Some(vr_tmp.path()), vec![]).exe,
            f4_real
        );

        let sk_launcher = vr_tmp.touch("SkyrimVRLauncher.exe");
        let sk_real = vr_tmp.touch("SkyrimVR.exe");
        assert_eq!(
            apply_direct_skip(&sk_launcher, None, Some(vr_tmp.path()), vec![]).exe,
            sk_real
        );
    }

    #[test]
    fn paradox_dowser_handles_bom_and_absolute_paths() {
        let tmp = TempDir::new("paradox_bom_abs");
        let launcher = tmp.touch("launcher/dowser.exe");
        let real_exe = tmp.touch("real/stellaris.exe");
        let settings = tmp.path().join("launcher/launcher-settings.json");
        let json = format!(
            "\u{feff}{{\"exePath\": {}}}",
            serde_json::to_string(&real_exe.to_string_lossy()).unwrap()
        );
        fs::write(&settings, json).expect("write json");

        let plan = apply_direct_skip(&launcher, launcher.parent(), Some(tmp.path()), vec![]);
        assert_eq!(plan.exe, real_exe);

        assert!(is_abs_any_os(r"C:\Games\Stellaris\stellaris.exe"));
        assert!(is_abs_any_os("D:/Games/Stellaris/stellaris.exe"));
        assert!(is_abs_any_os(r"\\server\share\game.exe"));
        #[cfg(not(target_os = "windows"))]
        assert!(is_abs_any_os("/opt/games/stellaris"));
        #[cfg(target_os = "windows")]
        assert!(!is_abs_any_os("/opt/games/stellaris"));
        assert!(!is_abs_any_os(r"binaries\stellaris.exe"));
        assert!(!is_abs_any_os("../binaries/stellaris.exe"));
    }
}
