//! Ubisoft Connect adapter: reads `HKLM\SOFTWARE\WOW6432Node\Ubisoft\Launcher\Installs`
//! and supports optional owned-library sync.

use crate::credentials;
use crate::models::DiscoveredGame;
use std::collections::HashMap;

/// Scans installed Ubisoft Connect games locally without any network requests.
pub fn scan_installed_local() -> Vec<DiscoveredGame> {
    scan_installed_registry()
}

/// Checks whether a specific Ubisoft Connect install ID is currently installed locally.
pub fn check_installed_game(install_id: &str) -> Option<DiscoveredGame> {
    let target = install_id.trim();
    if target.is_empty() {
        return None;
    }
    scan_installed_local()
        .into_iter()
        .find(|g| g.external_app_id.as_deref() == Some(target))
}

/// Scans installed Ubisoft Connect games and optionally fetches owned titles.
pub async fn scan(include_owned: bool) -> Result<Vec<DiscoveredGame>, String> {
    let mut games_by_id: HashMap<String, DiscoveredGame> = HashMap::new();

    for game in scan_installed_local() {
        if let Some(ref id) = game.external_app_id {
            games_by_id.insert(id.clone(), game);
        }
    }

    if include_owned {
        if let Ok(Some(token)) = credentials::get_secret("ubisoft_access_token") {
            if !token.trim().is_empty() {
                if let Ok(owned) = fetch_owned_games(token.trim()).await {
                    for g in owned {
                        if let Some(ref id) = g.external_app_id {
                            games_by_id.entry(id.clone()).or_insert(g);
                        }
                    }
                }
            }
        }
    }

    let mut out: Vec<DiscoveredGame> = games_by_id.into_values().collect();
    out.sort_by_key(|a| a.title.to_lowercase());
    Ok(out)
}

#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
fn is_ubisoft_non_game(title: &str, install_dir: &str) -> bool {
    let title_l = title.trim().to_ascii_lowercase();
    let dir_l = install_dir.trim().to_ascii_lowercase();
    if title_l.is_empty() {
        return false;
    }
    if matches!(
        title_l.as_str(),
        "ubisoft connect" | "uplay" | "ubisoft game launcher" | "ubisoft connect pc"
    ) || dir_l.ends_with("ubisoft game launcher")
    {
        return true;
    }
    title_l
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|tok| matches!(tok, "dlc" | "redist" | "redistributable"))
}

#[cfg(target_os = "windows")]
fn lookup_uninstall_display_name(hklm: &winreg::RegKey, install_id: &str) -> Option<String> {
    for base in [
        r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
    ] {
        let key_path = format!(r"{base}\Uplay Install {install_id}");
        if let Ok(sub) = hklm.open_subkey(&key_path) {
            if let Ok(name) = sub.get_value::<String, _>("DisplayName") {
                let trimmed = name.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn scan_installed_registry() -> Vec<DiscoveredGame> {
    use std::path::Path;
    use winreg::enums::HKEY_LOCAL_MACHINE;
    use winreg::RegKey;

    let mut out = Vec::new();
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let Ok(root) = hklm.open_subkey(r"SOFTWARE\WOW6432Node\Ubisoft\Launcher\Installs") else {
        return out;
    };

    for install_id in root.enum_keys().flatten() {
        let Ok(sub) = root.open_subkey(&install_id) else {
            continue;
        };
        let Ok(install_dir) = sub.get_value::<String, _>("InstallDir") else {
            continue;
        };
        let dir_clean = install_dir
            .trim()
            .trim_matches('"')
            .trim()
            .trim_end_matches(['\\', '/'])
            .to_string();
        if dir_clean.is_empty() || !Path::new(&dir_clean).is_dir() {
            continue;
        }
        let has_entries = std::fs::read_dir(&dir_clean)
            .map(|mut it| it.next().is_some())
            .unwrap_or(false);
        if !has_entries {
            continue;
        }
        let title = lookup_uninstall_display_name(&hklm, &install_id)
            .or_else(|| {
                Path::new(&dir_clean)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(String::from)
            })
            .unwrap_or_else(|| format!("Ubisoft Game {install_id}"));

        if is_ubisoft_non_game(&title, &dir_clean) {
            continue;
        }

        out.push(DiscoveredGame {
            title,
            launcher_type: "ubisoft".to_string(),
            external_app_id: Some(install_id.clone()),
            edition_label: None,
            platform_label: "PC".to_string(),
            emulator_id: None,
            emulator_profile_id: None,
            multi_disc_group_key: None,
            rom_path: None,
            install_dir: Some(dir_clean),
            executable_path: None,
            launch_uri: Some(format!("uplay://launch/{install_id}/0")),
            install_uri: Some(format!("uplay://install/{install_id}")),
            launch_args: None,
            is_installed: true,
            install_size_bytes: None,
            release_date: None,
            controller_support: None,
        });
    }

    out
}

#[cfg(not(target_os = "windows"))]
fn scan_installed_registry() -> Vec<DiscoveredGame> {
    Vec::new()
}

async fn fetch_owned_games(_token: &str) -> Result<Vec<DiscoveredGame>, String> {
    // Ubisoft Connect owned library requires a session ticket obtained via the
    // built-in WebView2 login flow.
    Ok(Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_ubisoft_self_and_dlc_entries() {
        assert!(is_ubisoft_non_game("Ubisoft Connect", r"C:\Program Files\Ubisoft\Ubisoft Game Launcher"));
        assert!(is_ubisoft_non_game("Uplay", r"C:\Games\Uplay"));
        assert!(is_ubisoft_non_game("Assassin's Creed DLC", r"C:\Games\AC"));
        assert!(!is_ubisoft_non_game("Assassin's Creed Odyssey", r"C:\Games\AC Odyssey"));
    }
}
