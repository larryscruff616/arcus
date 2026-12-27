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
                            #[cfg(target_os = "windows")]
                            {
                                let dir_ok = game
                                    .install_dir
                                    .as_deref()
                                    .map(|d| std::path::Path::new(d).is_dir())
                                    .unwrap_or(false);
                                if !dir_ok {
                                    continue;
                                }
                            }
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
        let access_opt = credentials::get_secret("epic_access_token")
            .ok()
            .flatten()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let refresh_opt = credentials::get_secret("epic_refresh_token")
            .ok()
            .flatten()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let account_id = credentials::get_secret("epic_account_id")
            .ok()
            .flatten()
            .map(|s| s.trim().to_string())
            .unwrap_or_default();

        let token_to_use = match (access_opt, refresh_opt.as_deref()) {
            (Some(tok), _) => Some(tok),
            (None, Some(rt)) => refresh_epic_token(rt).await.ok(),
            (None, None) => None,
        };

        if let Some(tok) = token_to_use {
            if let Ok(owned) =
                fetch_owned_games(&tok, refresh_opt.as_deref(), &account_id).await
            {
                for g in owned {
                    if let Some(ref id) = g.external_app_id {
                        games_by_id.entry(id.clone()).or_insert(g);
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

const EPIC_BASIC_AUTH: &str =
    "MzRhMDJjZjhmNDQxNGUyOWIxNTkyMTg3NmRhMzZmOWE6ZGFhZmJjY2MzNzc3NDUwMzlkZmZlNTNkOTRmYzc2Y2Y=";

#[derive(Deserialize)]
struct EpicTokenResponse {
    access_token: Option<String>,
    refresh_token: Option<String>,
    account_id: Option<String>,
}

async fn refresh_epic_token(refresh_token: &str) -> Result<String, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {e}"))?;

    let resp = client
        .post("https://account-public-service-prod03.ol.epicgames.com/account/api/oauth/token")
        .header("Authorization", format!("Basic {EPIC_BASIC_AUTH}"))
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(format!(
            "grant_type=refresh_token&refresh_token={refresh_token}&token_type=eg1"
        ))
        .send()
        .await
        .map_err(|e| format!("Epic token refresh failed: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("Epic token refresh returned HTTP {}", resp.status()));
    }

    let body: EpicTokenResponse = resp
        .json()
        .await
        .map_err(|e| format!("Failed to parse Epic token response: {e}"))?;
    let new_access = body
        .access_token
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "Epic token refresh did not return access_token".to_string())?;
    let _ = credentials::save_secret("epic_access_token", &new_access);
    if let Some(new_refresh) = body.refresh_token.filter(|s| !s.trim().is_empty()) {
        let _ = credentials::save_secret("epic_refresh_token", &new_refresh);
    }
    if let Some(acct) = body.account_id.filter(|s| !s.trim().is_empty()) {
        let _ = credentials::save_secret("epic_account_id", &acct);
    }
    Ok(new_access)
}

#[derive(Deserialize)]
struct EpicLibraryResponse {
    records: Option<Vec<EpicLibraryItem>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EpicLibraryItem {
    app_name: Option<String>,
    namespace: Option<String>,
    catalog_item_id: Option<String>,
    metadata: Option<EpicLibraryMetadata>,
}

#[derive(Deserialize)]
struct EpicLibraryMetadata {
    title: Option<String>,
}

#[derive(Deserialize)]
struct EpicAsset {
    #[serde(rename = "appName")]
    app_name: Option<String>,
    namespace: Option<String>,
    #[serde(rename = "catalogItemId")]
    catalog_item_id: Option<String>,
}

async fn fetch_owned_games(
    token: &str,
    refresh_token: Option<&str>,
    _account_id: &str,
) -> Result<Vec<DiscoveredGame>, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {e}"))?;

    let mut active_token = token.to_string();

    // 1) Preferred: library-service items endpoint with metadata for real titles
    let lib_url =
        "https://library-service.live.use1a.on.epicgames.com/library/api/public/items?includeMetadata=true";
    let mut lib_resp = client
        .get(lib_url)
        .bearer_auth(&active_token)
        .send()
        .await;

    if let Ok(ref r) = lib_resp {
        if r.status() == reqwest::StatusCode::UNAUTHORIZED {
            if let Some(rt) = refresh_token {
                if let Ok(new_tok) = refresh_epic_token(rt).await {
                    active_token = new_tok;
                    lib_resp = client
                        .get(lib_url)
                        .bearer_auth(&active_token)
                        .send()
                        .await;
                }
            }
        }
    }

    if let Ok(resp) = lib_resp {
        if resp.status().is_success() {
            if let Ok(body) = resp.json::<EpicLibraryResponse>().await {
                let mut out = Vec::new();
                for item in body.records.unwrap_or_default() {
                    let Some(app_name) = item.app_name.filter(|s| !s.trim().is_empty()) else {
                        continue;
                    };
                    let title = item
                        .metadata
                        .and_then(|m| m.title)
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| app_name.clone());
                    let ns = item.namespace.unwrap_or_default();
                    let cat = item.catalog_item_id.unwrap_or_default();
                    let launch_uri = if !ns.is_empty() && !cat.is_empty() {
                        format!(
                            "com.epicgames.launcher://apps/{ns}%3A{cat}%3A{app_name}?action=launch"
                        )
                    } else {
                        format!("com.epicgames.launcher://apps/{app_name}?action=launch")
                    };
                    out.push(DiscoveredGame {
                        title,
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
                        release_date: None,
                        controller_support: None,
                    });
                }
                if !out.is_empty() {
                    return Ok(out);
                }
            }
        }
    }

    // 2) Fallback: launcher public assets endpoint
    let assets_url = "https://launcher-public-service-prod06.ol.epicgames.com/launcher/api/public/assets/Windows?label=Live";
    let mut resp = client
        .get(assets_url)
        .bearer_auth(&active_token)
        .send()
        .await
        .map_err(|e| format!("Epic assets request failed: {e}"))?;

    if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
        if let Some(rt) = refresh_token {
            let new_tok = refresh_epic_token(rt).await?;
            resp = client
                .get(assets_url)
                .bearer_auth(&new_tok)
                .send()
                .await
                .map_err(|e| format!("Epic assets retry failed: {e}"))?;
        }
    }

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
