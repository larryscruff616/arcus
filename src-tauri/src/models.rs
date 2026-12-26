use serde::{Deserialize, Serialize};
use std::collections::HashMap;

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
    pub controller_support: String, // "full" | "partial" | "km_only"
    pub completion_status: String,  // "unplayed" | "playing" | "completed" | "dropped"
    pub is_favorite: bool,
    pub is_hidden: bool,
    pub total_playtime_sec: i64,
    pub last_played_at: Option<String>,
    pub poster_path: Option<String>,
    pub hero_path: Option<String>,
    pub logo_path: Option<String>,
    pub metadata_json: Option<String>,
    pub added_at: String,
    #[serde(default)]
    pub is_series_manual_override: bool,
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
    pub rom_path: Option<String>,
    pub install_dir: Option<String>,
    pub executable_path: Option<String>,
    pub launch_uri: Option<String>,
    pub install_uri: Option<String>,
    pub launch_args: Option<String>,
    pub is_installed: bool,
    pub is_default: bool,
    pub install_size_bytes: Option<i64>,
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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaySession {
    pub id: String,
    pub game_id: String,
    pub source_id: String,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub duration_sec: i64,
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
pub struct StoreConnectionSettings {
    pub enabled: bool,
    pub connected: bool,
    pub last_synced_at: Option<String>,
    pub last_game_count: i32,
}

impl Default for StoreConnectionSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            connected: false,
            last_synced_at: None,
            last_game_count: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub library_view_mode: String, // "series_merged" | "flat"
    pub close_to_tray: bool,
    pub start_with_windows: bool,
    pub on_game_launch: String, // "minimize_to_tray" | "minimize" | "stay_open"
    pub show_platform_banners: bool,
    pub selected_platform_banners: HashMap<String, String>,
    pub poster_zoom: i32,
    pub stores: HashMap<String, StoreConnectionSettings>,
    pub has_igdb_credentials: bool,
    pub has_steamgriddb_key: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        let mut stores = HashMap::new();
        for store in ["steam", "epic", "gog", "ea", "xbox", "ubisoft"] {
            stores.insert(store.to_string(), StoreConnectionSettings::default());
        }
        Self {
            library_view_mode: "series_merged".to_string(),
            close_to_tray: true,
            start_with_windows: false,
            on_game_launch: "minimize_to_tray".to_string(),
            show_platform_banners: true,
            selected_platform_banners: HashMap::new(),
            poster_zoom: 180,
            stores,
            has_igdb_credentials: false,
            has_steamgriddb_key: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoreSyncStatus {
    pub store: String,
    pub phase: String, // "idle" | "scanning_installed" | "syncing_owned" | "fetching_metadata" | "complete" | "error"
    pub is_running: bool,
    pub progress_current: i32,
    pub progress_total: i32,
    pub last_synced_at: Option<String>,
    pub game_count: i32,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncStatus {
    pub is_syncing: bool,
    pub active_store: Option<String>,
    pub stores: HashMap<String, StoreSyncStatus>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BannerVariant {
    pub id: String,
    pub region: String,
    pub label: String,
    pub file_path: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlatformBannerEntry {
    pub platform_id: String,
    pub display_name: String,
    pub default_banner: String,
    pub variants: Vec<BannerVariant>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BannerManifest {
    pub version: String,
    pub source: String,
    pub updated_at: String,
    pub platforms: HashMap<String, PlatformBannerEntry>,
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
// Shared interface structs used by `rust-launchers` and `commands.rs`
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredGame {
    pub title: String,
    pub launcher_type: String,
    pub external_app_id: Option<String>,
    pub edition_label: Option<String>,
    pub platform_label: String,
    pub emulator_id: Option<String>,
    pub rom_path: Option<String>,
    pub install_dir: Option<String>,
    pub executable_path: Option<String>,
    pub launch_uri: Option<String>,
    pub install_uri: Option<String>,
    pub launch_args: Option<String>,
    pub is_installed: bool,
    pub install_size_bytes: Option<i64>,
    pub playtime_sec: Option<i64>,
    pub release_date: Option<String>,
    pub controller_support: Option<String>,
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
    pub controller_support: Option<String>, // "full" | "partial" | "km_only"
    pub is_non_numbered_mainline: bool,
    pub source: String, // "igdb" | "wikidata" | "steam_store" | "none"
    pub external_id: Option<String>,
    pub steam_poster_url: Option<String>,
    pub steam_hero_url: Option<String>,
    pub steam_logo_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ArtworkCandidates {
    pub posters: Vec<String>,
    pub heroes: Vec<String>,
    pub logos: Vec<String>,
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
    pub games: Vec<Game>,
    pub series: Vec<Series>,
    pub categories: Vec<Category>,
    pub category_items: Vec<CategoryItem>,
    pub emulators: Vec<Emulator>,
    pub settings: AppSettings,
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
