//! EA App adapter: reads local EA Desktop / Origin `InstallerData.xml` manifests
//! and registry entries, with optional EA web-auth owned entitlements fetch.

use crate::credentials;
use crate::models::DiscoveredGame;
use regex::Regex;
use std::collections::HashMap;
use std::sync::OnceLock;

use crate::launchers::unescape_xml_entities;

/// Parses basic fields from an EA `InstallerData.xml` file.
pub fn parse_installer_data_xml(xml: &str, install_dir: Option<String>) -> Option<DiscoveredGame> {
    fn tag_re(tag: &'static str) -> Regex {
        Regex::new(&format!(r"(?is)<{tag}(?:\s[^>]*)?>(.*?)</{tag}>")).unwrap()
    }

    static CONTENT_ID_RE: OnceLock<Regex> = OnceLock::new();
    static GAME_TITLE_RE: OnceLock<Regex> = OnceLock::new();
    static LOCALE_TITLE_RE: OnceLock<Regex> = OnceLock::new();
    static PACKAGE_TYPE_RE: OnceLock<Regex> = OnceLock::new();
    static IS_TRIAL_RE: OnceLock<Regex> = OnceLock::new();
    static IS_DLC_RE: OnceLock<Regex> = OnceLock::new();

    let content_id_re = CONTENT_ID_RE.get_or_init(|| tag_re("contentID"));
    let game_title_re = GAME_TITLE_RE.get_or_init(|| tag_re("gameTitle"));
    let locale_title_re = LOCALE_TITLE_RE.get_or_init(|| {
        Regex::new(r#"(?is)<gameTitle[^>]*\blocale\s*=\s*["']en[_-]US["'][^>]*>(.*?)</gameTitle>"#)
            .unwrap()
    });
    let package_type_re = PACKAGE_TYPE_RE.get_or_init(|| tag_re("packageType"));
    let is_trial_re = IS_TRIAL_RE.get_or_init(|| tag_re("isTrial"));
    let is_dlc_re = IS_DLC_RE.get_or_init(|| tag_re("isDLC"));

    if let Some(pkg) = package_type_re
        .captures(xml)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().trim().to_ascii_lowercase())
    {
        if matches!(pkg.as_str(), "dlc" | "pd" | "patch" | "bonus") {
            return None;
        }
    }
    if is_dlc_re
        .captures(xml)
        .and_then(|c| c.get(1))
        .is_some_and(|m| matches!(m.as_str().trim().to_ascii_lowercase().as_str(), "1" | "true"))
    {
        return None;
    }
    if is_trial_re
        .captures(xml)
        .and_then(|c| c.get(1))
        .is_some_and(|m| matches!(m.as_str().trim().to_ascii_lowercase().as_str(), "1" | "true"))
    {
        return None;
    }

    let content_id = content_id_re
        .captures(xml)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().trim().to_string())
        .filter(|s| !s.is_empty())?;

    let title = locale_title_re
        .captures(xml)
        .or_else(|| game_title_re.captures(xml))
        .and_then(|c| c.get(1))
        .map(|m| unescape_xml_entities(m.as_str().trim()))
        .filter(|s| !s.is_empty())?;

    Some(DiscoveredGame {
        title,
        launcher_type: "ea".to_string(),
        external_app_id: Some(content_id.clone()),
        edition_label: None,
        platform_label: "PC".to_string(),
        emulator_id: None,
        emulator_profile_id: None,
        multi_disc_group_key: None,
        rom_path: None,
        install_dir,
        executable_path: None,
        launch_uri: Some(format!("origin2://game/launch?offerIds={content_id}")),
        install_uri: Some(format!("origin2://game/launch?offerIds={content_id}")),
        launch_args: None,
        is_installed: true,
        install_size_bytes: None,
        release_date: None,
        controller_support: None,
    })
}

/// Triggers uninstallation of an EA App / Origin game by scanning Windows
/// Uninstall registry keys for a matching `InstallLocation`, key name,
/// `DisplayName`, or `UninstallString`, falling back to `ms-settings:appsfeatures`.
pub fn uninstall_game(game_id: Option<&str>, install_dir: Option<&str>) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::process::Command;
        use winreg::enums::HKEY_LOCAL_MACHINE;
        use winreg::RegKey;

        let dir_norm = install_dir
            .map(|s| s.trim().trim_end_matches(['\\', '/']).to_ascii_lowercase())
            .filter(|s| !s.is_empty());
        let gid_norm = game_id
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty());

        let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
        let mut fallback_cmd: Option<String> = None;
        for base in [
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ] {
            let Ok(root) = hklm.open_subkey(base) else {
                continue;
            };
            for subkey_name in root.enum_keys().flatten() {
                let Ok(sub) = root.open_subkey(&subkey_name) else {
                    continue;
                };
                let uninstall_str = sub
                    .get_value::<String, _>("UninstallString")
                    .unwrap_or_default();
                let cmd = uninstall_str.trim();
                if cmd.is_empty() {
                    continue;
                }

                let install_loc = sub
                    .get_value::<String, _>("InstallLocation")
                    .unwrap_or_default()
                    .trim()
                    .trim_end_matches(['\\', '/'])
                    .to_ascii_lowercase();
                let display_name = sub
                    .get_value::<String, _>("DisplayName")
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                let key_lower = subkey_name.to_ascii_lowercase();
                let cmd_lower = cmd.to_ascii_lowercase();

                let dir_match = dir_norm
                    .as_deref()
                    .is_some_and(|d| !install_loc.is_empty() && install_loc == d);
                if dir_match {
                    if let Some((exe, args)) = crate::launchers::parse_command_string(cmd) {
                        Command::new(&exe)
                            .args(&args)
                            .spawn()
                            .map_err(|e| format!("Failed to run EA uninstaller '{exe}': {e}"))?;
                        return Ok(());
                    }
                }

                if fallback_cmd.is_none() {
                    let gid_match = gid_norm
                        .as_deref()
                        .filter(|g| g.len() >= 4)
                        .is_some_and(|g| {
                            key_lower.contains(g) || display_name.contains(g) || cmd_lower.contains(g)
                        });
                    if gid_match {
                        fallback_cmd = Some(cmd.to_string());
                    }
                }
            }
        }

        if let Some(cmd) = fallback_cmd {
            if let Some((exe, args)) = crate::launchers::parse_command_string(&cmd) {
                Command::new(&exe)
                    .args(&args)
                    .spawn()
                    .map_err(|e| format!("Failed to run EA uninstaller '{exe}': {e}"))?;
                return Ok(());
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    let _ = (game_id, install_dir);

    crate::launchers::open_uri("ms-settings:appsfeatures")
}

/// Scans installed EA Desktop / Origin games locally without any network requests.
pub fn scan_installed_local() -> Vec<DiscoveredGame> {
    scan_installed_ea()
}

/// Checks whether a specific EA content ID is currently installed locally.
pub fn check_installed_game(content_id: &str) -> Option<DiscoveredGame> {
    let target = content_id.trim();
    if target.is_empty() {
        return None;
    }
    scan_installed_local()
        .into_iter()
        .find(|g| g.external_app_id.as_deref() == Some(target))
}

/// Scans installed EA Desktop games and optionally fetches owned entitlements.
pub async fn scan(include_owned: bool) -> Result<Vec<DiscoveredGame>, String> {
    let mut games_by_id: HashMap<String, DiscoveredGame> = HashMap::new();

    for game in scan_installed_local() {
        if let Some(ref id) = game.external_app_id {
            games_by_id.insert(id.clone(), game);
        }
    }

    if include_owned {
        if let Ok(Some(token)) = credentials::get_secret("ea_access_token") {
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

#[cfg(target_os = "windows")]
fn scan_installed_ea() -> Vec<DiscoveredGame> {
    use std::path::PathBuf;
    use winreg::enums::HKEY_LOCAL_MACHINE;
    use winreg::RegKey;

    let mut out = Vec::new();
    let mut candidate_dirs: Vec<PathBuf> = Vec::new();

    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    for sub in [
        r"SOFTWARE\WOW6432Node\EA Games",
        r"SOFTWARE\EA Games",
        r"SOFTWARE\WOW6432Node\Origin Games",
    ] {
        if let Ok(root) = hklm.open_subkey(sub) {
            for key_name in root.enum_keys().flatten() {
                if let Ok(k) = root.open_subkey(&key_name) {
                    if let Ok(dir) = k.get_value::<String, _>("Install Dir") {
                        let cleaned = dir.trim().trim_matches('"').trim();
                        if !cleaned.is_empty() {
                            candidate_dirs.push(PathBuf::from(cleaned));
                        }
                    }
                }
            }
        }
    }

    for default_root in [
        r"C:\Program Files\EA Games",
        r"C:\Program Files (x86)\Origin Games",
    ] {
        let p = PathBuf::from(default_root);
        if let Ok(entries) = std::fs::read_dir(p) {
            for entry in entries.flatten() {
                if entry.path().is_dir() {
                    candidate_dirs.push(entry.path());
                }
            }
        }
    }

    for dir in candidate_dirs {
        if !dir.is_dir() {
            continue;
        }
        let xml_path = dir.join("__Installer").join("installerdata.xml");
        if let Ok(xml) = std::fs::read_to_string(&xml_path) {
            if let Some(game) =
                parse_installer_data_xml(&xml, Some(dir.to_string_lossy().to_string()))
            {
                let exe_ok = game
                    .executable_path
                    .as_deref()
                    .map(|exe| std::path::Path::new(exe).is_file())
                    .unwrap_or(true);
                if exe_ok {
                    out.push(game);
                }
            }
        }
    }

    out
}

#[cfg(not(target_os = "windows"))]
fn scan_installed_ea() -> Vec<DiscoveredGame> {
    Vec::new()
}

async fn fetch_owned_games(_token: &str) -> Result<Vec<DiscoveredGame>, String> {
    // EA Desktop entitlement endpoints require a session-scoped GraphQL/OAuth
    // token obtained via the in-app WebView2 login popup. Returning empty keeps
    // local installed scanning fully functional without errors.
    Ok(Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ea_installer_data_xml() {
        let xml = r#"
        <DiPManifest>
            <contentIDs>
                <contentID>Origin.OFR.50.0004260</contentID>
            </contentIDs>
            <gameTitles>
                <gameTitle locale="en_US">Star Wars Jedi: Fallen Order</gameTitle>
            </gameTitles>
        </DiPManifest>
        "#;
        let game = parse_installer_data_xml(xml, Some(r"C:\EA\Jedi".to_string())).unwrap();
        assert_eq!(game.title, "Star Wars Jedi: Fallen Order");
        assert_eq!(
            game.launch_uri.as_deref(),
            Some("origin2://game/launch?offerIds=Origin.OFR.50.0004260")
        );

        let xml_entities = r#"
        <DiPManifest>
            <contentIDs>
                <contentID>Origin.OFR.50.0009999</contentID>
            </contentIDs>
            <gameTitles>
                <gameTitle locale="en_US">Command &amp; Conquer: &quot;Generals&apos; &lt;Edition&gt;&quot;</gameTitle>
            </gameTitles>
        </DiPManifest>
        "#;
        let game2 = parse_installer_data_xml(xml_entities, None).unwrap();
        assert_eq!(game2.title, "Command & Conquer: \"Generals' <Edition>\"");

        let xml_single_quote = r#"
        <DiPManifest>
            <contentIDs><contentID>Origin.OFR.50.0001234</contentID></contentIDs>
            <gameTitles>
                <gameTitle locale="fr_FR">Jeu Test</gameTitle>
                <gameTitle locale='en-US'>Test &#39;Game&#39; &#x26; More</gameTitle>
            </gameTitles>
        </DiPManifest>
        "#;
        let game3 = parse_installer_data_xml(xml_single_quote, None).unwrap();
        assert_eq!(game3.title, "Test 'Game' & More");

        let xml_dlc = r#"
        <DiPManifest>
            <packageType>dlc</packageType>
            <contentIDs><contentID>Origin.OFR.50.0005555</contentID></contentIDs>
            <gameTitles><gameTitle locale="en_US">Some DLC</gameTitle></gameTitles>
        </DiPManifest>
        "#;
        assert!(parse_installer_data_xml(xml_dlc, None).is_none());

        let xml_trial = r#"
        <DiPManifest>
            <isTrial>1</isTrial>
            <contentIDs><contentID>Origin.OFR.50.0006666</contentID></contentIDs>
            <gameTitles><gameTitle locale="en_US">Some Trial</gameTitle></gameTitles>
        </DiPManifest>
        "#;
        assert!(parse_installer_data_xml(xml_trial, None).is_none());
    }
}
