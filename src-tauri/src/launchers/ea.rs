//! EA App adapter: reads local EA Desktop / Origin `InstallerData.xml` manifests
//! and registry entries, with optional EA web-auth owned entitlements fetch.

use crate::launchers::{
    build_http_client, finalize_games, find_installed_by_id, get_trimmed_secret, index_games_by_id,
    make_pc_game, merge_owned_games, strip_trademarks_and_collapse_ws, strip_xml_comments,
    unescape_xml_entities,
};
#[cfg(test)]
use crate::launchers::decode_xml_bytes;
#[cfg(target_os = "windows")]
use crate::launchers::{read_xml_file, spawn_uninstall_cmd, UNINSTALL_REG_PATHS};
use crate::models::DiscoveredGame;
use regex::Regex;
use std::sync::OnceLock;

/// Parses basic fields from an EA `InstallerData.xml` file.
pub fn parse_installer_data_xml(xml: &str, install_dir: Option<String>) -> Option<DiscoveredGame> {
    fn tag_re(tag: &'static str) -> Regex {
        Regex::new(&format!(r"(?is)<{tag}(?:\s[^>]*)?>(.*?)</{tag}>")).unwrap()
    }
    fn has_true_tag(re: &Regex, xml: &str) -> bool {
        re.captures(xml)
            .and_then(|c| c.get(1))
            .is_some_and(|m| matches!(m.as_str().trim().to_ascii_lowercase().as_str(), "1" | "true"))
    }

    static CONTENT_ID_RE: OnceLock<Regex> = OnceLock::new();
    static GAME_TITLE_RE: OnceLock<Regex> = OnceLock::new();
    static LOCALE_TITLE_RE: OnceLock<Regex> = OnceLock::new();
    static PACKAGE_TYPE_RE: OnceLock<Regex> = OnceLock::new();
    static IS_TRIAL_RE: OnceLock<Regex> = OnceLock::new();
    static IS_DLC_RE: OnceLock<Regex> = OnceLock::new();

    let cleaned_xml = strip_xml_comments(xml);
    let xml = cleaned_xml.as_str();

    let pkg_is_excluded = PACKAGE_TYPE_RE
        .get_or_init(|| tag_re("packageType"))
        .captures(xml)
        .and_then(|c| c.get(1))
        .is_some_and(|m| {
            matches!(
                m.as_str().trim().to_ascii_lowercase().as_str(),
                "dlc" | "pd" | "patch" | "bonus"
            )
        });
    if pkg_is_excluded
        || has_true_tag(IS_DLC_RE.get_or_init(|| tag_re("isDLC")), xml)
        || has_true_tag(IS_TRIAL_RE.get_or_init(|| tag_re("isTrial")), xml)
    {
        return None;
    }

    let content_id = CONTENT_ID_RE
        .get_or_init(|| tag_re("contentID"))
        .captures(xml)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().trim().to_string())
        .filter(|s| !s.is_empty())?;

    let locale_title_re = LOCALE_TITLE_RE.get_or_init(|| {
        Regex::new(r#"(?is)<gameTitle[^>]*\blocale\s*=\s*["']en[_-]US["'][^>]*>(.*?)</gameTitle>"#)
            .unwrap()
    });
    let title = locale_title_re
        .captures(xml)
        .or_else(|| GAME_TITLE_RE.get_or_init(|| tag_re("gameTitle")).captures(xml))
        .and_then(|c| c.get(1))
        .map(|m| unescape_xml_entities(m.as_str().trim()))
        .filter(|s| !s.is_empty())?;

    let uri = format!("origin2://game/launch?offerIds={content_id}");
    let mut game = make_pc_game("ea", content_id, title, true, Some(uri.clone()), Some(uri));
    game.install_dir = install_dir;
    Some(game)
}

/// Triggers uninstallation of an EA App / Origin game by scanning Windows
/// Uninstall registry keys for a matching `InstallLocation`, key name,
/// `DisplayName`, or `UninstallString`, falling back to `ms-settings:appsfeatures`.
pub fn uninstall_game(game_id: Option<&str>, install_dir: Option<&str>) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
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
        for base in UNINSTALL_REG_PATHS {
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
                if dir_norm
                    .as_deref()
                    .is_some_and(|d| !install_loc.is_empty() && install_loc == d)
                    && spawn_uninstall_cmd(cmd, "EA")?
                {
                    return Ok(());
                }

                if fallback_cmd.is_none() {
                    let display_name = sub
                        .get_value::<String, _>("DisplayName")
                        .unwrap_or_default()
                        .to_ascii_lowercase();
                    let publisher = sub
                        .get_value::<String, _>("Publisher")
                        .unwrap_or_default();
                    let key_lower = subkey_name.to_ascii_lowercase();
                    let cmd_lower = cmd.to_ascii_lowercase();
                    let exact_key_match = gid_norm.as_deref().is_some_and(|g| key_lower == g);
                    let gid_match = exact_key_match
                        || (is_ea_publisher(&publisher)
                            && gid_norm
                                .as_deref()
                                .filter(|g| g.len() >= 4)
                                .is_some_and(|g| {
                                    key_lower.contains(g)
                                        || display_name.contains(g)
                                        || cmd_lower.contains(g)
                                }));
                    if gid_match {
                        fallback_cmd = Some(cmd.to_string());
                    }
                }
            }
        }

        if let Some(cmd) = fallback_cmd {
            if spawn_uninstall_cmd(&cmd, "EA")? {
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
    find_installed_by_id(scan_installed_local(), content_id)
}

/// Scans installed EA Desktop games and optionally fetches owned entitlements.
pub async fn scan(include_owned: bool) -> Result<Vec<DiscoveredGame>, String> {
    let mut games_by_id = index_games_by_id(scan_installed_local());

    if include_owned {
        if let Some(token) = get_trimmed_secret("ea_access_token") {
            match fetch_owned_games(&token).await {
                Ok(owned) => merge_owned_games(&mut games_by_id, owned),
                Err(e) => {
                    let auth_err = e.contains("401") || e.contains("403");
                    if auth_err || games_by_id.is_empty() {
                        return Err(format!(
                            "EA owned-library sync failed: {e}. Try signing in again in Settings → Stores."
                        ));
                    }
                    eprintln!("[arcus][ea] owned-library sync failed (keeping installed games): {e}");
                }
            }
        }
    }

    Ok(finalize_games(games_by_id))
}

#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
fn is_ea_publisher(publisher: &str) -> bool {
    let p = publisher.trim().to_ascii_lowercase();
    p == "ea" || p.starts_with("ea ") || p.starts_with("ea,") || p.contains("electronic arts")
}

#[cfg(target_os = "windows")]
fn read_installer_data_xml(path: &std::path::Path) -> Option<String> {
    read_xml_file(path)
}

#[cfg(target_os = "windows")]
fn scan_installed_ea() -> Vec<DiscoveredGame> {
    use std::collections::HashSet;
    use std::path::PathBuf;
    use winreg::enums::HKEY_LOCAL_MACHINE;
    use winreg::RegKey;

    let mut out = Vec::new();
    let mut candidate_dirs: Vec<PathBuf> = Vec::new();
    let mut seen_dirs: HashSet<String> = HashSet::new();

    let mut push_dir = |dir: PathBuf| {
        let key = dir
            .to_string_lossy()
            .trim()
            .trim_end_matches(['\\', '/'])
            .replace('/', "\\")
            .to_ascii_lowercase();
        if !key.is_empty() && seen_dirs.insert(key) {
            candidate_dirs.push(dir);
        }
    };

    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    for sub in [
        r"SOFTWARE\WOW6432Node\EA Games",
        r"SOFTWARE\EA Games",
        r"SOFTWARE\WOW6432Node\Origin Games",
        r"SOFTWARE\Origin Games",
    ] {
        if let Ok(root) = hklm.open_subkey(sub) {
            for key_name in root.enum_keys().flatten() {
                if let Ok(k) = root.open_subkey(&key_name) {
                    if let Ok(dir) = k.get_value::<String, _>("Install Dir") {
                        let cleaned = dir.trim().trim_matches('"').trim();
                        if !cleaned.is_empty() {
                            push_dir(PathBuf::from(cleaned));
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
                    push_dir(entry.path());
                }
            }
        }
    }

    for dir in candidate_dirs {
        if !dir.is_dir() {
            continue;
        }
        let xml_path = dir.join("__Installer").join("installerdata.xml");
        if let Some(xml) = read_installer_data_xml(&xml_path) {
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

const EA_GRAPHQL_URL: &str = "https://service-aggregation-layer.juno.ea.com/graphql";
const EA_OWNED_GAMES_HASH: &str =
    "779f1cd1355699752e20c0b3877847f4e3010ef5de131c248e98f8eff84f0718";

fn clean_ea_title(raw: &str) -> String {
    strip_trademarks_and_collapse_ws(raw)
}

/// Parses one page of EA's `getPreloadedOwnedGames` GraphQL response into
/// `(games, next_cursor)`, filtering out trials and launcher wrappers.
pub fn parse_ea_owned_games_json(
    json_str: &str,
) -> Result<(Vec<DiscoveredGame>, Option<serde_json::Value>), String> {
    let val: serde_json::Value = serde_json::from_str(json_str)
        .map_err(|e| format!("Failed to parse EA GraphQL response: {e}"))?;

    let owned_node = match val.pointer("/data/me/ownedGameProducts") {
        Some(node) if !node.is_null() => node,
        _ => {
            if let Some(errs) = val.get("errors").and_then(|v| v.as_array()) {
                if let Some(first_msg) = errs
                    .first()
                    .and_then(|e| e.get("message"))
                    .and_then(|m| m.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    return Err(format!("EA GraphQL error: {first_msg}"));
                }
            }
            return Err("EA GraphQL response missing data.me.ownedGameProducts".to_string());
        }
    };

    let next_cursor = owned_node.get("next").and_then(|v| {
        if let Some(s) = v.as_str() {
            let trimmed = s.trim();
            (!trimmed.is_empty()).then(|| serde_json::Value::String(trimmed.to_string()))
        } else if let Some(n) = v.as_i64() {
            Some(serde_json::Value::from(n))
        } else {
            v.as_u64().map(serde_json::Value::from)
        }
    });

    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();

    if let Some(items) = owned_node.get("items").and_then(|v| v.as_array()) {
        for item in items {
            let is_ungated_trial = item
                .get("isUngatedTrial")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let has_trial_details = item.get("trialDetails").is_some_and(|v| !v.is_null());
            if is_ungated_trial || has_trial_details {
                continue;
            }

            let product = item.get("product");
            let is_launcher = item
                .pointer("/baseItem/isLauncher")
                .or_else(|| item.pointer("/product/baseItem/isLauncher"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if is_launcher {
                continue;
            }

            let Some(offer_id) = item
                .get("originOfferId")
                .or_else(|| product.and_then(|p| p.get("originOfferId")))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };

            let raw_name = product
                .and_then(|p| p.get("name"))
                .or_else(|| item.get("name"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let title = clean_ea_title(raw_name);
            if title.is_empty() || !seen.insert(offer_id.to_ascii_lowercase()) {
                continue;
            }

            let uri = format!("origin2://game/launch?offerIds={offer_id}");
            out.push(make_pc_game(
                "ea",
                offer_id.to_string(),
                title,
                false,
                Some(uri.clone()),
                Some(uri),
            ));
        }
    }

    Ok((out, next_cursor))
}

async fn fetch_owned_games(token: &str) -> Result<Vec<DiscoveredGame>, String> {
    use std::collections::HashSet;

    const MAX_EA_PAGES: usize = 20;

    let client = build_http_client(20, "EA")?;

    let extensions = serde_json::json!({
        "persistedQuery": {
            "version": 1,
            "sha256Hash": EA_OWNED_GAMES_HASH
        }
    })
    .to_string();

    let mut out = Vec::new();
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut seen_cursors: HashSet<String> = HashSet::new();
    let mut offset: Option<serde_json::Value> = None;

    for page_idx in 0..MAX_EA_PAGES {
        let variables = serde_json::json!({
            "isMac": false,
            "addFieldsToPreloadGames": true,
            "locale": "en",
            "limit": 500,
            "next": offset,
            "type": ["DIGITAL_FULL_GAME", "PACKAGED_FULL_GAME"],
            "entitlementEnabled": true,
            "storefronts": ["EA"],
            "ownershipMethods": [
                "UNKNOWN",
                "ASSOCIATION",
                "PURCHASE",
                "REDEMPTION",
                "GIFT_RECEIPT",
                "ENTITLEMENT_GRANT",
                "DIRECT_ENTITLEMENT",
                "PRE_ORDER_PURCHASE"
            ],
            "platforms": ["PC"]
        })
        .to_string();

        let resp = client
            .get(EA_GRAPHQL_URL)
            .bearer_auth(token)
            .query(&[
                ("operationName", "getPreloadedOwnedGames"),
                ("variables", variables.as_str()),
                ("extensions", extensions.as_str()),
            ])
            .send()
            .await
            .map_err(|e| format!("EA GraphQL request failed: {e}"))?;

        if !resp.status().is_success() {
            return Err(format!(
                "EA GraphQL returned HTTP {} on page {}",
                resp.status(),
                page_idx + 1
            ));
        }

        let body = resp
            .text()
            .await
            .map_err(|e| format!("Failed to read EA GraphQL response: {e}"))?;
        let (page_games, next) = parse_ea_owned_games_json(&body)?;
        for g in page_games {
            if let Some(ref id) = g.external_app_id {
                if seen_ids.insert(id.to_ascii_lowercase()) {
                    out.push(g);
                }
            }
        }
        match next {
            Some(c) if seen_cursors.insert(c.to_string()) => offset = Some(c),
            _ => break,
        }
    }

    Ok(out)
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

    #[test]
    fn ea_publisher_check_and_utf16_xml_decoding() {
        assert!(is_ea_publisher("Electronic Arts"));
        assert!(is_ea_publisher("Electronic Arts, Inc."));
        assert!(is_ea_publisher("EA"));
        assert!(is_ea_publisher("EA Sports"));
        assert!(is_ea_publisher("EA, Inc."));
        assert!(!is_ea_publisher("Easy Software"));
        assert!(!is_ea_publisher("Valve"));
        assert!(!is_ea_publisher(""));

        let xml = r#"<DiPManifest><contentIDs><contentID>OFR.1</contentID></contentIDs><gameTitles><gameTitle locale="en_US">Mass Effect</gameTitle></gameTitles></DiPManifest>"#;
        let mut utf16le = vec![0xFF, 0xFE];
        for u in xml.encode_utf16() {
            utf16le.extend_from_slice(&u.to_le_bytes());
        }
        assert_eq!(
            parse_installer_data_xml(&decode_xml_bytes(&utf16le), None)
                .unwrap()
                .title,
            "Mass Effect"
        );

        let mut utf16be = vec![0xFE, 0xFF];
        for u in xml.encode_utf16() {
            utf16be.extend_from_slice(&u.to_be_bytes());
        }
        assert_eq!(
            parse_installer_data_xml(&decode_xml_bytes(&utf16be), None)
                .unwrap()
                .title,
            "Mass Effect"
        );

        let utf8_bom = format!("\u{feff}{xml}");
        assert_eq!(
            parse_installer_data_xml(&decode_xml_bytes(utf8_bom.as_bytes()), None)
                .unwrap()
                .title,
            "Mass Effect"
        );
    }

    #[test]
    fn parses_ea_owned_games_graphql_and_filters_trials_and_launchers() {
        let json = r#"{
            "data": {
                "me": {
                    "ownedGameProducts": {
                        "next": "cursor_2",
                        "items": [
                            {
                                "originOfferId": "Origin.OFR.50.0004260",
                                "isUngatedTrial": false,
                                "trialDetails": null,
                                "baseItem": { "isLauncher": false },
                                "product": { "name": "Star Wars Jedi™: Fallen Order" }
                            },
                            {
                                "originOfferId": "Origin.OFR.TRIAL.1",
                                "isUngatedTrial": true,
                                "product": { "name": "Some Trial" }
                            },
                            {
                                "originOfferId": "Origin.OFR.TRIAL.2",
                                "trialDetails": { "duration": 10 },
                                "product": { "name": "EA Play Trial" }
                            },
                            {
                                "originOfferId": "Origin.OFR.LAUNCHER.1",
                                "baseItem": { "isLauncher": true },
                                "product": { "name": "Launcher Wrapper" }
                            }
                        ]
                    }
                }
            }
        }"#;
        let (games, next) = parse_ea_owned_games_json(json).unwrap();
        assert_eq!(next, Some(serde_json::Value::String("cursor_2".to_string())));
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].title, "Star Wars Jedi : Fallen Order");
        assert_eq!(
            games[0].external_app_id.as_deref(),
            Some("Origin.OFR.50.0004260")
        );
        assert_eq!(
            games[0].launch_uri.as_deref(),
            Some("origin2://game/launch?offerIds=Origin.OFR.50.0004260")
        );
        assert!(!games[0].is_installed);
    }

    #[test]
    fn ea_xml_parser_ignores_comments() {
        let xml = r#"
        <DiPManifest>
            <!-- <packageType>dlc</packageType> <isTrial>1</isTrial> -->
            <!-- <gameTitle locale="en_US">Commented Title</gameTitle> -->
            <contentIDs><contentID>Origin.OFR.50.0007777</contentID></contentIDs>
            <gameTitles><gameTitle locale="en_US">Real Game Title</gameTitle></gameTitles>
        </DiPManifest>
        "#;
        let game = parse_installer_data_xml(xml, None).unwrap();
        assert_eq!(game.title, "Real Game Title");
        assert_eq!(
            game.external_app_id.as_deref(),
            Some("Origin.OFR.50.0007777")
        );
    }

    #[test]
    fn ea_graphql_allows_partial_errors_and_preserves_int_cursor() {
        let partial = r#"{
            "errors": [{ "message": "non-fatal field warning" }],
            "data": {
                "me": {
                    "ownedGameProducts": {
                        "next": 500,
                        "items": [
                            {
                                "originOfferId": "Origin.OFR.50.0008888",
                                "product": { "name": "It Takes Two" }
                            }
                        ]
                    }
                }
            }
        }"#;
        let (games, next) = parse_ea_owned_games_json(partial).unwrap();
        assert_eq!(next, Some(serde_json::Value::from(500)));
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].title, "It Takes Two");

        let fatal = r#"{
            "errors": [{ "message": "Unauthorized" }],
            "data": { "me": null }
        }"#;
        let err = parse_ea_owned_games_json(fatal).unwrap_err();
        assert!(err.contains("Unauthorized"));
    }
}
