//! Native 3-layer Windows game exit tracker inspired by Playnite:
//! 1. **Steam Registry**: polls `HKCU\Software\Valve\Steam\Apps\{app_id}` (`Running` DWORD)
//!    so we never mistakenly watch `steam.exe`.
//! 2. **Process Tree**: tracks a spawned PID and all descendant processes via ToolHelp snapshots.
//! 3. **Directory Watch**: checks whether any running process executable resides under `install_dir`
//!    (used for launcher-wrapped games or when a stub launcher exits within 5 seconds).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};

static SHUTDOWN_REQUESTED: AtomicBool = AtomicBool::new(false);

/// Signals all active game exit-monitor loops to exit promptly during shutdown.
pub fn request_shutdown() {
    SHUTDOWN_REQUESTED.store(true, Ordering::SeqCst);
}

/// Returns `true` if `request_shutdown()` has been called.
pub fn is_shutdown_requested() -> bool {
    SHUTDOWN_REQUESTED.load(Ordering::SeqCst)
}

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

fn strip_extended_windows_prefix(path: &str) -> std::borrow::Cow<'_, str> {
    if let Some(rest) = path
        .strip_prefix(r"\\?\")
        .or_else(|| path.strip_prefix("//?/"))
    {
        if rest.len() >= 4
            && (rest.as_bytes()[..4].eq_ignore_ascii_case(b"UNC\\")
                || rest.as_bytes()[..4].eq_ignore_ascii_case(b"UNC/"))
        {
            return std::borrow::Cow::Owned(format!(r"\\{}", &rest[4..]));
        }
        return std::borrow::Cow::Borrowed(rest);
    }
    std::borrow::Cow::Borrowed(path)
}

fn normalize_windows_path(path: &str) -> Option<String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let stripped = strip_extended_windows_prefix(trimmed);
    let is_unc = stripped.starts_with(r"\\") || stripped.starts_with("//");
    let body = if is_unc {
        &stripped[2..]
    } else {
        stripped.as_ref()
    };
    let mut normalized = String::with_capacity(stripped.len());
    if is_unc {
        normalized.push_str(r"\\");
    }
    let mut prev_sep = false;
    for ch in body.chars() {
        let mapped = if ch == '/' { '\\' } else { ch };
        if mapped == '\\' {
            if prev_sep {
                continue;
            }
            prev_sep = true;
            normalized.push('\\');
        } else {
            prev_sep = false;
            for lc in mapped.to_lowercase() {
                normalized.push(lc);
            }
        }
    }
    if normalized.is_empty() || normalized == r"\\" {
        None
    } else {
        Some(normalized)
    }
}

/// Normalizes a directory path for prefix matching on Windows paths:
/// trims whitespace, strips the `\\?\` (and `\\?\UNC\`) extended-length prefix,
/// replaces `/` with `\`, collapses repeated `\` separators, lowercases ASCII/Unicode,
/// and ensures a trailing `\`.
pub fn normalize_dir_prefix(dir: &str) -> Option<String> {
    let mut normalized = normalize_windows_path(dir)?;
    if !normalized.ends_with('\\') {
        normalized.push('\\');
    }
    Some(normalized)
}

/// Returns `true` if `dir` is narrow enough for directory-based process monitoring:
/// requires at least 2 path segments below the drive root (e.g. `C:\Games\Hades`),
/// UNC share root (`\\server\share\dir1\dir2`), or POSIX root (`/games/hades`).
pub fn is_safe_monitor_dir(dir: &str) -> bool {
    let Some(prefix) = normalize_dir_prefix(dir) else {
        return false;
    };
    let bytes = prefix.as_bytes();
    let tail = if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\' {
        &prefix[3..]
    } else if let Some(after_unc) = prefix.strip_prefix(r"\\") {
        let mut parts = after_unc.split('\\').filter(|s| !s.is_empty());
        // Require server + share + at least 2 segments below share
        let _server = parts.next();
        let _share = parts.next();
        return parts.count() >= 2;
    } else if let Some(after_root) = prefix.strip_prefix('\\') {
        after_root
    } else {
        prefix.as_str()
    };
    tail.split('\\').filter(|s| !s.is_empty()).count() >= 2
}

/// Returns `true` if `exe_path` lies inside `normalized_dir_prefix`
/// (case-insensitive, slash-normalized, stripping any `\\?\` prefix).
pub fn is_path_in_directory(exe_path: &str, normalized_dir_prefix: &str) -> bool {
    if normalized_dir_prefix.is_empty() {
        return false;
    }
    let Some(normalized) = normalize_windows_path(exe_path) else {
        return false;
    };
    normalized.starts_with(normalized_dir_prefix)
}

/// Returns `true` for processes that should be ignored during directory fallback watching,
/// such as WebView2 helpers and common redistributable installers (`_CommonRedist`, `vc_redist`, etc.).
pub fn is_excluded_dir_process(exe_path: &str) -> bool {
    let Some(normalized) = normalize_windows_path(exe_path) else {
        return true;
    };
    if normalized.contains(r"\_commonredist\")
        || normalized.contains(r"\redist\")
        || normalized.contains(r"\directx\")
    {
        return true;
    }
    let file_name = normalized.rsplit('\\').next().unwrap_or(&normalized);
    file_name == "msedgewebview2.exe"
        || file_name.starts_with("vc_redist")
        || file_name.starts_with("vcredist")
        || file_name.starts_with("dxsetup")
        || file_name.starts_with("dotnetfx")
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

/// Advances a creation-time-tracked PID map (`pid -> creation_filetime`) by one snapshot:
/// - Prunes dead PIDs and any PID whose creation time changed (PID reuse).
/// - Fixed-point expands children whose surviving `parent_pid` is in `tracked`.
/// Returns `true` while at least one tracked process remains alive.
pub fn step_process_tree_with_times(
    tracked: &mut HashMap<u32, Option<u64>>,
    snapshot: &[(u32, u32)],
    mut query_creation_time: impl FnMut(u32) -> Option<u64>,
) -> bool {
    if tracked.is_empty() {
        return false;
    }

    let alive: HashSet<u32> = snapshot
        .iter()
        .map(|&(pid, _)| pid)
        .filter(|&pid| pid != 0)
        .collect();

    // Prune dead or reused PIDs before expanding children so a reused PID's
    // unrelated child processes are never adopted into the tracked tree.
    tracked.retain(|&pid, expected_time| {
        if !alive.contains(&pid) {
            return false;
        }
        match *expected_time {
            Some(orig) => query_creation_time(pid) == Some(orig),
            None => {
                *expected_time = query_creation_time(pid);
                true
            }
        }
    });

    loop {
        let mut to_add = Vec::new();
        for &(pid, parent_pid) in snapshot {
            if pid == 0 || parent_pid == 0 || tracked.contains_key(&pid) {
                continue;
            }
            if tracked.contains_key(&parent_pid) {
                to_add.push(pid);
            }
        }
        if to_add.is_empty() {
            break;
        }
        for pid in to_add {
            tracked.entry(pid).or_insert_with(|| query_creation_time(pid));
        }
    }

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
        CloseHandle, GetLastError, ERROR_INSUFFICIENT_BUFFER, FILETIME, HANDLE,
        INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    const POLL_INTERVAL: Duration = Duration::from_secs(1);
    const DIR_START_TIMEOUT: Duration = Duration::from_secs(45);
    const STEAM_START_TIMEOUT: Duration = Duration::from_secs(60);
    const STEAM_DIR_FALLBACK_AFTER: Duration = Duration::from_secs(15);
    const STUB_EXIT_THRESHOLD: Duration = Duration::from_secs(5);
    const MAX_CONSECUTIVE_SNAPSHOT_ERRORS: u32 = 10;

    fn is_valid_handle(h: HANDLE) -> bool {
        !h.is_null() && h != INVALID_HANDLE_VALUE
    }

    fn exe_name_from_entry(entry: &PROCESSENTRY32W) -> String {
        let len = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        String::from_utf16_lossy(&entry.szExeFile[..len])
    }

    fn snapshot_processes_with_names() -> Option<Vec<(u32, u32, String)>> {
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
                    out.push((
                        entry.th32ProcessID,
                        entry.th32ParentProcessID,
                        exe_name_from_entry(&entry),
                    ));
                    if Process32NextW(snap, &mut entry) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snap);
        }
        Some(out)
    }

    fn snapshot_processes() -> Option<Vec<(u32, u32)>> {
        snapshot_processes_with_names().map(|entries| {
            entries
                .into_iter()
                .map(|(pid, parent_pid, _)| (pid, parent_pid))
                .collect()
        })
    }

    fn query_process_creation_time(pid: u32) -> Option<u64> {
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if !is_valid_handle(handle) {
                return None;
            }
            let mut creation: FILETIME = std::mem::zeroed();
            let mut exit: FILETIME = std::mem::zeroed();
            let mut kernel: FILETIME = std::mem::zeroed();
            let mut user: FILETIME = std::mem::zeroed();
            let ok = GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user);
            CloseHandle(handle);
            if ok == 0 {
                return None;
            }
            Some(((creation.dwHighDateTime as u64) << 32) | (creation.dwLowDateTime as u64))
        }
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

    fn is_steam_process_running() -> Option<bool> {
        let snapshot = snapshot_processes_with_names()?;
        Some(
            snapshot
                .iter()
                .any(|(pid, _, exe_name)| *pid != 0 && exe_name.eq_ignore_ascii_case("steam.exe")),
        )
    }

    fn is_any_process_in_dir(normalized_dir_prefix: &str, excluded_pids: &HashSet<u32>) -> Option<bool> {
        let self_pid = std::process::id();
        let snapshot = snapshot_processes_with_names()?;
        for (pid, parent_pid, exe_name) in snapshot {
            if pid == 0
                || pid == self_pid
                || parent_pid == self_pid
                || excluded_pids.contains(&pid)
                || exe_name.eq_ignore_ascii_case("msedgewebview2.exe")
            {
                continue;
            }
            if let Some(exe_path) = query_process_image_path(pid) {
                if !is_excluded_dir_process(&exe_path)
                    && is_path_in_directory(&exe_path, normalized_dir_prefix)
                {
                    return Some(true);
                }
            }
        }
        Some(false)
    }

    fn current_pids() -> HashSet<u32> {
        snapshot_processes_with_names()
            .map(|snap| snap.into_iter().map(|(pid, _, _)| pid).collect())
            .unwrap_or_default()
    }

    /// Returns `Some(elapsed)` when the process tree exits (or hits retry cap),
    /// or `None` if aborted by `request_shutdown()`.
    fn monitor_process_tree(initial_pid: u32) -> Option<Duration> {
        let start = Instant::now();
        let mut tracked: HashMap<u32, Option<u64>> = HashMap::new();
        tracked.insert(initial_pid, query_process_creation_time(initial_pid));
        let mut consecutive_none = 0u32;

        loop {
            if is_shutdown_requested() {
                return None;
            }
            if let Some(snapshot) = snapshot_processes() {
                consecutive_none = 0;
                if !step_process_tree_with_times(&mut tracked, &snapshot, query_process_creation_time)
                {
                    break;
                }
            } else {
                consecutive_none += 1;
                if consecutive_none >= MAX_CONSECUTIVE_SNAPSHOT_ERRORS {
                    break;
                }
            }
            std::thread::sleep(POLL_INTERVAL);
        }

        Some(start.elapsed())
    }

    fn monitor_directory(dir: &str) -> bool {
        if !is_safe_monitor_dir(dir) {
            return false;
        }
        let pre_launch_pids = current_pids();
        monitor_directory_with_baseline(dir, pre_launch_pids, false)
    }

    fn monitor_directory_with_baseline(
        dir: &str,
        pre_launch_pids: HashSet<u32>,
        already_seen: bool,
    ) -> bool {
        if !is_safe_monitor_dir(dir) {
            return false;
        }
        let Some(prefix) = normalize_dir_prefix(dir) else {
            return false;
        };

        let start = Instant::now();
        let mut seen = already_seen;
        let mut consecutive_none = 0u32;
        while !seen && start.elapsed() < DIR_START_TIMEOUT {
            if is_shutdown_requested() {
                return false;
            }
            match is_any_process_in_dir(&prefix, &pre_launch_pids) {
                Some(true) => {
                    seen = true;
                    break;
                }
                Some(false) => {
                    consecutive_none = 0;
                }
                None => {
                    consecutive_none += 1;
                    if consecutive_none >= MAX_CONSECUTIVE_SNAPSHOT_ERRORS {
                        return false;
                    }
                }
            }
            std::thread::sleep(POLL_INTERVAL);
        }
        if !seen {
            return false;
        }

        let mut consecutive_absent = 0u32;
        consecutive_none = 0;
        loop {
            if is_shutdown_requested() {
                return false;
            }
            std::thread::sleep(POLL_INTERVAL);
            if is_shutdown_requested() {
                return false;
            }
            match is_any_process_in_dir(&prefix, &pre_launch_pids) {
                Some(true) => {
                    consecutive_absent = 0;
                    consecutive_none = 0;
                }
                Some(false) => {
                    consecutive_none = 0;
                    consecutive_absent += 1;
                    if consecutive_absent >= 2 {
                        return true;
                    }
                }
                None => {
                    consecutive_none += 1;
                    if consecutive_none >= MAX_CONSECUTIVE_SNAPSHOT_ERRORS {
                        return false;
                    }
                }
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
        let norm_dir = fallback_dir
            .filter(|d| is_safe_monitor_dir(d))
            .and_then(normalize_dir_prefix);
        let pre_launch_pids = current_pids();
        let mut running_seen = false;

        while start.elapsed() < STEAM_START_TIMEOUT {
            if is_shutdown_requested() {
                return false;
            }
            if read_steam_running(app_id) == Some(1) {
                running_seen = true;
                break;
            }
            if start.elapsed() >= STEAM_DIR_FALLBACK_AFTER {
                if let Some(ref prefix) = norm_dir {
                    if is_any_process_in_dir(prefix, &pre_launch_pids) == Some(true) {
                        if let Some(dir) = fallback_dir {
                            return monitor_directory_with_baseline(dir, pre_launch_pids, true);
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
        let mut consecutive_steam_dead = 0u32;
        loop {
            if is_shutdown_requested() {
                return false;
            }
            std::thread::sleep(POLL_INTERVAL);
            if is_shutdown_requested() {
                return false;
            }
            if read_steam_running(app_id) == Some(1) {
                consecutive_stopped = 0;
                if is_steam_process_running() == Some(false) {
                    consecutive_steam_dead += 1;
                    if consecutive_steam_dead >= 2 {
                        return true;
                    }
                } else {
                    consecutive_steam_dead = 0;
                }
            } else {
                consecutive_steam_dead = 0;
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
        if is_shutdown_requested() {
            return false;
        }
        match select_monitor_strategy(launcher_type, pid, external_app_id, install_dir) {
            MonitorStrategy::SteamRegistry {
                app_id,
                fallback_dir,
            } => monitor_steam_app(app_id, fallback_dir),
            MonitorStrategy::ProcessTree { pid, fallback_dir } => {
                let pre_launch_pids = fallback_dir
                    .filter(|d| is_safe_monitor_dir(d))
                    .map(|_| current_pids());
                let Some(elapsed) = monitor_process_tree(pid) else {
                    return false;
                };
                if elapsed < STUB_EXIT_THRESHOLD {
                    if let (Some(dir), Some(baseline)) = (fallback_dir, pre_launch_pids) {
                        return monitor_directory_with_baseline(dir, baseline, false);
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
        let mut tracked = HashMap::from([(100u32, Some(10u64))]);
        let times = |pid: u32| Some(pid as u64 / 10);
        // 100 -> 200 -> 300, plus a cycle 400 <-> 401 unrelated, and self-parent 100 -> 100
        let snap1 = vec![
            (100, 100),
            (200, 100),
            (300, 200),
            (400, 401),
            (401, 400),
            (999, 0),
        ];
        assert!(step_process_tree_with_times(&mut tracked, &snap1, times));
        assert!(tracked.contains_key(&100));
        assert!(tracked.contains_key(&200));
        assert!(tracked.contains_key(&300));
        assert!(!tracked.contains_key(&400));
        assert!(!tracked.contains_key(&999));

        // Parent 100 exits, child 200 and grandchild 300 remain alive
        let snap2 = vec![(200, 100), (300, 200)];
        assert!(step_process_tree_with_times(&mut tracked, &snap2, times));
        assert!(!tracked.contains_key(&100));
        assert!(tracked.contains_key(&200));
        assert!(tracked.contains_key(&300));

        // All tracked processes exit
        let snap3 = vec![(400, 401)];
        assert!(!step_process_tree_with_times(&mut tracked, &snap3, times));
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

    #[test]
    fn normalize_dir_prefix_collapses_repeated_separators() {
        assert_eq!(
            normalize_dir_prefix(r"\\?\C:\\Games///Hades\\"),
            Some(r"c:\games\hades\".to_string())
        );
        let prefix = normalize_dir_prefix(r"C:\Games\Hades").unwrap();
        assert!(is_path_in_directory(r"C:\\Games//Hades\Hades.exe", &prefix));
    }

    #[test]
    fn is_excluded_dir_process_filters_webview2_and_redist() {
        assert!(is_excluded_dir_process(
            r"C:\Program Files (x86)\Microsoft\EdgeWebView\Application\msedgewebview2.exe"
        ));
        assert!(is_excluded_dir_process(
            r"C:\Games\Witcher3\_CommonRedist\vcredist\2019\vc_redist.x64.exe"
        ));
        assert!(is_excluded_dir_process(
            r"C:\Games\Game\DirectX\DXSETUP.exe"
        ));
        assert!(is_excluded_dir_process(
            r"C:\Games\Game\Redist\vcredist_x86.exe"
        ));
        assert!(!is_excluded_dir_process(
            r"C:\Games\Witcher3\bin\x64\witcher3.exe"
        ));
    }

    #[test]
    fn step_process_tree_with_times_detects_pid_reuse_and_ignores_new_children() {
        let mut tracked = HashMap::from([(100u32, Some(1000u64))]);
        // Initial snapshot: 100 (t=1000) spawns child 200 (t=1050)
        let snap1 = vec![(100, 10), (200, 100)];
        let times1 = |pid| match pid {
            100 => Some(1000),
            200 => Some(1050),
            _ => None,
        };
        assert!(step_process_tree_with_times(&mut tracked, &snap1, times1));
        assert_eq!(tracked.get(&100), Some(&Some(1000)));
        assert_eq!(tracked.get(&200), Some(&Some(1050)));

        // PID 100 was reused by an unrelated browser (t=9999) which spawned 300 (t=10000);
        // original child 200 exited. Must prune 100 BEFORE expanding children, so 300 is NOT added.
        let snap2 = vec![(100, 10), (300, 100)];
        let times2 = |pid| match pid {
            100 => Some(9999),
            300 => Some(10000),
            _ => None,
        };
        assert!(!step_process_tree_with_times(&mut tracked, &snap2, times2));
        assert!(tracked.is_empty());
    }

    #[test]
    fn normalize_dir_prefix_handles_unc_extended_prefixes_case_insensitively() {
        assert_eq!(
            normalize_dir_prefix(r"\\?\UNC\Server\Share\Games\Hades"),
            Some(r"\\server\share\games\hades\".to_string())
        );
        assert_eq!(
            normalize_dir_prefix(r"\\?\unc\SERVER\share\Games\Hades/"),
            Some(r"\\server\share\games\hades\".to_string())
        );
        assert_eq!(
            normalize_dir_prefix("//?/Unc/Server/Share/Games/Hades"),
            Some(r"\\server\share\games\hades\".to_string())
        );
        let prefix = normalize_dir_prefix(r"\\?\UNC\Server\Share\Games\Hades").unwrap();
        assert!(is_path_in_directory(
            r"\\server\share\games\hades\Hades.exe",
            &prefix
        ));
        assert!(is_path_in_directory(
            r"\\?\unc\server\share\games\hades\bin\Hades.exe",
            &prefix
        ));
    }

    #[test]
    fn is_safe_monitor_dir_rejects_roots_and_shallow_dirs() {
        assert!(!is_safe_monitor_dir(""));
        assert!(!is_safe_monitor_dir(r"C:\"));
        assert!(!is_safe_monitor_dir(r"C:\Windows"));
        assert!(!is_safe_monitor_dir(r"C:\Program Files"));
        assert!(!is_safe_monitor_dir(r"C:\Games"));
        assert!(!is_safe_monitor_dir(r"\\?\C:\Windows\"));
        assert!(!is_safe_monitor_dir("/"));
        assert!(!is_safe_monitor_dir("/games"));
        assert!(!is_safe_monitor_dir(r"\\server\share\games"));

        assert!(is_safe_monitor_dir(r"C:\Games\Hades"));
        assert!(is_safe_monitor_dir(r"C:\Program Files (x86)\Steam\steamapps\common\Hades"));
        assert!(is_safe_monitor_dir("/games/hades"));
        assert!(is_safe_monitor_dir(r"\\?\UNC\server\share\games\hades"));
    }

    #[test]
    fn step_process_tree_with_times_prunes_unverifiable_and_backfills_none() {
        // 1. Some(orig) PID whose creation time returns None must be pruned and not adopt children.
        let mut tracked = HashMap::from([(100u32, Some(1000u64))]);
        let snap = vec![(100, 10), (200, 100)];
        let times = |pid| match pid {
            100 => None,
            200 => Some(2000),
            _ => None,
        };
        assert!(!step_process_tree_with_times(&mut tracked, &snap, times));
        assert!(tracked.is_empty());

        // 2. None creation time entry is retried and backfilled on subsequent ticks.
        let mut tracked = HashMap::from([(300u32, None)]);
        let snap2 = vec![(300, 10)];
        let times_none = |_| None;
        assert!(step_process_tree_with_times(&mut tracked, &snap2, times_none));
        assert_eq!(tracked.get(&300), Some(&None));

        let times_ready = |pid| if pid == 300 { Some(3333) } else { None };
        assert!(step_process_tree_with_times(&mut tracked, &snap2, times_ready));
        assert_eq!(tracked.get(&300), Some(&Some(3333)));
    }
}
