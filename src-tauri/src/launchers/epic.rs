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
    #[serde(rename = "bIsIncompleteInstall")]
    is_incomplete_install: Option<bool>,
}

/// Cleans trademark/copyright symbols and collapses repeated whitespace in Epic titles.
pub fn clean_epic_title(raw: &str) -> String {
    let stripped = raw.replace(['™', '®', '©'], " ");
    stripped.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Returns `true` if an Epic library record represents a launchable base game
/// rather than UE engine content, private sandboxes, plugins, digital extras, or DLC.
pub fn is_epic_library_game(
    namespace: &str,
    app_name: &str,
    sandbox_type: Option<&str>,
    category_paths: &[&str],
    has_main_game_item: bool,
) -> bool {
    if app_name.trim().is_empty() || namespace.trim().eq_ignore_ascii_case("ue") {
        return false;
    }
    if sandbox_type.is_some_and(|s| s.trim().eq_ignore_ascii_case("PRIVATE")) {
        return false;
    }

    if !category_paths.is_empty() {
        let has_applications = category_paths
            .iter()
            .any(|p| p.trim().eq_ignore_ascii_case("applications"));
        if !has_applications {
            return false;
        }
        let is_excluded = category_paths.iter().any(|p| {
            let trimmed = p.trim();
            trimmed.eq_ignore_ascii_case("digitalextras")
                || trimmed.eq_ignore_ascii_case("plugins")
                || trimmed.eq_ignore_ascii_case("plugins/engine")
        });
        if is_excluded {
            return false;
        }
        if has_main_game_item
            && !category_paths
                .iter()
                .any(|p| p.trim().eq_ignore_ascii_case("addons/launchable"))
        {
            return false;
        }
    }

    true
}

/// Parses an Epic Games Launcher `.item` JSON manifest into a `DiscoveredGame`.
pub fn parse_epic_manifest(json_str: &str) -> Option<DiscoveredGame> {
    let manifest: EpicManifest = serde_json::from_str(json_str).ok()?;

    // Skip DLC / non-executable items and incomplete/downloading installs.
    if manifest.is_application == Some(false)
        || manifest.is_executable == Some(false)
        || manifest.is_incomplete_install == Some(true)
    {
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

    let title = clean_epic_title(&manifest.display_name?);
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
    let install_uri = format!("com.epicgames.launcher://apps/{app_name}?action=install");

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
            emulator_profile_id: None,
            multi_disc_group_key: None,
        rom_path: None,
        install_dir,
        executable_path,
        launch_uri: Some(launch_uri),
        install_uri: Some(install_uri),
        launch_args: None,
        is_installed: true,
        install_size_bytes: manifest.install_size.filter(|&n| n > 0),
        release_date: None,
        controller_support: None,
    })
}

/// Scans installed Epic Games Store manifests locally without any network requests.
pub fn scan_installed_local() -> Vec<DiscoveredGame> {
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
                                let exe_ok = game
                                    .executable_path
                                    .as_deref()
                                    .map(|p| std::path::Path::new(p).is_file())
                                    .unwrap_or(true);
                                if !dir_ok || !exe_ok {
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

    games_by_id.into_values().collect()
}

/// Checks whether a specific Epic app name is currently installed locally.
pub fn check_installed_game(app_name: &str) -> Option<DiscoveredGame> {
    let target = app_name.trim();
    if target.is_empty() {
        return None;
    }
    scan_installed_local()
        .into_iter()
        .find(|g| g.external_app_id.as_deref() == Some(target))
}

/// Scans installed Epic manifests and optionally fetches owned entitlements.
pub async fn scan(include_owned: bool) -> Result<Vec<DiscoveredGame>, String> {
    let mut games_by_id: HashMap<String, DiscoveredGame> = HashMap::new();

    for game in scan_installed_local() {
        if let Some(ref id) = game.external_app_id {
            games_by_id.insert(id.clone(), game);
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
#[serde(rename_all = "camelCase")]
struct EpicLibraryResponse {
    records: Option<Vec<EpicLibraryItem>>,
    response_metadata: Option<EpicResponseMetadata>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EpicResponseMetadata {
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EpicLibraryItem {
    app_name: Option<String>,
    namespace: Option<String>,
    catalog_item_id: Option<String>,
    #[serde(default)]
    sandbox_type: Option<String>,
    #[serde(default)]
    categories: Option<Vec<EpicCategory>>,
    #[serde(default)]
    main_game_item: Option<serde_json::Value>,
    metadata: Option<EpicLibraryMetadata>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EpicLibraryMetadata {
    title: Option<String>,
    #[serde(default)]
    sandbox_type: Option<String>,
    #[serde(default)]
    categories: Option<Vec<EpicCategory>>,
    #[serde(default)]
    main_game_item: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct EpicCategory {
    #[serde(default)]
    path: Option<String>,
}

#[derive(Deserialize)]
struct EpicAsset {
    #[serde(rename = "appName")]
    app_name: Option<String>,
    namespace: Option<String>,
    #[serde(rename = "catalogItemId")]
    catalog_item_id: Option<String>,
}

fn encode_query_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn is_valid_epic_fallback_asset(namespace: &str, app_name: &str) -> bool {
    !app_name.trim().is_empty() && !namespace.trim().eq_ignore_ascii_case("ue")
}

async fn fetch_owned_games(
    token: &str,
    refresh_token: Option<&str>,
    _account_id: &str,
) -> Result<Vec<DiscoveredGame>, String> {
    use std::collections::HashSet;

    const MAX_EPIC_LIBRARY_PAGES: usize = 50;

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {e}"))?;

    let mut active_token = token.to_string();
    let mut refreshed_once = false;

    // 1) Preferred: paginated library-service items endpoint with metadata for real titles
    let lib_base_url =
        "https://library-service.live.use1a.on.epicgames.com/library/api/public/items?includeMetadata=true";
    let mut lib_out: Vec<DiscoveredGame> = Vec::new();
    let mut seen_cursors: HashSet<String> = HashSet::new();
    let mut cursor: Option<String> = None;

    for _ in 0..MAX_EPIC_LIBRARY_PAGES {
        let lib_url = match cursor.as_deref() {
            Some(c) => format!("{lib_base_url}&cursor={}", encode_query_component(c)),
            None => lib_base_url.to_string(),
        };
        let mut lib_resp = client
            .get(&lib_url)
            .bearer_auth(&active_token)
            .send()
            .await;

        if let Ok(ref r) = lib_resp {
            if r.status() == reqwest::StatusCode::UNAUTHORIZED && !refreshed_once {
                if let Some(rt) = refresh_token {
                    refreshed_once = true;
                    if let Ok(new_tok) = refresh_epic_token(rt).await {
                        active_token = new_tok;
                        lib_resp = client
                            .get(&lib_url)
                            .bearer_auth(&active_token)
                            .send()
                            .await;
                    }
                }
            }
        }

        let Ok(resp) = lib_resp else {
            break;
        };
        if !resp.status().is_success() {
            break;
        }
        let Ok(body) = resp.json::<EpicLibraryResponse>().await else {
            break;
        };

        for item in body.records.unwrap_or_default() {
            let Some(app_name) = item.app_name.filter(|s| !s.trim().is_empty()) else {
                continue;
            };
            let ns = item.namespace.unwrap_or_default();
            let cat = item.catalog_item_id.unwrap_or_default();
            let sandbox_type = item
                .sandbox_type
                .as_deref()
                .or_else(|| item.metadata.as_ref().and_then(|m| m.sandbox_type.as_deref()));
            let categories_slice = item
                .categories
                .as_deref()
                .filter(|c| !c.is_empty())
                .or_else(|| {
                    item.metadata
                        .as_ref()
                        .and_then(|m| m.categories.as_deref())
                })
                .unwrap_or(&[]);
            let category_paths: Vec<&str> = categories_slice
                .iter()
                .filter_map(|c| c.path.as_deref())
                .collect();
            let has_main_game_item = item.main_game_item.is_some()
                || item
                    .metadata
                    .as_ref()
                    .is_some_and(|m| m.main_game_item.is_some());

            if !is_epic_library_game(
                &ns,
                &app_name,
                sandbox_type,
                &category_paths,
                has_main_game_item,
            ) {
                continue;
            }

            let title = item
                .metadata
                .and_then(|m| m.title)
                .map(|s| clean_epic_title(&s))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| clean_epic_title(&app_name));
            let launch_uri = if !ns.is_empty() && !cat.is_empty() {
                format!(
                    "com.epicgames.launcher://apps/{ns}%3A{cat}%3A{app_name}?action=launch"
                )
            } else {
                format!("com.epicgames.launcher://apps/{app_name}?action=launch")
            };
            let install_uri = format!("com.epicgames.launcher://apps/{app_name}?action=install");
            lib_out.push(DiscoveredGame {
                title,
                launcher_type: "epic".to_string(),
                external_app_id: Some(app_name),
                edition_label: None,
                platform_label: "PC".to_string(),
                emulator_id: None,
                emulator_profile_id: None,
                multi_disc_group_key: None,
                rom_path: None,
                install_dir: None,
                executable_path: None,
                launch_uri: Some(launch_uri),
                install_uri: Some(install_uri),
                launch_args: None,
                is_installed: false,
                install_size_bytes: None,
                release_date: None,
                controller_support: None,
            });
        }

        let next = body
            .response_metadata
            .and_then(|m| m.next_cursor)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        match next {
            Some(c) if seen_cursors.insert(c.clone()) => cursor = Some(c),
            _ => break,
        }
    }

    if !lib_out.is_empty() {
        return Ok(lib_out);
    }

    // 2) Fallback: launcher public assets endpoint
    let assets_url = "https://launcher-public-service-prod06.ol.epicgames.com/launcher/api/public/assets/Windows?label=Live";
    let mut resp = client
        .get(assets_url)
        .bearer_auth(&active_token)
        .send()
        .await
        .map_err(|e| format!("Epic assets request failed: {e}"))?;

    if resp.status() == reqwest::StatusCode::UNAUTHORIZED && !refreshed_once {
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
        let app_name = asset.app_name.unwrap_or_default().trim().to_string();
        let ns = asset.namespace.unwrap_or_default().trim().to_string();
        if !is_valid_epic_fallback_asset(&ns, &app_name) {
            continue;
        }
        let cat = asset.catalog_item_id.unwrap_or_default();
        let launch_uri = if !ns.is_empty() && !cat.is_empty() {
            format!("com.epicgames.launcher://apps/{ns}%3A{cat}%3A{app_name}?action=launch")
        } else {
            format!("com.epicgames.launcher://apps/{app_name}?action=launch")
        };
        let install_uri = format!("com.epicgames.launcher://apps/{app_name}?action=install");

        out.push(DiscoveredGame {
            title: clean_epic_title(&app_name),
            launcher_type: "epic".to_string(),
            external_app_id: Some(app_name),
            edition_label: None,
            platform_label: "PC".to_string(),
            emulator_id: None,
            emulator_profile_id: None,
            multi_disc_group_key: None,
            rom_path: None,
            install_dir: None,
            executable_path: None,
            launch_uri: Some(launch_uri),
            install_uri: Some(install_uri),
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
            "DisplayName": "Control™  Ultimate",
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
        assert_eq!(game.title, "Control Ultimate");
        assert_eq!(
            game.launch_uri.as_deref(),
            Some("com.epicgames.launcher://apps/calluna%3A12345abc%3ACalluna?action=launch")
        );
        assert_eq!(
            game.install_uri.as_deref(),
            Some("com.epicgames.launcher://apps/Calluna?action=install")
        );
        assert!(game.is_installed);
    }

    #[test]
    fn cleans_epic_titles() {
        assert_eq!(clean_epic_title("Alan Wake®  2™"), "Alan Wake 2");
        assert_eq!(clean_epic_title("  Control©   Edition "), "Control Edition");
    }

    #[test]
    fn filters_epic_library_items() {
        // Real base game with applications category
        assert!(is_epic_library_game(
            "calluna",
            "Calluna",
            Some("PUBLIC"),
            &["games", "applications"],
            false
        ));
        // Empty app_name or UE namespace or PRIVATE sandbox
        assert!(!is_epic_library_game("calluna", "  ", None, &["applications"], false));
        assert!(!is_epic_library_game("ue", "UE_5.3", None, &["applications"], false));
        assert!(!is_epic_library_game("ns", "DevBuild", Some("PRIVATE"), &["applications"], false));
        // Missing applications category
        assert!(!is_epic_library_game("ns", "App", None, &["games"], false));
        // Digital extras / plugins rejected even if applications is present
        assert!(!is_epic_library_game("ns", "OST", None, &["applications", "digitalextras"], false));
        assert!(!is_epic_library_game("ns", "Plugin", None, &["applications", "plugins"], false));
        assert!(!is_epic_library_game("ns", "EnginePlugin", None, &["applications", "plugins/engine"], false));
        // Non-launchable DLC rejected, launchable addon kept
        assert!(!is_epic_library_game("ns", "DLC1", None, &["applications"], true));
        assert!(is_epic_library_game(
            "ns",
            "StandaloneAddon",
            None,
            &["applications", "addons/launchable"],
            true
        ));
        // No categories provided -> allow if namespace/sandbox ok
        assert!(is_epic_library_game("calluna", "Calluna", None, &[], false));
    }

    #[test]
    fn rejects_incomplete_epic_install() {
        let incomplete_json = r#"{
            "DisplayName": "Alan Wake 2",
            "AppName": "AlanWake2",
            "InstallLocation": "C:\\Program Files\\Epic Games\\AlanWake2",
            "LaunchExecutable": "AlanWake2.exe",
            "bIsApplication": true,
            "bIsExecutable": true,
            "bIsIncompleteInstall": true
        }"#;
        assert!(parse_epic_manifest(incomplete_json).is_none());

        let complete_json = r#"{
            "DisplayName": "Alan Wake 2",
            "AppName": "AlanWake2",
            "InstallLocation": "C:\\Program Files\\Epic Games\\AlanWake2",
            "LaunchExecutable": "AlanWake2.exe",
            "bIsApplication": true,
            "bIsExecutable": true,
            "bIsIncompleteInstall": false
        }"#;
        let game = parse_epic_manifest(complete_json).unwrap();
        assert_eq!(game.external_app_id.as_deref(), Some("AlanWake2"));
        assert!(game.is_installed);
    }

    #[test]
    fn filters_ue_namespace_in_fallback_assets_and_encodes_cursor() {
        assert!(is_valid_epic_fallback_asset("calluna", "Calluna"));
        assert!(!is_valid_epic_fallback_asset("ue", "UE_5.4"));
        assert!(!is_valid_epic_fallback_asset("UE", "FabPlugin"));
        assert!(!is_valid_epic_fallback_asset("calluna", "   "));
        assert_eq!(encode_query_component("abc+123/def=="), "abc%2B123%2Fdef%3D%3D");
    }
}
