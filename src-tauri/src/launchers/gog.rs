//! GOG Galaxy adapter: disk-verified Windows Registry scanner (`GOG.com\Games`
//! and `Uninstall\<id>_is1` entries) plus paginated GOG OAuth owned-library fetch.

use crate::credentials;
use crate::models::{DiscoveredGame, GameSource};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[cfg(target_os = "windows")]
fn detect_galaxy_exe() -> Option<PathBuf> {
    use std::path::Path;
    use winreg::enums::HKEY_LOCAL_MACHINE;
    use winreg::RegKey;

    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    for sub_path in [
        r"SOFTWARE\WOW6432Node\GOG.com\GalaxyClient\paths",
        r"SOFTWARE\GOG.com\GalaxyClient\paths",
    ] {
        if let Ok(key) = hklm.open_subkey(sub_path) {
            if let Ok(client_dir) = key.get_value::<String, _>("client") {
                let candidate = Path::new(client_dir.trim()).join("GalaxyClient.exe");
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn is_galaxy_running() -> bool {
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    Command::new("tasklist")
        .args(["/FI", "IMAGENAME eq GalaxyClient.exe", "/NH"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|out| {
            String::from_utf8_lossy(&out.stdout)
                .to_ascii_lowercase()
                .contains("galaxyclient.exe")
        })
        .unwrap_or(false)
}

#[cfg(target_os = "windows")]
fn lookup_registry_game_info(game_id: &str) -> Option<(String, Option<String>, Option<String>)> {
    use winreg::enums::HKEY_LOCAL_MACHINE;
    use winreg::RegKey;

    let target = game_id.trim();
    if target.is_empty() {
        return None;
    }

    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    for base in [
        r"SOFTWARE\WOW6432Node\GOG.com\Games",
        r"SOFTWARE\GOG.com\Games",
    ] {
        let Ok(games_key) = hklm.open_subkey(base) else {
            continue;
        };
        if let Ok(sub) = games_key.open_subkey(target) {
            if let Ok(install_dir) = sub.get_value::<String, _>("path") {
                let dir_clean = install_dir.trim().trim_end_matches(['\\', '/']).to_string();
                if !dir_clean.is_empty() {
                    let exe_path = sub
                        .get_value::<String, _>("exe")
                        .ok()
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty());
                    let launch_args = sub
                        .get_value::<String, _>("launchParam")
                        .ok()
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty());
                    return Some((dir_clean, exe_path, launch_args));
                }
            }
        }
        for subkey_name in games_key.enum_keys().flatten() {
            if subkey_name.to_ascii_uppercase().starts_with("GOGPACK") {
                continue;
            }
            let Ok(sub) = games_key.open_subkey(&subkey_name) else {
                continue;
            };
            let reg_gid = sub
                .get_value::<String, _>("gameID")
                .unwrap_or_else(|_| subkey_name.clone());
            if reg_gid.trim() != target {
                continue;
            }
            if let Ok(install_dir) = sub.get_value::<String, _>("path") {
                let dir_clean = install_dir.trim().trim_end_matches(['\\', '/']).to_string();
                if !dir_clean.is_empty() {
                    let exe_path = sub
                        .get_value::<String, _>("exe")
                        .ok()
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty());
                    let launch_args = sub
                        .get_value::<String, _>("launchParam")
                        .ok()
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty());
                    return Some((dir_clean, exe_path, launch_args));
                }
            }
        }
    }
    None
}

/// Triggers installation of a GOG game via GOG Galaxy client (on Windows) or protocol URI.
pub fn install_game(game_id: &str) -> Result<(), String> {
    let gid = game_id.trim();
    if gid.is_empty() {
        return Err("Missing GOG game ID for install.".to_string());
    }
    let galaxy_uri = format!("goggalaxy://openGameView/{gid}");

    #[cfg(target_os = "windows")]
    {
        use std::process::Command;

        if let Some(exe) = detect_galaxy_exe() {
            let gid = gid.to_string();
            std::thread::spawn(move || {
                use std::path::PathBuf;
                use std::time::{Duration, Instant};

                let lock_file: Option<PathBuf> = std::env::var_os("ProgramData").map(|pd| {
                    PathBuf::from(pd)
                        .join("GOG.com")
                        .join("Galaxy")
                        .join("lock-files")
                        .join("GOG Galaxy Notifications Renderer.exe.lock")
                });

                if !is_galaxy_running() {
                    let baseline_mtime = lock_file
                        .as_ref()
                        .and_then(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
                    if let Err(e) = Command::new(&exe).arg("/launchViaAutostart").spawn() {
                        eprintln!("[arcus][gog] failed to start GOG Galaxy autostart: {e}");
                    }

                    let has_lock_dir = lock_file
                        .as_ref()
                        .and_then(|p| p.parent())
                        .map(|d| d.exists())
                        .unwrap_or(false);

                    if has_lock_dir {
                        if let Some(ref lf) = lock_file {
                            let deadline = Instant::now() + Duration::from_secs(15);
                            while Instant::now() < deadline {
                                std::thread::sleep(Duration::from_millis(400));
                                let current_mtime =
                                    std::fs::metadata(lf).and_then(|m| m.modified()).ok();
                                let ready = match (baseline_mtime, current_mtime) {
                                    (Some(base), Some(cur)) => cur > base,
                                    (None, Some(_)) => true,
                                    _ => false,
                                };
                                if ready {
                                    break;
                                }
                            }
                        }
                    } else {
                        std::thread::sleep(Duration::from_millis(3500));
                    }
                }

                if let Err(e) = Command::new(&exe)
                    .args([format!("/gameId={gid}"), "/command=installGame".to_string()])
                    .spawn()
                {
                    eprintln!("[arcus][gog] failed to invoke GOG Galaxy install for '{gid}': {e}");
                }
            });
            return Ok(());
        }
    }

    crate::launchers::open_uri(&galaxy_uri)
        .or_else(|_| crate::launchers::open_uri("https://www.gog.com/account"))
}

/// Primary playable task parsed from a `goggame-{id}.info` manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GogPlayTask {
    File {
        path: PathBuf,
        working_dir: PathBuf,
        args: Vec<String>,
    },
    Url(String),
}

fn is_abs_path(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.starts_with(r"\\") {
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

fn is_allowed_gog_url(link: &str) -> bool {
    let lower = link.trim().to_ascii_lowercase();
    lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("goggalaxy://")
}

fn normalize_lexical(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => out.push(p.as_os_str()),
            Component::RootDir => out.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(n) => out.push(n),
        }
    }
    out
}

fn is_path_within_dir(path: &Path, base: &Path) -> bool {
    if let (Ok(canon_path), Ok(canon_base)) = (path.canonicalize(), base.canonicalize()) {
        return canon_path.starts_with(&canon_base);
    }
    let norm_path = normalize_lexical(path);
    let norm_base = normalize_lexical(base);
    norm_path.starts_with(&norm_base)
}

fn join_rel(base: &Path, rel: &str) -> PathBuf {
    let normalized = rel.trim().replace('\\', "/");
    let mut out = base.to_path_buf();
    for part in normalized.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            out.pop();
        } else {
            out.push(part);
        }
    }
    out
}

/// Parses the primary `playTasks` entry from a `goggame-{id}.info` JSON document.
pub fn parse_gog_primary_play_task(info_json: &str, install_dir: &Path) -> Option<GogPlayTask> {
    let clean = info_json.trim_start_matches('\u{feff}');
    let val = serde_json::from_str::<serde_json::Value>(clean).ok()?;
    let tasks = val.get("playTasks")?.as_array()?;
    if tasks.is_empty() {
        return None;
    }

    let is_hidden = |t: &serde_json::Value| {
        t.get("isHidden")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    };
    let is_primary = |t: &serde_json::Value| {
        t.get("isPrimary")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    };
    let category_lower = |t: &serde_json::Value| {
        t.get("category")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase()
    };
    let task_type_lower = |t: &serde_json::Value| {
        t.get("type")
            .and_then(|v| v.as_str())
            .unwrap_or("FileTask")
            .trim()
            .to_ascii_lowercase()
    };

    let selected = tasks
        .iter()
        .find(|t| is_primary(t) && !is_hidden(t))
        .or_else(|| {
            tasks.iter().find(|t| {
                !is_hidden(t) && !matches!(category_lower(t).as_str(), "document" | "tool")
            })
        })
        .or_else(|| {
            tasks
                .iter()
                .find(|t| !is_hidden(t) && task_type_lower(t) == "filetask")
        })
        .or_else(|| tasks.iter().find(|t| !is_hidden(t)))?;

    if task_type_lower(selected) == "urltask" {
        let link = selected
            .get("link")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty() && is_allowed_gog_url(s))?;
        return Some(GogPlayTask::Url(link.to_string()));
    }

    let raw_path = selected
        .get("path")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let raw_wd = selected
        .get("workingDir")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    let raw_args = selected
        .get("arguments")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");

    let norm_path = raw_path.replace('\\', "/").to_ascii_lowercase();
    let norm_wd = raw_wd
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_ascii_lowercase();

    let (full_exe, full_working_dir) = if !norm_wd.is_empty() {
        let wd = if is_abs_path(raw_wd) {
            PathBuf::from(raw_wd)
        } else {
            join_rel(install_dir, raw_wd)
        };
        let exe = if is_abs_path(raw_path) {
            PathBuf::from(raw_path)
        } else if norm_path == norm_wd || norm_path.starts_with(&format!("{norm_wd}/")) {
            join_rel(install_dir, raw_path)
        } else {
            let from_install = join_rel(install_dir, raw_path);
            let from_wd = join_rel(&wd, raw_path);
            if !from_install.exists() && from_wd.exists() {
                from_wd
            } else {
                from_install
            }
        };
        (exe, wd)
    } else {
        let exe = if is_abs_path(raw_path) {
            PathBuf::from(raw_path)
        } else {
            join_rel(install_dir, raw_path)
        };
        let wd = exe
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| install_dir.to_path_buf());
        (exe, wd)
    };

    if !is_path_within_dir(&full_exe, install_dir)
        || !is_path_within_dir(&full_working_dir, install_dir)
    {
        return None;
    }

    let args = if raw_args.is_empty() {
        Vec::new()
    } else {
        crate::launchers::split_args(raw_args)
    };

    Some(GogPlayTask::File {
        path: full_exe,
        working_dir: full_working_dir,
        args,
    })
}

/// Launches a GOG game directly via `goggame-{id}.info` / executable (default, no Galaxy),
/// or optionally via GOG Galaxy when `launch_via_galaxy` is enabled and Galaxy is installed.
pub fn launch_game(
    source: &GameSource,
    launch_via_galaxy: bool,
    skip_launchers: bool,
) -> Result<Option<u32>, String> {
    let gid = source
        .external_app_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    #[cfg(target_os = "windows")]
    let reg_info = gid.and_then(lookup_registry_game_info);
    #[cfg(not(target_os = "windows"))]
    let reg_info: Option<(String, Option<String>, Option<String>)> = None;

    let install_dir = source
        .install_dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| reg_info.as_ref().map(|(d, _, _)| d.clone()));

    if launch_via_galaxy {
        #[cfg(target_os = "windows")]
        if let (Some(galaxy_exe), Some(game_id)) = (detect_galaxy_exe(), gid) {
            use std::process::Command;
            let mut cmd_args = vec![
                "/launchViaAutostart".to_string(),
                format!("/gameId={game_id}"),
                "/command=runGame".to_string(),
            ];
            if let Some(ref dir) = install_dir {
                cmd_args.push(format!("/path={dir}"));
            }
            Command::new(&galaxy_exe)
                .args(&cmd_args)
                .spawn()
                .map_err(|e| format!("Failed to launch GOG Galaxy: {e}"))?;
            return Ok(None);
        }
    }

    // Default: Direct launch without GOG Galaxy.
    if let (Some(game_id), Some(ref dir)) = (gid, &install_dir) {
        let install_dir_path = Path::new(dir);
        let info_path = install_dir_path.join(format!("goggame-{game_id}.info"));
        if info_path.is_file() {
            if let Ok(info_json) = std::fs::read_to_string(&info_path) {
                if let Some(task) = parse_gog_primary_play_task(&info_json, install_dir_path) {
                    match task {
                        GogPlayTask::Url(u) => {
                            return crate::launchers::open_uri(&u).map(|_| None);
                        }
                        GogPlayTask::File {
                            path,
                            working_dir,
                            mut args,
                        } => {
                            if let Some(user_args) = source
                                .launch_args
                                .as_deref()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                            {
                                args.extend(crate::launchers::split_args(user_args));
                            }
                            let (target_exe, target_dir, target_args) = if skip_launchers {
                                let plan = crate::launchers::sublauncher::apply_direct_skip(
                                    &path,
                                    Some(&working_dir),
                                    Some(install_dir_path),
                                    args,
                                );
                                (plan.exe, plan.working_dir, plan.args)
                            } else {
                                (path, Some(working_dir), args)
                            };
                            let mut cmd = std::process::Command::new(&target_exe);
                            if let Some(ref wd) = target_dir {
                                if wd.is_dir() {
                                    cmd.current_dir(wd);
                                }
                            }
                            if !target_args.is_empty() {
                                cmd.args(&target_args);
                            }
                            let child = cmd.spawn().map_err(|e| {
                                format!(
                                    "Failed to launch GOG executable '{}': {e}",
                                    target_exe.display()
                                )
                            })?;
                            return Ok(Some(child.id()));
                        }
                    }
                }
            }
        }
    }

    // Fallback: explicit source.executable_path or registry `exe`.
    let fallback_exe = source
        .executable_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| reg_info.as_ref().and_then(|(_, e, _)| e.clone()));

    if let Some(exe_str) = fallback_exe {
        let exe_path = PathBuf::from(&exe_str);
        if exe_path.is_file() || cfg!(target_os = "windows") {
            let install_dir_path = install_dir.as_deref().map(Path::new);
            let working_dir = install_dir_path
                .map(Path::to_path_buf)
                .or_else(|| {
                    exe_path
                        .parent()
                        .filter(|p| !p.as_os_str().is_empty())
                        .map(Path::to_path_buf)
                });
            let mut args = Vec::new();
            if let Some(ref reg_args) = reg_info.as_ref().and_then(|(_, _, a)| a.clone()) {
                args.extend(crate::launchers::split_args(reg_args));
            }
            if let Some(user_args) = source
                .launch_args
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                args.extend(crate::launchers::split_args(user_args));
            }
            let (target_exe, target_dir, target_args) = if skip_launchers {
                let plan = crate::launchers::sublauncher::apply_direct_skip(
                    &exe_path,
                    working_dir.as_deref(),
                    install_dir_path,
                    args,
                );
                (plan.exe, plan.working_dir, plan.args)
            } else {
                (exe_path, working_dir, args)
            };
            let mut cmd = std::process::Command::new(&target_exe);
            if let Some(ref wd) = target_dir {
                if wd.is_dir() {
                    cmd.current_dir(wd);
                }
            }
            if !target_args.is_empty() {
                cmd.args(&target_args);
            }
            let child = cmd.spawn().map_err(|e| {
                format!(
                    "Failed to launch GOG executable '{}': {e}",
                    target_exe.display()
                )
            })?;
            return Ok(Some(child.id()));
        }
    }

    Err(
        "GOG game executable not found on disk. Verify the install folder or reinstall the game."
            .to_string(),
    )
}

/// Scans installed GOG games locally without any network requests.
pub fn scan_installed_local() -> Vec<DiscoveredGame> {
    scan_installed_registry()
}

/// Checks whether a specific GOG game ID is currently installed locally.
pub fn check_installed_game(game_id: &str) -> Option<DiscoveredGame> {
    let target = game_id.trim();
    if target.is_empty() {
        return None;
    }
    scan_installed_local()
        .into_iter()
        .find(|g| g.external_app_id.as_deref() == Some(target))
}

/// Triggers uninstallation of a GOG game using its local Inno Setup uninstaller,
/// Windows Uninstall registry entry, or GOG Galaxy protocol URI fallback.
pub fn uninstall_game(game_id: Option<&str>, install_dir: Option<&str>) -> Result<(), String> {
    if let Some(dir) = install_dir.map(str::trim).filter(|s| !s.is_empty()) {
        let dir_path = std::path::Path::new(dir);
        if dir_path.is_dir() {
            for name in ["unins000.exe", "unins001.exe"] {
                let unins = dir_path.join(name);
                if unins.is_file() {
                    std::process::Command::new(&unins)
                        .spawn()
                        .map_err(|e| format!("Failed to launch GOG uninstaller {}: {e}", unins.display()))?;
                    return Ok(());
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    if let Some(gid) = game_id.map(str::trim).filter(|s| !s.is_empty()) {
        use std::process::Command;
        use winreg::enums::HKEY_LOCAL_MACHINE;
        use winreg::RegKey;

        let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
        for base in [
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ] {
            let key_path = format!(r"{base}\{gid}_is1");
            if let Ok(sub) = hklm.open_subkey(&key_path) {
                if let Ok(uninstall_str) = sub.get_value::<String, _>("UninstallString") {
                    if let Some((exe, args)) = crate::launchers::parse_command_string(&uninstall_str) {
                        Command::new(&exe)
                            .args(&args)
                            .spawn()
                            .map_err(|e| format!("Failed to run GOG uninstaller '{exe}': {e}"))?;
                        return Ok(());
                    }
                }
            }
        }
    }

    if let Some(gid) = game_id.map(str::trim).filter(|s| !s.is_empty()) {
        return crate::launchers::open_uri(&format!("goggalaxy://openGameView/{gid}"));
    }

    Err("Unable to uninstall GOG game: no uninstaller found and no GOG game ID configured.".to_string())
}

/// Scans installed GOG games and optionally fetches the owned library via OAuth.
pub async fn scan(include_owned: bool) -> Result<Vec<DiscoveredGame>, String> {
    let mut games_by_id: HashMap<String, DiscoveredGame> = HashMap::new();

    for game in scan_installed_registry() {
        if let Some(ref id) = game.external_app_id {
            games_by_id.insert(id.clone(), game);
        }
    }

    if include_owned {
        let access_opt = credentials::get_secret("gog_access_token")
            .ok()
            .flatten()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let refresh_opt = credentials::get_secret("gog_refresh_token")
            .ok()
            .flatten()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let (token_to_use, effective_refresh) = match (access_opt, refresh_opt) {
            (Some(tok), rt) => (Some(tok), rt),
            (None, Some(rt)) => match refresh_gog_token(&rt).await {
                Ok((new_access, new_refresh)) => (Some(new_access), Some(new_refresh)),
                Err(e) => {
                    eprintln!("[arcus][gog] token refresh failed during scan: {e}");
                    (None, Some(rt))
                }
            },
            (None, None) => (None, None),
        };

        if let Some(tok) = token_to_use {
            match fetch_owned_games(&tok, effective_refresh.as_deref()).await {
                Ok(owned) => {
                    for g in owned {
                        if let Some(ref id) = g.external_app_id {
                            games_by_id.entry(id.clone()).or_insert(g);
                        }
                    }
                }
                Err(e) => {
                    eprintln!("[arcus][gog] owned library sync failed (keeping installed games): {e}");
                }
            }
        }
    }

    let mut out: Vec<DiscoveredGame> = games_by_id.into_values().collect();
    out.sort_by_key(|a| a.title.to_lowercase());
    Ok(out)
}

/// Inspects a `goggame-<id>.info` JSON document to determine whether it represents
/// a playable base game rather than a DLC, expansion, or bonus pack.
pub fn parse_gog_info_is_base_game(info_json: &str, expected_game_id: &str) -> bool {
    let clean = info_json.trim_start_matches('\u{feff}');
    let Ok(val) = serde_json::from_str::<serde_json::Value>(clean) else {
        return false;
    };

    // Must have a non-empty `playTasks` array.
    let has_play_tasks = val
        .get("playTasks")
        .and_then(|v| v.as_array())
        .map(|arr| !arr.is_empty())
        .unwrap_or(false);
    if !has_play_tasks {
        return false;
    }

    let json_game_id = val
        .get("gameId")
        .and_then(|v| {
            v.as_str()
                .map(|s| s.trim().to_string())
                .or_else(|| v.as_u64().map(|n| n.to_string()))
        })
        .unwrap_or_default();

    let root_game_id = val
        .get("rootGameId")
        .and_then(|v| {
            v.as_str()
                .map(|s| s.trim().to_string())
                .or_else(|| v.as_u64().map(|n| n.to_string()))
        })
        .unwrap_or_default();

    if !root_game_id.is_empty() {
        let compare_id = if !json_game_id.is_empty() {
            json_game_id.as_str()
        } else {
            expected_game_id.trim()
        };
        if !compare_id.is_empty() && root_game_id != compare_id {
            return false;
        }
    }

    true
}

/// Returns `true` if a GOG catalog entry looks like DLC, a soundtrack, artbook,
/// bonus pack, or other non-base-game item.
pub fn is_gog_dlc_or_non_game(title: &str, game_type: Option<&str>) -> bool {
    if let Some(t) = game_type {
        let trimmed = t.trim();
        if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("game") {
            return true;
        }
    }

    let lower = title.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return true;
    }

    let phrase_patterns = [
        "soundtrack",
        "original score",
        "artbook",
        "art book",
        "wallpaper",
        "season pass",
        "expansion pass",
        "bonus content",
        "bonus pack",
        "goodies",
        "digital goodies",
        "game manual",
        "digital manual",
        "pdf manual",
        "demo",
        "dlc pack",
        "dlc -",
        "- dlc",
    ];
    if phrase_patterns.iter().any(|p| {
        if *p == "demo" {
            lower
                .split(|c: char| !c.is_ascii_alphanumeric())
                .any(|tok| tok == *p)
        } else {
            lower.contains(p)
        }
    }) {
        return true;
    }

    // Token-level checks for short acronyms/words like OST and DLC (avoid "mod" to preserve Garry's Mod).
    lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|tok| matches!(tok, "ost" | "dlc"))
}

/// Resolves and disk-verifies a GOG install candidate directory.
/// Returns `Some((resolved_exe_path, resolved_launch_args))` only when the
/// entry is a playable base game AND (either its primary play task is a URLTask
/// or its resolved executable actually exists on disk).
pub fn resolve_installed_gog_entry(
    dir_path: &Path,
    gid: &str,
    title: &str,
    registry_exe: Option<&str>,
    _registry_args: Option<&str>,
) -> Option<(Option<String>, Option<String>)> {
    if !dir_path.is_dir() {
        return None;
    }

    let mut exe_path = registry_exe
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let info_path = dir_path.join(format!("goggame-{gid}.info"));
    if info_path.is_file() {
        let info_json = std::fs::read_to_string(&info_path).ok()?;
        if !parse_gog_info_is_base_game(&info_json, gid) {
            return None;
        }
        let primary_task = parse_gog_primary_play_task(&info_json, dir_path);
        if matches!(primary_task, Some(GogPlayTask::Url(_))) {
            return Some((exe_path, None));
        }
        let exe_missing = exe_path
            .as_deref()
            .map(|p| !Path::new(p.trim()).is_file())
            .unwrap_or(true);
        if exe_missing {
            if let Some(GogPlayTask::File { path, .. }) = primary_task {
                exe_path = Some(path.to_string_lossy().to_string());
            }
        }
        // Require the resolved executable to actually exist on disk so a
        // staging/downloading folder that already has goggame-<id>.info is not
        // marked installed prematurely.
        let has_real_exe = exe_path
            .as_deref()
            .map(|p| Path::new(p.trim()).is_file())
            .unwrap_or(false);
        if !has_real_exe {
            return None;
        }
    } else {
        let has_real_exe = exe_path
            .as_deref()
            .map(|p| Path::new(p.trim()).is_file())
            .unwrap_or(false);
        if !has_real_exe || is_gog_dlc_or_non_game(title, None) {
            return None;
        }
    }

    // Leave launch_args as None so it stores user-added overrides only;
    // gog::launch_game re-reads goggame-{id}.info / registry launchParam directly.
    Some((exe_path, None))
}

#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
fn parse_display_icon_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let without_idx = match trimmed.rsplit_once(',') {
        Some((path, idx))
            if idx
                .trim()
                .strip_prefix('-')
                .unwrap_or(idx.trim())
                .chars()
                .all(|c| c.is_ascii_digit())
                && !idx.trim().is_empty() =>
        {
            path
        }
        _ => trimmed,
    };
    let cleaned = without_idx.trim().trim_matches('"').trim();
    if cleaned.is_empty() {
        return None;
    }
    let lower = cleaned.to_ascii_lowercase();
    if lower.ends_with(".exe") || lower.ends_with(".bat") || lower.ends_with(".cmd") {
        Some(cleaned.to_string())
    } else {
        None
    }
}

#[cfg(target_os = "windows")]
fn scan_installed_registry() -> Vec<DiscoveredGame> {
    use regex::Regex;
    use std::sync::OnceLock;
    use winreg::enums::HKEY_LOCAL_MACHINE;
    use winreg::RegKey;

    static UNINSTALL_ID_RE: OnceLock<Regex> = OnceLock::new();
    let uninstall_re = UNINSTALL_ID_RE.get_or_init(|| Regex::new(r"^(\d+)_is1$").unwrap());

    let mut games_by_id: HashMap<String, DiscoveredGame> = HashMap::new();
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);

    let mut consider_entry =
        |game_id: String,
         title: String,
         install_dir: String,
         exe_path: Option<String>,
         launch_args: Option<String>| {
            let gid = game_id.trim().to_string();
            let title_clean = title.trim().to_string();
            let dir_clean = install_dir.trim().trim_end_matches(['\\', '/']).to_string();
            if gid.is_empty() || title_clean.is_empty() || dir_clean.is_empty() {
                return;
            }
            if games_by_id.contains_key(&gid) {
                return;
            }
            let dir_path = Path::new(&dir_clean);
            let Some((exe_path, launch_args)) = resolve_installed_gog_entry(
                dir_path,
                &gid,
                &title_clean,
                exe_path.as_deref(),
                launch_args.as_deref(),
            ) else {
                return;
            };

            games_by_id.insert(
                gid.clone(),
                DiscoveredGame {
                    title: title_clean,
                    launcher_type: "gog".to_string(),
                    external_app_id: Some(gid.clone()),
                    edition_label: None,
                    platform_label: "PC".to_string(),
                    emulator_id: None,
                    emulator_profile_id: None,
                    multi_disc_group_key: None,
                    rom_path: None,
                    install_dir: Some(dir_clean),
                    executable_path: exe_path.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
                    launch_uri: None,
                    install_uri: Some(format!("goggalaxy://openGameView/{gid}")),
                    launch_args: launch_args.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
                    is_installed: true,
                    install_size_bytes: None,
                    release_date: None,
                    controller_support: None,
                },
            );
        };

    // 1) GOG.com\Games keys (WOW6432Node and native 64-bit)
    for sub_path in [
        r"SOFTWARE\WOW6432Node\GOG.com\Games",
        r"SOFTWARE\GOG.com\Games",
    ] {
        let Ok(games_key) = hklm.open_subkey(sub_path) else {
            continue;
        };
        for subkey_name in games_key.enum_keys().flatten() {
            if subkey_name.to_ascii_uppercase().starts_with("GOGPACK") {
                continue;
            }
            let Ok(sub) = games_key.open_subkey(&subkey_name) else {
                continue;
            };
            let game_id = sub
                .get_value::<String, _>("gameID")
                .unwrap_or_else(|_| subkey_name.clone());
            let title = sub
                .get_value::<String, _>("gameName")
                .or_else(|_| sub.get_value::<String, _>("productName"))
                .unwrap_or_default();
            let Ok(install_dir) = sub.get_value::<String, _>("path") else {
                continue;
            };
            let exe_path = sub
                .get_value::<String, _>("exe")
                .ok()
                .filter(|s| !s.trim().is_empty());
            let launch_args = sub
                .get_value::<String, _>("launchParam")
                .ok()
                .filter(|s| !s.trim().is_empty());
            consider_entry(game_id, title, install_dir, exe_path, launch_args);
        }
    }

    // 2) Windows Uninstall keys matching ^(\d+)_is1 with Publisher == "GOG.com"
    for sub_path in [
        r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
    ] {
        let Ok(uninstall_key) = hklm.open_subkey(sub_path) else {
            continue;
        };
        for subkey_name in uninstall_key.enum_keys().flatten() {
            let Some(caps) = uninstall_re.captures(&subkey_name) else {
                continue;
            };
            let game_id = caps[1].to_string();
            let Ok(sub) = uninstall_key.open_subkey(&subkey_name) else {
                continue;
            };
            let publisher = sub
                .get_value::<String, _>("Publisher")
                .unwrap_or_default();
            if !publisher.trim().eq_ignore_ascii_case("GOG.com") {
                continue;
            }
            let title = sub
                .get_value::<String, _>("DisplayName")
                .unwrap_or_default();
            let Ok(install_dir) = sub.get_value::<String, _>("InstallLocation") else {
                continue;
            };
            let exe_path = sub
                .get_value::<String, _>("DisplayIcon")
                .ok()
                .and_then(|s| parse_display_icon_path(&s));
            consider_entry(game_id, title, install_dir, exe_path, None);
        }
    }

    games_by_id.into_values().collect()
}

#[cfg(not(target_os = "windows"))]
fn scan_installed_registry() -> Vec<DiscoveredGame> {
    Vec::new()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GogFilteredProductsResponse {
    total_pages: Option<u32>,
    products: Option<Vec<GogFilteredProduct>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GogFilteredProduct {
    id: Option<serde_json::Value>,
    title: Option<String>,
    slug: Option<String>,
    url: Option<String>,
    release_date: Option<serde_json::Value>,
    is_game: Option<bool>,
}

/// Parses a single page of GOG's `getFilteredProducts` JSON response into
/// `(games, total_pages)`, filtering out non-game / DLC / soundtrack items.
pub fn parse_filtered_products_page(json_str: &str) -> Result<(Vec<DiscoveredGame>, u32), String> {
    let body: GogFilteredProductsResponse = serde_json::from_str(json_str)
        .map_err(|e| format!("Failed to parse GOG getFilteredProducts response: {e}"))?;
    let total_pages = body.total_pages.unwrap_or(1).max(1);
    let mut out = Vec::new();

    for p in body.products.unwrap_or_default() {
        if p.is_game == Some(false) {
            continue;
        }
        let id_str = p
            .id
            .and_then(|v| {
                v.as_u64()
                    .map(|n| n.to_string())
                    .or_else(|| v.as_str().map(|s| s.trim().to_string()))
            })
            .filter(|s| !s.is_empty());
        let Some(id_str) = id_str else {
            continue;
        };
        let title = p.title.unwrap_or_default().trim().to_string();
        if is_gog_dlc_or_non_game(&title, None) {
            continue;
        }
        let _ = (&p.slug, &p.url);
        let release_date = p.release_date.and_then(|v| {
            let raw = match v {
                serde_json::Value::String(s) => s,
                serde_json::Value::Object(map) => map
                    .get("date")
                    .and_then(|d| d.as_str())
                    .map(String::from)?,
                _ => return None,
            };
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return None;
            }
            crate::metadata::normalize_release_date_iso(trimmed).or_else(|| {
                if trimmed.len() == 4 && trimmed.bytes().all(|b| b.is_ascii_digit()) {
                    Some(trimmed.to_string())
                } else {
                    None
                }
            })
        });

        out.push(DiscoveredGame {
            title,
            launcher_type: "gog".to_string(),
            external_app_id: Some(id_str.clone()),
            edition_label: None,
            platform_label: "PC".to_string(),
            emulator_id: None,
            emulator_profile_id: None,
            multi_disc_group_key: None,
            rom_path: None,
            install_dir: None,
            executable_path: None,
            launch_uri: None,
            install_uri: Some(format!("goggalaxy://openGameView/{id_str}")),
            launch_args: None,
            is_installed: false,
            install_size_bytes: None,
            release_date,
            controller_support: None,
        });
    }

    Ok((out, total_pages))
}

#[derive(Deserialize)]
struct GogOwnedResponse {
    owned: Option<Vec<u64>>,
}

#[derive(Deserialize)]
struct GogProductDetail {
    id: Option<u64>,
    title: Option<String>,
    game_type: Option<String>,
}

const GOG_CLIENT_ID: &str = "46899977096215655";
const GOG_CLIENT_SECRET: &str =
    "9d85c43b1482497dbbce61f6e4aa173a433796eeae2ca8c5f6129f2dc4de46d9";
const MAX_GOG_PAGES: u32 = 200;

#[derive(Deserialize)]
struct GogTokenResponse {
    access_token: Option<String>,
    refresh_token: Option<String>,
}

async fn refresh_gog_token(refresh_token: &str) -> Result<(String, String), String> {
    let auth_gen = credentials::auth_generation("gog");
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {}", e.without_url()))?;

    let resp = client
        .get("https://auth.gog.com/token")
        .query(&[
            ("client_id", GOG_CLIENT_ID),
            ("client_secret", GOG_CLIENT_SECRET),
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
        ])
        .send()
        .await
        .map_err(|e| format!("GOG token refresh failed: {}", e.without_url()))?;
    if !resp.status().is_success() {
        return Err(format!("GOG token refresh returned HTTP {}", resp.status()));
    }
    let body: GogTokenResponse = resp
        .json()
        .await
        .map_err(|e| format!("Failed to parse GOG token response: {}", e.without_url()))?;
    let new_access = body
        .access_token
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "GOG token refresh did not return access_token".to_string())?;
    if credentials::auth_generation("gog") != auth_gen {
        return Err("GOG account was disconnected while refreshing token".to_string());
    }
    credentials::save_secret("gog_access_token", &new_access)
        .map_err(|e| format!("Failed to persist refreshed GOG access token: {e}"))?;
    let effective_refresh = if let Some(new_refresh) =
        body.refresh_token.filter(|s| !s.trim().is_empty())
    {
        credentials::save_secret("gog_refresh_token", &new_refresh)
            .map_err(|e| format!("Failed to persist rotated GOG refresh token: {e}"))?;
        new_refresh
    } else {
        refresh_token.to_string()
    };
    Ok((new_access, effective_refresh))
}

async fn send_gog_get_with_retry(
    client: &reqwest::Client,
    url: &str,
    bearer_token: Option<&str>,
) -> Result<reqwest::Response, String> {
    const MAX_ATTEMPTS: u32 = 3;
    for attempt in 0..MAX_ATTEMPTS {
        let mut req = client.get(url);
        if let Some(tok) = bearer_token {
            req = req.bearer_auth(tok);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| format!("GOG API request failed: {e}"))?;
        let status = resp.status();
        if (status == reqwest::StatusCode::TOO_MANY_REQUESTS || status.is_server_error())
            && attempt + 1 < MAX_ATTEMPTS
        {
            let delay_secs = crate::launchers::parse_retry_after_secs(resp.headers())
                .unwrap_or(1u64 << attempt);
            tokio::time::sleep(std::time::Duration::from_secs(delay_secs)).await;
            continue;
        }
        return Ok(resp);
    }
    Err("GOG API request exhausted retry attempts".to_string())
}

async fn fetch_owned_games(
    token: &str,
    refresh_token: Option<&str>,
) -> Result<Vec<DiscoveredGame>, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(25))
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {e}"))?;

    let mut active_token = token.to_string();
    let mut refreshed_once = false;

    // 1) Primary: paginated getFilteredProducts (mediaType=1 => games only)
    let mut collected = Vec::new();
    let mut primary_ok = false;
    let mut page: u32 = 1;
    let mut total_pages: u32 = 1;

    while page <= total_pages && page <= MAX_GOG_PAGES {
        let url = format!(
            "https://www.gog.com/account/getFilteredProducts?hiddenFlag=0&mediaType=1&page={page}&sortBy=title"
        );
        let mut resp = send_gog_get_with_retry(&client, &url, Some(&active_token)).await?;

        if resp.status() == reqwest::StatusCode::UNAUTHORIZED && !refreshed_once {
            if let Some(rt) = refresh_token {
                match refresh_gog_token(rt).await {
                    Ok((new_tok, _)) => {
                        refreshed_once = true;
                        active_token = new_tok;
                        resp = send_gog_get_with_retry(&client, &url, Some(&active_token)).await?;
                    }
                    Err(e) => {
                        return Err(format!("GOG token refresh failed on page {page}: {e}"));
                    }
                }
            }
        }

        if !resp.status().is_success() {
            return Err(format!(
                "GOG getFilteredProducts returned HTTP {} on page {page}",
                resp.status()
            ));
        }
        let text = resp
            .text()
            .await
            .map_err(|e| format!("Failed to read GOG page {page} response: {e}"))?;
        let (page_games, tp) = parse_filtered_products_page(&text)?;
        primary_ok = true;
        total_pages = tp.min(MAX_GOG_PAGES);
        collected.extend(page_games);
        page += 1;
    }

    if primary_ok && !collected.is_empty() {
        return Ok(collected);
    }

    // 2) Fallback: embed.gog.com/user/data/games + batched api.gog.com/products?ids=...
    let mut resp = send_gog_get_with_retry(
        &client,
        "https://embed.gog.com/user/data/games",
        Some(&active_token),
    )
    .await?;

    if resp.status() == reqwest::StatusCode::UNAUTHORIZED && !refreshed_once {
        if let Some(rt) = refresh_token {
            let (new_tok, _) = refresh_gog_token(rt).await?;
            active_token = new_tok;
            resp = send_gog_get_with_retry(
                &client,
                "https://embed.gog.com/user/data/games",
                Some(&active_token),
            )
            .await?;
        }
    }

    if !resp.status().is_success() {
        return Err(format!("GOG API returned HTTP {}", resp.status()));
    }

    let body: GogOwnedResponse = resp
        .json()
        .await
        .map_err(|e| format!("Failed to parse GOG owned games response: {e}"))?;

    let ids = body.owned.unwrap_or_default();
    let mut out = Vec::new();

    for chunk in ids.chunks(50) {
        let joined = chunk
            .iter()
            .map(|id| id.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let batch_url = format!("https://api.gog.com/products?ids={joined}");
        let batch_resp = send_gog_get_with_retry(&client, &batch_url, None).await?;
        if !batch_resp.status().is_success() {
            return Err(format!(
                "GOG products batch API returned HTTP {}",
                batch_resp.status()
            ));
        }
        let details = batch_resp
            .json::<Vec<GogProductDetail>>()
            .await
            .map_err(|e| format!("Failed to parse GOG products batch response: {e}"))?;
        for d in details {
            let Some(id) = d.id else {
                continue;
            };
            let title = d.title.unwrap_or_default().trim().to_string();
            // Strictly filter game_type == "game" and reject DLC/OST/etc.
            let is_game_type = d
                .game_type
                .as_deref()
                .map(|t| t.trim().eq_ignore_ascii_case("game"))
                .unwrap_or(false);
            if !is_game_type || is_gog_dlc_or_non_game(&title, d.game_type.as_deref()) {
                continue;
            }
            let id_str = id.to_string();
            out.push(DiscoveredGame {
                title,
                launcher_type: "gog".to_string(),
                external_app_id: Some(id_str.clone()),
                edition_label: None,
                platform_label: "PC".to_string(),
                emulator_id: None,
            emulator_profile_id: None,
            multi_disc_group_key: None,
                rom_path: None,
                install_dir: None,
                executable_path: None,
                launch_uri: None,
                install_uri: Some(format!("goggalaxy://openGameView/{id_str}")),
                launch_args: None,
                is_installed: false,
                install_size_bytes: None,
                release_date: None,
                controller_support: None,
            });
        }
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gog_info_base_game_vs_dlc() {
        let base_game = r#"{
            "gameId": "1207658924",
            "rootGameId": "1207658924",
            "name": "Deus Ex: Human Revolution - Director's Cut",
            "playTasks": [{ "isPrimary": true, "type": "FileTask", "path": "DXHRDC.exe" }]
        }"#;
        assert!(parse_gog_info_is_base_game(base_game, "1207658924"));

        let no_root = r#"{
            "gameId": "1495134320",
            "name": "The Witcher 3: Wild Hunt",
            "playTasks": [{ "isPrimary": true, "type": "FileTask", "path": "witcher3.exe" }]
        }"#;
        assert!(parse_gog_info_is_base_game(no_root, "1495134320"));

        let dlc_diff_root = r#"{
            "gameId": "1691852339",
            "rootGameId": "1495134320",
            "name": "Blood and Wine",
            "playTasks": [{ "isPrimary": true, "type": "FileTask", "path": "witcher3.exe" }]
        }"#;
        assert!(!parse_gog_info_is_base_game(dlc_diff_root, "1691852339"));

        let dlc_empty_tasks = r#"{
            "gameId": "12345",
            "name": "Bonus Goodies Pack",
            "playTasks": []
        }"#;
        assert!(!parse_gog_info_is_base_game(dlc_empty_tasks, "12345"));

        let dlc_missing_tasks = r#"{ "gameId": "12345", "name": "Artbook" }"#;
        assert!(!parse_gog_info_is_base_game(dlc_missing_tasks, "12345"));
    }

    #[test]
    fn filters_gog_dlc_and_non_games() {
        assert!(!is_gog_dlc_or_non_game("The Witcher 3: Wild Hunt", Some("game")));
        assert!(!is_gog_dlc_or_non_game("Ghost of a Tale", None));
        assert!(!is_gog_dlc_or_non_game("Modern Warfare", None));
        assert!(!is_gog_dlc_or_non_game("Manual Samuel", None));
        assert!(is_gog_dlc_or_non_game("Game Manual", None));
        assert!(is_gog_dlc_or_non_game("Digital Manual", None));
        assert!(is_gog_dlc_or_non_game("PDF Manual", None));
        assert!(is_gog_dlc_or_non_game("The Witcher 3 - Blood and Wine", Some("dlc")));
        assert!(is_gog_dlc_or_non_game("Cyberpunk 2077 Original Soundtrack", None));
        assert!(is_gog_dlc_or_non_game("Hades OST", None));
        assert!(is_gog_dlc_or_non_game("Baldur's Gate 3 Digital Artbook", None));
        assert!(is_gog_dlc_or_non_game("Fallout 4 Season Pass", None));
        assert!(is_gog_dlc_or_non_game("Hollow Knight Goodies Pack", None));
        assert!(is_gog_dlc_or_non_game("Game Bonus Content", None));
        assert!(is_gog_dlc_or_non_game("Some Game Demo", None));
    }

    #[test]
    fn parses_get_filtered_products_page() {
        let json = r#"{
            "page": 1,
            "totalPages": 4,
            "products": [
                {
                    "id": 1207664663,
                    "title": "The Witcher 3: Wild Hunt",
                    "slug": "the_witcher_3_wild_hunt",
                    "url": "/en/game/the_witcher_3_wild_hunt",
                    "releaseDate": { "date": "2015-05-19 00:00:00.000000" },
                    "isGame": true
                },
                {
                    "id": 111111,
                    "title": "The Witcher 3 - Soundtrack",
                    "isGame": true
                },
                {
                    "id": 222222,
                    "title": "Some DLC Pack",
                    "isGame": false
                }
            ]
        }"#;
        let (games, total_pages) = parse_filtered_products_page(json).unwrap();
        assert_eq!(total_pages, 4);
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].title, "The Witcher 3: Wild Hunt");
        assert_eq!(games[0].external_app_id.as_deref(), Some("1207664663"));
        assert_eq!(games[0].release_date.as_deref(), Some("2015-05-19"));
        assert!(!games[0].is_installed);
        assert_eq!(games[0].launch_uri, None);
    }

    #[test]
    fn parses_gog_primary_play_task() {
        let install = Path::new("/games/gog/test");

        // 1. Normal relative path with arguments
        let normal = r#"{
            "gameId": "100",
            "playTasks": [{
                "isPrimary": true,
                "type": "FileTask",
                "path": "bin\\game.exe",
                "arguments": "-fullscreen --lang \"en US\""
            }]
        }"#;
        assert_eq!(
            parse_gog_primary_play_task(normal, install),
            Some(GogPlayTask::File {
                path: install.join("bin").join("game.exe"),
                working_dir: install.join("bin"),
                args: vec![
                    "-fullscreen".to_string(),
                    "--lang".to_string(),
                    "en US".to_string(),
                ],
            })
        );

        // 2. Witcher 3 quirk: path already includes workingDir prefix (must NOT double-join)
        let witcher3 = r#"{
            "gameId": "1495134320",
            "playTasks": [{
                "isPrimary": true,
                "type": "FileTask",
                "path": "bin\\x64\\witcher3.exe",
                "workingDir": "bin\\x64"
            }]
        }"#;
        assert_eq!(
            parse_gog_primary_play_task(witcher3, install),
            Some(GogPlayTask::File {
                path: install.join("bin").join("x64").join("witcher3.exe"),
                working_dir: install.join("bin").join("x64"),
                args: vec![],
            })
        );

        // 3. URLTask
        let url_task = r#"{
            "gameId": "200",
            "playTasks": [{
                "isPrimary": true,
                "type": "URLTask",
                "link": "https://example.com/play"
            }]
        }"#;
        assert_eq!(
            parse_gog_primary_play_task(url_task, install),
            Some(GogPlayTask::Url("https://example.com/play".to_string()))
        );

        // 4. Multiple tasks selects isPrimary: true (non-hidden)
        let multi = r#"{
            "gameId": "300",
            "playTasks": [
                { "category": "document", "type": "FileTask", "path": "manual.pdf" },
                { "isPrimary": true, "isHidden": true, "type": "FileTask", "path": "hidden.exe" },
                { "isPrimary": true, "type": "FileTask", "path": "Game.exe" },
                { "category": "tool", "type": "FileTask", "path": "config.exe" }
            ]
        }"#;
        assert_eq!(
            parse_gog_primary_play_task(multi, install),
            Some(GogPlayTask::File {
                path: install.join("Game.exe"),
                working_dir: install.to_path_buf(),
                args: vec![],
            })
        );
    }

    #[test]
    fn resolves_installed_gog_entry_requires_exe_on_disk() {
        let base = std::env::temp_dir().join(format!(
            "arcus_gog_resolve_test_{}_{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&base).unwrap();

        let base_info = r#"{
            "gameId": "123",
            "rootGameId": "123",
            "playTasks": [{
                "isPrimary": true,
                "type": "FileTask",
                "path": "game.exe",
                "arguments": "-dx11"
            }]
        }"#;
        std::fs::write(base.join("goggame-123.info"), base_info).unwrap();

        // (a) .info points to game.exe, but game.exe does not exist yet -> None
        assert_eq!(
            resolve_installed_gog_entry(&base, "123", "Test Game", None, None),
            None
        );

        // (b) game.exe exists on disk -> Some((exe_path, None)) since launch_args is user-only
        let exe_file = base.join("game.exe");
        std::fs::write(&exe_file, b"MZ").unwrap();
        assert_eq!(
            resolve_installed_gog_entry(&base, "123", "Test Game", None, None),
            Some((Some(exe_file.to_string_lossy().to_string()), None))
        );

        // (c) DLC info (rootGameId != gameId) -> None even when exe exists
        let dlc_info = r#"{
            "gameId": "456",
            "rootGameId": "123",
            "playTasks": [{
                "isPrimary": true,
                "type": "FileTask",
                "path": "game.exe"
            }]
        }"#;
        std::fs::write(base.join("goggame-456.info"), dlc_info).unwrap();
        assert_eq!(
            resolve_installed_gog_entry(&base, "456", "Test DLC", None, None),
            None
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn display_icon_comma_path_garrys_mod_bom_and_join_rel() {
        // Papers, Please path containing a comma must not truncate.
        assert_eq!(
            parse_display_icon_path(r#""C:\GOG Games\Papers, Please\PapersPlease.exe",0"#),
            Some(r"C:\GOG Games\Papers, Please\PapersPlease.exe".to_string())
        );
        assert_eq!(
            parse_display_icon_path(r#"C:\GOG Games\Papers, Please\PapersPlease.exe,-1"#),
            Some(r"C:\GOG Games\Papers, Please\PapersPlease.exe".to_string())
        );
        assert_eq!(
            parse_display_icon_path(r#"C:\GOG Games\Papers, Please\PapersPlease.exe"#),
            Some(r"C:\GOG Games\Papers, Please\PapersPlease.exe".to_string())
        );
        // EMU-15: non-executable icon files must never become executable_path.
        assert_eq!(parse_display_icon_path(r#"C:\GOG Games\Foo\goggame-123.ico"#), None);
        assert_eq!(parse_display_icon_path(r#"C:\GOG Games\Foo\icon.dll,0"#), None);
        assert_eq!(
            parse_display_icon_path(r#"C:\GOG Games\Foo\launch.bat"#),
            Some(r"C:\GOG Games\Foo\launch.bat".to_string())
        );
        assert_eq!(
            parse_display_icon_path(r#"C:\GOG Games\Foo\launch.cmd,0"#),
            Some(r"C:\GOG Games\Foo\launch.cmd".to_string())
        );

        // Garry's Mod must NOT be filtered out.
        assert!(!is_gog_dlc_or_non_game("Garry's Mod", Some("game")));
        assert!(is_gog_dlc_or_non_game("Some Game DLC", None));

        // BOM stripping in .info JSON
        let bom_info = "\u{feff}{\"gameId\": \"99\", \"playTasks\": [{\"isPrimary\": true, \"type\": \"FileTask\", \"path\": \"bin\\\\game.exe\"}]}";
        assert!(parse_gog_info_is_base_game(bom_info, "99"));
        assert!(parse_gog_primary_play_task(bom_info, Path::new("/gog")).is_some());

        // Plain string releaseDate normalization
        let page = r#"{"totalPages": 1, "products": [{"id": 1, "title": "Test", "releaseDate": "2020-05-19T00:00:00Z", "isGame": true}]}"#;
        let (games, _) = parse_filtered_products_page(page).unwrap();
        assert_eq!(games[0].release_date.as_deref(), Some("2020-05-19"));

        // join_rel collapses `..`
        assert_eq!(
            join_rel(Path::new("/games/gog/sub"), r"..\bin\game.exe"),
            PathBuf::from("/games/gog/bin/game.exe")
        );
    }

    #[test]
    fn gog_play_task_security_and_abs_path_gating() {
        let install = Path::new("/games/gog/test");

        // SEC-03: allowed URL schemes
        for url in [
            "http://example.com/play",
            "https://example.com/play",
            "goggalaxy://openGameView/123",
            "HTTPS://example.com/play",
        ] {
            let json = format!(
                r#"{{"playTasks":[{{"isPrimary":true,"type":"URLTask","link":"{url}"}}]}}"#
            );
            assert_eq!(
                parse_gog_primary_play_task(&json, install),
                Some(GogPlayTask::Url(url.to_string()))
            );
        }

        // SEC-03: rejected URL schemes
        for bad in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "cmd://run",
            "ms-settings:display",
            "http:relative",
        ] {
            let json = format!(
                r#"{{"playTasks":[{{"isPrimary":true,"type":"URLTask","link":"{bad}"}}]}}"#
            );
            assert_eq!(parse_gog_primary_play_task(&json, install), None);
        }

        // SEC-03: reject escaping relative and arbitrary absolute FileTask paths
        let escape = r#"{"playTasks":[{"isPrimary":true,"type":"FileTask","path":"../../bin/sh"}]}"#;
        assert_eq!(parse_gog_primary_play_task(escape, install), None);

        let escape_wd = r#"{"playTasks":[{"isPrimary":true,"type":"FileTask","path":"game.exe","workingDir":"../other"}]}"#;
        assert_eq!(parse_gog_primary_play_task(escape_wd, install), None);

        let abs_outside = r#"{"playTasks":[{"isPrimary":true,"type":"FileTask","path":"C:\\Windows\\System32\\cmd.exe"}]}"#;
        assert_eq!(parse_gog_primary_play_task(abs_outside, install), None);

        // STORE-09: leading slash absolute check gated to non-Windows
        assert!(is_abs_path(r"C:\Games\Test\game.exe"));
        assert!(is_abs_path(r"\\server\share\game.exe"));
        #[cfg(not(target_os = "windows"))]
        assert!(is_abs_path("/opt/games/test"));
        #[cfg(target_os = "windows")]
        assert!(!is_abs_path("/opt/games/test"));
    }
}
