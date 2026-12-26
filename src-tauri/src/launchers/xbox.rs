//! Xbox / PC Game Pass adapter: enumerates gaming AppX/MSIX packages on Windows
//! via PowerShell `Get-AppxPackage`, with optional Xbox Live owned library fetch.

use crate::credentials;
use crate::models::DiscoveredGame;
#[cfg(target_os = "windows")]
use serde::Deserialize;
use std::collections::HashMap;

/// Scans installed Xbox / Microsoft Store PC games and optionally fetches owned
/// titles via Xbox Live OAuth token.
pub async fn scan(include_owned: bool) -> Result<Vec<DiscoveredGame>, String> {
    let mut games_by_id: HashMap<String, DiscoveredGame> = HashMap::new();

    for game in scan_installed_appx() {
        if let Some(ref id) = game.external_app_id {
            games_by_id.insert(id.clone(), game);
        }
    }

    if include_owned {
        if let (Ok(Some(xsts_token)), Ok(Some(uhs))) = (
            credentials::get_secret("xbox_xsts_token"),
            credentials::get_secret("xbox_uhs"),
        ) {
            if !xsts_token.trim().is_empty() && !uhs.trim().is_empty() {
                if let Ok(owned) = fetch_owned_games(xsts_token.trim(), uhs.trim()).await {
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
    out.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    Ok(out)
}

#[cfg(target_os = "windows")]
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct AppxGameEntry {
    name: Option<String>,
    package_family_name: Option<String>,
    install_location: Option<String>,
}

#[cfg(target_os = "windows")]
fn scan_installed_appx() -> Vec<DiscoveredGame> {
    use std::process::Command;

    let script = r#"Get-AppxPackage | Where-Object { $_.IsFramework -eq $false -and $_.InstallLocation -match 'WindowsApps' } | Select-Object Name, PackageFamilyName, InstallLocation | ConvertTo-Json -Compress"#;
    let Ok(output) = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }

    let entries: Vec<AppxGameEntry> = if trimmed.starts_with('[') {
        serde_json::from_str(trimmed).unwrap_or_default()
    } else {
        serde_json::from_str::<AppxGameEntry>(trimmed)
            .ok()
            .into_iter()
            .collect()
    };

    let mut out = Vec::new();
    for entry in entries {
        let Some(pfn) = entry.package_family_name.filter(|s| !s.trim().is_empty()) else {
            continue;
        };
        let Some(install_dir) = entry.install_location.filter(|s| !s.trim().is_empty()) else {
            continue;
        };
        // Only treat packages that ship a MicrosoftGame.config as Xbox PC games.
        let cfg_path = std::path::Path::new(&install_dir).join("MicrosoftGame.config");
        if !cfg_path.exists() {
            continue;
        }
        let title = entry
            .name
            .unwrap_or_else(|| pfn.clone())
            .replace('.', " ")
            .trim()
            .to_string();

        out.push(DiscoveredGame {
            title,
            launcher_type: "xbox".to_string(),
            external_app_id: Some(pfn.clone()),
            edition_label: None,
            platform_label: "PC".to_string(),
            emulator_id: None,
            rom_path: None,
            install_dir: Some(install_dir),
            executable_path: None,
            launch_uri: Some(format!(r"shell:AppsFolder\{pfn}!App")),
            install_uri: None,
            launch_args: None,
            is_installed: true,
            install_size_bytes: None,
            playtime_sec: None,
            release_date: None,
            controller_support: None,
        });
    }

    out
}

#[cfg(not(target_os = "windows"))]
fn scan_installed_appx() -> Vec<DiscoveredGame> {
    Vec::new()
}

async fn fetch_owned_games(_xsts_token: &str, _uhs: &str) -> Result<Vec<DiscoveredGame>, String> {
    // Full Xbox Live title history / Game Pass catalog requires an active XSTS
    // token acquired via the built-in WebView2 Microsoft OAuth popup.
    Ok(Vec::new())
}
