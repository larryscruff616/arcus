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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetadataSourceConfig {
    #[serde(default)]
    pub id: String, // "steam" | "igdb" | "launchbox" | "gog" | "steamgriddb"
    #[serde(default = "default_true")]
    pub enabled: bool,
}

pub fn default_metadata_sources() -> Vec<MetadataSourceConfig> {
    ["igdb", "gog", "steam", "launchbox", "steamgriddb"]
        .into_iter()
        .map(|id| MetadataSourceConfig {
            id: id.to_string(),
            enabled: true,
        })
        .collect()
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
    let rule = |id: &str, name: &str, start_date: &str, platforms: &[&str]| GenerationRule {
        id: id.to_string(),
        name: name.to_string(),
        start_date: start_date.to_string(),
        platforms: platforms.iter().map(|p| (*p).to_string()).collect(),
        is_custom: false,
    };
    vec![
        rule("gen-1", "Generation 1", "1972-09-01", &["Magnavox Odyssey", "Odyssey", "Atari Home Pong", "Pong"]),
        rule("gen-2", "Generation 2", "1976-11-01", &["Atari 2600", "Atari 5200", "Fairchild Channel F", "Intellivision", "ColecoVision", "Magnavox Odyssey 2", "Odyssey 2", "Vectrex"]),
        rule("gen-3", "Generation 3", "1985-10-18", &["Nintendo Entertainment System", "NES", "Famicom", "Sega Master System", "Master System", "Sega Mark III", "Atari 7800"]),
        rule("gen-4", "Generation 4", "1989-08-14", &["Sega Genesis", "Genesis", "Mega Drive", "Sega Mega Drive", "Super Nintendo Entertainment System", "Super Nintendo", "Super NES", "SNES", "Super Famicom", "Sega CD", "Mega CD", "Sega 32X", "PC Engine", "TurboGrafx-16", "Neo Geo", "Neo Geo CD", "SNK Neo Geo CD", "Game Boy", "Nintendo Game Boy", "Game Gear", "Sega Game Gear", "Atari Lynx"]),
        rule("gen-5", "Generation 5", "1995-05-11", &["Sega Saturn", "Saturn", "PlayStation", "PlayStation 1", "PS1", "PSX", "Nintendo 64", "N64", "3DO", "Atari Jaguar", "Game Boy Color", "Nintendo Game Boy Color", "GBC", "Virtual Boy", "Neo Geo Pocket", "Neo Geo Pocket Color"]),
        rule("gen-6", "Generation 6", "2000-10-26", &["PlayStation 2", "PS2", "Nintendo GameCube", "GameCube", "NGC", "Xbox", "Dreamcast", "Sega Dreamcast", "Game Boy Advance", "Nintendo Game Boy Advance", "GBA", "N-Gage", "WonderSwan", "WonderSwan Color"]),
        rule("gen-7", "Generation 7", "2005-11-22", &["Xbox 360", "PlayStation 3", "PS3", "Nintendo Wii", "Wii", "Nintendo DS", "NDS", "PSP", "PlayStation Portable"]),
        rule("gen-8", "Generation 8", "2013-11-15", &["PlayStation 4", "PS4", "Xbox One", "Wii U", "Nintendo Wii U", "Nintendo Switch", "Switch", "Nintendo 3DS", "3DS", "PlayStation Vita", "PS Vita"]),
        rule("gen-9", "Generation 9", "2020-11-10", &["PlayStation 5", "PS5", "Xbox Series X|S", "Xbox Series X", "Xbox Series S", "Nintendo Switch 2", "Switch 2"]),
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
    let route = |primary: &str, fallback: &str| SourceMetadataRoute {
        primary: primary.to_string(),
        fallback: Some(fallback.to_string()),
        artwork: "same".to_string(),
        cover_artwork: None,
        hero_artwork: None,
        logo_artwork: default_logo_artwork(),
    };
    let mut routes = HashMap::new();
    routes.insert("gog".to_string(), route("gog", "steam"));
    routes.insert("steam".to_string(), route("steam", "igdb"));
    for key in ["epic", "ea", "xbox", "ubisoft", "custom"] {
        routes.insert(key.to_string(), route("steam", "launchbox"));
    }
    routes.insert("emulator".to_string(), route("igdb", "launchbox"));
    routes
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
}

impl Default for CollectionVisibilitySettings {
    fn default() -> Self {
        Self {
            show_in_library: true,
            show_in_sources: true,
            show_in_platform_filter: true,
            show_in_controller_filter: true,
            show_in_status_filter: true,
            show_in_generation_filter: false,
            show_in_type_filter: false,
            show_in_search: true,
            min_games_for_collection: default_min_games_for_collection(),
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
    fn default_source_metadata_routes_check() {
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
