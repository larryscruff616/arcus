//! Background game session and playtime tracker.
//!
//! Monitors either a spawned process PID directly or (for URI-launched store
//! games) executables running out of the game's `install_dir` via Windows
//! ToolHelp snapshots. When the game exits, writes a `play_sessions` row and
//! updates `games.total_playtime_sec` and `games.last_played_at`.

use chrono::Utc;
use rusqlite::{params, Connection};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use uuid::Uuid;

/// Spawns a background thread that monitors the launched game until exit and
/// persists the resulting play session to SQLite.
pub fn track_game_session(
    game_id: String,
    source_id: String,
    pid: Option<u32>,
    install_dir: Option<String>,
    db_path: PathBuf,
) {
    std::thread::Builder::new()
        .name(format!("arcus-tracker-{game_id}"))
        .spawn(move || {
            let started_at = Utc::now();
            let start_instant = Instant::now();

            monitor_until_exit(pid, install_dir.as_deref());

            let duration_sec = start_instant.elapsed().as_secs() as i64;
            let ended_at = Utc::now();

            if duration_sec >= 1 {
                if let Err(err) = record_play_session(
                    &db_path,
                    &game_id,
                    &source_id,
                    &started_at.to_rfc3339(),
                    &ended_at.to_rfc3339(),
                    duration_sec,
                ) {
                    eprintln!("[arcus::process_tracker] failed to record session: {err}");
                }
            }
        })
        .ok();
}

/// Persists a finished play session row and increments the parent game's totals.
pub fn record_play_session(
    db_path: &PathBuf,
    game_id: &str,
    source_id: &str,
    started_at: &str,
    ended_at: &str,
    duration_sec: i64,
) -> Result<(), String> {
    let conn = Connection::open(db_path).map_err(|e| format!("Failed to open SQLite db: {e}"))?;
    let session_id = Uuid::new_v4().to_string();

    conn.execute(
        "INSERT INTO play_sessions (id, game_id, source_id, started_at, ended_at, duration_sec)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![session_id, game_id, source_id, started_at, ended_at, duration_sec],
    )
    .map_err(|e| format!("Failed to insert play_sessions row: {e}"))?;

    conn.execute(
        "UPDATE games
         SET total_playtime_sec = total_playtime_sec + ?1,
             last_played_at = ?2
         WHERE id = ?3",
        params![duration_sec, ended_at, game_id],
    )
    .map_err(|e| format!("Failed to update game playtime: {e}"))?;

    Ok(())
}

#[cfg(target_os = "windows")]
fn monitor_until_exit(pid: Option<u32>, install_dir: Option<&str>) {
    let poll = Duration::from_secs(2);
    let normalized_dir = install_dir
        .map(|d| d.trim().trim_end_matches(['\\', '/']).to_lowercase())
        .filter(|d| !d.is_empty());

    // 1. If we have a direct child PID, monitor it until it exits.
    if let Some(target_pid) = pid {
        while is_pid_running_win(target_pid) {
            std::thread::sleep(poll);
        }
        // In case the spawned executable was a launcher stub, check briefly if
        // anything else is still running out of `install_dir`.
        if let Some(ref dir) = normalized_dir {
            let grace_deadline = Instant::now() + Duration::from_secs(10);
            let mut found_in_dir = false;
            while Instant::now() < grace_deadline {
                if has_process_in_dir_win(dir) {
                    found_in_dir = true;
                    break;
                }
                std::thread::sleep(Duration::from_secs(1));
            }
            if found_in_dir {
                while has_process_in_dir_win(dir) {
                    std::thread::sleep(poll);
                }
            }
        }
        return;
    }

    // 2. For URI-launched games, wait up to 90s for an executable from
    //    `install_dir` to appear, then track until all matching processes exit.
    if let Some(ref dir) = normalized_dir {
        let wait_deadline = Instant::now() + Duration::from_secs(90);
        let mut saw_game = false;
        while Instant::now() < wait_deadline {
            if has_process_in_dir_win(dir) {
                saw_game = true;
                break;
            }
            std::thread::sleep(poll);
        }
        if saw_game {
            while has_process_in_dir_win(dir) {
                std::thread::sleep(poll);
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn is_pid_running_win(target_pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut found = false;
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                if entry.th32ProcessID == target_pid {
                    found = true;
                    break;
                }
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
        found
    }
}

#[cfg(target_os = "windows")]
fn has_process_in_dir_win(normalized_dir: &str) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Module32FirstW, Process32FirstW, Process32NextW, MODULEENTRY32W,
        PROCESSENTRY32W, TH32CS_SNAPMODULE, TH32CS_SNAPMODULE32, TH32CS_SNAPPROCESS,
    };

    fn wide_buf_to_string(buf: &[u16]) -> String {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..len])
    }

    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut found = false;
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                let pid = entry.th32ProcessID;
                if pid != 0 {
                    let mod_snap =
                        CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid);
                    if mod_snap != INVALID_HANDLE_VALUE {
                        let mut mod_entry: MODULEENTRY32W = std::mem::zeroed();
                        mod_entry.dwSize = std::mem::size_of::<MODULEENTRY32W>() as u32;
                        if Module32FirstW(mod_snap, &mut mod_entry) != 0 {
                            let exe_path = wide_buf_to_string(&mod_entry.szExePath).to_lowercase();
                            if exe_path.starts_with(normalized_dir) {
                                found = true;
                            }
                        }
                        CloseHandle(mod_snap);
                    }
                }
                if found || Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
        found
    }
}

#[cfg(not(target_os = "windows"))]
fn monitor_until_exit(pid: Option<u32>, _install_dir: Option<&str>) {
    if let Some(target_pid) = pid {
        let proc_dir = format!("/proc/{target_pid}");
        while std::path::Path::new(&proc_dir).exists() {
            std::thread::sleep(Duration::from_secs(1));
        }
    }
}
