//! Epic Games Store adapter: parses local `.item` JSON manifests and supports
//! optional Epic OAuth owned-library import.

use crate::credentials;
use crate::models::DiscoveredGame;
use serde::Deserialize;
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct EpicManifest {
    display_name: Option<String>,
    app_name: Option<String>,
    catalog_namespace: Option<String>,
    catalog_item_id: Option<String>,
    main_game_catalog_item_id: Option<String>,
    install_location: Option<String>,
    launch_executable: Option<String>,
    install_size: Option<i64>,
    #[serde(rename = "bIsApplication")]
    is_application: Option<bool>,
    #[serde(rename = "bIsExecutable")]
    is_executable: Option<bool>,
}

/// Parses an Epic Games Launcher `.item` JSON manifest into a `DiscoveredGame`.
pub fn parse_epic_manifest(json_str: &str) -> Option<DiscoveredGame> {
    let manifest: EpicManifest = serde_json::from_str(json_str).ok()?;

    // Skip DLC / non-executable items.
    if manifest.is_application == Some(false) || manifest.is_executable == Some(false) {
        return None;
    }
    if let (Some(cat_id), Some(main_id)) = (
        manifest.catalog_item_id.as_deref(),
        manifest.main_game_catalog_item_id.as_deref(),
    ) {
        if !cat_id.is_empty() && !main_id.is_empty() && cat_id != main_id {
            return None;
        }
    }

    let title = manifest.display_name?.trim().to_string();
    let app_name = manifest.app_name?.trim().to_string();
    if title.is_empty() || app_name.is_empty() {
        return None;
    }

    let namespace = manifest
        .catalog_namespace
        .unwrap_or_default()
        .trim()
        .to_string();
    let catalog_item = manifest
        .catalog_item_id
        .unwrap_or_default()
        .trim()
        .to_string();

    let launch_uri = if !namespace.is_empty() && !catalog_item.is_empty() {
        format!(
            "com.epicgames.launcher://apps/{}%3A{}%3A{}?action=launch",
            namespace, catalog_item, app_name
        )
    } else {
        format!("com.epicgames.launcher://apps/{}?action=launch", app_name)
    };

    let install_dir = manifest
        .install_location
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let executable_path = match (&install_dir, manifest.launch_executable.as_deref()) {
        (Some(dir), Some(rel)) if !rel.trim().is_empty() => {
            Some(PathBuf::from(dir).join(rel.trim()).to_string_lossy().to_string())
        }
        _ => None,
    };

    Some(DiscoveredGame {
        title,
        launcher_type: "epic".to_string(),
        external_app_id: Some(app_name),
        edition_label: None,
        platform_label: "PC".to_string(),
        emulator_id: None,
        rom_path: None,
        install_dir,
        executable_path,
        launch_uri: Some(launch_uri),
        install_uri: None,
        launch_args: None,
        is_installed: true,
        install_size_bytes: manifest.install_size.filter(|&n| n > 0),
        playtime_sec: None,
        release_date: None,
        controller_support: None,
    })
}

/// Scans installed Epic manifests and optionally fetches owned entitlements.
pub async fn scan(include_owned: bool) -> Result<Vec<DiscoveredGame>, String> {
    let mut games_by_id: HashMap<String, DiscoveredGame> = HashMap::new();

    if let Some(manifests_dir) = epic_manifests_dir() {
        if let Ok(entries) = std::fs::read_dir(&manifests_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) == Some("item") {
                    if let Ok(content) = std::fs::read_to_string(&path) {
                        if let Some(game) = parse_epic_manifest(&content) {
                            if let Some(ref id) = game.external_app_id {
                                games_by_id.insert(id.clone(), game);
                            }
                        }
                    }
                }
            }
        }
    }

    if include_owned {
        if let (Ok(Some(token)), Ok(Some(account_id))) = (
            credentials::get_secret("epic_access_token"),
            credentials::get_secret("epic_account_id"),
        ) {
            if !token.trim().is_empty() && !account_id.trim().is_empty() {
                if let Ok(owned) = fetch_owned_games(token.trim(), account_id.trim()).await {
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
fn epic_manifests_dir() -> Option<PathBuf> {
    let program_data =
        std::env::var("PROGRAMDATA").unwrap_or_else(|_| r"C:\ProgramData".to_string());
    let dir = PathBuf::from(program_data)
        .join("Epic")
        .join("EpicGamesLauncher")
        .join("Data")
        .join("Manifests");
    dir.exists().then_some(dir)
}

#[cfg(not(target_os = "windows"))]
fn epic_manifests_dir() -> Option<PathBuf> {
    None
}

#[derive(Deserialize)]
struct EpicAsset {
    #[serde(rename = "appName")]
    app_name: Option<String>,
    namespace: Option<String>,
    #[serde(rename = "catalogItemId")]
    catalog_item_id: Option<String>,
}

async fn fetch_owned_games(token: &str, account_id: &str) -> Result<Vec<DiscoveredGame>, String> {
    let url = format!(
        "https://launcher-public-service-prod06.ol.epicgames.com/launcher/api/public/assets/Windows?label=Live"
    );
    let _ = account_id; // Reserved for entitlement lookups.
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {e}"))?;

    let resp = client
        .get(&url)
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| format!("Epic assets request failed: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("Epic assets API returned HTTP {}", resp.status()));
    }

    let assets: Vec<EpicAsset> = resp
        .json()
        .await
        .map_err(|e| format!("Failed to parse Epic assets response: {e}"))?;

    let mut out = Vec::new();
    for asset in assets {
        let Some(app_name) = asset.app_name.filter(|s| !s.trim().is_empty()) else {
            continue;
        };
        let ns = asset.namespace.unwrap_or_default();
        let cat = asset.catalog_item_id.unwrap_or_default();
        let launch_uri = if !ns.is_empty() && !cat.is_empty() {
            format!("com.epicgames.launcher://apps/{ns}%3A{cat}%3A{app_name}?action=launch")
        } else {
            format!("com.epicgames.launcher://apps/{app_name}?action=launch")
        };

        out.push(DiscoveredGame {
            title: app_name.clone(),
            launcher_type: "epic".to_string(),
            external_app_id: Some(app_name),
            edition_label: None,
            platform_label: "PC".to_string(),
            emulator_id: None,
            rom_path: None,
            install_dir: None,
            executable_path: None,
            launch_uri: Some(launch_uri),
            install_uri: None,
            launch_args: None,
            is_installed: false,
            install_size_bytes: None,
            playtime_sec: None,
            release_date: None,
            controller_support: None,
        });
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_epic_item_manifest() {
        let json = r#"{
            "DisplayName": "Control",
            "AppName": "Calluna",
            "CatalogNamespace": "calluna",
            "CatalogItemId": "12345abc",
            "MainGameCatalogItemId": "12345abc",
            "InstallLocation": "C:\\Program Files\\Epic Games\\Control",
            "LaunchExecutable": "Control.exe",
            "InstallSize": 45000000000,
            "bIsApplication": true,
            "bIsExecutable": true
        }"#;
        let game = parse_epic_manifest(json).unwrap();
        assert_eq!(game.title, "Control");
        assert_eq!(
            game.launch_uri.as_deref(),
            Some("com.epicgames.launcher://apps/calluna%3A12345abc%3ACalluna?action=launch")
        );
        assert!(game.is_installed);
    }
}
