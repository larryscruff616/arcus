//! Native 3-layer Windows game exit tracker inspired by Playnite:
//! 1. **Steam Registry**: polls `HKCU\Software\Valve\Steam\Apps\{app_id}` (`Running` DWORD)
//!    so we never mistakenly watch `steam.exe`.
//! 2. **Process Tree**: tracks a spawned PID and all descendant processes via ToolHelp snapshots.
//! 3. **Directory Watch**: checks whether any running process executable resides under `install_dir`
//!    (used for launcher-wrapped games or when a stub launcher exits within 5 seconds).

use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MonitorStrategy<'a> {
    SteamRegistry {
        app_id: &'a str,
        fallback_dir: Option<&'a str>,
    },
    ProcessTree {
        pid: u32,
        fallback_dir: Option<&'a str>,
    },
    Directory {
        dir: &'a str,
    },
    None,
}

/// Normalizes a directory path for prefix matching on Windows paths:
/// trims whitespace, strips the `\\?\` extended-length prefix, replaces `/` with `\`,
/// lowercases ASCII/Unicode, and ensures a trailing `\`.
pub fn normalize_dir_prefix(dir: &str) -> Option<String> {
    let trimmed = dir.trim();
    if trimmed.is_empty() {
        return None;
    }
    let stripped = trimmed
        .strip_prefix(r"\\?\")
        .or_else(|| trimmed.strip_prefix("//?/"))
        .unwrap_or(trimmed);
    let mut normalized = stripped.replace('/', "\\").to_lowercase();
    if normalized.is_empty() {
        return None;
    }
    if !normalized.ends_with('\\') {
        normalized.push('\\');
    }
    Some(normalized)
}

/// Returns `true` if `exe_path` lies inside `normalized_dir_prefix`
/// (case-insensitive, slash-normalized, stripping any `\\?\` prefix).
pub fn is_path_in_directory(exe_path: &str, normalized_dir_prefix: &str) -> bool {
    let trimmed = exe_path.trim();
    if trimmed.is_empty() || normalized_dir_prefix.is_empty() {
        return false;
    }
    let stripped = trimmed
        .strip_prefix(r"\\?\")
        .or_else(|| trimmed.strip_prefix("//?/"))
        .unwrap_or(trimmed);
    let normalized = stripped.replace('/', "\\").to_lowercase();
    normalized.starts_with(normalized_dir_prefix)
}

/// Advances the tracked PID set by one process snapshot (`(pid, parent_pid)` pairs):
/// - Fixed-point expands children whose `parent_pid` is currently in `tracked` (ignoring PID 0).
/// - Prunes any PID no longer present in `snapshot`.
/// Returns `true` while at least one tracked process remains alive.
pub fn step_process_tree(tracked: &mut HashSet<u32>, snapshot: &[(u32, u32)]) -> bool {
    if tracked.is_empty() {
        return false;
    }

    let alive: HashSet<u32> = snapshot
        .iter()
        .map(|&(pid, _)| pid)
        .filter(|&pid| pid != 0)
        .collect();

    loop {
        let mut added = false;
        for &(pid, parent_pid) in snapshot {
            if pid == 0 || parent_pid == 0 {
                continue;
            }
            if tracked.contains(&parent_pid) && tracked.insert(pid) {
                added = true;
            }
        }
        if !added {
            break;
        }
    }

    tracked.retain(|pid| alive.contains(pid));
    !tracked.is_empty()
}

/// Chooses the appropriate exit-monitoring strategy for a launched game source.
///
/// Steam games with a non-empty `external_app_id` **always** use `SteamRegistry`
/// so we never monitor the persistent `steam.exe` process.
pub fn select_monitor_strategy<'a>(
    launcher_type: &str,
    pid: Option<u32>,
    external_app_id: Option<&'a str>,
    install_dir: Option<&'a str>,
) -> MonitorStrategy<'a> {
    let clean_ext_id = external_app_id.map(str::trim).filter(|s| !s.is_empty());
    let clean_dir = install_dir.map(str::trim).filter(|s| !s.is_empty());

    if launcher_type.eq_ignore_ascii_case("steam") {
        if let Some(app_id) = clean_ext_id {
            return MonitorStrategy::SteamRegistry {
                app_id,
                fallback_dir: clean_dir,
            };
        }
    }

    if let Some(p) = pid {
        let fallback_dir = if launcher_type.eq_ignore_ascii_case("emulator") {
            None
        } else {
            clean_dir
        };
        return MonitorStrategy::ProcessTree {
            pid: p,
            fallback_dir,
        };
    }

    if let Some(dir) = clean_dir {
        return MonitorStrategy::Directory { dir };
    }

    MonitorStrategy::None
}

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_INSUFFICIENT_BUFFER, HANDLE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    const POLL_INTERVAL: Duration = Duration::from_secs(1);
    const DIR_START_TIMEOUT: Duration = Duration::from_secs(45);
    const STEAM_START_TIMEOUT: Duration = Duration::from_secs(60);
    const STEAM_DIR_FALLBACK_AFTER: Duration = Duration::from_secs(15);
    const STUB_EXIT_THRESHOLD: Duration = Duration::from_secs(5);

    fn is_valid_handle(h: HANDLE) -> bool {
        !h.is_null() && h != INVALID_HANDLE_VALUE
    }

    fn snapshot_processes() -> Option<Vec<(u32, u32)>> {
        let mut out = Vec::new();
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if !is_valid_handle(snap) {
                return None;
            }
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            if Process32FirstW(snap, &mut entry) != 0 {
                loop {
                    out.push((entry.th32ProcessID, entry.th32ParentProcessID));
                    if Process32NextW(snap, &mut entry) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snap);
        }
        Some(out)
    }

    fn query_process_image_path(pid: u32) -> Option<String> {
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if !is_valid_handle(handle) {
                return None;
            }
            let mut cap = 1024usize;
            let result = loop {
                let mut buf = vec![0u16; cap];
                let mut len = buf.len() as u32;
                let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len);
                if ok != 0 && len > 0 {
                    break Some(String::from_utf16_lossy(&buf[..len as usize]));
                }
                if GetLastError() != ERROR_INSUFFICIENT_BUFFER || cap >= 32768 {
                    break None;
                }
                cap = (cap * 2).min(32768);
            };
            CloseHandle(handle);
            result
        }
    }

    fn is_any_process_in_dir(normalized_dir_prefix: &str) -> Option<bool> {
        let self_pid = std::process::id();
        let snapshot = snapshot_processes()?;
        for (pid, _) in snapshot {
            if pid == 0 || pid == self_pid {
                continue;
            }
            if let Some(exe_path) = query_process_image_path(pid) {
                if is_path_in_directory(&exe_path, normalized_dir_prefix) {
                    return Some(true);
                }
            }
        }
        Some(false)
    }

    fn monitor_process_tree(initial_pid: u32) -> Duration {
        let start = Instant::now();
        let mut tracked = HashSet::new();
        tracked.insert(initial_pid);

        loop {
            if let Some(snapshot) = snapshot_processes() {
                if !step_process_tree(&mut tracked, &snapshot) {
                    break;
                }
            }
            std::thread::sleep(POLL_INTERVAL);
        }

        start.elapsed()
    }

    fn monitor_directory(dir: &str) -> bool {
        let Some(prefix) = normalize_dir_prefix(dir) else {
            return false;
        };

        let start = Instant::now();
        let mut seen = false;
        while start.elapsed() < DIR_START_TIMEOUT {
            if is_any_process_in_dir(&prefix) == Some(true) {
                seen = true;
                break;
            }
            std::thread::sleep(POLL_INTERVAL);
        }
        if !seen {
            return false;
        }

        let mut consecutive_absent = 0u32;
        loop {
            std::thread::sleep(POLL_INTERVAL);
            match is_any_process_in_dir(&prefix) {
                Some(true) => consecutive_absent = 0,
                Some(false) => {
                    consecutive_absent += 1;
                    if consecutive_absent >= 2 {
                        return true;
                    }
                }
                None => {}
            }
        }
    }

    fn read_steam_running(app_id: &str) -> Option<u32> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let key_path = format!(r"Software\Valve\Steam\Apps\{app_id}");
        let key = hkcu.open_subkey(&key_path).ok()?;
        key.get_value::<u32, _>("Running").ok()
    }

    fn monitor_steam_app(app_id: &str, fallback_dir: Option<&str>) -> bool {
        let start = Instant::now();
        let norm_dir = fallback_dir.and_then(normalize_dir_prefix);
        let mut running_seen = false;

        while start.elapsed() < STEAM_START_TIMEOUT {
            if read_steam_running(app_id) == Some(1) {
                running_seen = true;
                break;
            }
            if start.elapsed() >= STEAM_DIR_FALLBACK_AFTER {
                if let Some(ref prefix) = norm_dir {
                    if is_any_process_in_dir(prefix) == Some(true) {
                        if let Some(dir) = fallback_dir {
                            return monitor_directory(dir);
                        }
                    }
                }
            }
            std::thread::sleep(POLL_INTERVAL);
        }

        if !running_seen {
            return false;
        }

        let mut consecutive_stopped = 0u32;
        loop {
            std::thread::sleep(POLL_INTERVAL);
            if read_steam_running(app_id) == Some(1) {
                consecutive_stopped = 0;
            } else {
                consecutive_stopped += 1;
                if consecutive_stopped >= 2 {
                    return true;
                }
            }
        }
    }

    pub fn wait_for_game_exit(
        launcher_type: &str,
        pid: Option<u32>,
        external_app_id: Option<&str>,
        install_dir: Option<&str>,
    ) -> bool {
        match select_monitor_strategy(launcher_type, pid, external_app_id, install_dir) {
            MonitorStrategy::SteamRegistry {
                app_id,
                fallback_dir,
            } => monitor_steam_app(app_id, fallback_dir),
            MonitorStrategy::ProcessTree { pid, fallback_dir } => {
                let elapsed = monitor_process_tree(pid);
                if elapsed < STUB_EXIT_THRESHOLD {
                    if let Some(dir) = fallback_dir {
                        return monitor_directory(dir);
                    }
                }
                true
            }
            MonitorStrategy::Directory { dir } => monitor_directory(dir),
            MonitorStrategy::None => false,
        }
    }
}

/// Blocks until the launched game is observed exiting.
/// Returns `true` when a `ProcessTree` exits (or hands off to `Directory` if it exits in `< 5s`
/// with a `fallback_dir`), or when a `SteamRegistry`/`Directory` session is observed running and exiting.
#[cfg(target_os = "windows")]
pub fn wait_for_game_exit(
    launcher_type: &str,
    pid: Option<u32>,
    external_app_id: Option<&str>,
    install_dir: Option<&str>,
) -> bool {
    imp::wait_for_game_exit(launcher_type, pid, external_app_id, install_dir)
}

#[cfg(not(target_os = "windows"))]
pub fn wait_for_game_exit(
    _launcher_type: &str,
    _pid: Option<u32>,
    _external_app_id: Option<&str>,
    _install_dir: Option<&str>,
) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_dir_prefix_handles_slashes_extended_prefix_and_empty() {
        assert_eq!(normalize_dir_prefix(""), None);
        assert_eq!(normalize_dir_prefix("   "), None);
        assert_eq!(
            normalize_dir_prefix(r"\\?\C:\Program Files\Game"),
            Some(r"c:\program files\game\".to_string())
        );
        assert_eq!(
            normalize_dir_prefix("D:/Games/Cyberpunk/"),
            Some(r"d:\games\cyberpunk\".to_string())
        );
    }

    #[test]
    fn is_path_in_directory_matches_case_insensitively_and_strips_verbatim_prefix() {
        let prefix = normalize_dir_prefix(r"C:\Games\Hades").unwrap();
        assert!(is_path_in_directory(
            r"\\?\C:\GAMES\hades\x64\Hades.exe",
            &prefix
        ));
        assert!(is_path_in_directory("c:/games/hades/hades.exe", &prefix));
        assert!(!is_path_in_directory(r"C:\Games\Hades 2\Hades2.exe", &prefix));
        assert!(!is_path_in_directory("", &prefix));
    }

    #[test]
    fn step_process_tree_tracks_multihop_descendants_handles_cycles_and_prunes() {
        let mut tracked = HashSet::from([100u32]);
        // 100 -> 200 -> 300, plus a cycle 400 <-> 401 unrelated, and self-parent 100 -> 100
        let snap1 = vec![
            (100, 100),
            (200, 100),
            (300, 200),
            (400, 401),
            (401, 400),
            (999, 0),
        ];
        assert!(step_process_tree(&mut tracked, &snap1));
        assert!(tracked.contains(&100));
        assert!(tracked.contains(&200));
        assert!(tracked.contains(&300));
        assert!(!tracked.contains(&400));
        assert!(!tracked.contains(&999));

        // Parent 100 exits, child 200 and grandchild 300 remain alive
        let snap2 = vec![(200, 100), (300, 200)];
        assert!(step_process_tree(&mut tracked, &snap2));
        assert!(!tracked.contains(&100));
        assert!(tracked.contains(&200));
        assert!(tracked.contains(&300));

        // All tracked processes exit
        let snap3 = vec![(400, 401)];
        assert!(!step_process_tree(&mut tracked, &snap3));
        assert!(tracked.is_empty());
    }

    #[test]
    fn select_monitor_strategy_respects_steam_emulator_and_pc_rules() {
        // Steam ALWAYS ignores PID and uses SteamRegistry when external_app_id is present.
        assert_eq!(
            select_monitor_strategy("steam", Some(1234), Some("1145360"), Some(r"C:\Games\Hades")),
            MonitorStrategy::SteamRegistry {
                app_id: "1145360",
                fallback_dir: Some(r"C:\Games\Hades"),
            }
        );

        // Emulator with PID must NOT fall back to install_dir (ROM folder).
        assert_eq!(
            select_monitor_strategy("emulator", Some(5678), Some("rom"), Some(r"C:\ROMs\GBA")),
            MonitorStrategy::ProcessTree {
                pid: 5678,
                fallback_dir: None,
            }
        );

        // PC game with PID keeps install_dir as stub-exit fallback.
        assert_eq!(
            select_monitor_strategy("gog", Some(9012), Some("1207664663"), Some(r"C:\Games\Witcher3")),
            MonitorStrategy::ProcessTree {
                pid: 9012,
                fallback_dir: Some(r"C:\Games\Witcher3"),
            }
        );

        // Launcher URI without PID falls back to Directory watch.
        assert_eq!(
            select_monitor_strategy("epic", None, Some("Calluna"), Some(r"C:\Games\AlanWake")),
            MonitorStrategy::Directory {
                dir: r"C:\Games\AlanWake",
            }
        );

        assert_eq!(select_monitor_strategy("custom", None, None, None), MonitorStrategy::None);
    }
}
