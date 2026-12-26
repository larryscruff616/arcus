//! GOG Galaxy adapter: scans Windows Registry (`HKLM\SOFTWARE\WOW6432Node\GOG.com\Games`)
//! and optional local `galaxy-2.0.db`, plus optional GOG OAuth owned-library fetch.

use crate::credentials;
use crate::models::DiscoveredGame;
use serde::Deserialize;
use std::collections::HashMap;

/// Scans installed GOG games and optionally fetches the owned library via OAuth.
pub async fn scan(include_owned: bool) -> Result<Vec<DiscoveredGame>, String> {
    let mut games_by_id: HashMap<String, DiscoveredGame> = HashMap::new();

    for game in scan_installed_registry() {
        if let Some(ref id) = game.external_app_id {
            games_by_id.insert(id.clone(), game);
        }
    }

    for game in scan_galaxy_db() {
        if let Some(ref id) = game.external_app_id {
            games_by_id.entry(id.clone()).or_insert(game);
        }
    }

    if include_owned {
        if let Ok(Some(token)) = credentials::get_secret("gog_access_token") {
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
    out.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    Ok(out)
}

#[cfg(target_os = "windows")]
fn scan_installed_registry() -> Vec<DiscoveredGame> {
    use winreg::enums::HKEY_LOCAL_MACHINE;
    use winreg::RegKey;

    let mut results = Vec::new();
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let Ok(games_key) = hklm.open_subkey(r"SOFTWARE\WOW6432Node\GOG.com\Games") else {
        return results;
    };

    for subkey_name in games_key.enum_keys().flatten() {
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
        if title.trim().is_empty() {
            continue;
        }
        let install_dir = sub
            .get_value::<String, _>("path")
            .ok()
            .filter(|s| !s.trim().is_empty());
        let exe_path = sub
            .get_value::<String, _>("exe")
            .ok()
            .filter(|s| !s.trim().is_empty());
        let launch_args = sub
            .get_value::<String, _>("launchParam")
            .ok()
            .filter(|s| !s.trim().is_empty());

        results.push(DiscoveredGame {
            title: title.trim().to_string(),
            launcher_type: "gog".to_string(),
            external_app_id: Some(game_id.clone()),
            edition_label: None,
            platform_label: "PC".to_string(),
            emulator_id: None,
            rom_path: None,
            install_dir,
            executable_path: exe_path,
            launch_uri: Some(format!("goggalaxy://openGameView/{game_id}")),
            install_uri: None,
            launch_args,
            is_installed: true,
            install_size_bytes: None,
            playtime_sec: None,
            release_date: None,
            controller_support: None,
        });
    }

    results
}

#[cfg(not(target_os = "windows"))]
fn scan_installed_registry() -> Vec<DiscoveredGame> {
    Vec::new()
}

#[cfg(target_os = "windows")]
fn scan_galaxy_db() -> Vec<DiscoveredGame> {
    use rusqlite::Connection;
    use std::path::PathBuf;

    let program_data =
        std::env::var("PROGRAMDATA").unwrap_or_else(|_| r"C:\ProgramData".to_string());
    let db_path = PathBuf::from(program_data)
        .join("GOG.com")
        .join("Galaxy")
        .join("storage")
        .join("galaxy-2.0.db");
    if !db_path.exists() {
        return Vec::new();
    }

    let Ok(conn) = Connection::open_with_flags(
        db_path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    let Ok(mut stmt) = conn.prepare(
        "SELECT ibp.productId, ibp.installationPath, gp.value
         FROM InstalledBaseProducts ibp
         LEFT JOIN GamePieces gp
           ON gp.releaseKey = 'gog_' || ibp.productId AND gp.gamePieceTypeId = 1",
    ) else {
        return Vec::new();
    };

    let rows = stmt.query_map([], |row| {
        let product_id: i64 = row.get(0)?;
        let install_path: Option<String> = row.get(1)?;
        let meta_json: Option<String> = row.get(2)?;
        Ok((product_id.to_string(), install_path, meta_json))
    });

    if let Ok(iter) = rows {
        for item in iter.flatten() {
            let (id, install_dir, meta_json) = item;
            let title = meta_json
                .and_then(|j| serde_json::from_str::<serde_json::Value>(&j).ok())
                .and_then(|v| v.get("title").and_then(|t| t.as_str()).map(String::from))
                .unwrap_or_default();
            if title.trim().is_empty() {
                continue;
            }
            out.push(DiscoveredGame {
                title,
                launcher_type: "gog".to_string(),
                external_app_id: Some(id.clone()),
                edition_label: None,
                platform_label: "PC".to_string(),
                emulator_id: None,
                rom_path: None,
                install_dir,
                executable_path: None,
                launch_uri: Some(format!("goggalaxy://openGameView/{id}")),
                install_uri: None,
                launch_args: None,
                is_installed: true,
                install_size_bytes: None,
                playtime_sec: None,
                release_date: None,
                controller_support: None,
            });
        }
    }

    out
}

#[cfg(not(target_os = "windows"))]
fn scan_galaxy_db() -> Vec<DiscoveredGame> {
    Vec::new()
}

#[derive(Deserialize)]
struct GogOwnedResponse {
    owned: Option<Vec<u64>>,
}

#[derive(Deserialize)]
struct GogProductDetail {
    id: Option<u64>,
    title: Option<String>,
}

async fn fetch_owned_games(token: &str) -> Result<Vec<DiscoveredGame>, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {e}"))?;

    let resp = client
        .get("https://embed.gog.com/user/data/games")
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| format!("GOG owned games request failed: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("GOG API returned HTTP {}", resp.status()));
    }

    let body: GogOwnedResponse = resp
        .json()
        .await
        .map_err(|e| format!("Failed to parse GOG owned games response: {e}"))?;

    let mut out = Vec::new();
    for id in body.owned.unwrap_or_default().into_iter().take(250) {
        let id_str = id.to_string();
        let detail_url = format!("https://api.gog.com/products/{id}");
        let title = match client.get(&detail_url).send().await {
            Ok(r) if r.status().is_success() => r
                .json::<GogProductDetail>()
                .await
                .ok()
                .and_then(|d| {
                    let _ = d.id;
                    d.title
                })
                .unwrap_or_else(|| format!("GOG Game {id_str}")),
            _ => format!("GOG Game {id_str}"),
        };

        out.push(DiscoveredGame {
            title,
            launcher_type: "gog".to_string(),
            external_app_id: Some(id_str.clone()),
            edition_label: None,
            platform_label: "PC".to_string(),
            emulator_id: None,
            rom_path: None,
            install_dir: None,
            executable_path: None,
            launch_uri: Some(format!("goggalaxy://openGameView/{id_str}")),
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
