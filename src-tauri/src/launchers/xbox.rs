//! Xbox / Microsoft Store PC adapter: enumerates installed gaming AppX/MSIX
//! packages with `MicrosoftGame.config` verification, and fetches owned PC
//! titles via Xbox Live while excluding Game Pass-only subscriptions,
//! console-only titles, and system/runtime packages.

use crate::credentials;
use crate::models::DiscoveredGame;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};

/// Scans installed Xbox / Microsoft Store PC games locally without any network requests.
pub fn scan_installed_local() -> Vec<DiscoveredGame> {
    scan_installed_appx()
}

/// Checks whether a specific Xbox PackageFamilyName is currently installed locally.
pub fn check_installed_game(pfn: &str) -> Option<DiscoveredGame> {
    let target = pfn.trim();
    if target.is_empty() {
        return None;
    }
    scan_installed_local()
        .into_iter()
        .find(|g| g.external_app_id.as_deref() == Some(target))
}

/// Scans installed Xbox / Microsoft Store PC games and optionally fetches owned
/// PC titles via Xbox Live OAuth credentials (strictly excluding Game Pass-only
/// subscription titles, console-only games, and system/runtime packages).
pub async fn scan(include_owned: bool) -> Result<Vec<DiscoveredGame>, String> {
    let mut games_by_id: HashMap<String, DiscoveredGame> = HashMap::new();

    let installed = scan_installed_local();

    let xsts_opt = credentials::get_secret("xbox_xsts_token")
        .ok()
        .flatten()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let uhs_opt = credentials::get_secret("xbox_uhs")
        .ok()
        .flatten()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let xuid_opt = credentials::get_secret("xbox_xuid")
        .ok()
        .flatten()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let msa_opt = credentials::get_secret("xbox_msa_token")
        .ok()
        .flatten()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    // Best-effort fetch of PC Game Pass exclusion sets so installed Game Pass
    // games don't leak into an owned-only library when online.
    let (gp_pfns, gp_product_ids) = if include_owned {
        fetch_gamepass_pc_exclusions().await
    } else {
        (HashSet::new(), HashSet::new())
    };

    let mut explicitly_owned_ids: HashSet<String> = HashSet::new();
    let mut mygames_ok = false;
    let owned_games = if include_owned {
        if let (Some(ref xsts), Some(ref uhs), Some(ref xuid)) = (&xsts_opt, &uhs_opt, &xuid_opt) {
            let ctx = XboxFetchCtx {
                xsts_token: xsts,
                uhs,
                xuid,
                msa_token: msa_opt.as_deref(),
                gp_pfns: &gp_pfns,
                gp_product_ids: &gp_product_ids,
            };
            match fetch_owned_games(&ctx, &mut explicitly_owned_ids, &mut mygames_ok).await {
                Ok(games) => games,
                Err(e) => {
                    eprintln!("[arcus][xbox] owned library sync failed (keeping installed games): {e}");
                    Vec::new()
                }
            }
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };

    let mut installed_by_pfn_lower: HashMap<String, DiscoveredGame> = HashMap::new();
    for game in installed {
        if let Some(ref pfn) = game.external_app_id {
            let pfn_lower = pfn.trim().to_ascii_lowercase();
            installed_by_pfn_lower.insert(pfn_lower.clone(), game.clone());
            // Only subtract Game Pass titles from locally installed games when
            // pcgafd/mygames succeeded so owned titles are not falsely dropped offline.
            if include_owned
                && mygames_ok
                && !gp_pfns.is_empty()
                && gp_pfns.contains(&pfn_lower)
                && !explicitly_owned_ids.contains(&pfn_lower)
            {
                continue;
            }
            games_by_id.insert(pfn.clone(), game);
        }
    }

    for g in owned_games {
        if let Some(ref id) = g.external_app_id {
            if games_by_id.contains_key(id) {
                continue;
            }
            let id_lower = id.trim().to_ascii_lowercase();
            // If this owned title was previously stripped from `installed` because
            // mygames matched its productId/storeId rather than its PFN, restore
            // the installed entry so is_installed / install_dir are preserved.
            if let Some(inst) = installed_by_pfn_lower.get(&id_lower) {
                games_by_id.insert(
                    inst.external_app_id.clone().unwrap_or_else(|| id.clone()),
                    inst.clone(),
                );
            } else {
                games_by_id.insert(id.clone(), g);
            }
        }
    }

    let mut out: Vec<DiscoveredGame> = games_by_id.into_values().collect();
    out.sort_by_key(|a| a.title.to_lowercase());
    Ok(out)
}

/// Returns `true` if a package name or PackageFamilyName corresponds to a
/// Windows/Xbox system component, runtime, or backwards-compatibility stub.
pub fn is_xbox_system_or_runtime_package(name: &str, pfn: &str) -> bool {
    let name_l = name.trim().to_ascii_lowercase();
    let pfn_l = pfn.trim().to_ascii_lowercase();

    if name_l.contains("xbox360backwardcompat")
        || pfn_l.contains("xbox360backwardcompat")
        || name_l.contains("backwardcompat")
        || pfn_l.contains("backwardcompat")
    {
        return true;
    }

    const SYSTEM_MARKERS: &[&str] = &[
        "gamingservices",
        "xboxapp",
        "xboxgamingoverlay",
        "xboxidentityprovider",
        "xboxspeechtotext",
        "xbox.tcui",
        "storepurchaseapp",
        "windowsstore",
        "desktopappinstaller",
        "vclibs",
        "directx",
        "ui.xaml",
        "gamingapp",
        "net.native",
        "webexperience",
        "heifimage",
        "av1video",
        "vp9video",
        "webmediaextensions",
        "rawimageextension",
        "screensketch",
        "solitairecollection",
        "yourphone",
        "feedbackhub",
        "clipchamp",
        "microsoft.xboxapp",
        "microsoft.xboxgamingoverlay",
        "microsoft.xboxidentityprovider",
        "microsoft.xboxspeechtotext",
        "microsoft.xbox.tcui",
        "microsoft.gamingapp",
        "microsoft.gamingservices",
        "microsoft.windowsstore",
        "microsoft.storepurchaseapp",
        "microsoft.desktopappinstaller",
        "microsoft.vclibs",
        "microsoft.directx",
        "microsoft.ui.xaml",
        "microsoft.xbox360backwardcompat",
    ];

    SYSTEM_MARKERS
        .iter()
        .any(|m| name_l.contains(m) || pfn_l.contains(m))
}

use crate::launchers::unescape_xml_entities;

#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
fn strip_xml_comments(xml: &str) -> String {
    use regex::Regex;
    use std::sync::OnceLock;
    static COMMENT_RE: OnceLock<Regex> = OnceLock::new();
    COMMENT_RE
        .get_or_init(|| Regex::new(r"(?s)<!--.*?-->").unwrap())
        .replace_all(xml, "")
        .into_owned()
}

#[cfg(target_os = "windows")]
fn read_xml_file(path: &std::path::Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return Some(String::from_utf16_lossy(&units));
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return Some(String::from_utf16_lossy(&units));
    }
    // Heuristic for BOM-less UTF-16LE (every second byte is 0x00 in ASCII XML header).
    if bytes.len() >= 4 && bytes[0] == b'<' && bytes[1] == 0 {
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return Some(String::from_utf16_lossy(&units));
    }
    let text = String::from_utf8_lossy(&bytes).into_owned();
    Some(text.trim_start_matches('\u{feff}').to_string())
}

/// Parses `<ShellVisuals DefaultDisplayName="...">` from a `MicrosoftGame.config`
/// XML string, ignoring `ms-resource:` placeholders and unescaping XML entities.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn parse_microsoft_game_config_title(xml: &str) -> Option<String> {
    use regex::Regex;
    use std::sync::OnceLock;

    static DISPLAY_NAME_RE: OnceLock<Regex> = OnceLock::new();
    let re = DISPLAY_NAME_RE.get_or_init(|| {
        Regex::new(r#"(?is)<ShellVisuals[^>]*\bDefaultDisplayName\s*=\s*["']([^"']+)["']"#)
            .unwrap()
    });
    let cleaned = strip_xml_comments(xml);

    re.captures(&cleaned)
        .and_then(|c| c.get(1))
        .map(|m| unescape_xml_entities(m.as_str().trim()))
        .filter(|s| !s.is_empty() && !s.to_ascii_lowercase().starts_with("ms-resource:"))
}

/// Parses `<Executable ... Id="...">` from a `MicrosoftGame.config` XML string.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn parse_microsoft_game_config_app_id(xml: &str) -> Option<String> {
    use regex::Regex;
    use std::sync::OnceLock;

    static EXEC_ID_RE: OnceLock<Regex> = OnceLock::new();
    let re = EXEC_ID_RE.get_or_init(|| {
        Regex::new(r#"(?is)<Executable[^>]*\bId\s*=\s*["']([^"']+)["']"#).unwrap()
    });
    let cleaned = strip_xml_comments(xml);

    re.captures(&cleaned)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Parses `<Application ... Id="...">` from an `AppxManifest.xml` XML string.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn parse_appx_manifest_app_id(xml: &str) -> Option<String> {
    use regex::Regex;
    use std::sync::OnceLock;

    static APP_ID_RE: OnceLock<Regex> = OnceLock::new();
    let re = APP_ID_RE.get_or_init(|| {
        Regex::new(r#"(?is)<Application[^>]*\bId\s*=\s*["']([^"']+)["']"#).unwrap()
    });
    let cleaned = strip_xml_comments(xml);

    re.captures(&cleaned)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Cleans trademark/copyright symbols and trailing PC/Windows platform suffixes
/// from Xbox / Microsoft Store titles.
pub fn clean_xbox_title(raw: &str) -> String {
    let mut s = raw
        .replace(['™', '®', '©'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");

    const TRAILING_SUFFIXES: &[&str] = &[
        "(windows 11)",
        "(windows 10)",
        "(windows)",
        "(pc)",
        "- windows 10",
        "- windows",
        "for windows 10",
        "for windows",
    ];

    loop {
        let lower = s.to_ascii_lowercase();
        let mut stripped = false;
        for suffix in TRAILING_SUFFIXES {
            if lower.ends_with(suffix) {
                let new_len = s.len() - suffix.len();
                s = s[..new_len].trim().to_string();
                stripped = true;
                break;
            }
        }
        if !stripped {
            break;
        }
    }

    s.split_whitespace().collect::<Vec<_>>().join(" ")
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
    use std::path::Path;
    use std::process::Command;

    let script = r#"Get-AppxPackage | Where-Object { $_.IsFramework -eq $false -and $_.Status -eq 'Ok' } | Select-Object Name, PackageFamilyName, InstallLocation | ConvertTo-Json -Compress"#;
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script]);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let Ok(output) = cmd.output() else {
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
        let raw_name = entry.name.unwrap_or_default();
        if is_xbox_system_or_runtime_package(&raw_name, &pfn) {
            continue;
        }
        let dir_path = Path::new(&install_dir);
        if !dir_path.is_dir() {
            continue;
        }
        // Only treat packages that ship a MicrosoftGame.config as Xbox PC games.
        let cfg_path = dir_path.join("MicrosoftGame.config");
        if !cfg_path.is_file() {
            continue;
        }

        let cfg_xml = read_xml_file(&cfg_path);
        let config_title = cfg_xml
            .as_deref()
            .and_then(parse_microsoft_game_config_title);
        let app_id = cfg_xml
            .as_deref()
            .and_then(parse_microsoft_game_config_app_id)
            .or_else(|| {
                read_xml_file(&dir_path.join("AppxManifest.xml"))
                    .or_else(|| read_xml_file(&dir_path.join("Content").join("AppxManifest.xml")))
                    .and_then(|xml| parse_appx_manifest_app_id(&xml))
            })
            .unwrap_or_else(|| "App".to_string());

        let title = clean_xbox_title(&config_title.unwrap_or_else(|| {
            let fallback = if raw_name.trim().is_empty() {
                pfn.clone()
            } else {
                raw_name.clone()
            };
            fallback.replace('.', " ").trim().to_string()
        }));

        out.push(DiscoveredGame {
            title,
            launcher_type: "xbox".to_string(),
            external_app_id: Some(pfn.clone()),
            edition_label: None,
            platform_label: "PC".to_string(),
            emulator_id: None,
            emulator_profile_id: None,
            multi_disc_group_key: None,
            rom_path: None,
            install_dir: Some(install_dir),
            executable_path: None,
            launch_uri: Some(format!(r"shell:AppsFolder\{pfn}!{app_id}")),
            install_uri: Some(format!("ms-windows-store://pdp/?PFN={pfn}")),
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
fn scan_installed_appx() -> Vec<DiscoveredGame> {
    Vec::new()
}

/// TitleHub title record used for pure filtering & unit tests.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XboxTitleCandidate {
    pub name: Option<String>,
    pub pfn: Option<String>,
    pub title_id: Option<String>,
    #[serde(rename = "type")]
    pub title_type: Option<String>,
    pub devices: Option<Vec<String>>,
    pub product_id: Option<String>,
    pub acquisition_type: Option<String>,
    pub is_explicitly_owned: Option<bool>,
}

/// Filters Xbox Live TitleHub candidates to ONLY owned PC games:
/// - `type == "Game"` (case-insensitive)
/// - `devices` contains `"PC"` (case-insensitive)
/// - NOT a system/runtime package
/// - NOT in the PC Game Pass exclusion sets unless explicitly owned
pub fn filter_owned_pc_titles(
    candidates: &[XboxTitleCandidate],
    gp_pfns: &HashSet<String>,
    gp_product_ids: &HashSet<String>,
    owned_override_ids: &HashSet<String>,
) -> Vec<DiscoveredGame> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    for t in candidates {
        let is_game = t
            .title_type
            .as_deref()
            .map(|s| s.trim().eq_ignore_ascii_case("game"))
            .unwrap_or(false);
        if !is_game {
            continue;
        }

        let is_pc = t
            .devices
            .as_ref()
            .map(|devs| devs.iter().any(|d| d.trim().eq_ignore_ascii_case("pc")))
            .unwrap_or(false);
        if !is_pc {
            continue;
        }

        let name = t.name.as_deref().unwrap_or("").trim().to_string();
        let pfn = t.pfn.as_deref().unwrap_or("").trim().to_string();
        let product_id = t.product_id.as_deref().unwrap_or("").trim().to_string();
        let title_id = t.title_id.as_deref().unwrap_or("").trim().to_string();

        if name.is_empty() || is_xbox_system_or_runtime_package(&name, &pfn) {
            continue;
        }

        let pfn_l = pfn.to_ascii_lowercase();
        let prod_l = product_id.to_ascii_lowercase();

        let explicitly_owned = t.is_explicitly_owned == Some(true)
            || t.acquisition_type
                .as_deref()
                .map(|a| a.trim().eq_ignore_ascii_case("single"))
                .unwrap_or(false)
            || (!pfn_l.is_empty() && owned_override_ids.contains(&pfn_l))
            || (!prod_l.is_empty() && owned_override_ids.contains(&prod_l));

        let in_game_pass = (!pfn_l.is_empty() && gp_pfns.contains(&pfn_l))
            || (!prod_l.is_empty() && gp_product_ids.contains(&prod_l));

        if in_game_pass && !explicitly_owned {
            continue;
        }

        let external_id = if !pfn.is_empty() {
            pfn.clone()
        } else if !product_id.is_empty() {
            product_id.clone()
        } else if !title_id.is_empty() {
            title_id
        } else {
            continue;
        };

        if !seen.insert(external_id.to_ascii_lowercase()) {
            continue;
        }

        let launch_uri = if !pfn.is_empty() {
            Some(format!(r"shell:AppsFolder\{pfn}!App"))
        } else {
            None
        };
        let install_uri = if !pfn.is_empty() {
            Some(format!("ms-windows-store://pdp/?PFN={pfn}"))
        } else if !product_id.is_empty() {
            Some(format!("ms-windows-store://pdp/?productid={product_id}"))
        } else {
            None
        };

        out.push(DiscoveredGame {
            title: clean_xbox_title(&name),
            launcher_type: "xbox".to_string(),
            external_app_id: Some(external_id),
            edition_label: None,
            platform_label: "PC".to_string(),
            emulator_id: None,
            emulator_profile_id: None,
            multi_disc_group_key: None,
            rom_path: None,
            install_dir: None,
            executable_path: None,
            launch_uri,
            install_uri,
            launch_args: None,
            is_installed: false,
            install_size_bytes: None,
            release_date: None,
            controller_support: None,
        });
    }

    out
}

async fn fetch_gamepass_pc_exclusions() -> (HashSet<String>, HashSet<String>) {
    let mut gp_pfns = HashSet::new();
    let mut gp_product_ids = HashSet::new();

    let Ok(client) = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
    else {
        return (gp_pfns, gp_product_ids);
    };

    // 1) PC Game Pass PFN list
    if let Ok(resp) = client
        .get("https://catalog.gamepass.com/misc/pc-pfns-list")
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(val) = resp.json::<serde_json::Value>().await {
                if let Some(arr) = val.as_array() {
                    for item in arr {
                        if let Some(s) = item.as_str().map(|s| s.trim().to_ascii_lowercase()) {
                            if !s.is_empty() {
                                gp_pfns.insert(s);
                            }
                        }
                    }
                } else if let Some(obj) = val.as_object() {
                    for (k, _) in obj {
                        let kl = k.trim().to_ascii_lowercase();
                        if !kl.is_empty() {
                            gp_pfns.insert(kl);
                        }
                    }
                }
            }
        }
    }

    // 2) PC Game Pass product IDs (SIGL)
    if let Ok(resp) = client
        .get("https://catalog.gamepass.com/sigls/v2?id=fdd9e2a7-0fee-49f6-ad69-4354098401ff&language=en-us&market=US")
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(arr) = resp.json::<Vec<serde_json::Value>>().await {
                for item in arr {
                    if let Some(id) = item
                        .get("id")
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim().to_ascii_lowercase())
                        .filter(|s| !s.is_empty())
                    {
                        gp_product_ids.insert(id);
                    }
                }
            }
        }
    }

    (gp_pfns, gp_product_ids)
}

struct XboxFetchCtx<'a> {
    xsts_token: &'a str,
    uhs: &'a str,
    xuid: &'a str,
    msa_token: Option<&'a str>,
    gp_pfns: &'a HashSet<String>,
    gp_product_ids: &'a HashSet<String>,
}

async fn refresh_xsts_from_msa(
    client: &reqwest::Client,
    msa_token: &str,
) -> Result<(String, String, Option<String>), String> {
    let auth_gen = credentials::auth_generation("xbox");
    let user_body = serde_json::json!({
        "Properties": {
            "AuthMethod": "RPS",
            "SiteName": "user.auth.xboxlive.com",
            "RpsTicket": msa_token
        },
        "RelyingParty": "http://auth.xboxlive.com",
        "TokenType": "JWT"
    });
    let user_resp = client
        .post("https://user.auth.xboxlive.com/user/authenticate")
        .header("Accept", "application/json")
        .json(&user_body)
        .send()
        .await
        .map_err(|e| format!("Xbox user authenticate failed: {e}"))?;
    if !user_resp.status().is_success() {
        return Err(format!(
            "Xbox user authenticate returned HTTP {}",
            user_resp.status()
        ));
    }
    let user_json: serde_json::Value = user_resp
        .json()
        .await
        .map_err(|e| format!("Failed to parse Xbox user token response: {e}"))?;
    let user_token = user_json
        .get("Token")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "Xbox user authenticate response missing Token".to_string())?;

    let xsts_body = serde_json::json!({
        "Properties": {
            "SandboxId": "RETAIL",
            "UserTokens": [user_token]
        },
        "RelyingParty": "http://xboxlive.com",
        "TokenType": "JWT"
    });
    let xsts_resp = client
        .post("https://xsts.auth.xboxlive.com/xsts/authorize")
        .header("Accept", "application/json")
        .json(&xsts_body)
        .send()
        .await
        .map_err(|e| format!("Xbox XSTS authorize failed: {e}"))?;
    if !xsts_resp.status().is_success() {
        return Err(format!(
            "Xbox XSTS authorize returned HTTP {}",
            xsts_resp.status()
        ));
    }
    let xsts_json: serde_json::Value = xsts_resp
        .json()
        .await
        .map_err(|e| format!("Failed to parse Xbox XSTS response: {e}"))?;
    let new_xsts = xsts_json
        .get("Token")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Xbox XSTS response missing Token".to_string())?
        .to_string();
    let xui = xsts_json
        .get("DisplayClaims")
        .and_then(|d| d.get("xui"))
        .and_then(|x| x.as_array())
        .and_then(|arr| arr.first());
    let new_uhs = xui
        .and_then(|u| u.get("uhs"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Xbox XSTS response missing uhs".to_string())?
        .to_string();
    let new_xuid = xui
        .and_then(|u| u.get("xid"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
        .map(String::from);

    if credentials::auth_generation("xbox") != auth_gen {
        return Err("Xbox account was disconnected while refreshing XSTS token".to_string());
    }
    let _ = credentials::save_secret("xbox_xsts_token", &new_xsts);
    let _ = credentials::save_secret("xbox_uhs", &new_uhs);
    if let Some(ref x) = new_xuid {
        let _ = credentials::save_secret("xbox_xuid", x);
    }
    Ok((new_xsts, new_uhs, new_xuid))
}

async fn fetch_owned_games(
    ctx: &XboxFetchCtx<'_>,
    explicitly_owned_ids: &mut HashSet<String>,
    mygames_ok: &mut bool,
) -> Result<Vec<DiscoveredGame>, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {e}"))?;

    let mut active_xuid = ctx.xuid.trim().to_string();
    if active_xuid.is_empty() || !active_xuid.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!("Invalid Xbox xuid '{active_xuid}'"));
    }
    let mut active_xbl_auth = format!("XBL3.0 x={};{}", ctx.uhs, ctx.xsts_token);
    let mut refreshed_once = false;

    // Best-effort query to pcgafd/mygames for explicit ownership/acquisitionType info.
    let mut owned_override_ids: HashSet<String> = HashSet::new();
    let mut mygames_req = client
        .get("https://beige.xboxservices.com/pcgafd/mygames?market=US&language=en-US&appVersion=2605.1001.14.0")
        .header("x-ms-authorization-social", &active_xbl_auth)
        .header("Accept", "application/json");
    if let Some(msa) = ctx.msa_token.filter(|s| !s.trim().is_empty()) {
        mygames_req = mygames_req.header("Authorization", format!("t={msa}"));
    }
    if let Ok(resp) = mygames_req.send().await {
        if resp.status().is_success() {
            if let Ok(val) = resp.json::<serde_json::Value>().await {
                if let Some(items) = val
                    .get("items")
                    .or_else(|| val.get("games"))
                    .and_then(|v| v.as_array())
                {
                    *mygames_ok = true;
                    for item in items {
                        let acq = item
                            .get("acquisitionType")
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        let owned_flag = item
                            .get("isOwned")
                            .or_else(|| item.get("owned"))
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        if owned_flag || acq.eq_ignore_ascii_case("single") {
                            for key in ["pfn", "packageFamilyName", "productId", "storeId"] {
                                if let Some(s) = item
                                    .get(key)
                                    .and_then(|v| v.as_str())
                                    .map(|s| s.trim().to_ascii_lowercase())
                                    .filter(|s| !s.is_empty())
                                {
                                    owned_override_ids.insert(s.clone());
                                    explicitly_owned_ids.insert(s);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // Query Xbox Live TitleHub history.
    let url = format!(
        "https://titlehub.xboxlive.com/users/xuid({active_xuid})/titles/titlehistory/decoration/detail"
    );
    let mut resp = client
        .get(&url)
        .header("x-xbl-contract-version", "2")
        .header("Authorization", &active_xbl_auth)
        .header("Accept-Language", "en-US")
        .send()
        .await
        .map_err(|e| format!("Xbox TitleHub request failed: {e}"))?;

    if resp.status() == reqwest::StatusCode::UNAUTHORIZED && !refreshed_once {
        if let Some(msa) = ctx.msa_token.filter(|s| !s.trim().is_empty()) {
            let (new_xsts, new_uhs, new_xuid) = refresh_xsts_from_msa(&client, msa).await?;
            refreshed_once = true;
            active_xbl_auth = format!("XBL3.0 x={new_uhs};{new_xsts}");
            if let Some(x) = new_xuid {
                active_xuid = x;
            }
            let retry_url = format!(
                "https://titlehub.xboxlive.com/users/xuid({active_xuid})/titles/titlehistory/decoration/detail"
            );
            resp = client
                .get(&retry_url)
                .header("x-xbl-contract-version", "2")
                .header("Authorization", &active_xbl_auth)
                .header("Accept-Language", "en-US")
                .send()
                .await
                .map_err(|e| format!("Xbox TitleHub retry failed: {e}"))?;
        }
    }
    let _ = refreshed_once;

    if !resp.status().is_success() {
        return Err(format!("Xbox TitleHub returned HTTP {}", resp.status()));
    }

    let val: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("Failed to parse Xbox TitleHub response: {e}"))?;

    let mut candidates = Vec::new();
    if let Some(titles) = val.get("titles").and_then(|v| v.as_array()) {
        for item in titles {
            let name = item.get("name").and_then(|v| v.as_str()).map(String::from);
            let pfn = item.get("pfn").and_then(|v| v.as_str()).map(String::from);
            let title_id = item
                .get("titleId")
                .and_then(|v| v.as_str().map(String::from).or_else(|| v.as_u64().map(|n| n.to_string())));
            let title_type = item.get("type").and_then(|v| v.as_str()).map(String::from);
            let devices = item.get("devices").and_then(|v| v.as_array()).map(|arr| {
                arr.iter()
                    .filter_map(|d| d.as_str().map(String::from))
                    .collect()
            });
            let product_id = item
                .get("detail")
                .and_then(|d| d.get("productId"))
                .or_else(|| item.get("productId"))
                .and_then(|v| v.as_str())
                .map(String::from);
            let acquisition_type = item
                .get("detail")
                .and_then(|d| d.get("acquisitionType"))
                .or_else(|| item.get("acquisitionType"))
                .and_then(|v| v.as_str())
                .map(String::from);

            candidates.push(XboxTitleCandidate {
                name,
                pfn,
                title_id,
                title_type,
                devices,
                product_id,
                acquisition_type,
                is_explicitly_owned: None,
            });
        }
    }

    Ok(filter_owned_pc_titles(
        &candidates,
        ctx.gp_pfns,
        ctx.gp_product_ids,
        &owned_override_ids,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_system_and_runtime_packages() {
        assert!(is_xbox_system_or_runtime_package(
            "Microsoft.Xbox360BackwardCompat",
            "Microsoft.Xbox360BackwardCompat_8wekyb3d8bbwe"
        ));
        assert!(is_xbox_system_or_runtime_package(
            "Microsoft.GamingServices",
            "Microsoft.GamingServices_8wekyb3d8bbwe"
        ));
        assert!(is_xbox_system_or_runtime_package(
            "Microsoft.XboxGamingOverlay",
            "Microsoft.XboxGamingOverlay_8wekyb3d8bbwe"
        ));
        assert!(is_xbox_system_or_runtime_package(
            "Microsoft.VCLibs.140.00",
            "Microsoft.VCLibs.140.00_8wekyb3d8bbwe"
        ));
        // Real Microsoft-published games must NOT be rejected.
        assert!(!is_xbox_system_or_runtime_package(
            "Microsoft.FlightSimulator",
            "Microsoft.FlightSimulator_8wekyb3d8bbwe"
        ));
        assert!(!is_xbox_system_or_runtime_package(
            "Halo Infinite",
            "Microsoft.254428597CFE2_8wekyb3d8bbwe"
        ));
    }

    #[test]
    fn parses_microsoft_game_config_display_name() {
        let xml = r#"<Game><ShellVisuals DefaultDisplayName="Forza Horizon 5" PublisherDisplayName="Xbox Game Studios" /></Game>"#;
        assert_eq!(
            parse_microsoft_game_config_title(xml).as_deref(),
            Some("Forza Horizon 5")
        );

        let res_xml = r#"<Game><ShellVisuals DefaultDisplayName="ms-resource:AppDisplayName" /></Game>"#;
        assert_eq!(parse_microsoft_game_config_title(res_xml), None);

        let ent_xml = r#"<Game><ShellVisuals DefaultDisplayName="Tom &amp; Jerry: &quot;Chase&apos; &lt;Edition&gt;&quot;" /><ExecutableList><Executable Name="Game.exe" Id="GameApp" /></ExecutableList></Game>"#;
        assert_eq!(
            parse_microsoft_game_config_title(ent_xml).as_deref(),
            Some("Tom & Jerry: \"Chase' <Edition>\"")
        );
        assert_eq!(
            parse_microsoft_game_config_app_id(ent_xml).as_deref(),
            Some("GameApp")
        );

        let appx_xml = r#"<Package><Applications><Application Id="ShippingApp" Executable="Game.exe" /></Applications></Package>"#;
        assert_eq!(
            parse_appx_manifest_app_id(appx_xml).as_deref(),
            Some("ShippingApp")
        );

        let comment_and_single = r#"<Game><!-- <ShellVisuals DefaultDisplayName="Wrong" /> --><ShellVisuals DefaultDisplayName='Good &#x26; Right' /><ExecutableList><!-- <Executable Id="WrongId" /> --><Executable Id='RealId' /></ExecutableList></Game>"#;
        assert_eq!(
            parse_microsoft_game_config_title(comment_and_single).as_deref(),
            Some("Good & Right")
        );
        assert_eq!(
            parse_microsoft_game_config_app_id(comment_and_single).as_deref(),
            Some("RealId")
        );
        let appx_single = r#"<Package><!-- <Application Id="Bad" /> --><Applications><Application Id='GoodApp' /></Applications></Package>"#;
        assert_eq!(
            parse_appx_manifest_app_id(appx_single).as_deref(),
            Some("GoodApp")
        );
    }

    #[test]
    fn filters_owned_pc_titles_strictly() {
        let mut gp_pfns = HashSet::new();
        gp_pfns.insert("studio.gamepassonly_abc".to_string());
        gp_pfns.insert("studio.ownedandgp_abc".to_string());

        let mut gp_product_ids = HashSet::new();
        gp_product_ids.insert("9gpprod".to_string());

        let mut owned_override = HashSet::new();
        owned_override.insert("studio.ownedandgp_abc".to_string());

        let candidates = vec![
            // System runtime -> reject
            XboxTitleCandidate {
                name: Some("Xbox 360 Backward Compat".into()),
                pfn: Some("Microsoft.Xbox360BackwardCompat_8wekyb3d8bbwe".into()),
                title_id: Some("1".into()),
                title_type: Some("Game".into()),
                devices: Some(vec!["PC".into()]),
                product_id: None,
                acquisition_type: Some("Single".into()),
                is_explicitly_owned: Some(true),
            },
            // Console-only -> reject
            XboxTitleCandidate {
                name: Some("Console Exclusive".into()),
                pfn: Some("Studio.ConsoleGame_abc".into()),
                title_id: Some("2".into()),
                title_type: Some("Game".into()),
                devices: Some(vec!["XboxSeries".into()]),
                product_id: None,
                acquisition_type: Some("Single".into()),
                is_explicitly_owned: Some(true),
            },
            // Non-game application -> reject
            XboxTitleCandidate {
                name: Some("Xbox Accessories".into()),
                pfn: Some("Microsoft.Accessories_abc".into()),
                title_id: Some("3".into()),
                title_type: Some("Application".into()),
                devices: Some(vec!["PC".into()]),
                product_id: None,
                acquisition_type: Some("Single".into()),
                is_explicitly_owned: Some(true),
            },
            // Game Pass only -> reject
            XboxTitleCandidate {
                name: Some("Game Pass Rental".into()),
                pfn: Some("Studio.GamePassOnly_abc".into()),
                title_id: Some("4".into()),
                title_type: Some("Game".into()),
                devices: Some(vec!["PC".into()]),
                product_id: Some("9GPPROD".into()),
                acquisition_type: Some("Recurring".into()),
                is_explicitly_owned: Some(false),
            },
            // Owned PC game NOT on Game Pass -> keep
            XboxTitleCandidate {
                name: Some("Age of Empires IV".into()),
                pfn: Some("Microsoft.Cardinal_8wekyb3d8bbwe".into()),
                title_id: Some("5".into()),
                title_type: Some("Game".into()),
                devices: Some(vec!["PC".into()]),
                product_id: Some("9N94NCGM1Q2N".into()),
                acquisition_type: None,
                is_explicitly_owned: None,
            },
            // Owned PC game that is ALSO on Game Pass -> keep because explicitly owned
            XboxTitleCandidate {
                name: Some("Forza Horizon 5".into()),
                pfn: Some("Studio.OwnedAndGP_abc".into()),
                title_id: Some("6".into()),
                title_type: Some("Game".into()),
                devices: Some(vec!["PC".into(), "XboxSeries".into()]),
                product_id: Some("9NKX70BBCDRN".into()),
                acquisition_type: None,
                is_explicitly_owned: None,
            },
        ];

        let filtered = filter_owned_pc_titles(&candidates, &gp_pfns, &gp_product_ids, &owned_override);
        let titles: Vec<&str> = filtered.iter().map(|g| g.title.as_str()).collect();
        assert_eq!(titles, vec!["Age of Empires IV", "Forza Horizon 5"]);
        assert_eq!(
            filtered[0].install_uri.as_deref(),
            Some("ms-windows-store://pdp/?PFN=Microsoft.Cardinal_8wekyb3d8bbwe")
        );
    }

    #[test]
    fn cleans_xbox_titles() {
        assert_eq!(clean_xbox_title("Forza Horizon® 5 (PC)"), "Forza Horizon 5");
        assert_eq!(clean_xbox_title("Halo Infinite™ - Windows 10"), "Halo Infinite");
        assert_eq!(clean_xbox_title("Sea of Thieves© (Windows 11)"), "Sea of Thieves");
        assert_eq!(clean_xbox_title("Minecraft for Windows"), "Minecraft");
        assert_eq!(clean_xbox_title("Gears 5 (Windows) (PC)"), "Gears 5");
        assert_eq!(clean_xbox_title("Starfield"), "Starfield");
    }
}
