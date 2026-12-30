/**
 * Shared TypeScript contracts for Arcus v0.4.0.
 * Mirrors the local SQLite schema and Tauri v2 IPC payloads 1:1.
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

export type StoreLauncherType = Exclude<LauncherType, 'emulator' | 'custom'>;

export type MetadataRoutingKey = StoreLauncherType | 'emulator' | 'custom';

export type BlacklistSourceType =
  | 'steam'
  | 'epic'
  | 'gog'
  | 'ea'
  | 'xbox'
  | 'ubisoft'
  | 'rom';

/** Simplified controller support: controller-enabled vs Keyboard & Mouse only. */
export type ControllerSupport = 'controller' | 'km_only';

/** Filter option for the Library toolbar Controller dropdown (single-select). */
export type ControllerFilterMode = 'both' | 'controller' | 'km_only';

export type CompletionStatus = 'unplayed' | 'playing' | 'completed';

export type VisibilityFilterMode = 'visible' | 'hidden' | 'both';

export type MetadataDevFilter = 'all' | 'missing_cover' | 'missing_metadata';

export type EditionTag = 'remaster' | 'remake';

export type SeriesDisplayMode = 'cards' | 'sections';

export type SeriesSortMode = 'release_date' | 'chronological' | 'custom';

export type LibraryViewMode = 'series_merged' | 'flat';

export type OnGameLaunchBehavior = 'minimize_to_tray' | 'minimize' | 'stay_open';

export type CoverAspectRatio = 'igdb' | '3:4' | '2:3' | '1:1';

export type CoverFitMode = 'auto' | 'cover' | 'contain' | 'fill';

export type LibrarySortField =
  | 'title'
  | 'release_date_desc'
  | 'release_date_asc'
  | 'recently_added'
  | 'recently_played';

export type MetadataProviderId = 'steam' | 'igdb' | 'launchbox' | 'gog';

export type MetadataSourceId =
  | 'steam'
  | 'igdb'
  | 'launchbox'
  | 'gog'
  | 'steamgriddb';

export type ArtworkProviderId = 'same' | MetadataSourceId;

export interface MetadataSourceConfig {
  id: MetadataSourceId;
  enabled: boolean;
}

export interface SourceMetadataRoute {
  primary: MetadataProviderId;
  fallback: MetadataProviderId | null;
  artwork: ArtworkProviderId;
  cover_artwork?: ArtworkProviderId | null;
  hero_artwork?: ArtworkProviderId | null;
  logo_artwork?: ArtworkProviderId | null;
}

export interface GenerationRule {
  id: string;
  name: string;
  start_date: string; // YYYY-MM-DD
  platforms: string[];
  is_custom: boolean;
}

export interface SidebarLayoutSettings {
  nav_order: string[];
  hidden_nav: string[];
  categories_order: string[];
  hidden_categories: string[];
  show_categories_section: boolean;
  sources_order: string[];
  hidden_sources: string[];
  show_sources_section: boolean;
}

export interface CollectionVisibilitySettings {
  show_in_library: boolean;
  show_in_favorites: boolean;
  show_in_sources: boolean;
  show_in_platform_filter: boolean;
  show_in_controller_filter: boolean;
  show_in_status_filter: boolean;
  show_in_generation_filter: boolean;
  show_in_type_filter: boolean;
  show_in_search: boolean;
  min_games_for_collection: number;
  category_overrides: Record<string, boolean>;
}

export interface AppUpdateInfo {
  current_version: string;
  latest_version: string | null;
  update_available: boolean;
  release_url: string | null;
  installer_download_url: string | null;
  release_notes: string | null;
}

export interface SmartCategoryRules {
  platforms?: string[];
  controller_mode?: ControllerFilterMode;
  completion_statuses?: CompletionStatus[];
  generation_ids?: string[];
  edition_tags?: EditionTag[];
}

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
  custom_sub_order?: boolean;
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
  poster_path: string | null;
  hero_path: string | null;
  logo_path: string | null;
  icon_path?: string | null;
  metadata_json: string | null;
  added_at: string;
  last_played_at: string | null;
  generation_id: string | null;
  is_generation_manual_override?: boolean;
  is_series_manual_override?: boolean;
  franchise?: string | null;
  is_franchise_locked?: boolean;
  extra_generation_ids?: string[];
  edition_tag?: EditionTag | null;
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
  emulator_profile_id?: string | null;
  rom_path: string | null;
  install_dir: string | null;
  executable_path: string | null;
  launch_uri: string | null;
  install_uri: string | null;
  launch_args: string | null;
  is_installed: boolean;
  is_default: boolean;
  install_size_bytes: number | null;
  skip_launcher_override?: boolean | null;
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
  profile_name?: string | null;
  launch_args_template?: string | null;
  file_extensions_json?: string | null;
}

export interface RetroArchCoreInfo {
  id: string;
  name: string;
  core_file: string;
  platforms: string[];
  default_args: string;
  file_extensions: string[];
  installed: boolean;
}

export interface EmulatorPreset {
  id: string;
  name: string;
  website?: string | null;
  exe_patterns: string[];
  product_name_hints: string[];
  default_args: string;
  platforms: string[];
  file_extensions: string[];
  update_repo?: string | null;
}

export type EmulatorPresetEntry = EmulatorPreset;

export interface EmulatorPresetDatabase {
  source: string;
  repo_commit: string;
  emulator_count: number;
  emulators: EmulatorPresetEntry[];
}

export interface GameSourcePatch {
  edition_label?: string | null;
  platform_label?: string;
  emulator_id?: string | null;
  emulator_profile_id?: string | null;
  skip_launcher_override?: boolean | null;
  is_default?: boolean;
  launch_args?: string | null;
  executable_path?: string | null;
}

export interface DetectedEmulator {
  preset_id: string;
  name: string;
  executable_path: string;
  working_dir: string;
  launch_args_template: string;
  platforms: string[];
  file_extensions: string[];
  installed_version: string | null;
  update_repo: string | null;
}

export interface EmulatorUpdateInfo {
  update_repo: string;
  installed_version: string | null;
  latest_version: string | null;
  update_available: boolean;
  download_url: string | null;
  release_notes: string | null;
}

export interface Category {
  id: string;
  name: string;
  is_smart_filter: boolean;
  filter_rules_json: string | null;
  pin_to_home: boolean;
  poster_path?: string | null;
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

export interface BlacklistGameEntry {
  game_id: string;
  source_type: BlacklistSourceType;
  identifier: string;
  title: string;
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
  gog_launch_via_galaxy: boolean;
  skip_game_launchers: boolean;
  cover_aspect_ratio: CoverAspectRatio;
  cover_fit_mode: CoverFitMode;
  dim_uninstalled_games: boolean;
  show_platform_banners: boolean;
  enabled_banner_platforms: string[];
  sidebar_collapsed: boolean;
  selected_platform_banners: Record<string, string>;
  custom_platform_banners?: Record<string, string>;
  poster_zoom: number;
  metadata_sources: MetadataSourceConfig[];
  source_metadata_routes: Record<MetadataRoutingKey, SourceMetadataRoute>;
  generations: GenerationRule[];
  sidebar_layout: SidebarLayoutSettings;
  collection_visibility?: CollectionVisibilitySettings;
  show_collection_stack_edge?: boolean;
  show_collection_game_count?: boolean;
  restore_after_game_exit?: boolean;
  start_minimized?: boolean;
  auto_daily_backup?: boolean;
  saved_library_filters_json?: string | null;
  stores: Partial<Record<StoreLauncherType, StoreConnectionSettings>>;
  has_igdb_credentials: boolean;
  has_steamgriddb_key: boolean;
}

export type SyncTargetKey = LauncherType | 'all' | 'bulk_selected' | (string & {});

export type SyncPhase =
  | 'idle'
  | 'scanning_installed'
  | 'syncing_owned'
  | 'fetching_metadata'
  | 'cancelling'
  | 'complete'
  | 'error'
  | 'cancelled';

export interface StoreSyncStatus {
  store: SyncTargetKey;
  phase: SyncPhase;
  is_running: boolean;
  progress_current: number;
  progress_total: number;
  last_synced_at: string | null;
  game_count: number;
  error_message: string | null;
  detail_message?: string | null;
}

export interface SyncStatus {
  is_syncing: boolean;
  active_store: SyncTargetKey | null;
  stores: Record<string, StoreSyncStatus>;
}

/** Real Banner Depot manifest structure (265 platforms / 564 EU-default WebP banners). */
export interface BannerVariant {
  file: string;
  resolved_file_path?: string;
  label: string;
  region: string;
  source_path?: string | null;
  artist?: string | null;
}

export interface PlatformBannerEntry {
  id: string;
  name: string;
  category: string;
  default_banner: string;
  resolved_default_path?: string;
  aliases: string[];
  variants: BannerVariant[];
}

export interface BannerManifest {
  source_url: string;
  repo_url: string;
  repo_commit: string;
  default_region: string;
  format: string;
  platform_count: number;
  banner_count: number;
  platforms: PlatformBannerEntry[];
}

export interface BannerManifestSummary {
  version: string;
  source: string;
  repo_commit: string;
  platform_count: number;
  banner_count: number;
  default_region: string;
}

export interface BannerUpdateStatus {
  current_commit: string;
  latest_commit: string | null;
  update_available: boolean;
  checked_at: string;
  error: string | null;
}

export interface ArtworkPaths {
  full_path: string;
  thumb_path: string;
}

export interface BackupResult {
  backup_path: string;
  included_artwork: boolean;
  size_bytes: number;
}

export interface AutoBackupEntry {
  file_name: string;
  path: string;
  size_bytes: number;
  created_at: string;
}

export interface MissingFileEntry {
  source_id: string;
  game_id: string;
  game_title: string;
  source_type: string;
  platform: string;
  executable_path: string;
}

export interface ParsedShortcutItem {
  source_path: string;
  title: string;
  launch_target: string;
  launch_args: string;
  working_dir: string | null;
  source_type: string;
  shortcut_kind: string;
  store_app_id: string | null;
  suggested_platform: string;
}

export interface FetchedMetadata {
  title: string | null;
  franchise_name: string | null;
  external_franchise_id: string | null;
  release_date: string | null;
  release_year: number | null;
  description: string | null;
  developer: string | null;
  publisher: string | null;
  controller_support: string | null;
  is_non_numbered_mainline: boolean;
  source: string;
  external_id: string | null;
  steam_poster_url: string | null;
  steam_hero_url: string | null;
  steam_logo_url: string | null;
  icon_url?: string | null;
}

export interface ArtworkCandidate {
  url: string;
  thumb_url: string | null;
  width: number | null;
  height: number | null;
  source: string;
}

export type ArtworkKind = 'poster' | 'hero' | 'logo' | 'icon';

export interface ArtworkCandidates {
  posters: ArtworkCandidate[];
  heroes: ArtworkCandidate[];
  logos: ArtworkCandidate[];
  icons: ArtworkCandidate[];
}

export interface MetadataSearchResult {
  source: string;
  external_id: string;
  title: string;
  release_date: string | null;
  release_year: number | null;
  developer: string | null;
  publisher: string | null;
  description: string | null;
  franchise_name: string | null;
  external_franchise_id: string | null;
  controller_support: string | null;
  cover_url: string | null;
  cover_thumb_url: string | null;
  hero_url: string | null;
  logo_url: string | null;
  icon_url: string | null;
  franchise_options?: string[];
}

export type BulkSelectedMetadataField =
  | 'title'
  | 'release_date'
  | 'developer'
  | 'publisher'
  | 'franchise'
  | 'controller_support'
  | 'description'
  | 'poster'
  | 'hero'
  | 'logo';

export interface ApplyMetadataResult {
  game: Game;
  applied_fields: string[];
  failed_fields: string[];
}

export interface BulkSelectedMetadataRequest {
  game_ids: string[];
  source: 'default' | MetadataSourceId;
  fields: BulkSelectedMetadataField[];
  overwrite_existing: boolean;
}

export interface BulkUpdateGamesRequest {
  game_ids: string[];
  series_id?: string | null;
  lock_series?: boolean;
  generation_id?: string | null;
  lock_generation?: boolean;
  franchise?: string | null;
  lock_franchise?: boolean;
  extra_generation_ids?: string[];
  edition_tag?: EditionTag | null;
  category_ids_add?: string[];
  category_ids_set?: string[];
  developer?: string | null;
  publisher?: string | null;
  controller_support?: ControllerSupport;
  completion_status?: CompletionStatus;
}

export interface LibraryPayload {
  series: Series[];
  games: Game[];
  categories: Category[];
  category_items: CategoryItem[];
  emulators: Emulator[];
  blacklist: BlacklistedItem[];
  settings: AppSettings;
  sync_status: SyncStatus;
  banner_summary?: BannerManifestSummary | null;
}

export interface LibraryFilterState {
  search_query: string;
  show_installed: boolean;
  show_uninstalled: boolean;
  controller_mode: ControllerFilterMode;
  sources: LauncherType[];
  platforms: string[];
  generation_ids: string[];
  edition_tags: EditionTag[];
  completion_statuses: CompletionStatus[];
  favorites_only: boolean;
  show_hidden: boolean;
  visibility_mode?: VisibilityFilterMode;
  metadata_filter?: MetadataDevFilter;
  category_id: string | null;
  sort_by: LibrarySortField;
  view_mode: LibraryViewMode;
}
