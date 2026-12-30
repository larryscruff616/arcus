// Arcus Core Library

pub mod models;
pub mod db;
pub mod smart_match;
pub mod artwork;
pub mod credentials;
pub mod metadata;
pub mod launchers;
pub mod jump_list;
pub mod updater;
#[cfg(feature = "gui")]
pub mod commands;
#[cfg(feature = "gui")]
pub mod store_auth;

/// Lightweight parser for Playnite's `Platforms.yaml` and `Emulators/*/emulator.yaml`
/// used by `commands::refresh_emulator_definitions` so refreshing never wipes rich metadata.
pub mod playnite_yaml {
    use std::collections::{HashMap, HashSet};

    fn unquote_yaml(s: &str) -> String {
        let trimmed = s.trim();
        if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
            let inner = &trimmed[1..trimmed.len() - 1];
            let mut out = String::with_capacity(inner.len());
            let mut chars = inner.chars();
            while let Some(ch) = chars.next() {
                if ch == '\\' {
                    match chars.next() {
                        Some('\\') => out.push('\\'),
                        Some('"') => out.push('"'),
                        Some('n') => out.push('\n'),
                        Some('r') => out.push('\r'),
                        Some('t') => out.push('\t'),
                        Some(other) => {
                            out.push('\\');
                            out.push(other);
                        }
                        None => out.push('\\'),
                    }
                } else {
                    out.push(ch);
                }
            }
            out
        } else if trimmed.len() >= 2 && trimmed.starts_with('\'') && trimmed.ends_with('\'') {
            trimmed[1..trimmed.len() - 1].replace("''", "'")
        } else {
            trimmed.to_string()
        }
    }

    pub fn normalize_playnite_args(raw: &str) -> String {
        raw.replace("{ImagePath}", "{rom_path}")
            .replace("{ImageDir}", "{rom_dir}")
            .replace("{ImageNameNoExt}", "{rom_name}")
    }

    pub fn normalize_ext(raw: &str) -> Option<String> {
        let clean = unquote_yaml(raw).trim().to_ascii_lowercase();
        if clean.is_empty() {
            return None;
        }
        if clean.starts_with('.') {
            Some(clean)
        } else {
            Some(format!(".{}", clean))
        }
    }

    /// Parses Playnite's `Platforms.yaml` into a map of `id -> display Name`.
    pub fn parse_platforms_yaml(yaml_text: &str) -> HashMap<String, String> {
        let mut map = HashMap::new();
        let mut current_id: Option<String> = None;
        let mut current_name: Option<String> = None;

        for line in yaml_text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if trimmed.starts_with("- ") {
                if let (Some(id), Some(name)) = (current_id.take(), current_name.take()) {
                    map.insert(id, name);
                }
                let rest = trimmed[2..].trim();
                if let Some(v) = rest.strip_prefix("Id:") {
                    current_id = Some(unquote_yaml(v));
                } else if let Some(v) = rest.strip_prefix("Name:") {
                    current_name = Some(unquote_yaml(v));
                }
            } else if let Some(v) = trimmed.strip_prefix("Id:") {
                current_id = Some(unquote_yaml(v));
            } else if let Some(v) = trimmed.strip_prefix("Name:") {
                current_name = Some(unquote_yaml(v));
            }
        }
        if let (Some(id), Some(name)) = (current_id, current_name) {
            map.insert(id, name);
        }
        map
    }

    /// Extracts known `id -> update_repo` mappings from bundled `resources/emulators.json`.
    pub fn extract_update_repos(emulators_json: &str) -> HashMap<String, String> {
        let mut out = HashMap::new();
        let Ok(val) = serde_json::from_str::<serde_json::Value>(emulators_json) else {
            return out;
        };
        let list = val
            .get("emulators")
            .and_then(|v| v.as_array())
            .or_else(|| val.as_array());
        if let Some(items) = list {
            for item in items {
                if let (Some(id), Some(repo)) = (
                    item.get("id").and_then(|v| v.as_str()),
                    item.get("update_repo").and_then(|v| v.as_str()),
                ) {
                    if !repo.trim().is_empty() {
                        out.insert(id.to_string(), repo.to_string());
                    }
                }
            }
        }
        out
    }

    fn strip_yaml_inline_comment(s: &str) -> &str {
        let mut in_single = false;
        let mut in_double = false;
        let mut prev_escaped = false;
        let mut prev_ws = true;
        for (idx, ch) in s.char_indices() {
            if in_double {
                if prev_escaped {
                    prev_escaped = false;
                } else if ch == '\\' {
                    prev_escaped = true;
                } else if ch == '"' {
                    in_double = false;
                }
            } else if in_single {
                if ch == '\'' {
                    in_single = false;
                }
            } else if ch == '"' {
                in_double = true;
            } else if ch == '\'' {
                in_single = true;
            } else if ch == '#' && prev_ws {
                return s[..idx].trim_end();
            }
            prev_ws = ch.is_whitespace();
        }
        s.trim_end()
    }

    fn is_yaml_mapping_item(trimmed: &str) -> bool {
        let Some(rest) = trimmed.strip_prefix("- ") else {
            return false;
        };
        let Some((key, after)) = rest.split_once(':') else {
            return false;
        };
        let key = key.trim();
        !key.is_empty()
            && !key.starts_with('"')
            && !key.starts_with('\'')
            && (after.is_empty() || after.starts_with(char::is_whitespace))
            && key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    }

    struct ProfileEntry {
        name: String,
        startup_args: Option<String>,
    }

    fn profile_rank(profile: &ProfileEntry) -> i32 {
        let name = profile.name.to_ascii_lowercase();
        let args = profile
            .startup_args
            .as_deref()
            .unwrap_or("")
            .to_ascii_lowercase();
        let mut score = 0;

        if name.contains("qt") || name.contains("avalonia") {
            score += 100;
        }
        if name.contains("default") {
            score += 30;
        }
        if name.contains("64bit") || name.contains("64-bit") || name.contains("x64") {
            score += 20;
        }
        if name.contains("32bit") || name.contains("32-bit") || name.contains("x86") {
            score -= 50;
        }
        if args.contains("--nogui") {
            score -= 100;
        }

        score
    }

    /// Parses a Playnite `Emulators/<id>/emulator.yaml` preserving profiles, executable patterns,
    /// normalized launch args (ranked to prefer modern Qt/64bit/non-`--nogui` profiles over legacy
    /// 32bit/`--nogui` ones), mapped platform names, normalized file extensions, and `update_repo`.
    pub fn parse_emulator_yaml(
        id: &str,
        yaml_text: &str,
        platform_names: &HashMap<String, String>,
        known_update_repos: &HashMap<String, String>,
    ) -> Option<serde_json::Value> {
        let mut name = String::new();
        let mut website: Option<String> = None;
        let mut in_profiles = false;
        let mut active_list: Option<&'static str> = None; // "platforms" | "extensions"
        let mut profile_indent: Option<usize> = None;

        let mut exe_patterns: Vec<String> = Vec::new();
        let mut exe_seen: HashSet<String> = HashSet::new();
        let mut platforms: Vec<String> = Vec::new();
        let mut plat_seen: HashSet<String> = HashSet::new();
        let mut extensions: Vec<String> = Vec::new();
        let mut ext_seen: HashSet<String> = HashSet::new();

        let mut profiles: Vec<ProfileEntry> = Vec::new();
        let mut current_profile: Option<ProfileEntry> = None;

        for line in yaml_text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let indent = line.chars().take_while(|c| c.is_whitespace()).count();

            if indent == 0 {
                if in_profiles && trimmed.starts_with("- ") {
                    // Keep `in_profiles` (and any active_list) active for 0-indented YAML sequence items.
                } else {
                    active_list = None;
                    if in_profiles {
                        if let Some(p) = current_profile.take() {
                            profiles.push(p);
                        }
                    }
                    if trimmed == "Profiles:" {
                        in_profiles = true;
                        profile_indent = None;
                        continue;
                    } else if trimmed.starts_with("Name:") && name.is_empty() {
                        in_profiles = false;
                        name = unquote_yaml(&trimmed["Name:".len()..]);
                        continue;
                    } else if trimmed.starts_with("Website:") && website.is_none() {
                        in_profiles = false;
                        let w = unquote_yaml(&trimmed["Website:".len()..]);
                        if !w.is_empty() {
                            website = Some(w);
                        }
                        continue;
                    } else {
                        in_profiles = false;
                        continue;
                    }
                }
            }

            if !in_profiles {
                continue;
            }

            let at_profile_level = match profile_indent {
                None => true,
                Some(pi) => indent <= pi,
            };
            let is_new_profile = trimmed.starts_with("- ")
                && at_profile_level
                && (active_list.is_none() || is_yaml_mapping_item(trimmed));

            if is_new_profile {
                active_list = None;
                if profile_indent.is_none() {
                    profile_indent = Some(indent);
                }
                if let Some(p) = current_profile.take() {
                    profiles.push(p);
                }
                current_profile = Some(ProfileEntry {
                    name: String::new(),
                    startup_args: None,
                });
            }

            if let Some(list_kind) = active_list {
                if let Some(item) = trimmed.strip_prefix("- ") {
                    let val = unquote_yaml(item);
                    if !val.is_empty() {
                        match list_kind {
                            "platforms" => {
                                let mapped = platform_names
                                    .get(&val)
                                    .cloned()
                                    .unwrap_or(val);
                                if plat_seen.insert(mapped.clone()) {
                                    platforms.push(mapped);
                                }
                            }
                            "extensions" => {
                                if let Some(ext) = normalize_ext(&val) {
                                    if ext_seen.insert(ext.clone()) {
                                        extensions.push(ext);
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    continue;
                } else {
                    active_list = None;
                }
            }

            let key_val = trimmed.strip_prefix("- ").unwrap_or(trimmed);
            if let Some(v) = key_val.strip_prefix("Name:") {
                if let Some(ref mut p) = current_profile {
                    p.name = unquote_yaml(v);
                }
            } else if let Some(v) = key_val.strip_prefix("StartupExecutable:") {
                let pat = unquote_yaml(v);
                if !pat.is_empty() && exe_seen.insert(pat.clone()) {
                    exe_patterns.push(pat);
                }
            } else if let Some(v) = key_val.strip_prefix("StartupArguments:") {
                let args = normalize_playnite_args(&unquote_yaml(v));
                if !args.is_empty() {
                    if let Some(ref mut p) = current_profile {
                        p.startup_args = Some(args);
                    }
                }
            } else if key_val.starts_with("Platforms:") {
                let rest = strip_yaml_inline_comment(key_val["Platforms:".len()..].trim());
                if rest.is_empty() {
                    active_list = Some("platforms");
                } else if rest.starts_with('[') && rest.ends_with(']') {
                    for part in rest[1..rest.len() - 1].split(',') {
                        let pid = unquote_yaml(part);
                        if !pid.is_empty() {
                            let mapped = platform_names.get(&pid).cloned().unwrap_or(pid);
                            if plat_seen.insert(mapped.clone()) {
                                platforms.push(mapped);
                            }
                        }
                    }
                }
            } else if key_val.starts_with("ImageExtensions:") {
                let rest = strip_yaml_inline_comment(key_val["ImageExtensions:".len()..].trim());
                if rest.is_empty() {
                    active_list = Some("extensions");
                } else if rest.starts_with('[') && rest.ends_with(']') {
                    for part in rest[1..rest.len() - 1].split(',') {
                        if let Some(ext) = normalize_ext(part) {
                            if ext_seen.insert(ext.clone()) {
                                extensions.push(ext);
                            }
                        }
                    }
                }
            }
        }

        if let Some(p) = current_profile.take() {
            profiles.push(p);
        }

        if name.is_empty() {
            return None;
        }

        let default_args = profiles
            .iter()
            .filter(|p| p.startup_args.is_some())
            .enumerate()
            .max_by(|(idx_a, a), (idx_b, b)| {
                profile_rank(a)
                    .cmp(&profile_rank(b))
                    .then_with(|| idx_b.cmp(idx_a))
            })
            .and_then(|(_, p)| p.startup_args.clone())
            .unwrap_or_else(|| "\"{rom_path}\"".to_string());

        let update_repo = known_update_repos.get(id).cloned();

        Some(serde_json::json!({
            "id": id,
            "name": name,
            "website": website,
            "exe_patterns": exe_patterns,
            "product_name_hints": [name],
            "default_args": default_args,
            "platforms": platforms,
            "file_extensions": extensions,
            "update_repo": update_repo,
        }))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn parses_playnite_platforms_and_emulator_profiles_and_preserves_update_repo() {
            let platforms_yaml = r#"
- Id: nintendo_gamecube
  Name: Nintendo GameCube
- Id: nintendo_wii
  Name: Nintendo Wii
"#;
            let plat_map = parse_platforms_yaml(platforms_yaml);
            assert_eq!(
                plat_map.get("nintendo_gamecube").map(String::as_str),
                Some("Nintendo GameCube")
            );
            assert_eq!(
                plat_map.get("nintendo_wii").map(String::as_str),
                Some("Nintendo Wii")
            );

            let emulator_yaml = r#"
Id: dolphin
Name: Dolphin
Website: 'https://dolphin-emu.org/'
Profiles:
  - Name: Default
    StartupArguments: '--exec="{ImagePath}" --batch --dir="{ImageDir}" --name="{ImageNameNoExt}"'
    Platforms: [nintendo_gamecube, nintendo_wii]
    ImageExtensions:
      - iso
      - .RVZ
      - wbfs
    StartupExecutable: '^Dolphin\.exe$'
"#;
            let mut repos = HashMap::new();
            repos.insert("dolphin".to_string(), "dolphin-emu/dolphin".to_string());

            let parsed = parse_emulator_yaml("dolphin", emulator_yaml, &plat_map, &repos)
                .expect("should parse dolphin yaml");

            assert_eq!(parsed["id"], "dolphin");
            assert_eq!(parsed["name"], "Dolphin");
            assert_eq!(parsed["website"], "https://dolphin-emu.org/");
            assert_eq!(parsed["update_repo"], "dolphin-emu/dolphin");
            assert_eq!(
                parsed["default_args"],
                "--exec=\"{rom_path}\" --batch --dir=\"{rom_dir}\" --name=\"{rom_name}\""
            );
            assert_eq!(parsed["exe_patterns"][0], r"^Dolphin\.exe$");
            assert_eq!(parsed["platforms"][0], "Nintendo GameCube");
            assert_eq!(parsed["platforms"][1], "Nintendo Wii");
            assert_eq!(parsed["file_extensions"][0], ".iso");
            assert_eq!(parsed["file_extensions"][1], ".rvz");
            assert_eq!(parsed["file_extensions"][2], ".wbfs");
        }

        #[test]
        fn prefers_modern_pcsx2_qt_profile_over_legacy_32bit_nogui_and_merges_patterns() {
            let platforms_yaml = r#"
- Id: sony_playstation2
  Name: Sony PlayStation 2
"#;
            let plat_map = parse_platforms_yaml(platforms_yaml);

            let emulator_yaml = r#"
Id: pcsx2
Name: PCSX2
Website: 'https://pcsx2.net/'
Profiles:
  - Name: Default 32bit
    StartupArguments: '"{ImagePath}" --nogui --fullboot --fullscreen'
    Platforms: [sony_playstation2]
    ImageExtensions: [iso, bin, mdf]
    StartupExecutable: ^pcsx2\.exe$
  - Name: Default 64bit
    StartupArguments: '"{ImagePath}" --nogui --fullboot --fullscreen'
    Platforms: [sony_playstation2]
    ImageExtensions: [iso, chd]
    StartupExecutable: ^pcsx2x64\.exe$
  - Name: Default QT
    StartupArguments: '-batch -fullscreen -- "{ImagePath}"'
    Platforms: [sony_playstation2]
    ImageExtensions:
      - iso
      - cso
      - m3u
    StartupExecutable: ^pcsx2-qt\.exe$
  - Name: 64bit AVX2
    StartupArguments: '"{ImagePath}" --nogui --fullboot --fullscreen'
    Platforms: [sony_playstation2]
    ImageExtensions: [iso]
    StartupExecutable: ^pcsx2x64-avx2\.exe$
  - Name: 64bit AVX2 QT
    StartupArguments: '-fullscreen -slowboot -- "{ImagePath}"'
    Platforms: [sony_playstation2]
    ImageExtensions: [iso]
    StartupExecutable: ^pcsx2-qtx64-avx2\.exe$
"#;
            let mut repos = HashMap::new();
            repos.insert("pcsx2".to_string(), "PCSX2/pcsx2".to_string());

            let parsed = parse_emulator_yaml("pcsx2", emulator_yaml, &plat_map, &repos)
                .expect("should parse pcsx2 yaml");

            assert_eq!(parsed["default_args"], "-batch -fullscreen -- \"{rom_path}\"");
            let exe_patterns = parsed["exe_patterns"].as_array().unwrap();
            assert_eq!(exe_patterns.len(), 5);
            assert!(exe_patterns.iter().any(|v| v == r"^pcsx2\.exe$"));
            assert!(exe_patterns.iter().any(|v| v == r"^pcsx2-qt\.exe$"));
            assert!(exe_patterns.iter().any(|v| v == r"^pcsx2-qtx64-avx2\.exe$"));

            let exts = parsed["file_extensions"].as_array().unwrap();
            assert!(exts.iter().any(|v| v == ".iso"));
            assert!(exts.iter().any(|v| v == ".bin"));
            assert!(exts.iter().any(|v| v == ".mdf"));
            assert!(exts.iter().any(|v| v == ".chd"));
            assert!(exts.iter().any(|v| v == ".cso"));
            assert!(exts.iter().any(|v| v == ".m3u"));
        }

        #[test]
        fn prefers_64bit_over_32bit_when_no_qt_profile_present() {
            let plat_map = HashMap::new();
            let repos = HashMap::new();
            let emulator_yaml = r#"
Id: example
Name: Example
Profiles:
  - Name: Default 32bit
    StartupArguments: '"{ImagePath}" --windowed'
    StartupExecutable: ^ex32\.exe$
  - Name: Default 64bit
    StartupArguments: '"{ImagePath}" --fullscreen'
    StartupExecutable: ^ex64\.exe$
"#;
            let parsed = parse_emulator_yaml("example", emulator_yaml, &plat_map, &repos)
                .expect("should parse example yaml");
            assert_eq!(parsed["default_args"], "\"{rom_path}\" --fullscreen");
        }

        #[test]
        fn handles_same_indent_platforms_and_extensions_lists_without_spawning_profiles() {
            let mut plat_map = HashMap::new();
            plat_map.insert("sony_psp".to_string(), "Sony PSP".to_string());
            plat_map.insert("sony_psx".to_string(), "Sony PlayStation".to_string());
            let repos = HashMap::new();
            let emulator_yaml = r#"
Id: sameindent
Name: SameIndent
Profiles:
  - Name: Default Qt
    StartupArguments: '"{ImagePath}" --qt'
    Platforms:
  - sony_psp
  - sony_psx
    ImageExtensions:
  - iso
  - chd
    StartupExecutable: '^same\.exe$'
"#;
            let parsed = parse_emulator_yaml("sameindent", emulator_yaml, &plat_map, &repos)
                .expect("should parse same-indent yaml");
            assert_eq!(parsed["default_args"], "\"{rom_path}\" --qt");
            assert_eq!(parsed["platforms"][0], "Sony PSP");
            assert_eq!(parsed["platforms"][1], "Sony PlayStation");
            assert_eq!(parsed["file_extensions"][0], ".iso");
            assert_eq!(parsed["file_extensions"][1], ".chd");
            assert_eq!(parsed["exe_patterns"][0], r"^same\.exe$");
        }

        #[test]
        fn handles_zero_indented_profiles_sequence_items() {
            let mut plat_map = HashMap::new();
            plat_map.insert("nintendo_snes".to_string(), "Super Nintendo".to_string());
            let repos = HashMap::new();
            let emulator_yaml = r#"
Id: zeroindent
Name: ZeroIndent
Profiles:
- Name: Default
  StartupArguments: '"{ImagePath}" --snes'
  Platforms:
  - nintendo_snes
  ImageExtensions:
  - sfc
  - smc
  StartupExecutable: '^zero\.exe$'
"#;
            let parsed = parse_emulator_yaml("zeroindent", emulator_yaml, &plat_map, &repos)
                .expect("should parse zero-indented profile yaml");
            assert_eq!(parsed["default_args"], "\"{rom_path}\" --snes");
            assert_eq!(parsed["platforms"][0], "Super Nintendo");
            assert_eq!(parsed["file_extensions"][0], ".sfc");
            assert_eq!(parsed["file_extensions"][1], ".smc");
            assert_eq!(parsed["exe_patterns"][0], r"^zero\.exe$");
        }

        #[test]
        fn unquotes_double_and_single_yaml_strings_separately() {
            assert_eq!(unquote_yaml(r#""a\\b\"c\n""#), "a\\b\"c\n");
            assert_eq!(unquote_yaml(r#""don''t touch""#), "don''t touch");
            assert_eq!(unquote_yaml("'it''s \\\\ literal \\\"'"), r#"it's \\ literal \""#);
            assert_eq!(unquote_yaml("plain"), "plain");
        }

        #[test]
        fn starts_new_profile_after_block_list_when_next_line_is_mapping_item() {
            let mut plat_map = HashMap::new();
            plat_map.insert("sony_ps2".to_string(), "Sony PlayStation 2".to_string());
            let repos = HashMap::new();
            let emulator_yaml = r#"
Id: blocklist
Name: BlockList
Profiles:
  - Name: Legacy 32bit
    StartupArguments: '"{ImagePath}" --nogui'
    Platforms:
      - sony_ps2
  - Name: Modern Qt
    StartupArguments: '-batch -- "{ImagePath}"'
    ImageExtensions:
      - iso
      - chd
  - Name: Extra Qt
    StartupArguments: '-fullscreen -- "{ImagePath}"'
"#;
            let parsed = parse_emulator_yaml("blocklist", emulator_yaml, &plat_map, &repos)
                .expect("should parse block list followed by new profile");
            assert_eq!(parsed["default_args"], "-batch -- \"{rom_path}\"");
            let platforms = parsed["platforms"].as_array().unwrap();
            assert_eq!(platforms.len(), 1);
            assert_eq!(platforms[0], "Sony PlayStation 2");
            let exts = parsed["file_extensions"].as_array().unwrap();
            assert_eq!(exts.len(), 2);
            assert!(exts.iter().any(|v| v == ".iso"));
            assert!(exts.iter().any(|v| v == ".chd"));
        }

        #[test]
        fn strips_unquoted_inline_comments_on_flow_lists() {
            let mut plat_map = HashMap::new();
            plat_map.insert("sony_ps2".to_string(), "Sony PlayStation 2".to_string());
            let repos = HashMap::new();
            let emulator_yaml = r#"
Id: flowcomments
Name: FlowComments
Profiles:
  - Name: Default
    StartupArguments: '"{ImagePath}"'
    Platforms: [sony_ps2] # PlayStation 2 only
    ImageExtensions: [iso, chd] # compressed formats
"#;
            let parsed = parse_emulator_yaml("flowcomments", emulator_yaml, &plat_map, &repos)
                .expect("should parse flow lists with inline comments");
            assert_eq!(parsed["platforms"][0], "Sony PlayStation 2");
            assert_eq!(parsed["file_extensions"][0], ".iso");
            assert_eq!(parsed["file_extensions"][1], ".chd");
            assert_eq!(
                strip_yaml_inline_comment(r#"["a # b", c] # trailing"#),
                r#"["a # b", c]"#
            );
            assert_eq!(
                strip_yaml_inline_comment("'it''s # ok' # trailing"),
                "'it''s # ok'"
            );
        }
    }
}

fn single_instance_ipc_path() -> std::path::PathBuf {
    db::app_data_dir().join("single-instance.ipc")
}

fn send_single_instance_ipc(cmd: &str) -> bool {
    use std::io::Write;
    use std::net::{SocketAddr, TcpStream};
    use std::time::Duration;

    let Ok(raw) = std::fs::read_to_string(single_instance_ipc_path()) else {
        return false;
    };
    let Some((port_str, token)) = raw.trim().split_once(':') else {
        return false;
    };
    let Ok(port) = port_str.parse::<u16>() else {
        return false;
    };
    if token.is_empty() {
        return false;
    }

    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(500)) else {
        return false;
    };
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
    let payload = format!("{token}\t{cmd}\n");
    stream.write_all(payload.as_bytes()).is_ok() && stream.flush().is_ok()
}

/// Forwards a `--launch-game <id>` request to a running Arcus instance over localhost IPC.
/// Returns `true` if the running instance accepted the message.
pub fn try_forward_launch_game(game_id: &str) -> bool {
    send_single_instance_ipc(&format!("launch:{game_id}"))
}

/// Requests the running Arcus instance to restore and focus its main window over localhost IPC.
pub fn try_forward_focus_window() -> bool {
    send_single_instance_ipc("focus")
}

#[cfg(feature = "gui")]
static CACHED_CLOSE_TO_TRAY: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

#[cfg(feature = "gui")]
static SHUTDOWN_IN_PROGRESS: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

#[cfg(feature = "gui")]
pub fn set_cached_close_to_tray(enabled: bool) {
    CACHED_CLOSE_TO_TRAY.store(enabled, std::sync::atomic::Ordering::SeqCst);
}

#[cfg(feature = "gui")]
fn restore_main_window(app: &tauri::AppHandle) {
    use tauri::Manager;
    if let Some(win) = app.get_webview_window("main") {
        let was_maximized = win.is_maximized().unwrap_or(false);
        let _ = win.unminimize();
        let _ = win.show();
        if was_maximized {
            let _ = win.maximize();
        }
        let _ = win.set_focus();
    }
}

#[cfg(feature = "gui")]
fn start_single_instance_ipc_listener(app: tauri::AppHandle) {
    use std::io::{BufRead, BufReader, Read};
    use std::net::TcpListener;

    let Ok(listener) = TcpListener::bind("127.0.0.1:0") else {
        return;
    };
    let Ok(addr) = listener.local_addr() else {
        return;
    };
    let token = uuid::Uuid::new_v4().to_string();
    let ipc_path = single_instance_ipc_path();
    if let Some(parent) = ipc_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp_path = ipc_path.with_extension(format!("ipc.tmp.{}", std::process::id()));
    let content = format!("{}:{token}", addr.port());
    if std::fs::write(&tmp_path, content).is_err() {
        let _ = std::fs::remove_file(&tmp_path);
        return;
    }
    if std::fs::rename(&tmp_path, &ipc_path).is_err() {
        let _ = std::fs::remove_file(&tmp_path);
        return;
    }

    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else {
                continue;
            };
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(500)));
            let mut line = String::new();
            let reader = BufReader::new(stream);
            if reader.take(4096).read_line(&mut line).is_err() {
                continue;
            }
            let Some((msg_token, cmd)) = line.trim_end_matches(&['\r', '\n'][..]).split_once('\t')
            else {
                continue;
            };
            if msg_token != token {
                continue;
            }
            if cmd == "focus" {
                restore_main_window(&app);
            } else if let Some(game_id) = cmd.strip_prefix("launch:") {
                let game_id = game_id.trim();
                if !game_id.is_empty() {
                    let app_handle = app.clone();
                    let gid = game_id.to_string();
                    tauri::async_runtime::spawn(async move {
                        let _ = tokio::task::spawn_blocking(move || {
                            commands::launch_game_from_ipc(&app_handle, &gid);
                        })
                        .await;
                    });
                }
            }
        }
    });
}

#[cfg(feature = "gui")]
fn build_tray_menu(
    app: &tauri::AppHandle,
) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};

    let menu = Menu::new(app)?;
    let open_item = MenuItem::with_id(app, "open", "Open Arcus", true, None::<&str>)?;
    menu.append(&open_item)?;

    if let Ok(conn) = db::open_db(&db::default_db_path()) {
        if let Ok(recent) = db::list_recently_played_games(&conn, 5) {
            if !recent.is_empty() {
                let sep = PredefinedMenuItem::separator(app)?;
                menu.append(&sep)?;
                for game in recent {
                    let id = format!("recent:{}", game.id);
                    #[cfg(target_os = "windows")]
                    let label = game.title.replace('&', "&&");
                    #[cfg(not(target_os = "windows"))]
                    let label = game.title;
                    let item = MenuItem::with_id(app, id, &label, true, None::<&str>)?;
                    menu.append(&item)?;
                }
            }
        }
    }

    let sep_bottom = PredefinedMenuItem::separator(app)?;
    menu.append(&sep_bottom)?;
    let quit_item = MenuItem::with_id(app, "quit", "Quit Arcus", true, None::<&str>)?;
    menu.append(&quit_item)?;
    Ok(menu)
}

#[cfg(feature = "gui")]
pub fn rebuild_tray_menu(app: &tauri::AppHandle) {
    if let Some(tray) = app.tray_by_id("arcus-tray") {
        if let Ok(menu) = build_tray_menu(app) {
            let _ = tray.set_menu(Some(menu));
        }
    }
}

#[cfg(feature = "gui")]
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
    use tauri::Manager;

    jump_list::set_app_user_model_id();

    // Ensure local SQLite schema is initialized, clear stale sync states, and refresh Jump List
    let startup_settings = match db::open_db(&db::default_db_path()) {
        Ok(conn) => {
            if let Err(e) = db::reset_stale_sync_states(&conn) {
                eprintln!("[arcus] Failed to reset stale sync states on startup: {e}");
            }
            if let Err(e) = jump_list::update_jump_list(&conn) {
                eprintln!("[arcus] Failed to update Jump List on startup: {e}");
            }
            db::get_app_settings(&conn).unwrap_or_else(|e| {
                eprintln!("[arcus] Failed to load startup app settings: {e}");
                models::AppSettings::default()
            })
        }
        Err(e) => {
            eprintln!("[arcus] Failed to open SQLite database on startup: {e}");
            models::AppSettings::default()
        }
    };

    let start_minimized = std::env::args().any(|a| a == "--minimized");

    if startup_settings.auto_daily_backup {
        std::thread::spawn(|| {
            // Requires `commands::JobGuard` and `JobGuard::try_acquire` to be `pub(crate)` (Wave 2).
            let Ok(_job) = commands::JobGuard::try_acquire() else {
                return;
            };
            let _ = db::run_daily_auto_backup(
                &db::default_db_path(),
                &commands::auto_backups_dir(),
                5,
                false,
            );
        });
    }

    let close_to_tray_on_startup = startup_settings.close_to_tray;
    set_cached_close_to_tray(close_to_tray_on_startup);

    tauri::Builder::default()
        .setup(move |app| {
            let app_icon = tauri::image::Image::from_bytes(include_bytes!("../icons/icon.png"))
                .ok()
                .or_else(|| app.default_window_icon().cloned());

            if let Some(main_win) = app.get_webview_window("main") {
                if let Some(ref icon) = app_icon {
                    let _ = main_win.set_icon(icon.clone());
                }
                if start_minimized {
                    if !close_to_tray_on_startup {
                        let _ = main_win.show();
                        let _ = main_win.minimize();
                    }
                } else {
                    let _ = main_win.show();
                    let _ = main_win.maximize();
                    let _ = main_win.set_focus();
                }
            }

            start_single_instance_ipc_listener(app.handle().clone());

            match build_tray_menu(app.handle()) {
                Ok(menu) => {
                    let mut tray_builder = TrayIconBuilder::with_id("arcus-tray")
                        .tooltip("Arcus")
                        .menu(&menu)
                        .show_menu_on_left_click(false)
                        .on_menu_event(|app, event| {
                            let id = event.id().as_ref();
                            if id == "open" {
                                restore_main_window(app);
                            } else if id == "quit" {
                                if !SHUTDOWN_IN_PROGRESS
                                    .swap(true, std::sync::atomic::Ordering::SeqCst)
                                {
                                    let app_handle = app.clone();
                                    std::thread::spawn(move || {
                                        commands::emit_flush_and_wait(&app_handle);
                                        commands::request_shutdown_cleanup(&app_handle);
                                        app_handle.exit(0);
                                    });
                                }
                            } else if let Some(game_id) = id.strip_prefix("recent:") {
                                let app_handle = app.clone();
                                let gid = game_id.to_string();
                                tauri::async_runtime::spawn(async move {
                                    let _ = tokio::task::spawn_blocking(move || {
                                        commands::launch_game_from_ipc(&app_handle, &gid);
                                    })
                                    .await;
                                });
                            }
                        })
                        .on_tray_icon_event(|tray, event| {
                            if let TrayIconEvent::Click {
                                button: MouseButton::Left,
                                button_state: MouseButtonState::Up,
                                ..
                            } = event
                            {
                                restore_main_window(tray.app_handle());
                            }
                        });

                    if let Some(icon) = app_icon {
                        tray_builder = tray_builder.icon(icon);
                    }
                    if let Err(e) = tray_builder.build(app) {
                        eprintln!("[arcus] Failed to initialize system tray icon: {e}");
                    }
                }
                Err(e) => {
                    eprintln!("[arcus] Failed to build tray menu; continuing without tray: {e}");
                }
            }

            let repair_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                commands::run_pending_gog_poster_repair(repair_handle).await;
            });

            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "main" {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    let close_to_tray =
                        CACHED_CLOSE_TO_TRAY.load(std::sync::atomic::Ordering::SeqCst);
                    if close_to_tray {
                        api.prevent_close();
                        let _ = window.hide();
                    } else {
                        api.prevent_close();
                        if !SHUTDOWN_IN_PROGRESS.swap(true, std::sync::atomic::Ordering::SeqCst) {
                            let app_handle = window.app_handle().clone();
                            tauri::async_runtime::spawn(async move {
                                let _ = tokio::task::spawn_blocking(move || {
                                    commands::emit_flush_and_wait(&app_handle);
                                    commands::request_shutdown_cleanup(&app_handle);
                                    app_handle.exit(0);
                                })
                                .await;
                            });
                        }
                    }
                }
            }
        })
        // FE-11: Reserved/internal commands kept registered with zero current TS callers:
        //   Diagnostics/lifecycle: `health_check`, `get_sync_status`
        //   Library/category API:  `search_games`, `get_game`, `set_default_game_source`,
        //                          `remove_game_from_category`
        //   Media/artwork API:     `generate_category_collage`, `fetch_artwork_candidates`
        //   Credentials API:       `delete_credential`, `has_credential`
        .invoke_handler(tauri::generate_handler![
            commands::health_check,
            commands::ack_shutdown_flush,
            commands::pick_file,
            commands::pick_files,
            commands::pick_folder,
            commands::load_library,
            commands::search_games,
            commands::get_game,
            commands::create_manual_game,
            commands::update_game,
            commands::bulk_update_games,
            commands::remove_game,
            commands::remove_games_batch,
            commands::move_game_to_series,
            commands::move_games_to_series_batch,
            commands::reorder_games_in_series,
            commands::reorder_sub_series,
            commands::set_games_hidden,
            commands::set_games_completion_status,
            commands::set_default_game_source,
            commands::unlink_game_source,
            commands::update_game_source,
            commands::patch_game_source,
            commands::merge_games,
            commands::split_game_source,
            commands::launch_game,
            commands::install_game,
            commands::uninstall_game,
            commands::reconcile_store_installs,
            commands::open_install_folder,
            commands::open_pcgamingwiki,
            commands::parse_shortcuts,
            commands::scan_custom_games_folder,
            commands::check_missing_files,
            commands::create_series,
            commands::update_series,
            commands::set_series_poster,
            commands::unmerge_sub_series,
            commands::delete_series,
            commands::delete_unused_series,
            commands::list_categories,
            commands::create_category,
            commands::update_category,
            commands::delete_category,
            commands::add_games_to_category,
            commands::remove_game_from_category,
            commands::set_game_categories,
            commands::open_store_login,
            commands::disconnect_store,
            commands::save_store_connection,
            commands::list_emulators,
            commands::save_emulator,
            commands::delete_emulator,
            commands::list_emulator_presets,
            commands::refresh_emulator_definitions,
            commands::detect_emulators,
            commands::scan_emulator_roms,
            commands::check_emulator_update,
            commands::list_retroarch_cores,
            commands::get_sync_status,
            commands::sync_store,
            commands::sync_all_stores,
            commands::cancel_sync,
            commands::bulk_update_metadata,
            commands::bulk_update_selected_metadata,
            commands::import_artwork_local,
            commands::import_artwork_url,
            commands::generate_series_collage,
            commands::generate_category_collage,
            commands::fetch_artwork_candidates,
            commands::fetch_artwork_by_source,
            commands::load_banner_manifest,
            commands::check_banner_updates,
            commands::upload_custom_banner,
            commands::refetch_game_metadata,
            commands::search_metadata_by_source,
            commands::fetch_steamgriddb_game_artwork,
            commands::enrich_metadata_search_result,
            commands::apply_metadata_search_result,
            commands::save_credential,
            commands::delete_credential,
            commands::has_credential,
            commands::test_igdb_connection,
            commands::test_steamgriddb_connection,
            commands::list_blacklisted_items,
            commands::blacklist_game,
            commands::blacklist_games_batch,
            commands::remove_blacklisted_item,
            commands::clear_blacklist,
            commands::get_app_settings,
            commands::save_app_settings,
            commands::patch_app_settings,
            commands::recompute_generations,
            commands::check_app_update,
            commands::install_app_update,
            commands::backup_library,
            commands::restore_library,
            commands::list_auto_backups,
            commands::run_auto_backup_now,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Arcus");
}
