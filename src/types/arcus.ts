/**
 * Shared TypeScript contracts for Arcus.
 * Mirrors the local SQLite schema and Tauri v2 IPC payloads defined in docs/DESIGN.md.
 */

export type LauncherType =
  | 'steam'
  | 'epic'
  | 'gog'
  | 'ea'
  | 'xbox'
  | 'ubisoft'
  | 'emulator'
  | 'custom';

export type BlacklistSourceType =
  | 'steam'
  | 'epic'
  | 'gog'
  | 'ea'
  | 'xbox'
  | 'ubisoft'
  | 'rom';

export type ControllerSupport = 'full' | 'partial' | 'km_only';

export type CompletionStatus = 'unplayed' | 'playing' | 'completed' | 'dropped';

export type SeriesDisplayMode = 'cards' | 'sections';

export type SeriesSortMode = 'release_date' | 'chronological' | 'custom';

export type LibraryViewMode = 'series_merged' | 'flat';

export type OnGameLaunchBehavior = 'minimize_to_tray' | 'minimize' | 'stay_open';

export type LibrarySortField =
  | 'title'
  | 'recently_played'
  | 'recently_added'
  | 'release_date_desc'
  | 'release_date_asc'
  | 'most_played';

export interface Series {
  id: string;
  parent_series_id: string | null;
  name: string;
  sort_title: string;
  overview: string | null;
  display_mode: SeriesDisplayMode;
  sort_mode: SeriesSortMode;
  sort_position: number;
  poster_path: string | null;
  hero_path: string | null;
  logo_path: string | null;
  external_franchise_id: string | null;
  is_manual_override: boolean;
  collapse_in_library: boolean;
}

export interface Game {
  id: string;
  series_id: string | null;
  series_position: number;
  title: string;
  sort_title: string;
  description: string | null;
  release_date: string | null;
  developer: string | null;
  publisher: string | null;
  controller_support: ControllerSupport;
  completion_status: CompletionStatus;
  is_favorite: boolean;
  is_hidden: boolean;
  total_playtime_sec: number;
  last_played_at: string | null;
  poster_path: string | null;
  hero_path: string | null;
  logo_path: string | null;
  metadata_json: string | null;
  added_at: string;
  /** Hydrated sources when queried via library commands (optional on raw rows). */
  sources?: GameSource[];
}

export interface GameSource {
  id: string;
  game_id: string;
  launcher_type: LauncherType;
  external_app_id: string | null;
  edition_label: string | null;
  platform_label: string;
  emulator_id: string | null;
  rom_path: string | null;
  install_dir: string | null;
  executable_path: string | null;
  launch_uri: string | null;
  install_uri: string | null;
  launch_args: string | null;
  is_installed: boolean;
  is_default: boolean;
  install_size_bytes: number | null;
}

export interface Emulator {
  id: string;
  name: string;
  executable_path: string;
  working_dir: string | null;
  launch_args_template: string;
  file_extensions_json: string;
  preset_id: string | null;
  auto_update_enabled: boolean;
  installed_version: string | null;
  platforms?: EmulatorPlatform[];
}

export interface EmulatorPlatform {
  id: string;
  emulator_id: string;
  platform_name: string;
  rom_folders_json: string;
  scan_subfolders: boolean;
  group_multi_disc: boolean;
  exclude_patterns_json: string;
}

export interface PlaySession {
  id: string;
  game_id: string;
  source_id: string;
  started_at: string;
  ended_at: string | null;
  duration_sec: number;
}

export interface Category {
  id: string;
  name: string;
  is_smart_filter: boolean;
  filter_rules_json: string | null;
  pin_to_home: boolean;
}

export interface CategoryItem {
  category_id: string;
  game_id: string;
  position: number;
}

export interface BlacklistedItem {
  id: string;
  source_type: BlacklistSourceType;
  identifier: string;
  title: string;
  added_at: string;
}

export interface StoreConnectionSettings {
  enabled: boolean;
  connected: boolean;
  last_synced_at: string | null;
  last_game_count: number;
}

export interface AppSettings {
  library_view_mode: LibraryViewMode;
  close_to_tray: boolean;
  start_with_windows: boolean;
  on_game_launch: OnGameLaunchBehavior;
  show_platform_banners: boolean;
  selected_platform_banners: Record<string, string>;
  poster_zoom: number;
  stores: Record<Exclude<LauncherType, 'emulator' | 'custom'>, StoreConnectionSettings>;
  has_igdb_credentials: boolean;
  has_steamgriddb_key: boolean;
}

export type SyncPhase = 'idle' | 'scanning_installed' | 'syncing_owned' | 'fetching_metadata' | 'complete' | 'error';

export interface StoreSyncStatus {
  store: LauncherType;
  phase: SyncPhase;
  is_running: boolean;
  progress_current: number;
  progress_total: number;
  last_synced_at: string | null;
  game_count: number;
  error_message: string | null;
}

export interface SyncStatus {
  is_syncing: boolean;
  active_store: LauncherType | 'all' | null;
  stores: Record<string, StoreSyncStatus>;
}

export interface BannerVariant {
  id: string;
  region: string;
  label: string;
  file_path: string;
  is_default: boolean;
}

export interface PlatformBannerEntry {
  platform_id: string;
  display_name: string;
  default_banner: string;
  variants: BannerVariant[];
}

export interface BannerManifest {
  version: string;
  source: string;
  updated_at: string;
  platforms: Record<string, PlatformBannerEntry>;
}

export interface LibraryFilterState {
  search_query: string;
  show_installed: boolean;
  show_uninstalled: boolean;
  controller_support: ControllerSupport[];
  sources: LauncherType[];
  platforms: string[];
  completion_statuses: CompletionStatus[];
  favorites_only: boolean;
  show_hidden: boolean;
  category_id: string | null;
  sort_by: LibrarySortField;
  view_mode: LibraryViewMode;
}

export interface SmartMatchResult {
  game_id: string;
  matched_series_id: string | null;
  matched_series_name: string | null;
  is_sub_group: boolean;
  suggested_sub_group_name: string | null;
  canonical_number: number | null;
  confidence: number;
  source: 'igdb' | 'wikidata' | 'title_prefix' | 'manual_override' | 'none';
  release_year: number | null;
}
