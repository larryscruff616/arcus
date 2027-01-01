//! Unified launcher & emulator adapter layer for Arcus.

pub mod custom;
pub mod ea;
pub mod emulators;
pub mod epic;
pub mod gog;
pub mod process_monitor;
pub mod steam;
pub mod sublauncher;
pub mod ubisoft;
pub mod xbox;

pub use custom::{parse_shortcut_files, scan_custom_games_folder, ParsedShortcutItem};

use crate::models::{
    DetectedEmulator, DiscoveredGame, Emulator, GameSource, RetroArchCoreInfo,
};

/// Scans a storefront for installed games and optionally fetches the user's
/// full owned library via authenticated API tokens stored in `credentials`.
pub async fn scan_store(store: &str, include_owned: bool) -> Result<Vec<DiscoveredGame>, String> {
    match store.to_lowercase().as_str() {
        "steam" => steam::scan(include_owned).await,
        "epic" => epic::scan(include_owned).await,
        "gog" => gog::scan(include_owned).await,
        "ea" => ea::scan(include_owned).await,
        "xbox" => xbox::scan(include_owned).await,
        "ubisoft" => ubisoft::scan(include_owned).await,
        other => Err(format!("Unsupported store '{other}'")),
    }
}

/// Auto-detects installed emulators across user-specified folders and standard
/// Windows paths using `emulators.json` definitions.
pub fn detect_emulators(
    search_dirs: Vec<String>,
    definitions_json: &str,
) -> Result<Vec<DetectedEmulator>, String> {
    emulators::detect_emulators(search_dirs, definitions_json)
}

/// Scans all configured platform ROM folders for a single emulator profile.
pub fn scan_emulator_roms(emulator: &Emulator) -> Result<Vec<DiscoveredGame>, String> {
    emulators::scan_emulator_roms(emulator)
}

/// Lists curated RetroArch Libretro cores and detects installed cores beside `executable_path`.
pub fn list_retroarch_cores(executable_path: Option<&str>) -> Vec<RetroArchCoreInfo> {
    emulators::list_retroarch_cores(executable_path)
}

/// Options controlling how game sources are launched.
#[derive(Debug, Clone, Copy)]
pub struct LaunchOptions {
    pub gog_launch_via_galaxy: bool,
    pub skip_game_launchers: bool,
}

impl Default for LaunchOptions {
    fn default() -> Self {
        Self {
            gog_launch_via_galaxy: false,
            skip_game_launchers: true,
        }
    }
}

/// Launches a game source (store URI, WinRT AppUserModelID, emulator ROM, or
/// standalone executable). Returns the spawned child PID when available.
pub fn launch_source(
    source: &GameSource,
    emulator: Option<&Emulator>,
    opts: &LaunchOptions,
) -> Result<Option<u32>, String> {
    let effective_skip = source
        .skip_launcher_override
        .unwrap_or(opts.skip_game_launchers);
    match source.launcher_type.to_lowercase().as_str() {
        "emulator" => emulators::launch_rom(source, emulator),
        "custom" => custom::launch(source, effective_skip),
        "gog" => gog::launch_game(source, opts.gog_launch_via_galaxy, effective_skip),
        "steam" => steam::launch_game(source, effective_skip),
        _ => {
            if let Some(ref uri) = source.launch_uri {
                if !uri.trim().is_empty() {
                    open_uri(uri)?;
                    return Ok(None);
                }
            }
            if source
                .executable_path
                .as_deref()
                .is_some_and(|p| !p.trim().is_empty())
            {
                return custom::launch(source, effective_skip);
            }
            Err(format!(
                "No launch URI or executable path configured for source '{}'",
                source.id
            ))
        }
    }
}

/// Resolves the storefront install URI for a game source, if supported.
pub fn resolve_install_uri(source: &GameSource) -> Option<String> {
    let launcher = source.launcher_type.trim().to_ascii_lowercase();
    if launcher == "emulator" || launcher == "custom" {
        return None;
    }

    let ext_id = source
        .external_app_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if launcher != "gog" {
        if let Some(uri) = source
            .install_uri
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some(uri.to_string());
        }
    }

    match launcher.as_str() {
        "gog" => ext_id.map(|id| format!("goggalaxy://openGameView/{id}")),
        "steam" => ext_id.map(|id| format!("steam://install/{id}")),
        "epic" => ext_id.map(|id| format!("com.epicgames.launcher://apps/{id}?action=install")),
        "ubisoft" => ext_id.map(|id| format!("uplay://install/{id}")),
        "xbox" => ext_id
            .and_then(|id| {
                if id.contains('_') {
                    Some(format!("ms-windows-store://pdp/?PFN={id}"))
                } else if is_xbox_store_big_id(id) {
                    Some(format!("ms-windows-store://pdp/?productid={id}"))
                } else {
                    None
                }
            })
            .or_else(|| Some("ms-windows-store://home".to_string())),
        "ea" => ext_id
            .map(|id| format!("origin2://game/launch?offerIds={id}"))
            .or_else(|| Some("origin2://library/open".to_string())),
        _ => None,
    }
}

/// Resolves the storefront uninstall URI for a game source, if supported.
pub fn resolve_uninstall_uri(source: &GameSource) -> Option<String> {
    let launcher = source.launcher_type.trim().to_ascii_lowercase();
    let ext_id = source
        .external_app_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    match launcher.as_str() {
        "steam" => ext_id.map(|id| format!("steam://uninstall/{id}")),
        "gog" => ext_id.map(|id| format!("goggalaxy://openGameView/{id}")),
        "epic" => Some("com.epicgames.launcher://store/library".to_string()),
        "ubisoft" => ext_id.map(|id| format!("uplay://uninstall/{id}")),
        "xbox" => Some("ms-settings:appsfeatures".to_string()),
        "ea" => Some("ms-settings:appsfeatures".to_string()),
        _ => None,
    }
}

/// Triggers installation of a storefront game source.
pub fn install_source(source: &GameSource) -> Result<(), String> {
    let launcher = source.launcher_type.trim().to_ascii_lowercase();
    let ext_id = source
        .external_app_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    match launcher.as_str() {
        "gog" => {
            if let Some(id) = ext_id {
                gog::install_game(id)
            } else if let Some(uri) = source
                .install_uri
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                open_uri(uri)
            } else {
                Err("No GOG game ID or install URI configured for this source.".to_string())
            }
        }
        "steam" | "epic" | "ubisoft" | "xbox" | "ea" => match resolve_install_uri(source) {
            Some(uri) => open_uri(&uri),
            None => Err(format!(
                "No install URI available for {launcher} source '{}'.",
                source.id
            )),
        },
        _ => Err("Install is only supported for storefront games.".to_string()),
    }
}

/// Triggers uninstallation of a storefront game source.
pub fn uninstall_source(source: &GameSource) -> Result<(), String> {
    let launcher = source.launcher_type.trim().to_ascii_lowercase();
    let ext_id = source
        .external_app_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    match launcher.as_str() {
        "gog" => gog::uninstall_game(ext_id, source.install_dir.as_deref()),
        "ea" => ea::uninstall_game(ext_id, source.install_dir.as_deref()),
        "steam" | "epic" | "ubisoft" | "xbox" => match resolve_uninstall_uri(source) {
            Some(uri) => open_uri(&uri),
            None => Err(format!(
                "No uninstall URI available for {launcher} source '{}'.",
                source.id
            )),
        },
        _ => Err("Uninstall is only supported for storefront games.".to_string()),
    }
}

/// Builds a `reqwest::Client` with the given timeout in seconds.
pub(crate) fn build_http_client(timeout_secs: u64, label: &str) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(timeout_secs))
        .build()
        .map_err(|e| format!("Failed to build {label} HTTP client: {}", e.without_url()))
}

const ALLOWED_LAUNCHER_SCHEMES: &[&str] = &[
    "steam",
    "com.epicgames.launcher",
    "goggalaxy",
    "uplay",
    "upc",
    "origin",
    "origin2",
    "ea",
    "xbox",
    "ms-windows-store",
    "ms-settings",
    "shell",
    "battlenet",
    "amazon-games",
    "itch",
];

fn extract_uri_scheme(uri: &str) -> Option<(String, &str)> {
    let (scheme, rest) = uri.split_once(':')?;
    if scheme.is_empty()
        || !scheme.as_bytes()[0].is_ascii_alphabetic()
        || !scheme
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    {
        return None;
    }
    Some((scheme.to_ascii_lowercase(), rest))
}

fn validate_web_url(url: &str) -> Result<&str, String> {
    if url.contains('\0') {
        return Err("Refusing to open URL containing NUL byte".to_string());
    }
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("Refusing to open empty URL".to_string());
    }
    let Some((scheme, rest)) = extract_uri_scheme(trimmed) else {
        return Err(format!("Refusing to open invalid web URL '{trimmed}'"));
    };
    if matches!(scheme.as_str(), "http" | "https") && rest.starts_with("//") && rest.len() > 2 {
        Ok(trimmed)
    } else {
        Err(format!("Blocked disallowed web URL scheme '{scheme}'"))
    }
}

fn validate_launcher_uri(uri: &str) -> Result<&str, String> {
    if uri.contains('\0') {
        return Err("Refusing to open URI containing NUL byte".to_string());
    }
    let trimmed = uri.trim();
    if trimmed.is_empty() {
        return Err("Refusing to open empty URI".to_string());
    }
    let Some((scheme, rest)) = extract_uri_scheme(trimmed) else {
        return Err(format!("Refusing to open invalid launcher URI '{trimmed}'"));
    };
    let non_empty_target = if let Some(after_slashes) = rest.strip_prefix("//") {
        !after_slashes.is_empty()
    } else {
        !rest.is_empty()
    };
    if ALLOWED_LAUNCHER_SCHEMES.contains(&scheme.as_str()) && non_empty_target {
        Ok(trimmed)
    } else {
        Err(format!("Blocked disallowed launcher URI scheme '{scheme}'"))
    }
}

fn validate_open_uri(uri: &str) -> Result<&str, String> {
    if uri.contains('\0') {
        return Err("Refusing to open URI containing NUL byte".to_string());
    }
    let trimmed = uri.trim();
    if validate_web_url(trimmed).is_ok() || validate_launcher_uri(trimmed).is_ok() {
        Ok(trimmed)
    } else {
        match extract_uri_scheme(trimmed) {
            Some((scheme, _)) => Err(format!("Blocked disallowed URI scheme '{scheme}'")),
            None => Err(format!("Refusing to open invalid URI '{trimmed}'")),
        }
    }
}

fn open_uri_unchecked(uri: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let op: Vec<u16> = OsStr::new("open")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let file: Vec<u16> = OsStr::new(uri)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let res = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                op.as_ptr(),
                file.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if (res as isize) <= 32 {
            return Err(format!(
                "Failed to launch URI '{uri}' (ShellExecuteW returned {})",
                res as isize
            ));
        }
        Ok(())
    }

    #[cfg(not(target_os = "windows"))]
    {
        // On non-Windows development/CI hosts, fall back to xdg-open if available.
        let status = std::process::Command::new("xdg-open").arg(uri).spawn();
        match status {
            Ok(_) => Ok(()),
            Err(e) => Err(format!("Failed to open URI '{uri}' on non-Windows host: {e}")),
        }
    }
}

/// Opens a validated web URL or allowlisted launcher URI using the OS default handler.
pub(crate) fn open_uri(uri: &str) -> Result<(), String> {
    let validated = validate_open_uri(uri)?;
    open_uri_unchecked(validated)
}

/// Returns `true` if `raw` starts with a URI scheme (`scheme://...`, e.g.
/// `battlenet://`, `itch://`, `origin2://`, `file://`).
pub(crate) fn is_launch_uri(raw: &str) -> bool {
    let s = raw.trim();
    let Some((scheme, rest)) = s.split_once("://") else {
        return false;
    };
    !rest.is_empty()
        && !scheme.is_empty()
        && scheme.as_bytes()[0].is_ascii_alphabetic()
        && scheme
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
}

/// Returns `true` if `id` is a 12-character alphanumeric Microsoft Store BigId
/// containing at least one ASCII letter (never all-digit legacy IDs).
fn is_xbox_store_big_id(id: &str) -> bool {
    id.len() == 12
        && id.bytes().all(|b| b.is_ascii_alphanumeric())
        && id.bytes().any(|b| b.is_ascii_alphabetic())
}

/// Splits a launch arguments string honoring double quotes only (matching
/// Windows `CommandLineToArgvW`), preserving single quotes and Windows
/// backslashes literally (never collapsing `\\server\share` UNC prefixes)
/// and only treating `\"` as an escaped quote when preceded by an odd number
/// of backslashes per Windows CRT rules.
pub(crate) fn split_args(args: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_double = false;
    let mut in_token = false;
    let mut chars = args.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            '"' => {
                in_double = !in_double;
                in_token = true;
            }
            '\\' => {
                in_token = true;
                let mut slashes = 1usize;
                while matches!(chars.peek(), Some('\\')) {
                    chars.next();
                    slashes += 1;
                }
                if matches!(chars.peek(), Some('"')) {
                    for _ in 0..(slashes / 2) {
                        cur.push('\\');
                    }
                    if slashes % 2 == 1 {
                        chars.next();
                        cur.push('"');
                    }
                } else {
                    for _ in 0..slashes {
                        cur.push('\\');
                    }
                }
            }
            c if c.is_whitespace() && !in_double => {
                if in_token {
                    out.push(std::mem::take(&mut cur));
                    in_token = false;
                }
            }
            c => {
                in_token = true;
                cur.push(c);
            }
        }
    }
    if in_token {
        out.push(cur);
    }
    out
}

/// Strips `<!-- ... -->` XML comments so commented-out tags are ignored by regex parsers.
pub(crate) fn strip_xml_comments(xml: &str) -> String {
    use regex::Regex;
    use std::sync::OnceLock;
    static COMMENT_RE: OnceLock<Regex> = OnceLock::new();
    COMMENT_RE
        .get_or_init(|| Regex::new(r"(?s)<!--.*?-->").unwrap())
        .replace_all(xml, "")
        .into_owned()
}

/// Decodes XML/HTML named entities (`&lt;`, `&gt;`, `&quot;`, `&apos;`, `&amp;`)
/// and numeric references (`&#123;`, `&#x1F;`) in a single pass so `&amp;#65;`
/// is not double-decoded.
pub(crate) fn unescape_xml_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after.find(';') {
            let entity = &after[..semi];
            let decoded: Option<char> = match entity {
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "amp" => Some('&'),
                _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                    u32::from_str_radix(&entity[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                }
                _ if entity.starts_with('#') => entity[1..]
                    .parse::<u32>()
                    .ok()
                    .and_then(char::from_u32),
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Percent-encodes a URI path or query component per RFC 3986 unreserved characters.
#[cfg_attr(not(any(feature = "gui", test)), allow(dead_code))]
pub(crate) fn percent_encode_uri_component(s: &str) -> String {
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

/// Extracts a bounded `Retry-After` delay (seconds, clamped to `1..=15`) from HTTP headers.
pub(crate) fn parse_retry_after_secs(headers: &reqwest::header::HeaderMap) -> Option<u64> {
    let raw = headers.get(reqwest::header::RETRY_AFTER)?.to_str().ok()?.trim();
    raw.parse::<u64>().ok().map(|s| s.clamp(1, 15))
}

/// Builds a `DiscoveredGame` populated with standard PC-storefront defaults.
pub(crate) fn make_pc_game(
    launcher_type: &str,
    external_app_id: String,
    title: String,
    is_installed: bool,
    launch_uri: Option<String>,
    install_uri: Option<String>,
) -> DiscoveredGame {
    DiscoveredGame {
        title,
        launcher_type: launcher_type.to_string(),
        external_app_id: Some(external_app_id),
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
        is_installed,
        install_size_bytes: None,
        release_date: None,
        controller_support: None,
    }
}

/// Reads a trimmed, non-empty secret from the credential store.
pub(crate) fn get_trimmed_secret(key: &str) -> Option<String> {
    crate::credentials::get_secret(key)
        .ok()
        .flatten()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Indexes games by `external_app_id` into a new map.
pub(crate) fn index_games_by_id(
    games: Vec<DiscoveredGame>,
) -> std::collections::HashMap<String, DiscoveredGame> {
    let mut map = std::collections::HashMap::with_capacity(games.len());
    for g in games {
        if let Some(ref id) = g.external_app_id {
            map.insert(id.clone(), g);
        }
    }
    map
}

/// Merges owned games without overwriting existing installed entries.
pub(crate) fn merge_owned_games(
    map: &mut std::collections::HashMap<String, DiscoveredGame>,
    owned: Vec<DiscoveredGame>,
) {
    for g in owned {
        if let Some(ref id) = g.external_app_id {
            map.entry(id.clone()).or_insert(g);
        }
    }
}

/// Collects mapped games sorted case-insensitively by title.
pub(crate) fn finalize_games(
    map: std::collections::HashMap<String, DiscoveredGame>,
) -> Vec<DiscoveredGame> {
    let mut out: Vec<DiscoveredGame> = map.into_values().collect();
    out.sort_by_key(|a| a.title.to_lowercase());
    out
}

/// Finds an installed game matching `target` (trimmed) by exact `external_app_id`.
pub(crate) fn find_installed_by_id(
    games: Vec<DiscoveredGame>,
    target: &str,
) -> Option<DiscoveredGame> {
    let target = target.trim();
    if target.is_empty() {
        return None;
    }
    games
        .into_iter()
        .find(|g| g.external_app_id.as_deref() == Some(target))
}

/// Strips trademark/copyright symbols (`™`, `®`, `©`) and collapses whitespace.
pub(crate) fn strip_trademarks_and_collapse_ws(raw: &str) -> String {
    raw.replace(['™', '®', '©'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Decodes UTF-16LE/BE (BOM or BOM-less `<` heuristic) or UTF-8 (BOM-stripped) XML bytes.
pub(crate) fn decode_xml_bytes(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) || (bytes.len() >= 4 && bytes[0] == b'<' && bytes[1] == 0) {
        let slice = if bytes.starts_with(&[0xFF, 0xFE]) {
            &bytes[2..]
        } else {
            bytes
        };
        let units: Vec<u16> = slice
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    String::from_utf8_lossy(bytes)
        .trim_start_matches('\u{feff}')
        .to_string()
}

/// Reads an XML file from disk using [`decode_xml_bytes`].
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn read_xml_file(path: &std::path::Path) -> Option<String> {
    std::fs::read(path).ok().map(|b| decode_xml_bytes(&b))
}

/// Extracts a non-empty string ID from a JSON string or unsigned integer value.
pub(crate) fn read_json_id(val: &serde_json::Value) -> Option<String> {
    val.as_u64()
        .map(|n| n.to_string())
        .or_else(|| val.as_str().map(|s| s.trim().to_string()))
        .filter(|s| !s.is_empty())
}

/// Extracts a trimmed, non-empty `&str` field from a JSON object.
pub(crate) fn json_non_empty_str<'a>(val: &'a serde_json::Value, key: &str) -> Option<&'a str> {
    val.get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// Trims whitespace and trailing path separators (`\` or `/`).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn strip_trailing_seps(s: &str) -> &str {
    s.trim().trim_end_matches(['\\', '/'])
}

/// Persists a credential secret with a contextual error message.
pub(crate) fn save_secret_ctx(key: &str, value: &str, what: &str) -> Result<(), String> {
    crate::credentials::save_secret(key, value)
        .map_err(|e| format!("Failed to persist {what}: {e}"))
}

/// Validates and persists a refreshed OAuth `(access_token, refresh_token)` pair,
/// guarding against concurrent account disconnect via `auth_generation`.
pub(crate) fn persist_oauth_token_pair(
    store: &str,
    label: &str,
    auth_gen: u64,
    access_key: &str,
    refresh_key: &str,
    new_access: Option<String>,
    new_refresh: Option<String>,
    fallback_refresh: &str,
) -> Result<(String, String), String> {
    let access = new_access
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| format!("{label} token refresh did not return access_token"))?;
    if crate::credentials::auth_generation(store) != auth_gen {
        return Err(format!(
            "{label} account was disconnected while refreshing token"
        ));
    }
    save_secret_ctx(access_key, &access, &format!("refreshed {label} access token"))?;
    let effective_refresh = match new_refresh.filter(|s| !s.trim().is_empty()) {
        Some(rt) => {
            save_secret_ctx(refresh_key, &rt, &format!("rotated {label} refresh token"))?;
            rt
        }
        None => fallback_refresh.to_string(),
    };
    Ok((access, effective_refresh))
}

/// Resolves an OAuth access token from credentials, attempting a refresh when
/// only a refresh token is present.
pub(crate) async fn resolve_oauth_token<F, Fut>(
    store: &str,
    access_key: &str,
    refresh_key: &str,
    refresh: F,
) -> (Option<String>, Option<String>)
where
    F: FnOnce(String) -> Fut,
    Fut: std::future::Future<Output = Result<(String, String), String>>,
{
    match (get_trimmed_secret(access_key), get_trimmed_secret(refresh_key)) {
        (Some(tok), rt) => (Some(tok), rt),
        (None, Some(rt)) => match refresh(rt.clone()).await {
            Ok((new_access, new_refresh)) => (Some(new_access), Some(new_refresh)),
            Err(e) => {
                eprintln!("[arcus][{store}] token refresh failed during scan: {e}");
                (None, Some(rt))
            }
        },
        (None, None) => (None, None),
    }
}

/// Reads a trimmed, non-empty string value from a Windows registry key.
#[cfg(target_os = "windows")]
pub(crate) fn read_reg_trimmed(key: &winreg::RegKey, name: &str) -> Option<String> {
    key.get_value::<String, _>(name)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Sends an HTTP GET with up to 3 attempts, retrying on `429` or `5xx` with `Retry-After` backoff.
pub(crate) async fn send_get_with_retry(
    client: &reqwest::Client,
    url: &str,
    bearer_token: Option<&str>,
    user_agent: Option<&str>,
    label: &str,
) -> Result<reqwest::Response, String> {
    const MAX_ATTEMPTS: u32 = 3;
    for attempt in 0..MAX_ATTEMPTS {
        let mut req = client.get(url);
        if let Some(ua) = user_agent {
            req = req.header("User-Agent", ua);
        }
        if let Some(tok) = bearer_token {
            req = req.bearer_auth(tok);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| format!("{label} API request failed: {e}"))?;
        let status = resp.status();
        if (status == reqwest::StatusCode::TOO_MANY_REQUESTS || status.is_server_error())
            && attempt + 1 < MAX_ATTEMPTS
        {
            let delay_secs = parse_retry_after_secs(resp.headers()).unwrap_or(1u64 << attempt);
            tokio::time::sleep(std::time::Duration::from_secs(delay_secs)).await;
            continue;
        }
        return Ok(resp);
    }
    Err(format!("{label} API request exhausted retry attempts"))
}

/// Standard HKLM Uninstall registry hives (WOW6432Node first, then native 64-bit).
#[cfg(target_os = "windows")]
pub(crate) const UNINSTALL_REG_PATHS: &[&str] = &[
    r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
];

/// Parses and spawns a Windows `UninstallString`, returning `Ok(true)` if spawned.
#[cfg(target_os = "windows")]
pub(crate) fn spawn_uninstall_cmd(cmd: &str, store_label: &str) -> Result<bool, String> {
    let Some((exe, args)) = parse_command_string(cmd) else {
        return Ok(false);
    };
    std::process::Command::new(&exe)
        .args(&args)
        .spawn()
        .map_err(|e| format!("Failed to run {store_label} uninstaller '{exe}': {e}"))?;
    Ok(true)
}

/// Parses a Windows `UninstallString` into `(executable, args)` without invoking `cmd.exe /C`,
/// preserving backslashes as literal path separators and handling both quoted and unquoted
/// `.exe` paths containing spaces or `.exe` in parent directory names.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn parse_command_string(raw: &str) -> Option<(String, Vec<String>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let (exe, rest) = if let Some(after_open) = trimmed.strip_prefix('"') {
        let close_idx = after_open.find('"')?;
        let exe_part = after_open[..close_idx].trim();
        let rest_part = after_open[close_idx + 1..].trim();
        (exe_part, rest_part)
    } else {
        // Collect all unquoted `.exe` boundaries followed by whitespace or EOL.
        // Prefer an existing file on disk; otherwise take the last matching `.exe`
        // so directory names like `Foo.exe Data\unins000.exe` don't truncate early.
        let lower = trimmed.to_ascii_lowercase();
        let mut candidates: Vec<usize> = Vec::new();
        let mut search_from = 0;
        while let Some(rel) = lower[search_from..].find(".exe") {
            let end = search_from + rel + 4;
            if end == trimmed.len() || trimmed[end..].starts_with(char::is_whitespace) {
                candidates.push(end);
            }
            search_from = end;
        }
        let exe_end = candidates
            .iter()
            .copied()
            .find(|&end| std::path::Path::new(trimmed[..end].trim()).is_file())
            .or_else(|| candidates.last().copied());
        if let Some(end) = exe_end {
            (trimmed[..end].trim(), trimmed[end..].trim())
        } else if let Some(ws_idx) = trimmed.find(char::is_whitespace) {
            (trimmed[..ws_idx].trim(), trimmed[ws_idx..].trim())
        } else {
            (trimmed, "")
        }
    };

    if exe.is_empty() {
        return None;
    }

    // Use `split_args` so Windows CRT backslash-quote escapes (`\"`) and literal UNC paths work.
    let args = split_args(rest);

    Some((exe.to_string(), args))
}

#[cfg(test)]
mod tests {
    use super::{parse_command_string, resolve_install_uri, resolve_uninstall_uri, split_args};
    use crate::models::GameSource;

    fn make_source(
        launcher_type: &str,
        external_app_id: Option<&str>,
        install_uri: Option<&str>,
    ) -> GameSource {
        GameSource {
            id: "src-1".to_string(),
            game_id: "game-1".to_string(),
            launcher_type: launcher_type.to_string(),
            external_app_id: external_app_id.map(str::to_string),
            edition_label: None,
            platform_label: "PC".to_string(),
            emulator_id: None,
            emulator_profile_id: None,
            rom_path: None,
            install_dir: None,
            executable_path: None,
            launch_uri: None,
            install_uri: install_uri.map(str::to_string),
            launch_args: None,
            is_installed: false,
            is_default: true,
            install_size_bytes: None,
            skip_launcher_override: None,
        }
    }

    #[test]
    fn split_args_handles_quotes_and_spaces() {
        let parsed = split_args(r#"-fullscreen -batch -- "C:\Games\PS2\Final Fantasy X.iso""#);
        assert_eq!(
            parsed,
            vec![
                "-fullscreen",
                "-batch",
                "--",
                r"C:\Games\PS2\Final Fantasy X.iso"
            ]
        );
        // UNC prefix must be preserved literally inside and outside quotes.
        assert_eq!(
            split_args(r#""\\server\share\Game Folder\game.iso" \\nas\roms\x.bin"#),
            vec![r"\\server\share\Game Folder\game.iso", r"\\nas\roms\x.bin"]
        );
        // Windows CRT rule: even backslashes before `"` emit half the slashes and close the quote.
        assert_eq!(split_args(r#""C:\\" -flag"#), vec![r"C:\", "-flag"]);
        // Odd backslashes before `"` escape the quote.
        assert_eq!(
            split_args(r#"--msg "hello \"world\"" -ok"#),
            vec!["--msg", r#"hello "world""#, "-ok"]
        );
    }

    #[test]
    fn parse_command_string_handles_quoted_and_unquoted_windows_uninstallers() {
        assert_eq!(
            parse_command_string(r#""C:\Program Files (x86)\GOG Galaxy\Games\Control\unins000.exe" /SILENT "C:\Path With Spaces\\""#),
            Some((
                r"C:\Program Files (x86)\GOG Galaxy\Games\Control\unins000.exe".to_string(),
                vec!["/SILENT".to_string(), r"C:\Path With Spaces\".to_string()]
            ))
        );
        assert_eq!(
            parse_command_string(r#"C:\Program Files\Foo.exe Dir\unins000.exe /MSG="hi \"there\"""#),
            Some((
                r"C:\Program Files\Foo.exe Dir\unins000.exe".to_string(),
                vec![r#"/MSG=hi "there""#.to_string()]
            ))
        );
        assert_eq!(
            parse_command_string(r"C:\Program Files (x86)\EA Games\Foo Bar\Cleanup.exe uninstall_pogo -silent"),
            Some((
                r"C:\Program Files (x86)\EA Games\Foo Bar\Cleanup.exe".to_string(),
                vec!["uninstall_pogo".to_string(), "-silent".to_string()]
            ))
        );
        assert_eq!(
            parse_command_string(r"MsiExec.exe /X{1234-5678}"),
            Some(("MsiExec.exe".to_string(), vec!["/X{1234-5678}".to_string()]))
        );
        assert_eq!(parse_command_string("   "), None);
    }

    #[test]
    fn unescapes_xml_entities_named_and_numeric_without_double_decoding() {
        use super::unescape_xml_entities;
        assert_eq!(
            unescape_xml_entities("Tom &amp; Jerry: &quot;Chase&apos; &lt;Ed&gt;&quot;"),
            "Tom & Jerry: \"Chase' <Ed>\""
        );
        assert_eq!(
            unescape_xml_entities("Pok&#233;mon &#x26; Friends &#X41;"),
            "Pokémon & Friends A"
        );
        assert_eq!(unescape_xml_entities("&amp;#65; &amp;lt;"), "&#65; &lt;");
        assert_eq!(unescape_xml_entities("No entities here"), "No entities here");
    }

    #[test]
    fn resolves_install_uris_for_all_sources() {
        assert_eq!(
            resolve_install_uri(&make_source("gog", Some("1207664663"), None)).as_deref(),
            Some("goggalaxy://openGameView/1207664663")
        );
        // For gog, resolve_install_uri returns goggalaxy://openGameView/{id} even if install_uri differs.
        assert_eq!(
            resolve_install_uri(&make_source("gog", Some("12345"), Some("https://example.com"))).as_deref(),
            Some("goggalaxy://openGameView/12345")
        );
        assert_eq!(
            resolve_install_uri(&make_source("steam", Some("1145360"), None)).as_deref(),
            Some("steam://install/1145360")
        );
        assert_eq!(
            resolve_install_uri(&make_source("epic", Some("Calluna"), None)).as_deref(),
            Some("com.epicgames.launcher://apps/Calluna?action=install")
        );
        assert_eq!(
            resolve_install_uri(&make_source("ubisoft", Some("5092"), None)).as_deref(),
            Some("uplay://install/5092")
        );
        assert_eq!(
            resolve_install_uri(&make_source("xbox", Some("Microsoft.Cardinal_8wekyb3d8bbwe"), None)).as_deref(),
            Some("ms-windows-store://pdp/?PFN=Microsoft.Cardinal_8wekyb3d8bbwe")
        );
        assert_eq!(
            resolve_install_uri(&make_source("xbox", Some("9N94NCGM1Q2N"), None)).as_deref(),
            Some("ms-windows-store://pdp/?productid=9N94NCGM1Q2N")
        );
        // All-digit or wrong-length non-PFN Xbox IDs fall back to Store home (EMU-32).
        assert_eq!(
            resolve_install_uri(&make_source("xbox", Some("123456789012"), None)).as_deref(),
            Some("ms-windows-store://home")
        );
        assert_eq!(
            resolve_install_uri(&make_source("xbox", Some("9N94NC"), None)).as_deref(),
            Some("ms-windows-store://home")
        );
        assert_eq!(
            resolve_install_uri(&make_source("xbox", None, None)).as_deref(),
            Some("ms-windows-store://home")
        );
        assert_eq!(
            resolve_install_uri(&make_source("ea", Some("Origin.OFR.50.0004260"), None)).as_deref(),
            Some("origin2://game/launch?offerIds=Origin.OFR.50.0004260")
        );
        assert_eq!(
            resolve_install_uri(&make_source("ea", None, None)).as_deref(),
            Some("origin2://library/open")
        );
        assert_eq!(
            resolve_install_uri(&make_source("steam", Some("1"), Some("steam://install/custom"))).as_deref(),
            Some("steam://install/custom")
        );
        assert_eq!(
            resolve_install_uri(&make_source("emulator", Some("rom"), Some("ignored://uri"))),
            None
        );
        assert_eq!(
            resolve_install_uri(&make_source("custom", Some("exe"), Some("ignored://uri"))),
            None
        );
    }

    #[test]
    fn split_args_treats_single_quotes_literally_and_handles_crt_escapes() {
        // EMU-11: single quotes must NOT toggle quoting (CommandLineToArgvW parity).
        assert_eq!(
            split_args(r#"C:\Games\Baldur's Gate 3\bg3.exe --name O'Brien"#),
            vec![r"C:\Games\Baldur's", "Gate", r"3\bg3.exe", "--name", "O'Brien"]
        );
        // Double quotes still preserve spaces and inner single quotes.
        assert_eq!(
            split_args(r#""C:\Games\Baldur's Gate 3\bg3.exe" -dx11"#),
            vec![r"C:\Games\Baldur's Gate 3\bg3.exe", "-dx11"]
        );
        // EMU-12: odd backslashes escape `"`; even backslashes emit half and toggle quote.
        assert_eq!(
            split_args(r#""C:\Dir\\\" -next"#),
            vec![r#"C:\Dir\" -next"#]
        );
        assert_eq!(
            split_args(r#""C:\Dir\\" -next"#),
            vec![r"C:\Dir\", "-next"]
        );
    }

    #[test]
    fn detects_custom_protocol_launch_uris() {
        use super::is_launch_uri;
        assert!(is_launch_uri("battlenet://launch/Hero"));
        assert!(is_launch_uri("itch://games/123"));
        assert!(is_launch_uri("origin2://game/launch?offerIds=OFR.1"));
        assert!(is_launch_uri("file:///C:/Games/Foo.exe"));
        assert!(is_launch_uri("com.epicgames.launcher://apps/App?action=launch"));
        assert!(!is_launch_uri(r"C:\Games\Hades\Hades.exe"));
        assert!(!is_launch_uri(r"\\server\share\game.exe"));
        assert!(!is_launch_uri("/usr/games/foo"));
        assert!(!is_launch_uri("foo://"));
    }

    #[test]
    fn resolves_uninstall_uris_for_all_sources() {
        assert_eq!(
            resolve_uninstall_uri(&make_source("steam", Some("1145360"), None)).as_deref(),
            Some("steam://uninstall/1145360")
        );
        assert_eq!(
            resolve_uninstall_uri(&make_source("gog", Some("1207664663"), None)).as_deref(),
            Some("goggalaxy://openGameView/1207664663")
        );
        assert_eq!(
            resolve_uninstall_uri(&make_source("epic", Some("Calluna"), None)).as_deref(),
            Some("com.epicgames.launcher://store/library")
        );
        assert_eq!(
            resolve_uninstall_uri(&make_source("ubisoft", Some("5092"), None)).as_deref(),
            Some("uplay://uninstall/5092")
        );
        assert_eq!(
            resolve_uninstall_uri(&make_source("xbox", Some("Pkg_abc"), None)).as_deref(),
            Some("ms-settings:appsfeatures")
        );
        assert_eq!(
            resolve_uninstall_uri(&make_source("ea", Some("Origin.OFR.1"), None)).as_deref(),
            Some("ms-settings:appsfeatures")
        );
        assert_eq!(resolve_uninstall_uri(&make_source("emulator", Some("rom"), None)), None);
        assert_eq!(resolve_uninstall_uri(&make_source("custom", Some("exe"), None)), None);
    }

    #[test]
    fn rejects_nul_bytes_in_uris_sec_08() {
        use super::{validate_launcher_uri, validate_open_uri, validate_web_url};
        assert!(validate_web_url("https://example.com\0/evil").is_err());
        assert!(validate_launcher_uri("steam://rungameid/123\0extra").is_err());
        assert!(validate_open_uri("goggalaxy://openGameView/1\0").is_err());
    }

    #[test]
    fn enforces_web_and_launcher_scheme_allowlists_sec_09() {
        use super::{validate_launcher_uri, validate_open_uri, validate_web_url};
        // Web URLs: http/https only.
        assert!(validate_web_url("https://store.steampowered.com/app/1145360").is_ok());
        assert!(validate_web_url("HTTP://example.com").is_ok());
        assert!(validate_web_url("steam://rungameid/1145360").is_err());
        assert!(validate_web_url("javascript:alert(1)").is_err());
        assert!(validate_web_url("file:///etc/passwd").is_err());
        assert!(validate_web_url("https://").is_err());

        // Launcher URIs: explicit allowlist only.
        assert!(validate_launcher_uri("steam://rungameid/1145360").is_ok());
        assert!(validate_launcher_uri("com.epicgames.launcher://apps/Calluna?action=launch").is_ok());
        assert!(validate_launcher_uri("goggalaxy://openGameView/1207664663").is_ok());
        assert!(validate_launcher_uri("uplay://launch/5092/0").is_ok());
        assert!(validate_launcher_uri("upc://launch/5092").is_ok());
        assert!(validate_launcher_uri("origin://game/launch").is_ok());
        assert!(validate_launcher_uri("origin2://game/launch?offerIds=OFR.1").is_ok());
        assert!(validate_launcher_uri("ea://launch").is_ok());
        assert!(validate_launcher_uri("xbox://launch").is_ok());
        assert!(validate_launcher_uri("ms-windows-store://pdp/?productid=9N94NCGM1Q2N").is_ok());
        assert!(validate_launcher_uri("ms-settings:appsfeatures").is_ok());
        assert!(validate_launcher_uri(r"shell:AppsFolder\Microsoft.Cardinal_8wekyb3d8bbwe!App").is_ok());
        assert!(validate_launcher_uri("battlenet://launch/Hero").is_ok());
        assert!(validate_launcher_uri("amazon-games://play/123").is_ok());
        assert!(validate_launcher_uri("itch://games/123").is_ok());
        assert!(validate_launcher_uri("https://example.com").is_err());
        assert!(validate_launcher_uri("javascript:alert(1)").is_err());
        assert!(validate_launcher_uri("file:///C:/Windows/System32/cmd.exe").is_err());
        assert!(validate_launcher_uri("unknownscheme://foo").is_err());
        assert!(validate_launcher_uri("steam://").is_err());

        // Combined open_uri helper accepts both allowlists and rejects everything else.
        assert!(validate_open_uri("https://www.gog.com/account").is_ok());
        assert!(validate_open_uri("steam://install/1145360").is_ok());
        assert!(validate_open_uri("ms-settings:appsfeatures").is_ok());
        assert!(validate_open_uri("javascript:alert(1)").is_err());
        assert!(validate_open_uri("file:///C:/foo.exe").is_err());
    }

    #[test]
    fn split_args_preserves_empty_quoted_arguments_store_22() {
        assert_eq!(split_args(r#""""#), vec![""]);
        assert_eq!(split_args(r#""" -flag"#), vec!["", "-flag"]);
        assert_eq!(split_args(r#"--arg "" -end"#), vec!["--arg", "", "-end"]);
        assert_eq!(split_args(r#"  ""   ""  "#), vec!["", ""]);
    }
}
