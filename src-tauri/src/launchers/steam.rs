//! Steam launcher adapter: pure-Rust VDF/ACF parser, non-game filtering,
//! local library scanning, and optional Steam Web API owned-library sync.

use crate::credentials;
use crate::models::{DiscoveredGame, GameSource};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// A minimal Valve KeyValues (VDF/ACF) AST node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VdfValue {
    Str(String),
    Map(HashMap<String, VdfValue>),
}

impl VdfValue {
    pub fn as_map(&self) -> Option<&HashMap<String, VdfValue>> {
        match self {
            VdfValue::Map(m) => Some(m),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            VdfValue::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }

    /// Case-insensitive lookup inside a VDF map node.
    pub fn get_ci(&self, key: &str) -> Option<&VdfValue> {
        let map = self.as_map()?;
        if let Some(v) = map.get(key) {
            return Some(v);
        }
        let target = key.to_ascii_lowercase();
        map.iter()
            .find(|(k, _)| k.to_ascii_lowercase() == target)
            .map(|(_, v)| v)
    }

    pub fn get_str_ci(&self, key: &str) -> Option<&str> {
        self.get_ci(key).and_then(|v| v.as_str())
    }
}

const MAX_VDF_DEPTH: usize = 64;

/// Parses a Valve KeyValues (VDF or ACF) text document.
pub fn parse_vdf(input: &str) -> VdfValue {
    let tokens = tokenize_vdf(input);
    let mut idx = 0;
    let map = parse_vdf_map(&tokens, &mut idx, 0);
    VdfValue::Map(map)
}

#[derive(Debug, PartialEq, Eq)]
enum Token {
    Str(String),
    LBrace,
    RBrace,
}

fn tokenize_vdf(input: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let chars: Vec<char> = input.trim_start_matches('\u{feff}').chars().collect();
    let mut i = 0;

    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        // Skip `//` line comments.
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        match c {
            '{' => {
                tokens.push(Token::LBrace);
                i += 1;
            }
            '}' => {
                tokens.push(Token::RBrace);
                i += 1;
            }
            '"' => {
                i += 1;
                let mut s = String::new();
                while i < chars.len() && chars[i] != '"' {
                    if chars[i] == '\\' && i + 1 < chars.len() {
                        i += 1;
                        match chars[i] {
                            'n' => s.push('\n'),
                            't' => s.push('\t'),
                            'r' => s.push('\r'),
                            '\\' => s.push('\\'),
                            '"' => s.push('"'),
                            other => s.push(other),
                        }
                    } else {
                        s.push(chars[i]);
                    }
                    i += 1;
                }
                if i < chars.len() {
                    i += 1; // consume closing quote
                    tokens.push(Token::Str(s));
                }
                // Unclosed quote at EOF is rejected rather than emitting a truncated token.
            }
            _ => {
                // Unquoted token (rare, but supported by Valve's parser).
                let mut s = String::new();
                while i < chars.len()
                    && !chars[i].is_whitespace()
                    && chars[i] != '{'
                    && chars[i] != '}'
                    && chars[i] != '"'
                {
                    if chars[i] == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
                        break;
                    }
                    s.push(chars[i]);
                    i += 1;
                }
                if !s.is_empty() {
                    tokens.push(Token::Str(s));
                }
            }
        }
    }

    tokens
}

fn skip_vdf_block(tokens: &[Token], idx: &mut usize) {
    let mut depth = 1usize;
    while *idx < tokens.len() && depth > 0 {
        match &tokens[*idx] {
            Token::LBrace => depth += 1,
            Token::RBrace => depth -= 1,
            Token::Str(_) => {}
        }
        *idx += 1;
    }
}

fn parse_vdf_map(tokens: &[Token], idx: &mut usize, depth: usize) -> HashMap<String, VdfValue> {
    if depth >= MAX_VDF_DEPTH {
        skip_vdf_block(tokens, idx);
        return HashMap::new();
    }
    let mut map = HashMap::new();
    while *idx < tokens.len() {
        match &tokens[*idx] {
            Token::RBrace => {
                *idx += 1;
                break;
            }
            Token::Str(key) => {
                let key = key.clone();
                *idx += 1;
                if *idx >= tokens.len() {
                    break;
                }
                match &tokens[*idx] {
                    Token::LBrace => {
                        *idx += 1;
                        let nested = parse_vdf_map(tokens, idx, depth + 1);
                        if depth + 1 < MAX_VDF_DEPTH {
                            map.insert(key, VdfValue::Map(nested));
                        }
                    }
                    Token::Str(val) => {
                        map.insert(key, VdfValue::Str(val.clone()));
                        *idx += 1;
                    }
                    Token::RBrace => {
                        *idx += 1;
                        break;
                    }
                }
            }
            Token::LBrace => {
                *idx += 1;
                let _ = parse_vdf_map(tokens, idx, depth + 1);
            }
        }
    }
    map
}

/// Extracts Steam library folder paths from `libraryfolders.vdf`.
pub fn parse_library_folders(vdf_content: &str) -> Vec<PathBuf> {
    let root = parse_vdf(vdf_content);
    let section = root
        .get_ci("libraryfolders")
        .or_else(|| root.get_ci("LibraryFolders"))
        .unwrap_or(&root);

    let mut folders = Vec::new();
    let mut seen = HashSet::new();

    if let Some(map) = section.as_map() {
        for (key, value) in map {
            // Only inspect non-empty numeric entries ("0", "1", "2", ...).
            if key.is_empty() || !key.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let path_str = match value {
                VdfValue::Str(s) => Some(s.as_str()),
                VdfValue::Map(_) => value.get_str_ci("path"),
            };
            if let Some(p) = path_str {
                let normalized = p.trim().to_string();
                if !normalized.is_empty() && seen.insert(normalized.to_ascii_lowercase()) {
                    folders.push(PathBuf::from(normalized));
                }
            }
        }
    }

    folders
}

/// Returns `true` if a Steam app ID or name corresponds to a known non-game
/// (Proton, Steamworks redistributables, runtimes, tools, soundtracks, servers).
pub fn is_steam_non_game(app_id: &str, name: &str) -> bool {
    const KNOWN_NON_GAME_IDS: &[&str] = &[
        "228980",  // Steamworks Common Redistributables
        "1070560", // Steam Linux Runtime
        "1391110", // Steam Linux Runtime - Soldier
        "1628350", // Steam Linux Runtime - Sniper
        "250820",  // SteamVR
        "1007",    // Steamworks SDK Redist
        "1493710", // Proton Experimental
        "1580130", // Proton 6.3
        "1887720", // Proton 7.0
        "2348590", // Proton 8.0
        "2805730", // Proton 9.0
        "2180100", // Proton Hotfix
        "2230260", // Proton Next
    ];

    if KNOWN_NON_GAME_IDS.contains(&app_id) {
        return true;
    }

    let lower = name.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return true;
    }

    let prefixes = [
        "proton ",
        "steam linux runtime",
        "steamworks common redistributables",
    ];
    if prefixes.iter().any(|p| lower.starts_with(p)) {
        return true;
    }

    let phrase_keywords = [
        "dedicated server",
        "soundtrack",
        "original soundtrack",
        "original score",
        "redistributable",
        "benchmark",
        "config tool",
        "modding tool",
        "creation kit",
        "authoring tools",
        "season pass",
        "expansion pass",
        "artbook",
        "art book",
        "wallpaper",
        "starter pack",
        "upgrade pack",
        "bonus content",
        "digital deluxe upgrade",
        "dlc - ",
        "(beta)",
        "- beta",
        "(test)",
        "[test]",
        "- test",
        "test server",
        "test client",
        "public test",
        "closed test",
        "open test",
        "tech test",
        "technical test",
        "network test",
        "stress test",
        "beta test",
        "alpha test",
        "test build",
        "test branch",
        "qa test",
        "internal test",
        "staging test",
    ];
    if phrase_keywords.iter().any(|kw| lower.contains(kw)) {
        return true;
    }

    lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|tok| matches!(tok, "ost" | "sdk" | "dlc" | "demo" | "playtest" | "beta"))
}

/// Parses a single `appmanifest_*.acf` file into a `DiscoveredGame`, skipping
/// non-games and unparseable manifests.
pub fn parse_app_manifest(acf_content: &str, steamapps_dir: &Path) -> Option<DiscoveredGame> {
    let root = parse_vdf(acf_content);
    let state = root.get_ci("AppState")?;

    let app_id = state.get_str_ci("appid")?.trim();
    if app_id.is_empty() || !app_id.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }

    let name = state.get_str_ci("name")?.trim();
    if is_steam_non_game(app_id, name) {
        return None;
    }

    let install_dir_name = state.get_str_ci("installdir").unwrap_or("").trim();
    let install_dir = if !install_dir_name.is_empty() {
        Some(
            steamapps_dir
                .join("common")
                .join(install_dir_name)
                .to_string_lossy()
                .to_string(),
        )
    } else {
        None
    };

    let is_installed = match state.get_str_ci("StateFlags") {
        Some(raw) => {
            let flags: u64 = raw.trim().parse().ok()?;
            // Bit 4 = StateFullyInstalled, Bit 2048 = StateUninstalling.
            if (flags & 4) == 0 || (flags & 2048) != 0 {
                return None;
            }
            true
        }
        None => true,
    };

    let size_bytes: Option<i64> = state
        .get_str_ci("SizeOnDisk")
        .and_then(|s| s.parse::<i64>().ok())
        .filter(|&n| n > 0);

    Some(DiscoveredGame {
        title: name.to_string(),
        launcher_type: "steam".to_string(),
        external_app_id: Some(app_id.to_string()),
        edition_label: None,
        platform_label: "PC".to_string(),
        emulator_id: None,
            emulator_profile_id: None,
            multi_disc_group_key: None,
        rom_path: None,
        install_dir,
        executable_path: None,
        launch_uri: Some(format!("steam://rungameid/{app_id}")),
        install_uri: Some(format!("steam://install/{app_id}")),
        launch_args: None,
        is_installed,
        install_size_bytes: size_bytes,
        release_date: None,
        controller_support: None,
    })
}

/// Scans local Steam libraries without any network requests.
pub fn scan_installed_local() -> Vec<DiscoveredGame> {
    let mut games_by_id: HashMap<String, DiscoveredGame> = HashMap::new();

    for steam_root in detect_steam_roots() {
        let steamapps = steam_root.join("steamapps");
        let normalize_root = |p: &Path| -> String {
            p.to_string_lossy()
                .trim()
                .replace('\\', "/")
                .trim_end_matches('/')
                .to_ascii_lowercase()
        };
        let mut seen_roots = HashSet::new();
        seen_roots.insert(normalize_root(&steam_root));
        let mut library_roots = vec![steam_root.clone()];

        let lib_vdf = steamapps.join("libraryfolders.vdf");
        if let Ok(content) = std::fs::read_to_string(&lib_vdf) {
            for lib in parse_library_folders(&content) {
                if seen_roots.insert(normalize_root(&lib)) {
                    library_roots.push(lib);
                }
            }
        }

        for lib in library_roots {
            let apps_dir = lib.join("steamapps");
            let entries = match std::fs::read_dir(&apps_dir) {
                Ok(e) => e,
                Err(_) => continue,
            };
            for entry in entries.flatten() {
                let fname = entry.file_name().to_string_lossy().to_string();
                if fname.starts_with("appmanifest_") && fname.ends_with(".acf") {
                    if let Ok(acf) = std::fs::read_to_string(entry.path()) {
                        if let Some(game) = parse_app_manifest(&acf, &apps_dir) {
                            #[cfg(target_os = "windows")]
                            {
                                let dir_ok = game
                                    .install_dir
                                    .as_deref()
                                    .map(|d| Path::new(d).is_dir())
                                    .unwrap_or(false);
                                if game.is_installed && !dir_ok {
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

/// Checks whether a specific Steam app ID is currently installed locally.
pub fn check_installed_game(app_id: &str) -> Option<DiscoveredGame> {
    let target = app_id.trim();
    if target.is_empty() {
        return None;
    }
    scan_installed_local()
        .into_iter()
        .find(|g| g.external_app_id.as_deref() == Some(target))
}

/// Detects the Steam executable path on Windows.
#[cfg(target_os = "windows")]
pub fn detect_steam_exe() -> Option<PathBuf> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(key) = hkcu.open_subkey(r"SOFTWARE\Valve\Steam") {
        if let Ok(steam_exe) = key.get_value::<String, _>("SteamExe") {
            let p = PathBuf::from(steam_exe.trim());
            if p.is_file() {
                return Some(p);
            }
        }
    }
    for root in detect_steam_roots() {
        let candidate = root.join("steam.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Returns `None` on non-Windows hosts.
#[cfg(not(target_os = "windows"))]
pub fn detect_steam_exe() -> Option<PathBuf> {
    None
}

/// Builds the command-line arguments passed to `steam.exe` for launching a game.
pub fn build_steam_launch_args(
    app_id: &str,
    install_dir: Option<&Path>,
    user_args: Option<&str>,
    skip_launchers: bool,
) -> Vec<String> {
    let mut extra = user_args
        .map(crate::launchers::split_args)
        .unwrap_or_default();
    if skip_launchers {
        extra.extend(crate::launchers::sublauncher::steam_skip_args(
            app_id,
            install_dir,
            &extra,
        ));
    }
    if extra.is_empty() {
        vec!["-silent".to_string(), format!("steam://rungameid/{app_id}")]
    } else {
        let mut args = vec![
            "-silent".to_string(),
            "-applaunch".to_string(),
            app_id.to_string(),
        ];
        args.extend(extra);
        args
    }
}

/// Launches a Steam game via `steam.exe -silent` when available, falling back to protocol URI.
pub fn launch_game(source: &GameSource, skip_launchers: bool) -> Result<Option<u32>, String> {
    let app_id = source
        .external_app_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if let (Some(steam_exe), Some(app_id)) = (detect_steam_exe(), app_id) {
        let args = build_steam_launch_args(
            app_id,
            source.install_dir.as_deref().map(Path::new),
            source.launch_args.as_deref(),
            skip_launchers,
        );
        let child = std::process::Command::new(&steam_exe)
            .args(&args)
            .spawn()
            .map_err(|e| format!("Failed to launch Steam '{}': {e}", steam_exe.display()))?;
        return Ok(Some(child.id()));
    }

    if let Some(uri) = source
        .launch_uri
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        crate::launchers::open_uri(uri)?;
        return Ok(None);
    }
    if let Some(app_id) = app_id {
        crate::launchers::open_uri(&format!("steam://rungameid/{app_id}"))?;
        return Ok(None);
    }
    crate::launchers::custom::launch(source, skip_launchers)
}

/// Scans local Steam libraries and optionally merges owned games from the Steam Web API.
pub async fn scan(include_owned: bool) -> Result<Vec<DiscoveredGame>, String> {
    let mut games_by_id: HashMap<String, DiscoveredGame> = HashMap::new();

    for game in scan_installed_local() {
        if let Some(ref id) = game.external_app_id {
            games_by_id.insert(id.clone(), game);
        }
    }

    if include_owned {
        let mut owned_games: Option<Vec<DiscoveredGame>> = None;

        // 1) Preferred: Steam Web JWT access token + account ID (no API key required)
        if let (Ok(Some(web_token)), Ok(Some(account_id))) = (
            credentials::get_secret("steam_web_token"),
            credentials::get_secret("steam_account_id"),
        ) {
            let jwt = web_token.trim();
            let sid = account_id.trim();
            if !jwt.is_empty() && !sid.is_empty() {
                if let Ok(owned) = fetch_owned_games_with_token(jwt, sid).await {
                    if !owned.is_empty() {
                        owned_games = Some(owned);
                    }
                }
            }
        }

        // 2) Fallback: steamLoginSecure cookie -> community games HTML
        if owned_games.is_none() {
            if let Ok(Some(cookie_raw)) = credentials::get_secret("steam_login_secure") {
                let cookie = cookie_raw.trim();
                let acct_opt = credentials::get_secret("steam_account_id")
                    .ok()
                    .flatten()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .or_else(|| parse_steam_login_secure(cookie).map(|(id, _)| id));
                if !cookie.is_empty() {
                    if let Some(sid) = acct_opt {
                        if let Ok(owned) = fetch_owned_games_with_cookie(cookie, &sid).await {
                            if !owned.is_empty() {
                                owned_games = Some(owned);
                            }
                        }
                    }
                }
            }
        }

        // 3) Legacy fallback: Steam Web API key + steam_id
        if owned_games.is_none() {
            if let (Ok(Some(api_key)), Ok(Some(steam_id))) = (
                credentials::get_secret("steam_api_key"),
                credentials::get_secret("steam_id"),
            ) {
                if !api_key.trim().is_empty() && !steam_id.trim().is_empty() {
                    if let Ok(owned) = fetch_owned_games(api_key.trim(), steam_id.trim()).await {
                        owned_games = Some(owned);
                    }
                }
            }
        }

        if let Some(owned) = owned_games {
            for mut g in owned {
                if let Some(ref id) = g.external_app_id {
                    if !games_by_id.contains_key(id) {
                        g.is_installed = false;
                        games_by_id.insert(id.clone(), g);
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
fn detect_steam_roots() -> Vec<PathBuf> {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use winreg::RegKey;

    let mut roots = Vec::new();
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(key) = hkcu.open_subkey(r"SOFTWARE\Valve\Steam") {
        if let Ok(path) = key.get_value::<String, _>("SteamPath") {
            let p = PathBuf::from(path);
            if p.exists() {
                roots.push(p);
            }
        }
    }
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    for sub in [r"SOFTWARE\WOW6432Node\Valve\Steam", r"SOFTWARE\Valve\Steam"] {
        if let Ok(key) = hklm.open_subkey(sub) {
            if let Ok(path) = key.get_value::<String, _>("InstallPath") {
                let p = PathBuf::from(path);
                if p.exists() && !roots.contains(&p) {
                    roots.push(p);
                }
            }
        }
    }
    for default_path in [r"C:\Program Files (x86)\Steam", r"C:\Program Files\Steam"] {
        let p = PathBuf::from(default_path);
        if p.exists() && !roots.contains(&p) {
            roots.push(p);
        }
    }
    roots
}

#[cfg(not(target_os = "windows"))]
fn detect_steam_roots() -> Vec<PathBuf> {
    Vec::new()
}

#[derive(Deserialize)]
struct SteamOwnedGamesResponse {
    response: Option<SteamOwnedGamesBody>,
}

#[derive(Deserialize)]
struct SteamOwnedGamesBody {
    games: Option<Vec<SteamOwnedGame>>,
}

#[derive(Deserialize)]
struct SteamOwnedGame {
    appid: u64,
    name: Option<String>,
}

/// Parses a `steamLoginSecure` cookie value into `(steamid64, web_jwt)`.
/// Handles both raw `||` and URL-encoded `%7C%7C` (case-insensitive) separators.
pub fn parse_steam_login_secure(raw: &str) -> Option<(String, String)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let normalized = trimmed
        .replace("%7C%7C", "||")
        .replace("%7c%7c", "||")
        .replace("%7C%7c", "||")
        .replace("%7c%7C", "||");

    let (steam_id, jwt) = normalized.split_once("||")?;
    let sid = steam_id.trim();
    let token = jwt.trim();

    if sid.len() < 10 || !sid.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    if token.is_empty() {
        return None;
    }

    Some((sid.to_string(), token.to_string()))
}

fn unescape_html_attr(s: &str) -> String {
    crate::launchers::unescape_xml_entities(s)
}

fn extract_json_array_slice(slice: &str) -> Option<&str> {
    let mut chars = slice.char_indices();
    if !matches!(chars.next(), Some((_, '['))) {
        return None;
    }
    let mut depth = 1usize;
    let mut in_string = false;
    let mut escape = false;
    for (idx, ch) in chars {
        if in_string {
            if escape {
                escape = false;
            } else if ch == '\\' {
                escape = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&slice[..=idx]);
                }
            }
            _ => {}
        }
    }
    None
}

/// Parses owned games from a Steam Community `/games/?tab=all` HTML page.
/// Supports both `data-profile-gameslist="..."` (newer React UI) and legacy `var rgGames = [...]`.
pub fn parse_steamcommunity_games_html(html: &str) -> Vec<DiscoveredGame> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    // 1) Try `data-profile-gameslist="..."`
    if let Some(pos) = html.find("data-profile-gameslist=\"") {
        let rest = &html[pos + "data-profile-gameslist=\"".len()..];
        if let Some(end) = rest.find('"') {
            let unescaped = unescape_html_attr(&rest[..end]);
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&unescaped) {
                if let Some(arr) = val.get("rgGames").and_then(|v| v.as_array()) {
                    extract_games_from_json_array(arr, &mut out, &mut seen);
                    if !out.is_empty() {
                        return out;
                    }
                }
            }
        }
    }

    // 2) Fallback: `var rgGames = [...];`
    if let Some(pos) = html.find("var rgGames =") {
        let rest = &html[pos + "var rgGames =".len()..];
        if let Some(arr_start) = rest.find('[') {
            let slice = &rest[arr_start..];
            if let Some(array_json) = extract_json_array_slice(slice) {
                if let Ok(arr) = serde_json::from_str::<Vec<serde_json::Value>>(array_json) {
                    extract_games_from_json_array(&arr, &mut out, &mut seen);
                }
            }
        }
    }

    out
}

fn extract_games_from_json_array(
    arr: &[serde_json::Value],
    out: &mut Vec<DiscoveredGame>,
    seen: &mut HashSet<String>,
) {
    for item in arr {
        let app_id_opt = item.get("appid").and_then(|v| {
            if let Some(n) = v.as_u64() {
                Some(n.to_string())
            } else {
                v.as_str().map(|s| s.trim().to_string())
            }
        });
        let Some(app_id) =
            app_id_opt.filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
        else {
            continue;
        };
        let title = item
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if is_steam_non_game(&app_id, &title) || !seen.insert(app_id.clone()) {
            continue;
        }
        out.push(DiscoveredGame {
            title,
            launcher_type: "steam".to_string(),
            external_app_id: Some(app_id.clone()),
            edition_label: None,
            platform_label: "PC".to_string(),
            emulator_id: None,
            emulator_profile_id: None,
            multi_disc_group_key: None,
            rom_path: None,
            install_dir: None,
            executable_path: None,
            launch_uri: Some(format!("steam://rungameid/{app_id}")),
            install_uri: Some(format!("steam://install/{app_id}")),
            launch_args: None,
            is_installed: false,
            install_size_bytes: None,
            release_date: None,
            controller_support: None,
        });
    }
}

async fn fetch_owned_games_with_token(
    access_token: &str,
    steam_id: &str,
) -> Result<Vec<DiscoveredGame>, String> {
    let params = [
        ("access_token", access_token),
        ("steamid", steam_id),
        ("include_appinfo", "1"),
        ("include_played_free_games", "1"),
        ("include_free_sub", "1"),
        ("format", "json"),
    ];
    fetch_owned_games_with_query(&params).await
}

const MAX_STEAM_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

async fn read_response_text_limited(
    mut resp: reqwest::Response,
    max_bytes: usize,
    context: &str,
) -> Result<String, String> {
    if let Some(len) = resp.content_length() {
        if len > max_bytes as u64 {
            return Err(format!("{context} exceeded {max_bytes} byte limit"));
        }
    }
    let mut buf = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("{context}: {}", e.without_url()))?
    {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return Err(format!("{context} exceeded {max_bytes} byte limit"));
        }
        buf.extend_from_slice(&chunk);
    }
    String::from_utf8(buf).map_err(|e| format!("{context}: invalid UTF-8: {e}"))
}

async fn fetch_owned_games_with_cookie(
    steam_login_secure: &str,
    steam_id: &str,
) -> Result<Vec<DiscoveredGame>, String> {
    let url = format!("https://steamcommunity.com/profiles/{steam_id}/games/?tab=all");
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) Arcus-Launcher/0.14")
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {e}"))?;

    let resp = client
        .get(&url)
        .header("Cookie", format!("steamLoginSecure={steam_login_secure}"))
        .send()
        .await
        .map_err(|e| format!("Steam Community games request failed: {}", e.without_url()))?;

    if !resp.status().is_success() {
        return Err(format!(
            "Steam Community games returned HTTP {}",
            resp.status()
        ));
    }

    let html = read_response_text_limited(
        resp,
        MAX_STEAM_RESPONSE_BYTES,
        "Failed to read Steam Community HTML",
    )
    .await?;
    Ok(parse_steamcommunity_games_html(&html))
}

async fn fetch_owned_games(api_key: &str, steam_id: &str) -> Result<Vec<DiscoveredGame>, String> {
    let params = [
        ("key", api_key),
        ("steamid", steam_id),
        ("include_appinfo", "1"),
        ("include_played_free_games", "1"),
        ("format", "json"),
    ];
    fetch_owned_games_with_query(&params).await
}

async fn fetch_owned_games_with_query(
    params: &[(&str, &str)],
) -> Result<Vec<DiscoveredGame>, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {e}"))?;

    let resp = client
        .get("https://api.steampowered.com/IPlayerService/GetOwnedGames/v1/")
        .query(params)
        .send()
        .await
        .map_err(|e| format!("Steam GetOwnedGames request failed: {}", e.without_url()))?;

    if !resp.status().is_success() {
        return Err(format!(
            "Steam GetOwnedGames returned HTTP {}",
            resp.status()
        ));
    }

    let raw_body = read_response_text_limited(
        resp,
        MAX_STEAM_RESPONSE_BYTES,
        "Failed to read Steam GetOwnedGames response",
    )
    .await?;
    let body: SteamOwnedGamesResponse = serde_json::from_str(&raw_body)
        .map_err(|e| format!("Failed to parse Steam GetOwnedGames response: {e}"))?;

    let mut out = Vec::new();
    if let Some(games) = body.response.and_then(|r| r.games) {
        for g in games {
            let app_id = g.appid.to_string();
            let title = g.name.unwrap_or_default().trim().to_string();
            if is_steam_non_game(&app_id, &title) {
                continue;
            }
            out.push(DiscoveredGame {
                title,
                launcher_type: "steam".to_string(),
                external_app_id: Some(app_id.clone()),
                edition_label: None,
                platform_label: "PC".to_string(),
                emulator_id: None,
            emulator_profile_id: None,
            multi_disc_group_key: None,
                rom_path: None,
                install_dir: None,
                executable_path: None,
                launch_uri: Some(format!("steam://rungameid/{app_id}")),
                install_uri: Some(format!("steam://install/{app_id}")),
                launch_args: None,
                is_installed: false,
                install_size_bytes: None,
                release_date: None,
                controller_support: None,
            });
        }
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_libraryfolders_vdf_new_format() {
        let sample = r#"
        "libraryfolders"
        {
            "0"
            {
                "path"      "C:\\Program Files (x86)\\Steam"
                "label"     ""
                "apps"
                {
                    "228980" "123456"
                    "1145360" "15000000"
                }
            }
            "1"
            {
                "path"      "D:\\Games\\SteamLibrary"
                "label"     "NVMe"
            }
        }
        "#;
        let folders = parse_library_folders(sample);
        assert_eq!(folders.len(), 2);
        assert!(folders.iter().any(|p| p.to_string_lossy().contains(r"C:\Program Files (x86)\Steam")));
        assert!(folders.iter().any(|p| p.to_string_lossy().contains(r"D:\Games\SteamLibrary")));
    }

    #[test]
    fn parses_libraryfolders_vdf_legacy_format() {
        let sample = r#"
        "LibraryFolders"
        {
            "TimeNextStatsReport" "1624486401"
            "1" "E:\\SteamLib"
            "2" "F:\\SteamLib2"
        }
        "#;
        let folders = parse_library_folders(sample);
        assert_eq!(folders.len(), 2);
        assert!(folders.iter().any(|p| p.to_string_lossy().contains(r"E:\SteamLib")));
        assert!(folders.iter().any(|p| p.to_string_lossy().contains(r"F:\SteamLib2")));
    }

    #[test]
    fn parses_app_manifest_and_filters_non_games() {
        let game_acf = r#"
        "AppState"
        {
            "appid"       "1145360"
            "name"        "Hades"
            "StateFlags"  "4"
            "installdir"  "Hades"
            "SizeOnDisk"  "15938355200"
        }
        "#;
        let game = parse_app_manifest(game_acf, Path::new("D:\\Steam\\steamapps")).unwrap();
        assert_eq!(game.title, "Hades");
        assert_eq!(game.external_app_id.as_deref(), Some("1145360"));
        assert_eq!(game.launch_uri.as_deref(), Some("steam://rungameid/1145360"));
        assert_eq!(game.install_uri.as_deref(), Some("steam://install/1145360"));
        assert!(game.is_installed);
        assert_eq!(game.install_size_bytes, Some(15_938_355_200));

        let redist_acf = r#"
        "AppState"
        {
            "appid"       "228980"
            "name"        "Steamworks Common Redistributables"
            "StateFlags"  "4"
            "installdir"  "Steamworks Shared"
        }
        "#;
        assert!(parse_app_manifest(redist_acf, Path::new("C:\\Steam\\steamapps")).is_none());

        assert!(is_steam_non_game("99999", "Proton Experimental"));
        assert!(is_steam_non_game("99998", "Elden Ring Original Soundtrack"));
        assert!(is_steam_non_game("99997", "Valheim Dedicated Server"));
        assert!(is_steam_non_game("99996", "Half-Life 2 Demo"));
        assert!(is_steam_non_game("99995", "Dota 2 - Test"));
        assert!(is_steam_non_game("99995", "Foo (Test)"));
        assert!(is_steam_non_game("99995", "Bar Test Server"));
        assert!(is_steam_non_game("99994", "Game Soundtrack"));
        assert!(is_steam_non_game("99993", "Dedicated Server"));
        assert!(is_steam_non_game("99992", "Foo Playtest"));
        assert!(is_steam_non_game("99991", "Bar (Beta)"));
        assert!(!is_steam_non_game("1091500", "Cyberpunk 2077"));
        assert!(!is_steam_non_game("1245620", "ELDEN RING"));
        // Make sure substrings/words inside real game titles aren't falsely skipped (EMU-30).
        assert!(!is_steam_non_game("2215430", "Ghost of Tsushima"));
        assert!(!is_steam_non_game("123456", "Demon's Souls"));
        assert!(!is_steam_non_game("123457", "Alphabet"));
        assert!(!is_steam_non_game("205650", "The Testament of Sherlock Holmes"));
        assert!(!is_steam_non_game("222960", "Test Drive Unlimited 2"));
        assert!(!is_steam_non_game("499520", "The Turing Test"));
    }

    #[test]
    fn vdf_strips_utf8_bom() {
        let bom_acf = "\u{feff}\"AppState\" { \"appid\" \"620\" \"name\" \"Portal 2\" \"StateFlags\" \"4\" }";
        let game = parse_app_manifest(bom_acf, Path::new("/steam/steamapps")).unwrap();
        assert_eq!(game.external_app_id.as_deref(), Some("620"));
        assert_eq!(game.title, "Portal 2");
    }

    #[test]
    fn parses_steam_login_secure_cookie() {
        let raw_encoded = "76561198012345678%7C%7CeyJhbGciOiJFZERTQSJ9.payload.sig";
        assert_eq!(
            parse_steam_login_secure(raw_encoded),
            Some((
                "76561198012345678".to_string(),
                "eyJhbGciOiJFZERTQSJ9.payload.sig".to_string()
            ))
        );

        let raw_plain = "76561198012345678||eyJhbGciOiJFZERTQSJ9.abc.def";
        assert_eq!(
            parse_steam_login_secure(raw_plain),
            Some((
                "76561198012345678".to_string(),
                "eyJhbGciOiJFZERTQSJ9.abc.def".to_string()
            ))
        );

        assert_eq!(parse_steam_login_secure("invalid"), None);
        assert_eq!(parse_steam_login_secure("notdigits||jwt"), None);
        assert_eq!(parse_steam_login_secure("76561198012345678||   "), None);
    }

    #[test]
    fn parses_steamcommunity_games_html_variants() {
        let attr_html = r#"<div id="gameslist_config" data-profile-gameslist="{&quot;rgGames&quot;:[{&quot;appid&quot;:1145360,&quot;name&quot;:&quot;Hades&quot;},{&quot;appid&quot;:228980,&quot;name&quot;:&quot;Steamworks Common Redistributables&quot;}]}"></div>"#;
        let games = parse_steamcommunity_games_html(attr_html);
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].external_app_id.as_deref(), Some("1145360"));
        assert_eq!(games[0].title, "Hades");

        let script_html = r#"<script>var rgGames = [{"appid": 1245620, "name": "ELDEN RING"}, {"appid": "1091500", "name": "Cyberpunk 2077"}];</script>"#;
        let games2 = parse_steamcommunity_games_html(script_html);
        assert_eq!(games2.len(), 2);
        assert_eq!(games2[0].title, "ELDEN RING");
        assert_eq!(games2[1].title, "Cyberpunk 2077");

        // EMU-30: `];` inside a quoted game name must not truncate the JSON array.
        let tricky_html = r#"<script>var rgGames = [{"appid": 42, "name": "Game [Vol 1]; Remastered"}, {"appid": 99, "name": "After Bracket"}];</script>"#;
        let games3 = parse_steamcommunity_games_html(tricky_html);
        assert_eq!(games3.len(), 2);
        assert_eq!(games3[0].title, "Game [Vol 1]; Remastered");
        assert_eq!(games3[1].title, "After Bracket");
    }

    #[test]
    fn builds_steam_launch_args() {
        assert_eq!(
            build_steam_launch_args("1145360", None, None, true),
            vec!["-silent", "steam://rungameid/1145360"]
        );
        assert_eq!(
            build_steam_launch_args("1091500", None, None, true),
            vec!["-silent", "-applaunch", "1091500", "--launcher-skip"]
        );
        assert_eq!(
            build_steam_launch_args("1086940", None, None, true),
            vec!["-silent", "-applaunch", "1086940", "--skip-launcher"]
        );
        assert_eq!(
            build_steam_launch_args("1091500", None, None, false),
            vec!["-silent", "steam://rungameid/1091500"]
        );
        assert_eq!(
            build_steam_launch_args("1091500", None, Some("-windowed"), false),
            vec!["-silent", "-applaunch", "1091500", "-windowed"]
        );
    }

    #[test]
    fn rejects_uninstalled_state_flags() {
        let downloading_acf = r#"
        "AppState"
        {
            "appid"       "1145360"
            "name"        "Hades"
            "StateFlags"  "1026"
            "installdir"  "Hades"
        }
        "#;
        assert!(parse_app_manifest(downloading_acf, Path::new("D:\\Steam\\steamapps")).is_none());

        let installed_acf = r#"
        "AppState"
        {
            "appid"       "1145360"
            "name"        "Hades"
            "StateFlags"  "4"
            "installdir"  "Hades"
        }
        "#;
        assert!(parse_app_manifest(installed_acf, Path::new("D:\\Steam\\steamapps")).is_some());

        let minimal_acf = r#"
        "AppState"
        {
            "appid"       "1145360"
            "name"        "Hades"
            "installdir"  "Hades"
        }
        "#;
        assert!(parse_app_manifest(minimal_acf, Path::new("D:\\Steam\\steamapps")).is_some());

        // 2052 = 4 (StateFullyInstalled) | 2048 (StateUninstalling) -> must return None
        let uninstalling_acf = r#"
        "AppState"
        {
            "appid"       "1145360"
            "name"        "Hades"
            "StateFlags"  "2052"
            "installdir"  "Hades"
        }
        "#;
        assert!(parse_app_manifest(uninstalling_acf, Path::new("D:\\Steam\\steamapps")).is_none());

        // 1049602 = downloading/updating without StateFullyInstalled -> must return None
        let downloading_big_acf = r#"
        "AppState"
        {
            "appid"       "1145360"
            "name"        "Hades"
            "StateFlags"  "1049602"
            "installdir"  "Hades"
        }
        "#;
        assert!(parse_app_manifest(downloading_big_acf, Path::new("D:\\Steam\\steamapps")).is_none());
    }

    #[test]
    fn vdf_depth_cap_unclosed_quote_and_comment_break() {
        // Deeply nested VDF beyond MAX_VDF_DEPTH must not stack overflow.
        let mut deep = String::new();
        for i in 0..(MAX_VDF_DEPTH + 40) {
            deep.push_str(&format!("\"k{i}\" {{ "));
        }
        deep.push_str("\"leaf\" \"val\" ");
        for _ in 0..(MAX_VDF_DEPTH + 40) {
            deep.push_str("} ");
        }
        let parsed = parse_vdf(&deep);
        assert!(parsed.get_ci("k0").is_some());

        // Unclosed quote at EOF must be rejected.
        let unclosed = "\"AppState\" { \"appid\" \"123\" \"name\" \"Broken";
        let vdf = parse_vdf(unclosed);
        assert_eq!(vdf.get_ci("AppState").and_then(|s| s.get_str_ci("name")), None);

        // Unquoted token must stop before `//` comment.
        let commented = "\"k\" val//comment\n\"k2\" \"ok\"";
        let vdf2 = parse_vdf(commented);
        assert_eq!(vdf2.get_str_ci("k"), Some("val"));
        assert_eq!(vdf2.get_str_ci("k2"), Some("ok"));

        // Non-numeric appid must be skipped, and hex HTML entities must decode.
        let html = r#"<script>var rgGames = [{"appid": "abc123", "name": "Bad"}, {"appid": "42", "name": "Good"}];</script>"#;
        let games = parse_steamcommunity_games_html(html);
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].external_app_id.as_deref(), Some("42"));
        assert_eq!(unescape_html_attr("A &#x26; B &#39;C&#39;"), "A & B 'C'");
        assert!(is_steam_non_game("999", "Foo-Beta"));
        assert!(!is_steam_non_game("999", "Bethesda Pinball"));
    }

    #[test]
    fn vdf_orphan_key_and_empty_library_key_store_23() {
        // An orphan key immediately before `}` must consume only the inner brace.
        let vdf = parse_vdf(
            r#"
            "libraryfolders"
            {
                "0"
                {
                    "path" "C:\\Steam"
                    "orphan_key"
                }
                "1"
                {
                    "path" "D:\\SteamLibrary"
                }
            }
            "#,
        );
        let lf = vdf.get_ci("libraryfolders").expect("libraryfolders map");
        assert_eq!(
            lf.get_ci("0").and_then(|m| m.get_str_ci("path")),
            Some(r"C:\Steam")
        );
        assert_eq!(
            lf.get_ci("1").and_then(|m| m.get_str_ci("path")),
            Some(r"D:\SteamLibrary")
        );

        // Empty key "" must NOT be treated as a numeric library folder index.
        let folders = parse_library_folders(
            r#"
            "libraryfolders"
            {
                "" "C:\\ShouldIgnore"
                "0"
                {
                    "path" "C:\\Steam"
                }
                "1"
                {
                    "path" "D:\\SteamLibrary"
                }
            }
            "#,
        );
        assert_eq!(folders.len(), 2);
        assert!(!folders.iter().any(|p| p == &PathBuf::from(r"C:\ShouldIgnore")));
        assert!(folders.iter().any(|p| p == &PathBuf::from(r"C:\Steam")));
        assert!(folders.iter().any(|p| p == &PathBuf::from(r"D:\SteamLibrary")));
    }
}
