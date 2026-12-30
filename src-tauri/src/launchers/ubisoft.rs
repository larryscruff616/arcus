//! Ubisoft Connect adapter: reads `HKLM\SOFTWARE\WOW6432Node\Ubisoft\Launcher\Installs`
//! and supports optional owned-library sync.

use crate::credentials;
use crate::models::DiscoveredGame;
use std::collections::HashMap;

/// Scans installed Ubisoft Connect games locally without any network requests.
pub fn scan_installed_local() -> Vec<DiscoveredGame> {
    scan_installed_registry()
}

/// Checks whether a specific Ubisoft Connect install ID is currently installed locally.
pub fn check_installed_game(install_id: &str) -> Option<DiscoveredGame> {
    let target = install_id.trim();
    if target.is_empty() {
        return None;
    }
    scan_installed_local()
        .into_iter()
        .find(|g| g.external_app_id.as_deref() == Some(target))
}

/// Scans installed Ubisoft Connect games and optionally merges owned titles from
/// the local Ubisoft Connect configuration cache.
pub async fn scan(include_owned: bool) -> Result<Vec<DiscoveredGame>, String> {
    let mut games_by_id: HashMap<String, DiscoveredGame> = HashMap::new();

    for game in scan_installed_local() {
        if let Some(ref id) = game.external_app_id {
            games_by_id.insert(id.clone(), game);
        }
    }

    let cached_games = scan_ubisoft_local_cache();
    for g in cached_games {
        let Some(ref id) = g.external_app_id else {
            continue;
        };
        if let Some(existing) = games_by_id.get_mut(id) {
            if is_generic_ubisoft_title(&existing.title, existing.install_dir.as_deref())
                && !g.title.trim().is_empty()
            {
                existing.title = g.title;
            }
        } else if include_owned {
            games_by_id.insert(id.clone(), g);
        }
    }

    if include_owned {
        if let Ok(Some(token)) = credentials::get_secret("ubisoft_access_token") {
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

fn is_generic_ubisoft_title(title: &str, install_dir: Option<&str>) -> bool {
    let t = title.trim();
    if t.is_empty() || t.to_ascii_lowercase().starts_with("ubisoft game ") {
        return true;
    }
    if let Some(dir) = install_dir {
        if let Some(folder) = std::path::Path::new(dir).file_name().and_then(|n| n.to_str()) {
            if folder.eq_ignore_ascii_case(t) {
                return true;
            }
        }
    }
    false
}

#[derive(Debug, Default, Clone)]
struct UplayCacheGame {
    uplay_id: u32,
    install_id: u32,
    game_info: String,
}

fn read_pb_varint(buf: &[u8], pos: &mut usize) -> Option<u64> {
    let mut result = 0u64;
    let mut shift = 0u32;
    for _ in 0..10 {
        let &b = buf.get(*pos)?;
        *pos += 1;
        if shift == 63 && (b & 0x7F) > 1 {
            return None;
        }
        result |= ((b & 0x7F) as u64) << shift;
        if (b & 0x80) == 0 {
            return Some(result);
        }
        shift = shift.checked_add(7)?;
    }
    None
}

fn skip_pb_field(buf: &[u8], pos: &mut usize, wire_type: u64) -> Option<()> {
    match wire_type {
        0 => {
            let _ = read_pb_varint(buf, pos)?;
            Some(())
        }
        1 => {
            let next = pos.checked_add(8)?;
            if next > buf.len() {
                return None;
            }
            *pos = next;
            Some(())
        }
        2 => {
            let len = usize::try_from(read_pb_varint(buf, pos)?).ok()?;
            let next = pos.checked_add(len)?;
            if next > buf.len() {
                return None;
            }
            *pos = next;
            Some(())
        }
        5 => {
            let next = pos.checked_add(4)?;
            if next > buf.len() {
                return None;
            }
            *pos = next;
            Some(())
        }
        _ => None,
    }
}

fn decode_uplay_cache_game(buf: &[u8]) -> Option<UplayCacheGame> {
    let mut pos = 0usize;
    let mut entry = UplayCacheGame::default();
    while pos < buf.len() {
        let tag = read_pb_varint(buf, &mut pos)?;
        let field = tag >> 3;
        let wire = tag & 0x07;
        match (field, wire) {
            (1, 0) => entry.uplay_id = u32::try_from(read_pb_varint(buf, &mut pos)?).ok()?,
            (2, 0) => entry.install_id = u32::try_from(read_pb_varint(buf, &mut pos)?).ok()?,
            (3, 2) => {
                let len = usize::try_from(read_pb_varint(buf, &mut pos)?).ok()?;
                let end = pos.checked_add(len)?;
                let slice = buf.get(pos..end)?;
                pos = end;
                entry.game_info = String::from_utf8_lossy(slice).into_owned();
            }
            _ => skip_pb_field(buf, &mut pos, wire)?,
        }
    }
    Some(entry)
}

fn decode_uplay_cache_collection(buf: &[u8]) -> Vec<UplayCacheGame> {
    let mut pos = 0usize;
    let mut out = Vec::new();
    while pos < buf.len() {
        let Some(tag) = read_pb_varint(buf, &mut pos) else {
            break;
        };
        let field = tag >> 3;
        let wire = tag & 0x07;
        if field == 1 && wire == 2 {
            let Some(len_u64) = read_pb_varint(buf, &mut pos) else {
                break;
            };
            let Ok(len) = usize::try_from(len_u64) else {
                break;
            };
            let Some(end) = pos.checked_add(len) else {
                break;
            };
            let Some(slice) = buf.get(pos..end) else {
                break;
            };
            pos = end;
            if let Some(entry) = decode_uplay_cache_game(slice) {
                out.push(entry);
            }
        } else if skip_pb_field(buf, &mut pos, wire).is_none() {
            break;
        }
    }
    out
}

fn strip_yaml_comment(raw: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let mut chars = raw.char_indices().peekable();
    while let Some((idx, ch)) = chars.next() {
        if in_double {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
        } else if in_single {
            if ch == '\'' {
                if chars.peek().is_some_and(|(_, next)| *next == '\'') {
                    let _ = chars.next();
                } else {
                    in_single = false;
                }
            }
        } else {
            match ch {
                '"' => in_double = true,
                '\'' => in_single = true,
                '#' => return raw[..idx].trim_end(),
                _ => {}
            }
        }
    }
    raw.trim_end()
}

fn unquote_yaml_value(raw: &str) -> String {
    let t = strip_yaml_comment(raw).trim();
    if let Some(rest) = t.strip_prefix('"') {
        let mut out = String::with_capacity(rest.len());
        let mut chars = rest.chars();
        let mut closed = false;
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                if let Some(esc) = chars.next() {
                    match esc {
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        other => {
                            out.push('\\');
                            out.push(other);
                        }
                    }
                } else {
                    out.push('\\');
                }
            } else if ch == '"' {
                closed = chars.next().is_none();
                break;
            } else {
                out.push(ch);
            }
        }
        if closed {
            return out.trim().to_string();
        }
    } else if let Some(rest) = t.strip_prefix('\'') {
        let mut out = String::with_capacity(rest.len());
        let mut chars = rest.chars().peekable();
        let mut closed = false;
        while let Some(ch) = chars.next() {
            if ch == '\'' {
                if chars.peek() == Some(&'\'') {
                    let _ = chars.next();
                    out.push('\'');
                } else {
                    closed = chars.next().is_none();
                    break;
                }
            } else {
                out.push(ch);
            }
        }
        if closed {
            return out.trim().to_string();
        }
    }
    t.to_string()
}

#[derive(Debug, Default)]
struct ParsedUbisoftYaml {
    name: Option<String>,
    third_party_platform: Option<String>,
    is_ulc: bool,
    has_start_game: bool,
    addons: Vec<u32>,
    localizations: HashMap<String, String>,
}

fn parse_ubisoft_game_yaml(yaml: &str) -> ParsedUbisoftYaml {
    let mut parsed = ParsedUbisoftYaml::default();
    let mut top_section = "";
    let mut root_sub = "";
    let mut root_sub_indent = 0usize;
    let mut root_child_indent: Option<usize> = None;
    let mut loc_sub = "";
    let mut loc_sub_indent = 0usize;

    for raw_line in yaml.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = raw_line.bytes().take_while(|b| *b == b' ' || *b == b'\t').count();
        let no_comment = strip_yaml_comment(trimmed).trim();
        if no_comment.is_empty() {
            continue;
        }

        if indent == 0 {
            top_section = "";
            root_sub = "";
            root_child_indent = None;
            loc_sub = "";
            if let Some((key, val)) = no_comment.split_once(':') {
                if val.trim().is_empty() {
                    top_section = key.trim();
                }
            }
            continue;
        }

        if top_section == "root" {
            if root_sub == "addons"
                && (indent > root_sub_indent
                    || (indent == root_sub_indent && no_comment.starts_with('-')))
            {
                let item = no_comment.strip_prefix('-').unwrap_or(no_comment).trim();
                if let Some(id_str) = item.strip_prefix("id:") {
                    if let Ok(id) = unquote_yaml_value(id_str).parse::<u32>() {
                        parsed.addons.push(id);
                    }
                }
                continue;
            }
            if !root_sub.is_empty()
                && (indent < root_sub_indent
                    || (indent == root_sub_indent && !no_comment.starts_with('-')))
            {
                root_sub = "";
            }
            if root_child_indent.is_none() {
                root_child_indent = Some(indent);
            }
            if root_child_indent == Some(indent) {
                if let Some((k, v)) = no_comment.split_once(':') {
                    let key = k.trim();
                    let val = v.trim();
                    match key {
                        "start_game" => parsed.has_start_game = true,
                        "addons" => {
                            root_sub = "addons";
                            root_sub_indent = indent;
                        }
                        "name" if !val.is_empty() => {
                            parsed.name = Some(unquote_yaml_value(val));
                        }
                        "third_party_platform" => {
                            let v = unquote_yaml_value(val);
                            parsed.third_party_platform = Some(if v.is_empty() {
                                "present".to_string()
                            } else {
                                v
                            });
                        }
                        "is_ulc" => {
                            let v_l = unquote_yaml_value(val).to_ascii_lowercase();
                            parsed.is_ulc = matches!(v_l.as_str(), "yes" | "true" | "1");
                        }
                        _ => {}
                    }
                }
            }
        } else if top_section == "localizations" {
            if loc_sub == "default" && indent > loc_sub_indent {
                if let Some((k, v)) = no_comment.split_once(':') {
                    let key = unquote_yaml_value(k);
                    let val = unquote_yaml_value(v);
                    if !key.is_empty() && !val.is_empty() {
                        parsed.localizations.insert(key, val);
                    }
                }
                continue;
            }
            if !loc_sub.is_empty() && indent <= loc_sub_indent {
                loc_sub = "";
            }
            if let Some((sub, val)) = no_comment.split_once(':') {
                if val.trim().is_empty() && unquote_yaml_value(sub) == "default" {
                    loc_sub = "default";
                    loc_sub_indent = indent;
                }
            }
        }
    }

    parsed
}

/// Parses raw bytes of Ubisoft Connect's `cache\configuration\configurations` protobuf file
/// into owned PC game candidates.
pub fn parse_ubisoft_cache_bytes(bytes: &[u8]) -> Vec<DiscoveredGame> {
    use std::collections::HashSet;

    let raw_entries = decode_uplay_cache_collection(bytes);
    let mut parsed_entries = Vec::with_capacity(raw_entries.len());
    let mut addon_ids: HashSet<u32> = HashSet::new();

    for entry in raw_entries {
        let yaml = parse_ubisoft_game_yaml(&entry.game_info);
        for &aid in &yaml.addons {
            addon_ids.insert(aid);
        }
        parsed_entries.push((entry, yaml));
    }

    let mut out = Vec::new();
    let mut seen_ids: HashSet<u32> = HashSet::new();
    for (entry, yaml) in parsed_entries {
        if entry.uplay_id == 0 {
            continue;
        }
        if yaml.third_party_platform.is_some()
            || yaml.is_ulc
            || !yaml.has_start_game
            || addon_ids.contains(&entry.uplay_id)
        {
            continue;
        }
        let raw_name = yaml.name.unwrap_or_default();
        let resolved_title = yaml
            .localizations
            .get(&raw_name)
            .cloned()
            .unwrap_or(raw_name)
            .trim()
            .to_string();
        if resolved_title.is_empty() || is_ubisoft_non_game(&resolved_title, "") {
            continue;
        }
        if !seen_ids.insert(entry.uplay_id) {
            continue;
        }
        let id_str = entry.uplay_id.to_string();
        out.push(DiscoveredGame {
            title: resolved_title,
            launcher_type: "ubisoft".to_string(),
            external_app_id: Some(id_str.clone()),
            edition_label: None,
            platform_label: "PC".to_string(),
            emulator_id: None,
            emulator_profile_id: None,
            multi_disc_group_key: None,
            rom_path: None,
            install_dir: None,
            executable_path: None,
            launch_uri: Some(format!("uplay://launch/{id_str}/0")),
            install_uri: Some(format!("uplay://install/{id_str}")),
            launch_args: None,
            is_installed: false,
            install_size_bytes: None,
            release_date: None,
            controller_support: None,
        });
    }

    out
}

#[cfg(target_os = "windows")]
pub fn scan_ubisoft_local_cache() -> Vec<DiscoveredGame> {
    let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") else {
        return Vec::new();
    };
    let path = std::path::PathBuf::from(local_app_data)
        .join("Ubisoft Game Launcher")
        .join("cache")
        .join("configuration")
        .join("configurations");
    let Ok(bytes) = std::fs::read(&path) else {
        return Vec::new();
    };
    parse_ubisoft_cache_bytes(&bytes)
}

#[cfg(not(target_os = "windows"))]
pub fn scan_ubisoft_local_cache() -> Vec<DiscoveredGame> {
    Vec::new()
}

#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
fn is_ubisoft_non_game(title: &str, install_dir: &str) -> bool {
    let title_l = title.trim().to_ascii_lowercase();
    let dir_l = install_dir.trim().to_ascii_lowercase();
    if title_l.is_empty() {
        return false;
    }
    if matches!(
        title_l.as_str(),
        "ubisoft connect" | "uplay" | "ubisoft game launcher" | "ubisoft connect pc"
    ) || dir_l.ends_with("ubisoft game launcher")
    {
        return true;
    }
    title_l
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|tok| matches!(tok, "dlc" | "redist" | "redistributable"))
}

#[cfg(target_os = "windows")]
fn lookup_uninstall_display_name(hklm: &winreg::RegKey, install_id: &str) -> Option<String> {
    for base in [
        r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
    ] {
        let key_path = format!(r"{base}\Uplay Install {install_id}");
        if let Ok(sub) = hklm.open_subkey(&key_path) {
            if let Ok(name) = sub.get_value::<String, _>("DisplayName") {
                let trimmed = name.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn scan_installed_registry() -> Vec<DiscoveredGame> {
    use std::collections::HashSet;
    use std::path::Path;
    use winreg::enums::HKEY_LOCAL_MACHINE;
    use winreg::RegKey;

    let mut out = Vec::new();
    let mut seen_ids: HashSet<String> = HashSet::new();
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);

    for reg_path in [
        r"SOFTWARE\WOW6432Node\Ubisoft\Launcher\Installs",
        r"SOFTWARE\Ubisoft\Launcher\Installs",
    ] {
        let Ok(root) = hklm.open_subkey(reg_path) else {
            continue;
        };

        for install_id in root.enum_keys().flatten() {
            let id_key = install_id.trim().to_ascii_lowercase();
            if id_key.is_empty() || seen_ids.contains(&id_key) {
                continue;
            }
            let Ok(sub) = root.open_subkey(&install_id) else {
                continue;
            };
            let Ok(install_dir) = sub.get_value::<String, _>("InstallDir") else {
                continue;
            };
            let dir_clean = install_dir
                .trim()
                .trim_matches('"')
                .trim()
                .trim_end_matches(['\\', '/'])
                .to_string();
            if dir_clean.is_empty() || !Path::new(&dir_clean).is_dir() {
                continue;
            }
            let has_entries = std::fs::read_dir(&dir_clean)
                .map(|mut it| it.next().is_some())
                .unwrap_or(false);
            if !has_entries {
                continue;
            }
            let title = lookup_uninstall_display_name(&hklm, &install_id)
                .or_else(|| {
                    Path::new(&dir_clean)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(String::from)
                })
                .unwrap_or_else(|| format!("Ubisoft Game {install_id}"));

            if is_ubisoft_non_game(&title, &dir_clean) {
                continue;
            }

            seen_ids.insert(id_key);
            out.push(DiscoveredGame {
                title,
                launcher_type: "ubisoft".to_string(),
                external_app_id: Some(install_id.clone()),
                edition_label: None,
                platform_label: "PC".to_string(),
                emulator_id: None,
                emulator_profile_id: None,
                multi_disc_group_key: None,
                rom_path: None,
                install_dir: Some(dir_clean),
                executable_path: None,
                launch_uri: Some(format!("uplay://launch/{install_id}/0")),
                install_uri: Some(format!("uplay://install/{install_id}")),
                launch_args: None,
                is_installed: true,
                install_size_bytes: None,
                release_date: None,
                controller_support: None,
            });
        }
    }

    out
}

#[cfg(not(target_os = "windows"))]
fn scan_installed_registry() -> Vec<DiscoveredGame> {
    Vec::new()
}

async fn fetch_owned_games(_token: &str) -> Result<Vec<DiscoveredGame>, String> {
    // Ubisoft Connect owned library is read from the local configuration cache.
    Ok(Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_varint(mut v: u64, out: &mut Vec<u8>) {
        loop {
            let mut b = (v & 0x7F) as u8;
            v >>= 7;
            if v != 0 {
                b |= 0x80;
            }
            out.push(b);
            if v == 0 {
                break;
            }
        }
    }

    fn encode_cache_entry(uplay_id: u32, install_id: u32, yaml: &str) -> Vec<u8> {
        let mut msg = Vec::new();
        msg.push(0x08); // field 1, varint
        encode_varint(uplay_id as u64, &mut msg);
        msg.push(0x10); // field 2, varint
        encode_varint(install_id as u64, &mut msg);
        msg.push(0x1A); // field 3, len-delimited
        encode_varint(yaml.len() as u64, &mut msg);
        msg.extend_from_slice(yaml.as_bytes());

        let mut outer = Vec::new();
        outer.push(0x0A); // field 1, len-delimited
        encode_varint(msg.len() as u64, &mut outer);
        outer.extend_from_slice(&msg);
        outer
    }

    #[test]
    fn filters_ubisoft_self_and_dlc_entries() {
        assert!(is_ubisoft_non_game("Ubisoft Connect", r"C:\Program Files\Ubisoft\Ubisoft Game Launcher"));
        assert!(is_ubisoft_non_game("Uplay", r"C:\Games\Uplay"));
        assert!(is_ubisoft_non_game("Assassin's Creed DLC", r"C:\Games\AC"));
        assert!(!is_ubisoft_non_game("Assassin's Creed Odyssey", r"C:\Games\AC Odyssey"));
    }

    #[test]
    fn parses_ubisoft_cache_protobuf_and_yaml_filters() {
        let mut blob = Vec::new();
        // Valid game with localization lookup and an addon reference (id 200)
        blob.extend_from_slice(&encode_cache_entry(
            100,
            100,
            "version: 2.0\nroot:\n  name: l1\n  start_game:\n    online:\n      executables: []\n  addons:\n    - id: 200\nlocalizations:\n  default:\n    l1: \"Far Cry 6\"\n",
        ));
        // Referenced addon (must be skipped)
        blob.extend_from_slice(&encode_cache_entry(
            200,
            100,
            "root:\n  name: Addon Pack\n  start_game:\n    online: {}\n",
        ));
        // ULC entry (must be skipped)
        blob.extend_from_slice(&encode_cache_entry(
            300,
            300,
            "root:\n  name: Bonus Skin\n  is_ulc: yes\n  start_game:\n    online: {}\n",
        ));
        // Third-party Steam entry (must be skipped)
        blob.extend_from_slice(&encode_cache_entry(
            400,
            400,
            "root:\n  name: Steam Owned Game\n  third_party_platform:\n    name: Steam\n  start_game:\n    online: {}\n",
        ));
        // Missing start_game section (must be skipped)
        blob.extend_from_slice(&encode_cache_entry(
            500,
            500,
            "root:\n  name: No Start Game\n",
        ));

        let games = parse_ubisoft_cache_bytes(&blob);
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].title, "Far Cry 6");
        assert_eq!(games[0].external_app_id.as_deref(), Some("100"));
        assert!(!games[0].is_installed);
        assert_eq!(games[0].launch_uri.as_deref(), Some("uplay://launch/100/0"));

        // Truncated/corrupt protobuf must not panic
        assert!(parse_ubisoft_cache_bytes(&[0x0A, 0xFF, 0xFF]).is_empty());
        assert!(parse_ubisoft_cache_bytes(&blob[..10]).is_empty());
    }

    #[test]
    fn ubisoft_yaml_edge_cases_and_comments() {
        let yaml = "\
root: # section comment
    name: \"Game \\\"Title\\\"\" # trailing comment
    is_ulc: 'yes' # bonus flag
    addons:
    - id: 42 # dlc comment
    - id: 43
    start_game:
        online: {}
version: 2.0
    name: Leaked After Version
localizations: # loc comment
    default: # default comment
        \"l1\": 'Localized ''Name'' # kept' # inline comment
";
        let parsed = parse_ubisoft_game_yaml(yaml);
        assert_eq!(parsed.name.as_deref(), Some("Game \"Title\""));
        assert!(parsed.is_ulc);
        assert!(parsed.has_start_game);
        assert_eq!(parsed.addons, vec![42, 43]);
        assert_eq!(
            parsed.localizations.get("l1").map(String::as_str),
            Some("Localized 'Name' # kept")
        );

        // Non-spanning quotes must not be stripped
        assert_eq!(unquote_yaml_value(r#""foo" and "bar""#), r#""foo" and "bar""#);
    }

    #[test]
    fn ubisoft_varint_and_u32_overflow_rejected() {
        // shift == 63 with payload > 1 overflows u64
        let overflow_u64 = [0xFFu8, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x02];
        let mut pos = 0;
        assert_eq!(read_pb_varint(&overflow_u64, &mut pos), None);

        // uplay_id = u32::MAX + 1 (0x1_0000_0000) must be rejected, not truncated to 0
        let mut entry = vec![0x08]; // field 1, wire type 0
        entry.extend_from_slice(&[0x80, 0x80, 0x80, 0x80, 0x10]);
        assert!(decode_uplay_cache_game(&entry).is_none());
    }
}
