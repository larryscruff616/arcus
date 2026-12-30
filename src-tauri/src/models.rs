use serde::{Deserialize, Deserializer, Serialize};
use std::collections::HashMap;

/// Normalizes controller support to the two canonical v0.2.0 values:
/// `"controller"` (full/partial/any controller support) or `"km_only"` (Keyboard & Mouse default).
pub fn normalize_controller_support(raw: Option<&str>) -> String {
    let Some(s) = raw.map(|v| v.trim().to_ascii_lowercase()) else {
        return "km_only".to_string();
    };
    if s.is_empty()
        || s == "km_only"
        || s == "none"
        || s == "no"
        || s.contains("no controller")
        || s.contains("no gamepad")
        || s.contains("unsupported")
    {
        return "km_only".to_string();
    }
    if matches!(s.as_str(), "controller" | "gamepad" | "full" | "partial")
        || s.contains("controller")
        || s.contains("gamepad")
    {
        return "controller".to_string();
    }
    "km_only".to_string()
}

/// Helper so `Option<Option<T>>` distinguishes:
/// - omitted field -> `None`
/// - explicit JSON `null` -> `Some(None)`
/// - explicit value `v` -> `Some(Some(v))`
fn deserialize_double_option<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

// ---------------------------------------------------------------------------
// Core domain structs (mirror src/types/arcus.ts 1:1 with snake_case fields)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Series {
    pub id: String,
    pub parent_series_id: Option<String>,
    pub name: String,
    pub sort_title: String,
    pub overview: Option<String>,
    pub display_mode: String, // "cards" | "sections"
    pub sort_mode: String,    // "release_date" | "chronological" | "custom"
    pub sort_position: i32,
    pub poster_path: Option<String>,
    pub hero_path: Option<String>,
    pub logo_path: Option<String>,
    pub external_franchise_id: Option<String>,
    pub is_manual_override: bool,
    pub collapse_in_library: bool,
    #[serde(default)]
    pub custom_sub_order: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Game {
    pub id: String,
    pub series_id: Option<String>,
    pub series_position: i32,
    pub title: String,
    pub sort_title: String,
    pub description: Option<String>,
    pub release_date: Option<String>,
    pub developer: Option<String>,
    pub publisher: Option<String>,
    pub controller_support: String, // "controller" | "km_only"
    pub completion_status: String,  // "unplayed" | "playing" | "completed"
    pub is_favorite: bool,
    pub is_hidden: bool,
    pub poster_path: Option<String>,
    pub hero_path: Option<String>,
    pub logo_path: Option<String>,
    #[serde(default)]
    pub icon_path: Option<String>,
    pub metadata_json: Option<String>,
    pub added_at: String,
    #[serde(default)]
    pub is_series_manual_override: bool,
    #[serde(default)]
    pub last_played_at: Option<String>,
    #[serde(default)]
    pub generation_id: Option<String>,
    #[serde(default)]
    pub is_generation_manual_override: bool,
    #[serde(default)]
    pub franchise: Option<String>,
    #[serde(default)]
    pub is_franchise_locked: bool,
    #[serde(default)]
    pub extra_generation_ids: Vec<String>,
    #[serde(default)]
    pub edition_tag: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sources: Option<Vec<GameSource>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameSource {
    pub id: String,
    pub game_id: String,
    pub launcher_type: String, // "steam" | "epic" | "gog" | "ea" | "xbox" | "ubisoft" | "emulator" | "custom"
    pub external_app_id: Option<String>,
    pub edition_label: Option<String>,
    pub platform_label: String,
    pub emulator_id: Option<String>,
    #[serde(default)]
    pub emulator_profile_id: Option<String>,
    pub rom_path: Option<String>,
    pub install_dir: Option<String>,
    pub executable_path: Option<String>,
    pub launch_uri: Option<String>,
    pub install_uri: Option<String>,
    pub launch_args: Option<String>,
    pub is_installed: bool,
    pub is_default: bool,
    pub install_size_bytes: Option<i64>,
    #[serde(default)]
    pub skip_launcher_override: Option<bool>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct GameSourcePatch {
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub edition_label: Option<Option<String>>,
    #[serde(default)]
    pub platform_label: Option<String>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub emulator_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub emulator_profile_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub skip_launcher_override: Option<Option<bool>>,
    #[serde(default)]
    pub is_default: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub launch_args: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub executable_path: Option<Option<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Emulator {
    pub id: String,
    pub name: String,
    pub executable_path: String,
    pub working_dir: Option<String>,
    pub launch_args_template: String,
    pub file_extensions_json: String,
    pub preset_id: Option<String>,
    pub auto_update_enabled: bool,
    pub installed_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub platforms: Option<Vec<EmulatorPlatform>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmulatorPlatform {
    pub id: String,
    pub emulator_id: String,
    pub platform_name: String,
    pub rom_folders_json: String,
    pub scan_subfolders: bool,
    pub group_multi_disc: bool,
    pub exclude_patterns_json: String,
    #[serde(default)]
    pub profile_name: Option<String>,
    #[serde(default)]
    pub launch_args_template: Option<String>,
    #[serde(default)]
    pub file_extensions_json: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Category {
    pub id: String,
    pub name: String,
    pub is_smart_filter: bool,
    pub filter_rules_json: Option<String>,
    pub pin_to_home: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub poster_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CategoryItem {
    pub category_id: String,
    pub game_id: String,
    pub position: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlacklistedItem {
    pub id: String,
    pub source_type: String, // "steam" | "epic" | "gog" | "ea" | "xbox" | "ubisoft" | "rom"
    pub identifier: String,
    pub title: String,
    pub added_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlacklistGameEntry {
    pub game_id: String,
    pub source_type: String,
    pub identifier: String,
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoreConnectionSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub connected: bool,
    #[serde(default)]
    pub last_synced_at: Option<String>,
    #[serde(default)]
    pub last_game_count: i32,
}

impl Default for StoreConnectionSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            connected: false,
            last_synced_at: None,
            last_game_count: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetadataSourceConfig {
    #[serde(default)]
    pub id: String, // "steam" | "igdb" | "launchbox" | "gog" | "steamgriddb"
    #[serde(default = "default_true")]
    pub enabled: bool,
}

pub fn default_metadata_sources() -> Vec<MetadataSourceConfig> {
    vec![
        MetadataSourceConfig {
            id: "igdb".to_string(),
            enabled: true,
        },
        MetadataSourceConfig {
            id: "gog".to_string(),
            enabled: true,
        },
        MetadataSourceConfig {
            id: "steam".to_string(),
            enabled: true,
        },
        MetadataSourceConfig {
            id: "launchbox".to_string(),
            enabled: true,
        },
        MetadataSourceConfig {
            id: "steamgriddb".to_string(),
            enabled: true,
        },
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GenerationRule {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub start_date: String, // YYYY-MM-DD
    #[serde(default)]
    pub platforms: Vec<String>,
    #[serde(default)]
    pub is_custom: bool,
}

pub fn default_generations() -> Vec<GenerationRule> {
    vec![
        GenerationRule {
            id: "gen-1".to_string(),
            name: "Generation 1".to_string(),
            start_date: "1972-09-01".to_string(),
            platforms: vec![
                "Magnavox Odyssey".to_string(),
                "Odyssey".to_string(),
                "Atari Home Pong".to_string(),
                "Pong".to_string(),
            ],
            is_custom: false,
        },
        GenerationRule {
            id: "gen-2".to_string(),
            name: "Generation 2".to_string(),
            start_date: "1976-11-01".to_string(),
            platforms: vec![
                "Atari 2600".to_string(),
                "Atari 5200".to_string(),
                "Fairchild Channel F".to_string(),
                "Intellivision".to_string(),
                "ColecoVision".to_string(),
                "Magnavox Odyssey 2".to_string(),
                "Odyssey 2".to_string(),
                "Vectrex".to_string(),
            ],
            is_custom: false,
        },
        GenerationRule {
            id: "gen-3".to_string(),
            name: "Generation 3".to_string(),
            start_date: "1985-10-18".to_string(),
            platforms: vec![
                "Nintendo Entertainment System".to_string(),
                "NES".to_string(),
                "Famicom".to_string(),
                "Sega Master System".to_string(),
                "Master System".to_string(),
                "Sega Mark III".to_string(),
                "Atari 7800".to_string(),
            ],
            is_custom: false,
        },
        GenerationRule {
            id: "gen-4".to_string(),
            name: "Generation 4".to_string(),
            start_date: "1989-08-14".to_string(),
            platforms: vec![
                "Sega Genesis".to_string(),
                "Genesis".to_string(),
                "Mega Drive".to_string(),
                "Sega Mega Drive".to_string(),
                "Super Nintendo Entertainment System".to_string(),
                "Super Nintendo".to_string(),
                "Super NES".to_string(),
                "SNES".to_string(),
                "Super Famicom".to_string(),
                "Sega CD".to_string(),
                "Mega CD".to_string(),
                "Sega 32X".to_string(),
                "PC Engine".to_string(),
                "TurboGrafx-16".to_string(),
                "Neo Geo".to_string(),
                "Neo Geo CD".to_string(),
                "SNK Neo Geo CD".to_string(),
                "Game Boy".to_string(),
                "Nintendo Game Boy".to_string(),
                "Game Gear".to_string(),
                "Sega Game Gear".to_string(),
                "Atari Lynx".to_string(),
            ],
            is_custom: false,
        },
        GenerationRule {
            id: "gen-5".to_string(),
            name: "Generation 5".to_string(),
            start_date: "1995-05-11".to_string(),
            platforms: vec![
                "Sega Saturn".to_string(),
                "Saturn".to_string(),
                "PlayStation".to_string(),
                "PlayStation 1".to_string(),
                "PS1".to_string(),
                "PSX".to_string(),
                "Nintendo 64".to_string(),
                "N64".to_string(),
                "3DO".to_string(),
                "Atari Jaguar".to_string(),
                "Game Boy Color".to_string(),
                "Nintendo Game Boy Color".to_string(),
                "GBC".to_string(),
                "Virtual Boy".to_string(),
                "Neo Geo Pocket".to_string(),
                "Neo Geo Pocket Color".to_string(),
            ],
            is_custom: false,
        },
        GenerationRule {
            id: "gen-6".to_string(),
            name: "Generation 6".to_string(),
            start_date: "2000-10-26".to_string(),
            platforms: vec![
                "PlayStation 2".to_string(),
                "PS2".to_string(),
                "Nintendo GameCube".to_string(),
                "GameCube".to_string(),
                "NGC".to_string(),
                "Xbox".to_string(),
                "Dreamcast".to_string(),
                "Sega Dreamcast".to_string(),
                "Game Boy Advance".to_string(),
                "Nintendo Game Boy Advance".to_string(),
                "GBA".to_string(),
                "N-Gage".to_string(),
                "WonderSwan".to_string(),
                "WonderSwan Color".to_string(),
            ],
            is_custom: false,
        },
        GenerationRule {
            id: "gen-7".to_string(),
            name: "Generation 7".to_string(),
            start_date: "2005-11-22".to_string(),
            platforms: vec![
                "Xbox 360".to_string(),
                "PlayStation 3".to_string(),
                "PS3".to_string(),
                "Nintendo Wii".to_string(),
                "Wii".to_string(),
                "Nintendo DS".to_string(),
                "NDS".to_string(),
                "PSP".to_string(),
                "PlayStation Portable".to_string(),
            ],
            is_custom: false,
        },
        GenerationRule {
            id: "gen-8".to_string(),
            name: "Generation 8".to_string(),
            start_date: "2013-11-15".to_string(),
            platforms: vec![
                "PlayStation 4".to_string(),
                "PS4".to_string(),
                "Xbox One".to_string(),
                "Wii U".to_string(),
                "Nintendo Wii U".to_string(),
                "Nintendo Switch".to_string(),
                "Switch".to_string(),
                "Nintendo 3DS".to_string(),
                "3DS".to_string(),
                "PlayStation Vita".to_string(),
                "PS Vita".to_string(),
            ],
            is_custom: false,
        },
        GenerationRule {
            id: "gen-9".to_string(),
            name: "Generation 9".to_string(),
            start_date: "2020-11-10".to_string(),
            platforms: vec![
                "PlayStation 5".to_string(),
                "PS5".to_string(),
                "Xbox Series X|S".to_string(),
                "Xbox Series X".to_string(),
                "Xbox Series S".to_string(),
                "Nintendo Switch 2".to_string(),
                "Switch 2".to_string(),
            ],
            is_custom: false,
        },
    ]
}

fn is_leap_year(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0)
}

fn is_valid_ymd(y: i32, m: u32, d: u32) -> bool {
    if y < 1 || !(1..=12).contains(&m) || d < 1 {
        return false;
    }
    let max_day = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(y) {
                29
            } else {
                28
            }
        }
        _ => return false,
    };
    d <= max_day
}

fn parse_ascii_uint<T: std::str::FromStr>(slice: &str) -> Option<T> {
    if slice.is_empty() || !slice.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    slice.parse().ok()
}

/// Parses a date string into `(year, month, day)`.
/// Supports:
/// - `YYYY-MM-DD` (including ISO timestamps prefix like `2020-11-10T12:00:00Z`)
/// - `DD/MM/YYYY`
/// - `YYYY` (defaults to `01-01`)
pub fn parse_date_to_ymd(raw: &str) -> Option<(i32, u32, u32)> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }

    // YYYY-MM-DD (or ISO timestamp prefix)
    if s.len() >= 10 {
        let bytes = s.as_bytes();
        if bytes[4] == b'-' && bytes[7] == b'-' {
            // Allow exact date or ISO/SQL timestamp separator at index 10.
            if s.len() == 10 || matches!(bytes[10], b'T' | b't' | b' ') {
                let y: i32 = parse_ascii_uint(s.get(0..4)?)?;
                let m: u32 = parse_ascii_uint(s.get(5..7)?)?;
                let d: u32 = parse_ascii_uint(s.get(8..10)?)?;
                if is_valid_ymd(y, m, d) {
                    return Some((y, m, d));
                }
            }
            return None;
        }
        // DD/MM/YYYY (exact 10 chars)
        if bytes[2] == b'/' && bytes[5] == b'/' {
            if s.len() == 10 {
                let d: u32 = parse_ascii_uint(s.get(0..2)?)?;
                let m: u32 = parse_ascii_uint(s.get(3..5)?)?;
                let y: i32 = parse_ascii_uint(s.get(6..10)?)?;
                if is_valid_ymd(y, m, d) {
                    return Some((y, m, d));
                }
            }
            return None;
        }
    }

    // YYYY (year-only)
    if s.len() == 4 {
        let y: i32 = parse_ascii_uint(s)?;
        if is_valid_ymd(y, 1, 1) {
            return Some((y, 1, 1));
        }
    }

    None
}

fn contains_word_boundary(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() || needle.len() > haystack.len() {
        return false;
    }
    let mut start = 0;
    while let Some(rel) = haystack[start..].find(needle) {
        let idx = start + rel;
        let end = idx + needle.len();
        let before_ok = haystack[..idx]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        let after_ok = haystack[end..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric());
        if before_ok && after_ok {
            return true;
        }
        let step = haystack[idx..].chars().next().map_or(1, char::len_utf8);
        start = idx + step;
    }
    false
}

/// Computes the console generation ID for a game.
/// - For ROMs (`is_rom == true`): matches `platform_label` case-insensitively against each rule's `platforms`
///   (exact match first, then word-boundary substring fallback when length >= 3; forward matches rank
///   longest rule name first, reverse matches rank shortest rule name first).
/// - For non-ROMs (`is_rom == false`): parses `release_date` to `(y, m, d)` and returns the ID of the rule
///   whose `start_date` is the greatest date `<= (y, m, d)`.
pub fn compute_game_generation(
    is_rom: bool,
    platform_label: &str,
    release_date: Option<&str>,
    rules: &[GenerationRule],
) -> Option<String> {
    if is_rom {
        let target = platform_label.trim().to_ascii_lowercase();
        if target.is_empty() {
            return None;
        }
        // 1. Exact match first
        for rule in rules {
            for p in &rule.platforms {
                if p.trim().to_ascii_lowercase() == target {
                    return Some(rule.id.clone());
                }
            }
        }
        // 2. Word-boundary forward match (target contains rule platform); pick longest match so
        // "PlayStation 2" beats "PlayStation", "Game Boy Advance" beats "Game Boy", etc.
        let mut best_fwd: Option<(usize, &str)> = None;
        // 3. Word-boundary reverse match (rule platform contains target); pick shortest/closest p_lower.
        let mut best_rev: Option<(usize, &str)> = None;
        for rule in rules {
            for p in &rule.platforms {
                let p_lower = p.trim().to_ascii_lowercase();
                if p_lower.len() >= 3 && contains_word_boundary(&target, &p_lower) {
                    let score = p_lower.len();
                    if best_fwd.is_none_or(|(best_len, _)| score > best_len) {
                        best_fwd = Some((score, rule.id.as_str()));
                    }
                } else if target.len() >= 3
                    && p_lower.len() >= 3
                    && contains_word_boundary(&p_lower, &target)
                {
                    let len = p_lower.len();
                    if best_rev.is_none_or(|(best_len, _)| len < best_len) {
                        best_rev = Some((len, rule.id.as_str()));
                    }
                }
            }
        }
        best_fwd
            .or(best_rev)
            .map(|(_, id)| id.to_string())
    } else {
        let date = parse_date_to_ymd(release_date?)?;
        rules
            .iter()
            .filter_map(|rule| {
                let start = parse_date_to_ymd(&rule.start_date)?;
                if start <= date {
                    Some((start, rule.id.as_str()))
                } else {
                    None
                }
            })
            .max_by_key(|(start, _)| *start)
            .map(|(_, id)| id.to_string())
    }
}

fn default_logo_artwork() -> Option<String> {
    Some("steamgriddb".to_string())
}

fn default_metadata_route_primary() -> String {
    "steam".to_string()
}

fn default_metadata_route_artwork() -> String {
    "same".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SourceMetadataRoute {
    #[serde(default = "default_metadata_route_primary")]
    pub primary: String,          // "gog" | "steam" | "igdb" | "launchbox"
    #[serde(default)]
    pub fallback: Option<String>, // None | "gog" | "steam" | "igdb" | "launchbox"
    #[serde(default = "default_metadata_route_artwork")]
    pub artwork: String,          // "same" | "steamgriddb" | "gog" | "steam" | "igdb" | "launchbox"
    #[serde(default)]
    pub cover_artwork: Option<String>,
    #[serde(default)]
    pub hero_artwork: Option<String>,
    #[serde(default = "default_logo_artwork")]
    pub logo_artwork: Option<String>,
}

pub fn default_source_metadata_routes() -> HashMap<String, SourceMetadataRoute> {
    let mut routes = HashMap::new();
    routes.insert(
        "gog".to_string(),
        SourceMetadataRoute {
            primary: "gog".to_string(),
            fallback: Some("steam".to_string()),
            artwork: "same".to_string(),
            cover_artwork: None,
            hero_artwork: None,
            logo_artwork: default_logo_artwork(),
        },
    );
    routes.insert(
        "steam".to_string(),
        SourceMetadataRoute {
            primary: "steam".to_string(),
            fallback: Some("igdb".to_string()),
            artwork: "same".to_string(),
            cover_artwork: None,
            hero_artwork: None,
            logo_artwork: default_logo_artwork(),
        },
    );
    for key in ["epic", "ea", "xbox", "ubisoft", "custom"] {
        routes.insert(
            key.to_string(),
            SourceMetadataRoute {
                primary: "steam".to_string(),
                fallback: Some("launchbox".to_string()),
                artwork: "same".to_string(),
                cover_artwork: None,
                hero_artwork: None,
                logo_artwork: default_logo_artwork(),
            },
        );
    }
    routes.insert(
        "emulator".to_string(),
        SourceMetadataRoute {
            primary: "igdb".to_string(),
            fallback: Some("launchbox".to_string()),
            artwork: "same".to_string(),
            cover_artwork: None,
            hero_artwork: None,
            logo_artwork: default_logo_artwork(),
        },
    );
    routes
}

fn default_nav_order() -> Vec<String> {
    vec![
        "home".to_string(),
        "collections".to_string(),
        "favorites".to_string(),
    ]
}

fn default_sources_order() -> Vec<String> {
    vec![
        "gog".to_string(),
        "steam".to_string(),
        "epic".to_string(),
        "ea".to_string(),
        "xbox".to_string(),
        "ubisoft".to_string(),
        "emulator".to_string(),
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SidebarLayoutSettings {
    #[serde(default = "default_nav_order")]
    pub nav_order: Vec<String>,
    #[serde(default)]
    pub hidden_nav: Vec<String>,
    #[serde(default)]
    pub categories_order: Vec<String>,
    #[serde(default)]
    pub hidden_categories: Vec<String>,
    #[serde(default = "default_true")]
    pub show_categories_section: bool,
    #[serde(default = "default_sources_order")]
    pub sources_order: Vec<String>,
    #[serde(default)]
    pub hidden_sources: Vec<String>,
    #[serde(default = "default_true")]
    pub show_sources_section: bool,
}

impl Default for SidebarLayoutSettings {
    fn default() -> Self {
        Self {
            nav_order: default_nav_order(),
            hidden_nav: Vec::new(),
            categories_order: Vec::new(),
            hidden_categories: Vec::new(),
            show_categories_section: true,
            sources_order: default_sources_order(),
            hidden_sources: Vec::new(),
            show_sources_section: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppUpdateInfo {
    pub current_version: String,
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub release_url: Option<String>,
    pub installer_download_url: Option<String>,
    pub release_notes: Option<String>,
}

fn default_library_view_mode() -> String {
    "series_merged".to_string()
}

fn default_true() -> bool {
    true
}

fn default_on_game_launch() -> String {
    "minimize_to_tray".to_string()
}

fn default_poster_zoom() -> i32 {
    165
}

fn default_cover_aspect_ratio() -> String {
    "igdb".to_string()
}

fn default_cover_fit_mode() -> String {
    "auto".to_string()
}

fn default_min_games_for_collection() -> u32 {
    2
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CollectionVisibilitySettings {
    #[serde(default = "default_true")]
    pub show_in_library: bool,
    #[serde(default = "default_true")]
    pub show_in_favorites: bool,
    #[serde(default = "default_true")]
    pub show_in_sources: bool,
    #[serde(default = "default_true")]
    pub show_in_platform_filter: bool,
    #[serde(default = "default_true")]
    pub show_in_controller_filter: bool,
    #[serde(default = "default_true")]
    pub show_in_status_filter: bool,
    #[serde(default)]
    pub show_in_generation_filter: bool,
    #[serde(default)]
    pub show_in_type_filter: bool,
    #[serde(default = "default_true")]
    pub show_in_search: bool,
    #[serde(default = "default_min_games_for_collection")]
    pub min_games_for_collection: u32,
    #[serde(default)]
    pub category_overrides: HashMap<String, bool>,
}

impl Default for CollectionVisibilitySettings {
    fn default() -> Self {
        Self {
            show_in_library: true,
            show_in_favorites: true,
            show_in_sources: true,
            show_in_platform_filter: true,
            show_in_controller_filter: true,
            show_in_status_filter: true,
            show_in_generation_filter: false,
            show_in_type_filter: false,
            show_in_search: true,
            min_games_for_collection: default_min_games_for_collection(),
            category_overrides: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(default = "default_library_view_mode")]
    pub library_view_mode: String, // "series_merged" | "flat"
    #[serde(default = "default_true")]
    pub close_to_tray: bool,
    #[serde(default)]
    pub start_with_windows: bool,
    #[serde(default = "default_on_game_launch")]
    pub on_game_launch: String, // "minimize_to_tray" | "minimize" | "stay_open"
    #[serde(default)]
    pub gog_launch_via_galaxy: bool,
    #[serde(default = "default_true")]
    pub skip_game_launchers: bool,
    #[serde(default = "default_cover_aspect_ratio")]
    pub cover_aspect_ratio: String, // "igdb" | "3:4" | "2:3" | "1:1"
    #[serde(default = "default_cover_fit_mode")]
    pub cover_fit_mode: String, // "auto" | "cover" | "contain" | "fill"
    #[serde(default = "default_true")]
    pub dim_uninstalled_games: bool,
    #[serde(default = "default_true")]
    pub show_platform_banners: bool,
    #[serde(default)]
    pub enabled_banner_platforms: Vec<String>,
    #[serde(default)]
    pub sidebar_collapsed: bool,
    #[serde(default)]
    pub selected_platform_banners: HashMap<String, String>,
    #[serde(default)]
    pub custom_platform_banners: HashMap<String, String>,
    #[serde(default = "default_poster_zoom")]
    pub poster_zoom: i32,
    #[serde(default)]
    pub stores: HashMap<String, StoreConnectionSettings>,
    #[serde(default = "default_metadata_sources")]
    pub metadata_sources: Vec<MetadataSourceConfig>,
    #[serde(default = "default_source_metadata_routes")]
    pub source_metadata_routes: HashMap<String, SourceMetadataRoute>,
    #[serde(default = "default_generations")]
    pub generations: Vec<GenerationRule>,
    #[serde(default)]
    pub sidebar_layout: SidebarLayoutSettings,
    #[serde(default)]
    pub collection_visibility: CollectionVisibilitySettings,
    #[serde(default = "default_true")]
    pub show_collection_stack_edge: bool,
    #[serde(default = "default_true")]
    pub show_collection_game_count: bool,
    #[serde(default = "default_true")]
    pub restore_after_game_exit: bool,
    #[serde(default)]
    pub start_minimized: bool,
    #[serde(default)]
    pub auto_daily_backup: bool,
    #[serde(default)]
    pub saved_library_filters_json: Option<String>,
    #[serde(default)]
    pub has_igdb_credentials: bool,
    #[serde(default)]
    pub has_steamgriddb_key: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        let mut stores = HashMap::new();
        for store in ["gog", "steam", "epic", "ea", "xbox", "ubisoft"] {
            stores.insert(store.to_string(), StoreConnectionSettings::default());
        }
        Self {
            library_view_mode: default_library_view_mode(),
            close_to_tray: true,
            start_with_windows: false,
            on_game_launch: default_on_game_launch(),
            gog_launch_via_galaxy: false,
            skip_game_launchers: true,
            cover_aspect_ratio: default_cover_aspect_ratio(),
            cover_fit_mode: default_cover_fit_mode(),
            dim_uninstalled_games: true,
            show_platform_banners: true,
            enabled_banner_platforms: Vec::new(),
            sidebar_collapsed: false,
            selected_platform_banners: HashMap::new(),
            custom_platform_banners: HashMap::new(),
            poster_zoom: default_poster_zoom(),
            stores,
            metadata_sources: default_metadata_sources(),
            source_metadata_routes: default_source_metadata_routes(),
            generations: default_generations(),
            sidebar_layout: SidebarLayoutSettings::default(),
            collection_visibility: CollectionVisibilitySettings::default(),
            show_collection_stack_edge: true,
            show_collection_game_count: true,
            restore_after_game_exit: true,
            start_minimized: false,
            auto_daily_backup: false,
            saved_library_filters_json: None,
            has_igdb_credentials: false,
            has_steamgriddb_key: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoreSyncStatus {
    pub store: String,
    pub phase: String, // "idle" | "scanning_installed" | "syncing_owned" | "fetching_metadata" | "complete" | "error" | "cancelled"
    pub is_running: bool,
    pub progress_current: i32,
    pub progress_total: i32,
    pub last_synced_at: Option<String>,
    pub game_count: i32,
    pub error_message: Option<String>,
    #[serde(default)]
    pub detail_message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncStatus {
    pub is_syncing: bool,
    pub active_store: Option<String>,
    pub stores: HashMap<String, StoreSyncStatus>,
}

// ---------------------------------------------------------------------------
// Banner Depot Manifest (matches real resources/banners/manifest.json 1:1)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BannerVariant {
    pub file: String,
    pub label: String,
    pub region: String,
    #[serde(default)]
    pub source_path: Option<String>,
    #[serde(default)]
    pub artist: Option<String>,
    #[serde(default)]
    pub resolved_file_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlatformBannerEntry {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub category: String,
    pub default_banner: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub variants: Vec<BannerVariant>,
    #[serde(default)]
    pub resolved_default_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BannerManifest {
    pub source_url: String,
    pub repo_url: String,
    pub repo_commit: String,
    pub default_region: String,
    pub format: String,
    pub platform_count: usize,
    pub banner_count: usize,
    pub platforms: Vec<PlatformBannerEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SmartMatchResult {
    pub game_id: String,
    pub matched_series_id: Option<String>,
    pub matched_series_name: Option<String>,
    pub is_sub_group: bool,
    pub suggested_sub_group_name: Option<String>,
    pub canonical_number: Option<i32>,
    pub confidence: f32,
    pub source: String, // "igdb" | "wikidata" | "title_prefix" | "manual_override" | "none"
    pub release_year: Option<i32>,
}

// ---------------------------------------------------------------------------
// Shared interface structs used by `sources-v2` and `commands.rs`
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredGame {
    pub title: String,
    pub launcher_type: String,
    pub external_app_id: Option<String>,
    pub edition_label: Option<String>,
    pub platform_label: String,
    pub emulator_id: Option<String>,
    #[serde(default)]
    pub emulator_profile_id: Option<String>,
    pub rom_path: Option<String>,
    pub install_dir: Option<String>,
    pub executable_path: Option<String>,
    pub launch_uri: Option<String>,
    pub install_uri: Option<String>,
    pub launch_args: Option<String>,
    pub is_installed: bool,
    pub install_size_bytes: Option<i64>,
    pub release_date: Option<String>,
    pub controller_support: Option<String>,
    #[serde(default)]
    pub multi_disc_group_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RetroArchCoreInfo {
    pub id: String,
    pub name: String,
    pub core_file: String,
    pub platforms: Vec<String>,
    pub default_args: String,
    pub file_extensions: Vec<String>,
    pub installed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetectedEmulator {
    pub preset_id: String,
    pub name: String,
    pub executable_path: String,
    pub working_dir: String,
    pub launch_args_template: String,
    pub platforms: Vec<String>,
    pub file_extensions: Vec<String>,
    pub installed_version: Option<String>,
    pub update_repo: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmulatorUpdateInfo {
    pub update_repo: String,
    pub installed_version: Option<String>,
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub download_url: Option<String>,
    pub release_notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct FetchedMetadata {
    pub title: Option<String>,
    pub franchise_name: Option<String>,
    pub external_franchise_id: Option<String>,
    pub release_date: Option<String>,
    pub release_year: Option<i32>,
    pub description: Option<String>,
    pub developer: Option<String>,
    pub publisher: Option<String>,
    pub controller_support: Option<String>, // "controller" | "km_only"
    pub is_non_numbered_mainline: bool,
    pub source: String, // "steam" | "igdb" | "launchbox" | "gog" | "wikidata" | "steam_store" | "none"
    pub external_id: Option<String>,
    pub steam_poster_url: Option<String>,
    pub steam_hero_url: Option<String>,
    pub steam_logo_url: Option<String>,
    #[serde(default)]
    pub icon_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtworkCandidate {
    pub url: String,
    pub thumb_url: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ArtworkCandidates {
    pub posters: Vec<ArtworkCandidate>,
    pub heroes: Vec<ArtworkCandidate>,
    pub logos: Vec<ArtworkCandidate>,
    #[serde(default)]
    pub icons: Vec<ArtworkCandidate>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetadataSearchResult {
    pub source: String, // "igdb" | "gog" | "steam" | "launchbox" | "steamgriddb"
    pub external_id: String,
    pub title: String,
    pub release_date: Option<String>,
    pub release_year: Option<i32>,
    pub developer: Option<String>,
    pub publisher: Option<String>,
    pub description: Option<String>,
    pub franchise_name: Option<String>,
    pub external_franchise_id: Option<String>,
    pub controller_support: Option<String>,
    pub cover_url: Option<String>,
    pub cover_thumb_url: Option<String>,
    pub hero_url: Option<String>,
    pub logo_url: Option<String>,
    pub icon_url: Option<String>,
    #[serde(default)]
    pub franchise_options: Vec<String>,
}

// ---------------------------------------------------------------------------
// IPC Payload / Request structs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BannerManifestSummary {
    pub version: String,
    pub source: String,
    pub repo_commit: String,
    pub platform_count: usize,
    pub banner_count: usize,
    pub default_region: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryPayload {
    pub series: Vec<Series>,
    pub games: Vec<Game>,
    pub categories: Vec<Category>,
    pub category_items: Vec<CategoryItem>,
    pub emulators: Vec<Emulator>,
    pub blacklist: Vec<BlacklistedItem>,
    pub settings: AppSettings,
    pub sync_status: SyncStatus,
    pub banner_summary: Option<BannerManifestSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateManualGameRequest {
    pub title: String,
    pub executable_path: String,
    pub launch_args: Option<String>,
    pub working_dir: Option<String>,
    pub platform_label: Option<String>,
    pub series_id: Option<String>,
    #[serde(default)]
    pub launcher_type: Option<String>,
    #[serde(default)]
    pub external_app_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BulkUpdateGamesRequest {
    pub game_ids: Vec<String>,
    /// Outer `None` = don't touch; `Some(None)` = set to Standalone; `Some(Some(id))` = move to Series/Sub-Series.
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub series_id: Option<Option<String>>,
    pub lock_series: Option<bool>,
    pub category_ids_add: Option<Vec<String>>,
    pub category_ids_set: Option<Vec<String>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub developer: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub publisher: Option<Option<String>>,
    pub controller_support: Option<String>,
    pub completion_status: Option<String>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub generation_id: Option<Option<String>>,
    #[serde(default)]
    pub lock_generation: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub franchise: Option<Option<String>>,
    #[serde(default)]
    pub lock_franchise: Option<bool>,
    #[serde(default)]
    pub extra_generation_ids: Option<Vec<String>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub edition_tag: Option<Option<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BulkSelectedMetadataRequest {
    pub game_ids: Vec<String>,
    pub source: String, // "default" | "gog" | "steam" | "igdb" | "launchbox" | "steamgriddb"
    pub fields: Vec<String>, // "title"|"release_date"|"developer"|"publisher"|"franchise"|"controller_support"|"description"|"poster"|"hero"|"logo"
    #[serde(default = "default_true")]
    pub overwrite_existing: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApplyMetadataResult {
    pub game: Game,
    pub applied_fields: Vec<String>,
    pub failed_fields: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmulatorPresetDatabase {
    pub source: String,
    pub repo_commit: String,
    pub emulator_count: usize,
    pub emulators: Vec<EmulatorPresetEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmulatorPresetEntry {
    pub id: String,
    pub name: String,
    pub website: Option<String>,
    #[serde(default)]
    pub exe_patterns: Vec<String>,
    #[serde(default)]
    pub product_name_hints: Vec<String>,
    pub default_args: String,
    #[serde(default)]
    pub platforms: Vec<String>,
    #[serde(default)]
    pub file_extensions: Vec<String>,
    pub update_repo: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BannerUpdateStatus {
    pub current_commit: String,
    pub latest_commit: Option<String>,
    pub update_available: bool,
    pub checked_at: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtworkPaths {
    pub full_path: String,
    pub thumb_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupResult {
    pub backup_path: String,
    pub included_artwork: bool,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AutoBackupEntry {
    pub file_name: String,
    pub path: String,
    pub size_bytes: u64,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MissingFileEntry {
    pub source_id: String,
    pub game_id: String,
    pub game_title: String,
    pub source_type: String,
    pub platform: String,
    pub executable_path: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_date_to_ymd_formats() {
        assert_eq!(parse_date_to_ymd("2020-11-10"), Some((2020, 11, 10)));
        assert_eq!(parse_date_to_ymd("2020-11-10T15:30:00Z"), Some((2020, 11, 10)));
        assert_eq!(parse_date_to_ymd("10/11/2020"), Some((2020, 11, 10)));
        assert_eq!(parse_date_to_ymd("1995"), Some((1995, 1, 1)));
        assert_eq!(parse_date_to_ymd("  "), None);
        assert_eq!(parse_date_to_ymd("not-a-date"), None);
        assert_eq!(parse_date_to_ymd("2020-01-1日"), None);
    }

    #[test]
    fn compute_game_generation_pc_boundaries() {
        let rules = default_generations();
        assert_eq!(compute_game_generation(false, "PC", Some("2020-11-09"), &rules).as_deref(), Some("gen-8"));
        assert_eq!(compute_game_generation(false, "PC", Some("2020-11-10"), &rules).as_deref(), Some("gen-9"));
        assert_eq!(compute_game_generation(false, "PC", Some("1995-05-10"), &rules).as_deref(), Some("gen-4"));
        assert_eq!(compute_game_generation(false, "PC", Some("1995-05-11"), &rules).as_deref(), Some("gen-5"));
        assert_eq!(compute_game_generation(false, "PC", Some("10/11/2020"), &rules).as_deref(), Some("gen-9"));
        assert_eq!(compute_game_generation(false, "PC", Some("1996"), &rules).as_deref(), Some("gen-5"));
        assert_eq!(compute_game_generation(false, "PC", Some("1972-08-31"), &rules), None);
        assert_eq!(compute_game_generation(false, "PC", Some(""), &rules), None);
        assert_eq!(compute_game_generation(false, "PC", None, &rules), None);
    }

    #[test]
    fn compute_game_generation_rom_platforms() {
        let rules = default_generations();
        assert_eq!(compute_game_generation(true, "SNES", None, &rules).as_deref(), Some("gen-4"));
        assert_eq!(compute_game_generation(true, "snes", Some("2025-01-01"), &rules).as_deref(), Some("gen-4"));
        assert_eq!(compute_game_generation(true, "Sony PlayStation 2", None, &rules).as_deref(), Some("gen-6"));
        assert_eq!(compute_game_generation(true, "NES", None, &rules).as_deref(), Some("gen-3"));
        assert_eq!(compute_game_generation(true, "PlayStation 5", None, &rules).as_deref(), Some("gen-9"));
        assert_eq!(compute_game_generation(true, "Nintendo Switch", None, &rules).as_deref(), Some("gen-8"));
        assert_eq!(compute_game_generation(true, "Unknown Homebrew", None, &rules), None);
        assert_eq!(compute_game_generation(true, "ab", None, &rules), None);
    }

    #[test]
    fn default_routes_and_sidebar_layout() {
        let routes = default_source_metadata_routes();
        assert_eq!(routes["gog"].primary, "gog");
        assert_eq!(routes["gog"].fallback.as_deref(), Some("steam"));
        assert_eq!(routes["steam"].primary, "steam");
        assert_eq!(routes["steam"].fallback.as_deref(), Some("igdb"));
        assert_eq!(routes["emulator"].primary, "igdb");
        assert_eq!(routes["emulator"].fallback.as_deref(), Some("launchbox"));
        for k in ["epic", "ea", "xbox", "ubisoft", "custom"] {
            assert_eq!(routes[k].primary, "steam");
            assert_eq!(routes[k].fallback.as_deref(), Some("launchbox"));
        }

        let layout = SidebarLayoutSettings::default();
        assert_eq!(layout.nav_order, vec!["home", "collections", "favorites"]);
        assert_eq!(layout.sources_order, vec!["gog", "steam", "epic", "ea", "xbox", "ubisoft", "emulator"]);
        assert!(layout.show_categories_section);
        assert!(layout.show_sources_section);
    }

    #[test]
    fn parse_date_to_ymd_rejects_invalid_dates() {
        assert_eq!(parse_date_to_ymd("1995-02-31"), None);
        assert_eq!(parse_date_to_ymd("2021-02-29"), None);
        assert_eq!(parse_date_to_ymd("2020-02-29"), Some((2020, 2, 29)));
        assert_eq!(parse_date_to_ymd("2020-04-31"), None);
        assert_eq!(parse_date_to_ymd("0000"), None);
        assert_eq!(parse_date_to_ymd("0000-01-01"), None);
        assert_eq!(parse_date_to_ymd("+020-01-01"), None);
        assert_eq!(parse_date_to_ymd("2020-11-10foo"), None);
        assert_eq!(parse_date_to_ymd("10/11/2020foo"), None);
        assert_eq!(parse_date_to_ymd("31/02/1995"), None);
    }

    #[test]
    fn normalize_controller_support_phrases() {
        assert_eq!(normalize_controller_support(Some("Full Controller Support")), "controller");
        assert_eq!(normalize_controller_support(Some("Partial Controller Support")), "controller");
        assert_eq!(normalize_controller_support(Some("gamepad")), "controller");
        assert_eq!(normalize_controller_support(Some("full")), "controller");
        assert_eq!(normalize_controller_support(Some("partial")), "controller");
        assert_eq!(normalize_controller_support(Some("No controller support")), "km_only");
        assert_eq!(normalize_controller_support(Some("km_only")), "km_only");
        assert_eq!(normalize_controller_support(Some("none")), "km_only");
        assert_eq!(normalize_controller_support(None), "km_only");
    }

    #[test]
    fn db07_partial_settings_json_preserves_other_fields() {
        let json = r#"{
            "library_view_mode": "flat",
            "stores": {
                "steam": { "enabled": true }
            },
            "metadata_sources": [
                { "id": "igdb" }
            ],
            "source_metadata_routes": {
                "steam": { "primary": "igdb" }
            },
            "generations": [
                { "id": "custom-1", "name": "Custom" }
            ]
        }"#;
        let parsed: AppSettings = serde_json::from_str(json).expect("partial JSON should parse");
        assert_eq!(parsed.library_view_mode, "flat");
        assert!(parsed.stores["steam"].enabled);
        assert!(!parsed.stores["steam"].connected);
        assert_eq!(parsed.stores["steam"].last_game_count, 0);
        assert_eq!(parsed.metadata_sources.len(), 1);
        assert!(parsed.metadata_sources[0].enabled);
        assert_eq!(parsed.source_metadata_routes["steam"].primary, "igdb");
        assert_eq!(parsed.source_metadata_routes["steam"].artwork, "same");
        assert_eq!(parsed.generations[0].id, "custom-1");
        assert!(parsed.generations[0].platforms.is_empty());
    }

    #[test]
    fn db20_compute_game_generation_word_boundaries_and_reverse_scoring() {
        let rules = default_generations();
        // Super NES matches gen-4 directly
        assert_eq!(compute_game_generation(true, "Super NES", None, &rules).as_deref(), Some("gen-4"));
        // Word boundary prevents false substring matches like "NES" inside "Genesis" or "SNES"
        let custom_rules = vec![
            GenerationRule {
                id: "gen-a".to_string(),
                name: "Gen A".to_string(),
                start_date: "1985-01-01".to_string(),
                platforms: vec!["NES".to_string()],
                is_custom: false,
            },
        ];
        assert_eq!(compute_game_generation(true, "Genesis", None, &custom_rules), None);
        assert_eq!(compute_game_generation(true, "SNES", None, &custom_rules), None);
        assert_eq!(compute_game_generation(true, "Nintendo NES Mini", None, &custom_rules).as_deref(), Some("gen-a"));

        // Reverse match picks shortest/closest p_lower rather than longest
        let rev_rules = vec![
            GenerationRule {
                id: "gen-long".to_string(),
                name: "Gen Long".to_string(),
                start_date: "2000-01-01".to_string(),
                platforms: vec!["Sony PlayStation Portable Deluxe Edition".to_string()],
                is_custom: false,
            },
            GenerationRule {
                id: "gen-short".to_string(),
                name: "Gen Short".to_string(),
                start_date: "2005-01-01".to_string(),
                platforms: vec!["PlayStation Portable".to_string()],
                is_custom: false,
            },
        ];
        assert_eq!(
            compute_game_generation(true, "Portable", None, &rev_rules).as_deref(),
            Some("gen-short")
        );
    }
}
