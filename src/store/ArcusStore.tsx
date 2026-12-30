import React, {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import type {
  AppSettings,
  AppUpdateInfo,
  BannerManifest,
  BlacklistedItem,
  BlacklistGameEntry,
  BlacklistSourceType,
  BulkSelectedMetadataRequest,
  BulkUpdateGamesRequest,
  Category,
  CategoryItem,
  CompletionStatus,
  ControllerFilterMode,
  CoverAspectRatio,
  CoverFitMode,
  EditionTag,
  Emulator,
  Game,
  LauncherType,
  LibraryFilterState,
  LibrarySortField,
  LibraryViewMode,
  MetadataSourceId,
  ParsedShortcutItem,
  Series,
  SidebarLayoutSettings,
  StoreLauncherType,
  StoreSyncStatus,
  SyncStatus,
  VisibilityFilterMode,
} from '../types/arcus';
import { arcusApi, isTauriRuntime } from '../lib/api';
import {
  compareNamesAZ,
  DEFAULT_COLLECTION_VISIBILITY,
  DEFAULT_GENERATIONS,
  DEFAULT_METADATA_SOURCES,
  DEFAULT_SIDEBAR_LAYOUT,
  DEFAULT_SOURCE_METADATA_ROUTES,
  ensureCollectionSuffix,
  evaluateSmartCategory,
  LAUNCHER_LABELS,
  METADATA_ROUTING_KEYS,
  normalizeControllerSupport,
  STORE_LAUNCHERS,
  toSmartTitleCase,
} from '../lib/format';

export type ActiveView =
  | 'library'
  | 'home'
  | 'series'
  | 'series_hub'
  | 'game_detail'
  | 'settings';

export type SettingsTab =
  | 'general'
  | 'appearance'
  | 'stores'
  | 'emulators'
  | 'metadata'
  | 'collections'
  | 'generations'
  | 'data';

export type ActiveModal =
  | { type: 'none' }
  | { type: 'edit_game'; gameId: string }
  | { type: 'bulk_edit_games'; gameIds: string[] }
  | { type: 'bulk_search_metadata'; gameIds: string[]; fromSeries?: boolean }
  | { type: 'merge_games'; gameIds: string[] }
  | { type: 'edit_series'; seriesId: string }
  | { type: 'add_manual_game' }
  | { type: 'create_sub_series'; parentSeriesId: string }
  | { type: 'search_metadata'; gameId: string; initialSource: MetadataSourceId }
  | { type: 'shortcut_import'; items: ParsedShortcutItem[] }
  | { type: 'missing_files' }
  | { type: 'duplicate_finder' };

export type ContextMenuState =
  | { kind: 'game'; x: number; y: number; gameId: string }
  | { kind: 'series'; x: number; y: number; seriesId: string }
  | { kind: 'category'; x: number; y: number; categoryId: string };

export interface ToastMessage {
  id: string;
  message: string;
  tone: 'info' | 'success' | 'warning' | 'error';
}

export interface PendingViewScrollRestore {
  view: ActiveView;
  seriesId: string | null;
  scrollTop: number;
}

interface NavEntry {
  view: ActiveView;
  selectedGameId: string | null;
  selectedSeriesId: string | null;
  seriesHubCategoryId?: string | null;
  seriesHubFilters?: LibraryFilterState | null;
  seriesHubShowHidden?: boolean;
  activeSettingsTab: SettingsTab;
  libraryScrollTop: number;
  scrollTop?: number;
}

function makeEmptyStores(): AppSettings['stores'] {
  return {
    steam: { enabled: false, connected: false, last_synced_at: null, last_game_count: 0 },
    epic: { enabled: false, connected: false, last_synced_at: null, last_game_count: 0 },
    gog: { enabled: false, connected: false, last_synced_at: null, last_game_count: 0 },
    ea: { enabled: false, connected: false, last_synced_at: null, last_game_count: 0 },
    xbox: { enabled: false, connected: false, last_synced_at: null, last_game_count: 0 },
    ubisoft: { enabled: false, connected: false, last_synced_at: null, last_game_count: 0 },
  };
}

const DEFAULT_SETTINGS: AppSettings = {
  library_view_mode: 'series_merged',
  close_to_tray: true,
  start_with_windows: false,
  start_minimized: false,
  auto_daily_backup: false,
  saved_library_filters_json: null,
  on_game_launch: 'minimize_to_tray',
  restore_after_game_exit: true,
  gog_launch_via_galaxy: false,
  skip_game_launchers: true,
  cover_aspect_ratio: 'igdb',
  cover_fit_mode: 'auto',
  dim_uninstalled_games: true,
  show_collection_stack_edge: true,
  show_collection_game_count: true,
  show_platform_banners: true,
  enabled_banner_platforms: [],
  sidebar_collapsed: false,
  selected_platform_banners: {},
  custom_platform_banners: {},
  poster_zoom: 165,
  metadata_sources: DEFAULT_METADATA_SOURCES,
  source_metadata_routes: DEFAULT_SOURCE_METADATA_ROUTES,
  generations: DEFAULT_GENERATIONS,
  sidebar_layout: DEFAULT_SIDEBAR_LAYOUT,
  collection_visibility: DEFAULT_COLLECTION_VISIBILITY,
  stores: makeEmptyStores(),
  has_igdb_credentials: false,
  has_steamgriddb_key: false,
};

const EMPTY_SYNC_STATUS: SyncStatus = {
  is_syncing: false,
  active_store: null,
  stores: {},
};

const DEFAULT_FILTERS: LibraryFilterState = {
  search_query: '',
  show_installed: true,
  show_uninstalled: true,
  controller_mode: 'both',
  sources: [],
  platforms: [],
  generation_ids: [],
  completion_statuses: [],
  edition_tags: [],
  favorites_only: false,
  show_hidden: false,
  visibility_mode: 'visible',
  metadata_filter: 'all',
  category_id: null,
  sort_by: 'title',
  view_mode: 'series_merged',
};

interface PersistedLibraryFiltersPayload {
  filters: {
    visibility_mode: VisibilityFilterMode;
    platforms: string[];
    generation_ids: string[];
    edition_tags: EditionTag[];
    controller_mode: ControllerFilterMode;
    completion_statuses: CompletionStatus[];
    sources: LauncherType[];
  };
  sort_by: LibrarySortField;
  view_mode?: LibraryViewMode;
}

const VALID_VISIBILITY_MODES = new Set<VisibilityFilterMode>(['visible', 'hidden', 'both']);
const VALID_CONTROLLER_MODES = new Set<ControllerFilterMode>(['both', 'controller', 'km_only']);
const VALID_COMPLETION_STATUSES = new Set<CompletionStatus>(['unplayed', 'playing', 'completed']);
const VALID_EDITION_TAGS = new Set<EditionTag>(['remaster', 'remake']);
const VALID_SORT_FIELDS = new Set<LibrarySortField>([
  'title',
  'release_date_desc',
  'release_date_asc',
  'recently_added',
  'recently_played',
]);
const VALID_VIEW_MODES = new Set<LibraryViewMode>(['series_merged', 'flat']);
const VALID_LAUNCHER_TYPES = new Set<LauncherType>([
  'steam',
  'epic',
  'gog',
  'ea',
  'xbox',
  'ubisoft',
  'emulator',
  'custom',
]);

function buildPersistedFiltersJson(f: LibraryFilterState): string {
  const visMode: VisibilityFilterMode =
    f.visibility_mode && VALID_VISIBILITY_MODES.has(f.visibility_mode)
      ? f.visibility_mode
      : f.show_hidden
        ? 'both'
        : 'visible';
  const payload: PersistedLibraryFiltersPayload = {
    filters: {
      visibility_mode: visMode,
      platforms: Array.isArray(f.platforms) ? f.platforms : [],
      generation_ids: Array.isArray(f.generation_ids) ? f.generation_ids : [],
      edition_tags: Array.isArray(f.edition_tags) ? f.edition_tags : [],
      controller_mode: f.controller_mode,
      completion_statuses: Array.isArray(f.completion_statuses)
        ? f.completion_statuses.filter((s) => VALID_COMPLETION_STATUSES.has(s))
        : [],
      sources: Array.isArray(f.sources) ? f.sources : [],
    },
    sort_by: VALID_SORT_FIELDS.has(f.sort_by) ? f.sort_by : 'title',
  };
  return JSON.stringify(payload);
}

function parsePersistedFilters(
  rawJson: string | null | undefined,
  validGenerationIds: Set<string>,
  fallbackViewMode: LibraryViewMode
): Partial<LibraryFilterState> | null {
  if (!rawJson || typeof rawJson !== 'string') return null;
  let parsed: unknown;
  try {
    parsed = JSON.parse(rawJson);
  } catch {
    return null;
  }
  if (!parsed || typeof parsed !== 'object') return null;
  const obj = parsed as Partial<PersistedLibraryFiltersPayload>;
  const rawF = obj.filters && typeof obj.filters === 'object' ? obj.filters : undefined;

  const visMode: VisibilityFilterMode =
    rawF?.visibility_mode && VALID_VISIBILITY_MODES.has(rawF.visibility_mode)
      ? rawF.visibility_mode
      : 'visible';
  const controllerMode: ControllerFilterMode =
    rawF?.controller_mode && VALID_CONTROLLER_MODES.has(rawF.controller_mode)
      ? rawF.controller_mode
      : 'both';
  const platforms = Array.isArray(rawF?.platforms)
    ? rawF.platforms.filter((p): p is string => typeof p === 'string' && p.length > 0)
    : [];
  const generation_ids = Array.isArray(rawF?.generation_ids)
    ? rawF.generation_ids.filter(
        (id): id is string => typeof id === 'string' && validGenerationIds.has(id)
      )
    : [];
  const edition_tags = Array.isArray(rawF?.edition_tags)
    ? rawF.edition_tags.filter(
        (t): t is EditionTag => typeof t === 'string' && VALID_EDITION_TAGS.has(t as EditionTag)
      )
    : [];
  const completion_statuses = Array.isArray(rawF?.completion_statuses)
    ? rawF.completion_statuses.filter(
        (s): s is CompletionStatus =>
          typeof s === 'string' && VALID_COMPLETION_STATUSES.has(s as CompletionStatus)
      )
    : [];
  const sources = Array.isArray(rawF?.sources)
    ? rawF.sources.filter(
        (s): s is LauncherType => typeof s === 'string' && VALID_LAUNCHER_TYPES.has(s as LauncherType)
      )
    : [];
  const sort_by: LibrarySortField =
    obj.sort_by && VALID_SORT_FIELDS.has(obj.sort_by) ? obj.sort_by : 'title';
  const view_mode: LibraryViewMode =
    obj.view_mode && VALID_VIEW_MODES.has(obj.view_mode) ? obj.view_mode : fallbackViewMode;

  return {
    visibility_mode: visMode,
    show_hidden: visMode === 'hidden' || visMode === 'both',
    platforms,
    generation_ids,
    edition_tags,
    controller_mode: controllerMode,
    completion_statuses,
    sources,
    sort_by,
    view_mode,
    search_query: '',
    metadata_filter: 'all',
  };
}

function normalizeGame(g: Game): Game {
  const rawStatus = g.completion_status as string;
  const completion_status: CompletionStatus =
    rawStatus === 'dropped' || !VALID_COMPLETION_STATUSES.has(rawStatus as CompletionStatus)
      ? 'unplayed'
      : g.completion_status;
  return {
    ...g,
    completion_status,
    controller_support: normalizeControllerSupport(g.controller_support),
    sources: g.sources ?? [],
  };
}

function normalizeSettings(incoming: AppSettings | undefined): AppSettings {
  if (!incoming) return DEFAULT_SETTINGS;
  const stores = makeEmptyStores();
  for (const key of STORE_LAUNCHERS) {
    if (incoming.stores?.[key]) {
      stores[key] = { ...stores[key], ...incoming.stores[key] };
    }
  }
  const metadataSources =
    Array.isArray(incoming.metadata_sources) && incoming.metadata_sources.length > 0
      ? incoming.metadata_sources
      : DEFAULT_METADATA_SOURCES;

  const sourceMetadataRoutes = { ...DEFAULT_SOURCE_METADATA_ROUTES };
  if (incoming.source_metadata_routes) {
    for (const key of METADATA_ROUTING_KEYS) {
      if (incoming.source_metadata_routes[key]) {
        const merged = {
          ...DEFAULT_SOURCE_METADATA_ROUTES[key],
          ...incoming.source_metadata_routes[key],
        };
        if (!merged.logo_artwork) {
          merged.logo_artwork = 'steamgriddb';
        }
        sourceMetadataRoutes[key] = merged;
      }
    }
  }

  const generations =
    Array.isArray(incoming.generations) && incoming.generations.length > 0
      ? incoming.generations
      : DEFAULT_GENERATIONS;

  const rawLayout = incoming.sidebar_layout;
  const sidebarLayout: SidebarLayoutSettings = rawLayout
    ? {
        nav_order:
          Array.isArray(rawLayout.nav_order) && rawLayout.nav_order.length > 0
            ? rawLayout.nav_order
            : [...DEFAULT_SIDEBAR_LAYOUT.nav_order],
        hidden_nav: Array.isArray(rawLayout.hidden_nav) ? rawLayout.hidden_nav : [],
        categories_order: Array.isArray(rawLayout.categories_order)
          ? rawLayout.categories_order
          : [],
        hidden_categories: Array.isArray(rawLayout.hidden_categories)
          ? rawLayout.hidden_categories
          : [],
        show_categories_section:
          typeof rawLayout.show_categories_section === 'boolean'
            ? rawLayout.show_categories_section
            : true,
        sources_order:
          Array.isArray(rawLayout.sources_order) && rawLayout.sources_order.length > 0
            ? rawLayout.sources_order
            : [...DEFAULT_SIDEBAR_LAYOUT.sources_order],
        hidden_sources: Array.isArray(rawLayout.hidden_sources) ? rawLayout.hidden_sources : [],
        show_sources_section:
          typeof rawLayout.show_sources_section === 'boolean'
            ? rawLayout.show_sources_section
            : true,
      }
    : DEFAULT_SIDEBAR_LAYOUT;

  return {
    ...DEFAULT_SETTINGS,
    ...incoming,
    start_minimized: Boolean(incoming.start_minimized),
    auto_daily_backup: Boolean(incoming.auto_daily_backup),
    saved_library_filters_json:
      typeof incoming.saved_library_filters_json === 'string'
        ? incoming.saved_library_filters_json
        : null,
    metadata_sources: metadataSources,
    source_metadata_routes: sourceMetadataRoutes,
    generations,
    sidebar_layout: sidebarLayout,
    collection_visibility: {
      ...DEFAULT_COLLECTION_VISIBILITY,
      ...(incoming.collection_visibility ?? {}),
      min_games_for_collection: Math.max(
        2,
        Number(incoming.collection_visibility?.min_games_for_collection) || 2
      ),
      category_overrides: {
        ...(incoming.collection_visibility?.category_overrides ?? {}),
      },
    },
    stores,
    enabled_banner_platforms: Array.isArray(incoming.enabled_banner_platforms)
      ? incoming.enabled_banner_platforms
      : [],
    gog_launch_via_galaxy: Boolean(incoming.gog_launch_via_galaxy),
    skip_game_launchers:
      typeof incoming.skip_game_launchers === 'boolean' ? incoming.skip_game_launchers : true,
    restore_after_game_exit:
      typeof incoming.restore_after_game_exit === 'boolean'
        ? incoming.restore_after_game_exit
        : true,
    cover_aspect_ratio: 'igdb',
    cover_fit_mode:
      incoming.cover_fit_mode === 'auto' ||
      incoming.cover_fit_mode === 'cover' ||
      incoming.cover_fit_mode === 'contain' ||
      incoming.cover_fit_mode === 'fill'
        ? incoming.cover_fit_mode
        : 'auto',
    dim_uninstalled_games:
      typeof incoming.dim_uninstalled_games === 'boolean'
        ? incoming.dim_uninstalled_games
        : true,
    show_collection_stack_edge:
      typeof incoming.show_collection_stack_edge === 'boolean'
        ? incoming.show_collection_stack_edge
        : true,
    show_collection_game_count:
      typeof incoming.show_collection_game_count === 'boolean'
        ? incoming.show_collection_game_count
        : true,
    sidebar_collapsed: Boolean(incoming.sidebar_collapsed),
    selected_platform_banners: incoming.selected_platform_banners ?? {},
    custom_platform_banners: incoming.custom_platform_banners ?? {},
  };
}

const EMPTY_BANNER_MAP: Record<string, string> = {};

const STARTUP_CACHE_KEY = 'arcus_startup_cache_v1';

interface StartupCacheSnapshot {
  games: Game[];
  series: Series[];
  categories: Category[];
  category_items: CategoryItem[];
  settings: AppSettings;
  bannerManifest: BannerManifest | null;
}

function readStartupCache(): StartupCacheSnapshot | null {
  if (!isTauriRuntime()) return null;
  try {
    const raw = window.localStorage.getItem(STARTUP_CACHE_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as Partial<StartupCacheSnapshot>;
    if (!parsed || typeof parsed !== 'object' || !Array.isArray(parsed.games)) {
      return null;
    }
    return {
      games: parsed.games.map(normalizeGame),
      series: Array.isArray(parsed.series) ? parsed.series : [],
      categories: Array.isArray(parsed.categories) ? parsed.categories : [],
      category_items: Array.isArray(parsed.category_items) ? parsed.category_items : [],
      settings: normalizeSettings(parsed.settings),
      bannerManifest: parsed.bannerManifest ?? null,
    };
  } catch {
    return null;
  }
}

function writeStartupCache(snapshot: StartupCacheSnapshot): void {
  if (!isTauriRuntime()) return;
  try {
    window.localStorage.setItem(STARTUP_CACHE_KEY, JSON.stringify(snapshot));
  } catch (err) {
    const isQuotaError =
      err instanceof DOMException &&
      (err.name === 'QuotaExceededError' ||
        err.name === 'NS_ERROR_DOM_QUOTA_REACHED' ||
        err.code === 22 ||
        err.code === 1014);
    if (isQuotaError) {
      try {
        const compact: StartupCacheSnapshot = {
          ...snapshot,
          games: snapshot.games.map((g) => ({
            ...g,
            description: null,
            metadata_json: null,
          })),
        };
        window.localStorage.setItem(STARTUP_CACHE_KEY, JSON.stringify(compact));
      } catch {
        try {
          window.localStorage.removeItem(STARTUP_CACHE_KEY);
        } catch {
          // Ignore storage removal errors
        }
      }
    }
  }
}

interface NavState {
  entries: NavEntry[];
  index: number;
}

/** Cycle-safe BFS collecting rootId and all descendant series IDs (FE2-03). */
function collectSeriesSubtreeIds(rootId: string, allSeries: Series[]): Set<string> {
  const childrenByParent = new Map<string, string[]>();
  for (const s of allSeries) {
    if (s.parent_series_id) {
      const list = childrenByParent.get(s.parent_series_id);
      if (list) list.push(s.id);
      else childrenByParent.set(s.parent_series_id, [s.id]);
    }
  }
  const visited = new Set<string>([rootId]);
  const queue: string[] = [rootId];
  while (queue.length > 0) {
    const current = queue.shift()!;
    const kids = childrenByParent.get(current);
    if (!kids) continue;
    for (const kid of kids) {
      if (!visited.has(kid)) {
        visited.add(kid);
        queue.push(kid);
      }
    }
  }
  return visited;
}

/** Shallowly merge settings patches, preserving sibling store keys (CONF-01). */
function mergeSettingsPatch(
  base: Partial<AppSettings>,
  incoming: Partial<AppSettings>
): Partial<AppSettings> {
  const merged: Partial<AppSettings> = { ...base, ...incoming };
  if (base.stores && incoming.stores) {
    const stores = { ...base.stores } as Record<string, Record<string, unknown>>;
    for (const [k, v] of Object.entries(incoming.stores)) {
      stores[k] = {
        ...(stores[k] ?? {}),
        ...(v as unknown as Record<string, unknown>),
      };
    }
    merged.stores = stores as unknown as AppSettings['stores'];
  }
  return merged;
}

/** Apply a partial settings patch onto a full AppSettings snapshot safely (CONF-01). */
function applySettingsPatch(
  current: AppSettings,
  patch: Partial<AppSettings>
): AppSettings {
  const next: AppSettings = { ...current, ...patch };
  if (patch.stores) {
    const stores = { ...current.stores } as Record<string, Record<string, unknown>>;
    for (const [k, v] of Object.entries(patch.stores)) {
      stores[k] = {
        ...(stores[k] ?? {}),
        ...(v as unknown as Record<string, unknown>),
      };
    }
    next.stores = stores as unknown as AppSettings['stores'];
  }
  return next;
}

interface SyncContextValue {
  syncStatus: SyncStatus;
  triggerSync: (target: LauncherType | 'all', includeOwned?: boolean) => Promise<void>;
  cancelSync: () => Promise<void>;
}

interface ContextMenuContextValue {
  contextMenu: ContextMenuState | null;
  openContextMenu: (x: number, y: number, gameId: string) => void;
  openSeriesContextMenu: (x: number, y: number, seriesId: string) => void;
  closeContextMenu: () => void;
}

interface BannerSettingsContextValue {
  showPlatformBanners: boolean;
  bannerManifest: BannerManifest | null;
  selectedPlatformBanners: Record<string, string>;
  customPlatformBanners: Record<string, string>;
  coverAspectRatio: CoverAspectRatio;
  coverFitMode: CoverFitMode;
  dimUninstalledGames: boolean;
  showCollectionStackEdge: boolean;
  showCollectionGameCount: boolean;
}

interface ToastsContextValue {
  toasts: ToastMessage[];
  pushToast: (
    message: string,
    tone?: ToastMessage['tone'],
    options?: { silent?: boolean }
  ) => void;
  dismissToast: (id: string) => void;
}

interface CollectionDropHoverContextValue {
  hoveredCollectionDropId: string | null;
  setHoveredCollectionDropId: (id: string | null) => void;
}

interface ArcusCoreContextValue {
  // Hydration status
  isLoading: boolean;
  loadError: string | null;

  // Navigation & history
  activeView: ActiveView;
  selectedGameId: string | null;
  selectedSeriesId: string | null;
  seriesHubCategoryId: string | null;
  seriesHubFilters: LibraryFilterState | null;
  seriesHubShowHidden: boolean;
  setSeriesHubShowHidden: (show: boolean) => void;
  seriesListShowHidden: boolean;
  setSeriesListShowHidden: (show: boolean) => void;
  isPreviousViewSeriesHub: (seriesId: string, parentSeriesId?: string | null) => boolean;
  activeSettingsTab: SettingsTab;
  setActiveSettingsTab: (tab: SettingsTab) => void;
  settingsModalOpen: boolean;
  openSettingsModal: (tab?: SettingsTab) => void;
  closeSettingsModal: () => void;
  devMode: boolean;
  toggleDevMode: () => void;
  canGoBack: boolean;
  canGoForward: boolean;
  goBack: () => void;
  goForward: () => void;
  libraryScrollTopRef: React.MutableRefObject<number>;
  pendingLibraryScrollRestore: number | null;
  clearPendingLibraryScrollRestore: () => void;
  viewScrollTopRef: React.MutableRefObject<number>;
  pendingViewScrollRestore: PendingViewScrollRestore | null;
  clearPendingViewScrollRestore: () => void;

  navigateLibrary: (opts?: { resetSource?: boolean; resetCategory?: boolean; favoritesOnly?: boolean }) => void;
  navigateSeriesList: () => void;
  navigateSeriesHub: (
    seriesId: string,
    categoryId?: string | null,
    filterSnapshot?: LibraryFilterState | null,
    showHidden?: boolean
  ) => void;
  clearSeriesHubCategory: () => void;
  navigateGameDetail: (gameId: string) => void;
  navigateSettings: (tab?: SettingsTab) => void;

  // Data (100% SQLite-backed)
  games: Game[];
  series: Series[];
  categories: Category[];
  categoryItems: CategoryItem[];
  emulators: Emulator[];
  blacklist: BlacklistedItem[];
  settings: AppSettings;
  bannerManifest: BannerManifest | null;
  refreshLibrary: () => Promise<void>;
  reloadLibrary: () => Promise<void>;
  refreshBannerManifest: () => Promise<void>;

  // Filters & Selection
  filters: LibraryFilterState;
  updateFilters: (patch: Partial<LibraryFilterState>) => void;
  resetFilters: (opts?: { includeSearch?: boolean }) => void;
  selectedKeys: string[];
  selectedGameIds: string[];
  expandSelectedGameIds: (keys?: string[], scopedGameIds?: string[]) => string[];
  toggleSelectKey: (key: string, opts?: { ctrl?: boolean; shift?: boolean; visibleKeys?: string[] }) => void;
  selectAllKeys: (keys: string[]) => void;
  clearSelection: () => void;

  // Modals / Remove Confirm
  activeModal: ActiveModal;
  setActiveModal: (modal: ActiveModal) => void;
  removeConfirm: { gameIds: string[] } | null;
  requestRemoveGames: (gameIds: string[]) => void;
  closeRemoveConfirm: () => void;

  // App Updates
  appUpdate: AppUpdateInfo | null;
  checkingUpdate: boolean;
  installingUpdate: boolean;
  checkForUpdates: (silent?: boolean) => Promise<void>;
  installAppUpdate: () => Promise<void>;

  // Derived helpers
  getSeriesMembers: (seriesId: string, includeSubSeries?: boolean) => Game[];
  getSubSeries: (parentId: string) => Series[];
  getGameCategoryIds: (gameId: string) => string[];
  getCategoryGames: (categoryId: string, includeHidden?: boolean) => Game[];
  isGameInstalled: (game: Game) => boolean;

  // Real IPC Mutations
  addManualGame: (input: { title: string; executablePath: string; launchArgs: string; platform: string }) => Promise<void>;
  updateGame: (game: Game, categoryIds?: string[]) => Promise<void>;
  bulkUpdateGames: (req: BulkUpdateGamesRequest) => Promise<boolean>;
  mergeGames: (
    primaryGameId: string,
    secondaryGameIds: string[],
    sourceLabels?: Record<string, string>
  ) => Promise<boolean>;
  splitGameSource: (sourceId: string) => Promise<string | null>;
  bulkUpdateMetadata: (
    targetKind: 'store' | 'platform',
    targetValue: string,
    overwriteArtwork: boolean
  ) => Promise<void>;
  bulkUpdateSelectedMetadata: (
    request: BulkSelectedMetadataRequest
  ) => Promise<StoreSyncStatus | null>;
  setGameStatus: (gameId: string, status: CompletionStatus) => Promise<void>;
  toggleHideGame: (gameIds: string[], hidden: boolean) => Promise<void>;
  hideSeries: (seriesId: string, hidden: boolean) => Promise<void>;
  removeOrBlacklistGames: (gameIds: string[], blacklist: boolean) => Promise<void>;
  restoreBlacklistedItem: (itemId: string) => Promise<void>;
  clearBlacklist: () => Promise<void>;
  recomputeGenerations: () => Promise<number>;

  createSeries: (name: string, parentSeriesId?: string | null) => Promise<Series | null>;
  updateSeries: (seriesItem: Series, opts?: { markManualOverride?: boolean }) => Promise<void>;
  deleteSeries: (seriesId: string) => Promise<void>;
  deleteUnusedSeries: () => Promise<number>;
  unmergeSubSeries: (seriesId: string) => Promise<void>;
  moveGamesToSeries: (gameIds: string[], seriesId: string | null) => Promise<void>;
  reorderGameInSeries: (
    seriesId: string,
    draggedId: string,
    targetId: string,
    displayedOrderIds?: string[]
  ) => Promise<void>;
  reorderSubSeries: (parentSeriesId: string, orderedSubIds: string[]) => Promise<void>;

  updateSettings: (patch: Partial<AppSettings>) => Promise<void>;
  updateSettingsNow: (patch: Partial<AppSettings>) => Promise<AppSettings>;
  cancelPendingSaves: () => Promise<void>;
  registerBeforeExitFlush: (fn: () => Promise<void>) => () => void;
  toggleStoreEnabled: (store: StoreLauncherType, enabled: boolean) => Promise<void>;
  connectStore: (store: StoreLauncherType) => Promise<void>;
  disconnectStore: (store: StoreLauncherType) => Promise<void>;

  launchGame: (gameId: string, sourceId?: string) => Promise<void>;
  installGame: (gameId: string, sourceId?: string) => Promise<void>;
  uninstallGame: (gameId: string, sourceId?: string) => Promise<void>;
  openInstallFolder: (gameId: string, sourceId?: string) => Promise<void>;

  saveEmulator: (emu: Emulator) => Promise<void>;
  deleteEmulator: (emuId: string) => Promise<void>;
  scanEmulatorRoms: (emuId: string) => Promise<number>;
}

interface ArcusContextValue
  extends ArcusCoreContextValue,
    SyncContextValue,
    ContextMenuContextValue,
    ToastsContextValue {}

const ArcusCoreContext = createContext<ArcusCoreContextValue | null>(null);
const SyncContext = createContext<SyncContextValue | null>(null);
const ContextMenuContext = createContext<ContextMenuContextValue | null>(null);
const BannerSettingsContext = createContext<BannerSettingsContextValue | null>(null);
const ToastsContext = createContext<ToastsContextValue | null>(null);
const CollectionDropHoverContext = createContext<CollectionDropHoverContextValue | null>(null);

function errMessage(err: unknown): string {
  if (typeof err === 'string') return err;
  if (err && typeof err === 'object' && 'message' in err) {
    return String((err as { message: unknown }).message);
  }
  return String(err);
}

export function ArcusProvider({ children }: { children: React.ReactNode }) {
  const initialCacheRef = useRef<StartupCacheSnapshot | null | undefined>(undefined);
  if (initialCacheRef.current === undefined) {
    initialCacheRef.current = readStartupCache();
  }
  const initialCache = initialCacheRef.current;

  const [isLoading, setIsLoading] = useState(initialCache === null);
  const [loadError, setLoadError] = useState<string | null>(null);

  // Navigation history stack (consolidated atomically — FE2-06)
  const [navState, setNavState] = useState<NavState>({
    entries: [
      {
        view: 'library',
        selectedGameId: null,
        selectedSeriesId: null,
        activeSettingsTab: 'general',
        libraryScrollTop: 0,
      },
    ],
    index: 0,
  });
  const navStateRef = useRef<NavState>(navState);
  navStateRef.current = navState;
  const [seriesListShowHidden, setSeriesListShowHidden] = useState(false);
  const libraryScrollTopRef = useRef(0);
  const [pendingLibraryScrollRestore, setPendingLibraryScrollRestore] = useState<number | null>(null);
  const viewScrollTopRef = useRef(0);
  const [pendingViewScrollRestore, setPendingViewScrollRestore] =
    useState<PendingViewScrollRestore | null>(null);

  const currentNav = navState.entries[navState.index] ?? navState.entries[0];
  const activeView = currentNav.view;
  const selectedGameId = currentNav.selectedGameId;
  const selectedSeriesId = currentNav.selectedSeriesId;
  const seriesHubCategoryId = currentNav.seriesHubCategoryId ?? null;
  const seriesHubFilters = currentNav.seriesHubFilters ?? null;
  const seriesHubShowHidden = Boolean(currentNav.seriesHubShowHidden);
  const activeSettingsTab = currentNav.activeSettingsTab;

  // Real SQLite-backed state (seeded synchronously from startup cache when available)
  const [games, setGames] = useState<Game[]>(() => initialCache?.games ?? []);
  const [series, setSeries] = useState<Series[]>(() => initialCache?.series ?? []);
  const [categories, setCategories] = useState<Category[]>(() => initialCache?.categories ?? []);
  const [categoryItems, setCategoryItems] = useState<CategoryItem[]>(
    () => initialCache?.category_items ?? []
  );
  const [emulators, setEmulators] = useState<Emulator[]>([]);
  const [blacklist, setBlacklist] = useState<BlacklistedItem[]>([]);
  const [settings, setSettings] = useState<AppSettings>(
    () => initialCache?.settings ?? DEFAULT_SETTINGS
  );
  const [syncStatus, setSyncStatus] = useState<SyncStatus>(EMPTY_SYNC_STATUS);
  const [bannerManifest, setBannerManifest] = useState<BannerManifest | null>(
    () => initialCache?.bannerManifest ?? null
  );

  const [filters, setFilters] = useState<LibraryFilterState>(() => {
    if (!initialCache) return DEFAULT_FILTERS;
    const base: LibraryFilterState = {
      ...DEFAULT_FILTERS,
      view_mode: initialCache.settings.library_view_mode,
    };
    const validGenIds = new Set(initialCache.settings.generations.map((g) => g.id));
    const restored = parsePersistedFilters(
      initialCache.settings.saved_library_filters_json,
      validGenIds,
      initialCache.settings.library_view_mode
    );
    return restored ? { ...base, ...restored } : base;
  });
  const [selectedKeys, setSelectedKeys] = useState<string[]>([]);
  const [lastSelectedKey, setLastSelectedKey] = useState<string | null>(null);
  const [activeModal, setActiveModal] = useState<ActiveModal>({ type: 'none' });
  const [settingsModalOpen, setSettingsModalOpen] = useState(false);
  const [devMode, setDevMode] = useState(false);
  const [hoveredCollectionDropId, setHoveredCollectionDropId] = useState<string | null>(null);
  const [removeConfirm, setRemoveConfirm] = useState<{ gameIds: string[] } | null>(null);
  const [contextMenu, setContextMenu] = useState<ContextMenuState | null>(null);
  const [toasts, setToasts] = useState<ToastMessage[]>([]);
  const [appUpdate, setAppUpdate] = useState<AppUpdateInfo | null>(null);
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [installingUpdate, setInstallingUpdate] = useState(false);
  const [settingsLoadedFromBackend, setSettingsLoadedFromBackend] = useState(false);

  // Refs kept in sync every render so hot-path callbacks stay referentially stable
  const gamesRef = useRef<Game[]>(games);
  gamesRef.current = games;
  const seriesRef = useRef<Series[]>(series);
  seriesRef.current = series;
  const categoriesRef = useRef<Category[]>(categories);
  categoriesRef.current = categories;
  const categoryItemsRef = useRef<CategoryItem[]>(categoryItems);
  categoryItemsRef.current = categoryItems;
  const settingsRef = useRef<AppSettings>(settings);
  settingsRef.current = settings;
  const bannerManifestRef = useRef<BannerManifest | null>(bannerManifest);
  bannerManifestRef.current = bannerManifest;
  const selectedKeysRef = useRef<string[]>(selectedKeys);
  selectedKeysRef.current = selectedKeys;
  const lastSelectedKeyRef = useRef<string | null>(lastSelectedKey);
  lastSelectedKeyRef.current = lastSelectedKey;
  const lastSelectionActionRef = useRef<'select' | 'deselect'>('select');
  const activeViewRef = useRef<ActiveView>(activeView);
  activeViewRef.current = activeView;
  const selectedGameIdRef = useRef<string | null>(selectedGameId);
  selectedGameIdRef.current = selectedGameId;
  const selectedSeriesIdRef = useRef<string | null>(selectedSeriesId);
  selectedSeriesIdRef.current = selectedSeriesId;
  const filtersRef = useRef<LibraryFilterState>(filters);
  filtersRef.current = filters;
  const syncStatusRef = useRef<SyncStatus>(syncStatus);
  syncStatusRef.current = syncStatus;
  const hasHydratedFiltersRef = useRef(false);
  const userMutatedFiltersRef = useRef(false);
  const lastSavedFiltersJsonRef = useRef<string | null>(
    initialCache?.settings.saved_library_filters_json ?? null
  );
  const filterSaveTimerRef = useRef<number | null>(null);
  const settingsSaveTimerRef = useRef<number | null>(null);
  const pendingSettingsPatchRef = useRef<Partial<AppSettings> | null>(null);
  const settingsSaveInFlightRef = useRef<Promise<void> | null>(null);
  const settingsEpochRef = useRef<number>(0);
  const beforeExitCallbacksRef = useRef<Set<() => Promise<void>>>(new Set());
  const mutationVersionRef = useRef<number>(0);
  const inFlightMutationsRef = useRef<number>(0);
  const hasOpenModal = activeModal.type !== 'none' || removeConfirm !== null || settingsModalOpen;
  const hasOpenModalRef = useRef<boolean>(hasOpenModal);
  hasOpenModalRef.current = hasOpenModal;
  const lastReconcileRef = useRef<number>(0);

  const refreshInFlightRef = useRef<Promise<void> | null>(null);
  const refreshQueuedRef = useRef(false);

  useEffect(() => {
    if (hasOpenModal) {
      setContextMenu(null);
    }
  }, [hasOpenModal]);

  const pushToast = useCallback(
    (
      message: string,
      tone: ToastMessage['tone'] = 'info',
      options?: { silent?: boolean }
    ) => {
      if (options?.silent) return;
      const id = `toast-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`;
      setToasts((prev) => [...prev.slice(-3), { id, message, tone }]);
      window.setTimeout(() => {
        setToasts((prev) => prev.filter((t) => t.id !== id));
      }, tone === 'error' ? 5500 : 3200);
    },
    []
  );

  const dismissToast = useCallback((id: string) => {
    setToasts((prev) => prev.filter((t) => t.id !== id));
  }, []);

  const refreshLibrary = useCallback(async () => {
    if (!isTauriRuntime()) {
      setSettingsLoadedFromBackend(true);
      setIsLoading(false);
      return;
    }
    if (refreshInFlightRef.current) {
      refreshQueuedRef.current = true;
      return refreshInFlightRef.current;
    }
    const run = async () => {
      try {
        do {
          refreshQueuedRef.current = false;
          const startVersion = mutationVersionRef.current;
          const payload = await arcusApi.loadLibrary();
          // Discard stale snapshot if an optimistic local mutation is in flight or committed mid-flight (CONF-14, FE-05)
          if (inFlightMutationsRef.current > 0 || mutationVersionRef.current !== startVersion) {
            if (inFlightMutationsRef.current > 0) {
              await new Promise<void>((resolve) => window.setTimeout(resolve, 50));
            }
            refreshQueuedRef.current = true;
            continue;
          }
          const normGames = (payload.games ?? []).map(normalizeGame);
          const nextSeries = payload.series ?? [];
          const nextCategories = payload.categories ?? [];
          const nextCategoryItems = payload.category_items ?? [];
          setGames(normGames);
          setSeries(nextSeries);
          setCategories(nextCategories);
          setCategoryItems(nextCategoryItems);
          setEmulators(payload.emulators ?? []);
          setBlacklist(payload.blacklist ?? []);
          const normSettings = normalizeSettings(payload.settings);
          const hasLocalSettingsSaveActive =
            settingsSaveTimerRef.current !== null ||
            settingsSaveInFlightRef.current !== null ||
            pendingSettingsPatchRef.current !== null;
          let mergedSettings: AppSettings;
          if (hasLocalSettingsSaveActive) {
            const current = settingsRef.current;
            const mergedStores = { ...current.stores };
            for (const key of STORE_LAUNCHERS) {
              if (normSettings.stores?.[key]) {
                mergedStores[key] = {
                  ...(mergedStores[key] ?? normSettings.stores[key]!),
                  connected: normSettings.stores[key]!.connected,
                  last_synced_at: normSettings.stores[key]!.last_synced_at,
                  last_game_count: normSettings.stores[key]!.last_game_count,
                };
              }
            }
            mergedSettings = {
              ...current,
              stores: mergedStores,
              has_igdb_credentials: normSettings.has_igdb_credentials,
              has_steamgriddb_key: normSettings.has_steamgriddb_key,
            };
          } else {
            mergedSettings = normSettings;
          }
          setSettings(mergedSettings);
          settingsRef.current = mergedSettings;
          if (!hasHydratedFiltersRef.current && !mergedSettings.saved_library_filters_json) {
            setFilters((f) => ({ ...f, view_mode: mergedSettings.library_view_mode }));
          }
          setSettingsLoadedFromBackend(true);
          if (payload.sync_status) {
            const incoming = payload.sync_status;
            setSyncStatus((prev) => {
              const mergedStores: Record<string, StoreSyncStatus> = { ...incoming.stores };
              let hasCancelling = false;
              for (const [storeKey, prevEntry] of Object.entries(prev.stores)) {
                const nextEntry = mergedStores[storeKey];
                if (
                  prevEntry.phase === 'cancelling' &&
                  prevEntry.is_running &&
                  nextEntry?.is_running &&
                  nextEntry.phase !== 'cancelled' &&
                  nextEntry.phase !== 'complete' &&
                  nextEntry.phase !== 'error'
                ) {
                  mergedStores[storeKey] = {
                    ...nextEntry,
                    phase: 'cancelling',
                    is_running: true,
                  };
                  hasCancelling = true;
                }
              }
              if (!hasCancelling) {
                return incoming;
              }
              return {
                ...incoming,
                is_syncing: true,
                active_store: incoming.active_store ?? prev.active_store,
                stores: mergedStores,
              };
            });
          }
          setLoadError(null);
          writeStartupCache({
            games: normGames,
            series: nextSeries,
            categories: nextCategories,
            category_items: nextCategoryItems,
            settings: mergedSettings,
            bannerManifest: bannerManifestRef.current,
          });
        } while (refreshQueuedRef.current);
      } catch (err) {
        const msg = errMessage(err);
        setLoadError(msg);
        pushToast(`Failed to load library: ${msg}`, 'error');
      } finally {
        refreshInFlightRef.current = null;
        refreshQueuedRef.current = false;
        setIsLoading(false);
      }
    };
    const promise = run();
    refreshInFlightRef.current = promise;
    return promise;
  }, [pushToast]);

  const enqueueSettingsSave = useCallback(
    (patch: Partial<AppSettings>): Promise<void> => {
      pendingSettingsPatchRef.current = pendingSettingsPatchRef.current
        ? mergeSettingsPatch(pendingSettingsPatchRef.current, patch)
        : { ...patch };
      if (!isTauriRuntime()) return Promise.resolve();
      if (settingsSaveInFlightRef.current) return settingsSaveInFlightRef.current;
      const drain = async () => {
        try {
          while (pendingSettingsPatchRef.current !== null) {
            const epoch = settingsEpochRef.current;
            const nextPatch = pendingSettingsPatchRef.current;
            pendingSettingsPatchRef.current = null;
            try {
              const saved = await arcusApi.patchAppSettings(nextPatch);
              if (settingsEpochRef.current !== epoch) {
                continue;
              }
              const norm = normalizeSettings(saved);
              const finalSettings = pendingSettingsPatchRef.current
                ? applySettingsPatch(norm, pendingSettingsPatchRef.current)
                : norm;
              settingsRef.current = finalSettings;
              setSettings(finalSettings);
            } catch (err) {
              if (settingsEpochRef.current !== epoch) {
                continue;
              }
              pushToast(`Failed to save settings: ${errMessage(err)}`, 'error');
              // Refresh authoritative settings so optimistic state does not stay drifted (FE-04)
              try {
                const fresh = await arcusApi.loadLibrary();
                if (settingsEpochRef.current === epoch && fresh?.settings) {
                  const norm = normalizeSettings(fresh.settings);
                  const finalSettings = pendingSettingsPatchRef.current
                    ? applySettingsPatch(norm, pendingSettingsPatchRef.current)
                    : norm;
                  settingsRef.current = finalSettings;
                  setSettings(finalSettings);
                }
              } catch {
                // Best-effort rollback refresh
              }
            }
          }
        } finally {
          settingsSaveInFlightRef.current = null;
        }
      };
      const promise = drain();
      settingsSaveInFlightRef.current = promise;
      return promise;
    },
    [pushToast]
  );

  const scheduleSettingsSave = useCallback(
    (patch: Partial<AppSettings>) => {
      pendingSettingsPatchRef.current = pendingSettingsPatchRef.current
        ? mergeSettingsPatch(pendingSettingsPatchRef.current, patch)
        : { ...patch };
      if (!isTauriRuntime()) return;
      if (settingsSaveTimerRef.current !== null) {
        window.clearTimeout(settingsSaveTimerRef.current);
      }
      settingsSaveTimerRef.current = window.setTimeout(() => {
        settingsSaveTimerRef.current = null;
        if (pendingSettingsPatchRef.current !== null) {
          const toFlush = pendingSettingsPatchRef.current;
          pendingSettingsPatchRef.current = null;
          void enqueueSettingsSave(toFlush);
        }
      }, 120);
    },
    [enqueueSettingsSave]
  );

  const flushPendingSettingsSave = useCallback(() => {
    if (settingsSaveTimerRef.current !== null) {
      window.clearTimeout(settingsSaveTimerRef.current);
      settingsSaveTimerRef.current = null;
    }
    if (pendingSettingsPatchRef.current !== null) {
      const toFlush = pendingSettingsPatchRef.current;
      pendingSettingsPatchRef.current = null;
      void enqueueSettingsSave(toFlush);
    }
  }, [enqueueSettingsSave]);

  const flushPendingSettingsSaveAsync = useCallback(async () => {
    if (settingsSaveTimerRef.current !== null) {
      window.clearTimeout(settingsSaveTimerRef.current);
      settingsSaveTimerRef.current = null;
    }
    while (pendingSettingsPatchRef.current !== null || settingsSaveInFlightRef.current !== null) {
      if (pendingSettingsPatchRef.current !== null) {
        const toFlush = pendingSettingsPatchRef.current;
        pendingSettingsPatchRef.current = null;
        await enqueueSettingsSave(toFlush).catch(() => {});
      } else if (settingsSaveInFlightRef.current) {
        await settingsSaveInFlightRef.current.catch(() => {});
      }
    }
  }, [enqueueSettingsSave]);

  const cancelPendingSaves = useCallback(async (): Promise<void> => {
    settingsEpochRef.current += 1;
    if (settingsSaveTimerRef.current !== null) {
      window.clearTimeout(settingsSaveTimerRef.current);
      settingsSaveTimerRef.current = null;
    }
    if (filterSaveTimerRef.current !== null) {
      window.clearTimeout(filterSaveTimerRef.current);
      filterSaveTimerRef.current = null;
    }
    pendingSettingsPatchRef.current = null;
    lastSavedFiltersJsonRef.current = buildPersistedFiltersJson(filtersRef.current);
    if (settingsSaveInFlightRef.current) {
      await settingsSaveInFlightRef.current.catch(() => {});
    }
  }, []);

  const registerBeforeExitFlush = useCallback((fn: () => Promise<void>) => {
    beforeExitCallbacksRef.current.add(fn);
    return () => {
      beforeExitCallbacksRef.current.delete(fn);
    };
  }, []);

  const flushPendingFilterSave = useCallback(() => {
    if (filterSaveTimerRef.current !== null) {
      window.clearTimeout(filterSaveTimerRef.current);
      filterSaveTimerRef.current = null;
    }
    if (!hasHydratedFiltersRef.current) return;
    const latestJson = buildPersistedFiltersJson(filtersRef.current);
    if (latestJson === lastSavedFiltersJsonRef.current) return;
    lastSavedFiltersJsonRef.current = latestJson;
    settingsRef.current = {
      ...settingsRef.current,
      saved_library_filters_json: latestJson,
    };
    setSettings((prev) =>
      prev.saved_library_filters_json === latestJson
        ? prev
        : { ...prev, saved_library_filters_json: latestJson }
    );
    void enqueueSettingsSave({ saved_library_filters_json: latestJson });
  }, [enqueueSettingsSave]);

  // Hydrate persisted library filters ONCE after settings & generations have loaded
  useEffect(() => {
    if (hasHydratedFiltersRef.current) return;
    if (!settingsLoadedFromBackend) return;
    const validGenIds = new Set(settings.generations.map((g) => g.id));
    const restored = parsePersistedFilters(
      settings.saved_library_filters_json,
      validGenIds,
      settings.library_view_mode
    );
    hasHydratedFiltersRef.current = true;
    if (userMutatedFiltersRef.current) {
      // User edited filters/search before backend hydration finished; keep their edits
      lastSavedFiltersJsonRef.current = null;
      return;
    }
    if (restored) {
      const merged: LibraryFilterState = {
        ...filtersRef.current,
        ...restored,
      };
      lastSavedFiltersJsonRef.current = buildPersistedFiltersJson(merged);
      setFilters(merged);
    } else if (settings.saved_library_filters_json === null) {
      const resetState: LibraryFilterState = {
        ...DEFAULT_FILTERS,
        view_mode: settings.library_view_mode,
      };
      lastSavedFiltersJsonRef.current = buildPersistedFiltersJson(resetState);
      setFilters(resetState);
    } else {
      lastSavedFiltersJsonRef.current = buildPersistedFiltersJson(filtersRef.current);
    }
  }, [settingsLoadedFromBackend, settings.saved_library_filters_json, settings.generations, settings.library_view_mode]);

  // Persist library filters with 500ms debounce and flush on beforeunload / close
  useEffect(() => {
    if (!hasHydratedFiltersRef.current) return;
    const nextJson = buildPersistedFiltersJson(filters);
    if (nextJson === lastSavedFiltersJsonRef.current) return;

    if (filterSaveTimerRef.current !== null) {
      window.clearTimeout(filterSaveTimerRef.current);
    }
    filterSaveTimerRef.current = window.setTimeout(() => {
      filterSaveTimerRef.current = null;
      flushPendingFilterSave();
    }, 500);

    return () => {
      if (filterSaveTimerRef.current !== null) {
        window.clearTimeout(filterSaveTimerRef.current);
        filterSaveTimerRef.current = null;
      }
    };
  }, [
    flushPendingFilterSave,
    filters.visibility_mode,
    filters.show_hidden,
    filters.platforms,
    filters.generation_ids,
    filters.edition_tags,
    filters.controller_mode,
    filters.completion_statuses,
    filters.sources,
    filters.sort_by,
  ]);

  useEffect(() => {
    const flushAllPending = () => {
      flushPendingFilterSave();
      flushPendingSettingsSave();
      for (const fn of beforeExitCallbacksRef.current) {
        void fn().catch(() => {});
      }
    };
    window.addEventListener('beforeunload', flushAllPending);

    const runAsyncFlush = async () => {
      flushPendingFilterSave();
      await Promise.allSettled([
        flushPendingSettingsSaveAsync(),
        ...Array.from(beforeExitCallbacksRef.current, (fn) => fn()),
      ]);
    };

    let cancelled = false;
    let unlistenClose: (() => void) | undefined;
    let unlistenFlush: (() => void) | undefined;
    if (isTauriRuntime()) {
      void getCurrentWindow()
        .onCloseRequested((event) => {
          if (settingsRef.current.close_to_tray) {
            event.preventDefault();
          }
          void runAsyncFlush();
        })
        .then((fn) => {
          if (cancelled) fn();
          else unlistenClose = fn;
        })
        .catch(() => {});

      void listen('arcus-flush-before-exit', async () => {
        try {
          await runAsyncFlush();
        } finally {
          await arcusApi.ackShutdownFlush().catch(() => {});
        }
      })
        .then((fn) => {
          if (cancelled) fn();
          else unlistenFlush = fn;
        })
        .catch(() => {});
    }

    return () => {
      cancelled = true;
      window.removeEventListener('beforeunload', flushAllPending);
      if (unlistenClose) unlistenClose();
      if (unlistenFlush) unlistenFlush();
    };
  }, [flushPendingFilterSave, flushPendingSettingsSave, flushPendingSettingsSaveAsync]);

  const refreshBannerManifest = useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      const manifest = await arcusApi.loadBannerManifest();
      bannerManifestRef.current = manifest;
      setBannerManifest(manifest);
      const cached = readStartupCache();
      if (cached) {
        writeStartupCache({ ...cached, bannerManifest: manifest });
      }
    } catch (err) {
      console.warn('[Arcus] Banner manifest load failed:', err);
    }
  }, []);

  const checkForUpdates = useCallback(
    async (silent = false) => {
      if (!isTauriRuntime()) return;
      setCheckingUpdate(true);
      try {
        const info = await arcusApi.checkAppUpdate();
        setAppUpdate(info);
        if (!silent) {
          if (info.update_available && info.latest_version) {
            pushToast(`Arcus ${info.latest_version} is available!`, 'info');
          } else {
            pushToast(`You're up to date (v${info.current_version})`, 'success');
          }
        }
      } catch (err) {
        if (!silent) {
          pushToast(`Update check failed: ${errMessage(err)}`, 'error');
        }
      } finally {
        setCheckingUpdate(false);
      }
    },
    [pushToast]
  );

  const installAppUpdate = useCallback(async () => {
    if (!appUpdate?.installer_download_url) {
      pushToast('No installer download URL available for this release', 'warning');
      return;
    }
    setInstallingUpdate(true);
    try {
      await arcusApi.installAppUpdate(appUpdate.installer_download_url);
      pushToast('Launching Arcus updater...', 'info');
    } catch (err) {
      pushToast(`Update install failed: ${errMessage(err)}`, 'error');
    } finally {
      setInstallingUpdate(false);
    }
  }, [appUpdate, pushToast]);

  useEffect(() => {
    void refreshLibrary();
    void refreshBannerManifest();
  }, [refreshLibrary, refreshBannerManifest]);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    const timer = window.setTimeout(() => {
      void checkForUpdates(true);
    }, 3000);
    return () => window.clearTimeout(timer);
  }, [checkForUpdates]);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    let unlistenAuth: (() => void) | undefined;
    let unlistenAuthError: (() => void) | undefined;
    let unlistenSync: (() => void) | undefined;
    let unlistenLibrary: (() => void) | undefined;
    let libraryDebounce: number | undefined;

    void listen<{ store: string; connected: boolean }>('store-auth-changed', (event) => {
      const { store, connected } = event.payload;
      const label = LAUNCHER_LABELS[store as LauncherType] ?? store;
      void refreshLibrary();
      pushToast(
        connected ? `Connected to ${label}` : `Signed out of ${label}`,
        connected ? 'success' : 'info'
      );
    })
      .then((fn) => {
        if (active) unlistenAuth = fn;
        else fn();
      })
      .catch(() => {});

    void listen<{ store: string; error: string }>('store-auth-error', (event) => {
      const { store, error } = event.payload;
      const label = LAUNCHER_LABELS[store as LauncherType] ?? store;
      pushToast(`${label} sign-in failed: ${error}`, 'error');
    })
      .then((fn) => {
        if (active) unlistenAuthError = fn;
        else fn();
      })
      .catch(() => {});

    void listen<StoreSyncStatus>('sync-progress', (event) => {
      const payload = event.payload;
      setSyncStatus((prev) => {
        const nextStores = { ...prev.stores, [payload.store]: payload };
        const runningEntry = Object.values(nextStores).find(
          (s) => s.is_running || s.phase === 'cancelling'
        );
        const isSyncing = Boolean(runningEntry);
        return {
          is_syncing: isSyncing,
          active_store: runningEntry ? runningEntry.store : isSyncing ? prev.active_store : null,
          stores: nextStores,
        };
      });
    })
      .then((fn) => {
        if (active) unlistenSync = fn;
        else fn();
      })
      .catch(() => {});

    void listen('library-updated', () => {
      if (libraryDebounce !== undefined) {
        window.clearTimeout(libraryDebounce);
      }
      libraryDebounce = window.setTimeout(() => {
        libraryDebounce = undefined;
        void refreshLibrary();
      }, 500);
    })
      .then((fn) => {
        if (active) unlistenLibrary = fn;
        else fn();
      })
      .catch(() => {});

    return () => {
      active = false;
      if (libraryDebounce !== undefined) window.clearTimeout(libraryDebounce);
      if (unlistenAuth) unlistenAuth();
      if (unlistenAuthError) unlistenAuthError();
      if (unlistenSync) unlistenSync();
      if (unlistenLibrary) unlistenLibrary();
    };
  }, [refreshLibrary, pushToast]);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    const onFocus = () => {
      const now = Date.now();
      if (now - lastReconcileRef.current < 15_000) return;
      lastReconcileRef.current = now;
      void arcusApi.reconcileStoreInstalls().catch(() => {});
    };
    window.addEventListener('focus', onFocus);
    return () => window.removeEventListener('focus', onFocus);
  }, []);

  // Helper to push a new history entry while capturing current scroll position
  const pushNav = useCallback(
    (next: Omit<NavEntry, 'libraryScrollTop' | 'scrollTop'>) => {
      setNavState((prev) => {
        const sliced = prev.entries.slice(0, prev.index + 1);
        const current = sliced[sliced.length - 1];
        if (current) {
          sliced[sliced.length - 1] =
            current.view === 'library'
              ? { ...current, libraryScrollTop: libraryScrollTopRef.current }
              : { ...current, scrollTop: viewScrollTopRef.current };
        }
        const entry: NavEntry = {
          ...next,
          libraryScrollTop: next.view === 'library' ? 0 : libraryScrollTopRef.current,
          scrollTop: 0,
        };
        const entries = [...sliced.slice(-49), entry];
        return { entries, index: entries.length - 1 };
      });
      if (
        next.view !== activeViewRef.current ||
        next.selectedSeriesId !== selectedSeriesIdRef.current
      ) {
        setSelectedKeys([]);
        setLastSelectedKey(null);
        lastSelectedKeyRef.current = null;
        lastSelectionActionRef.current = 'select';
      }
    },
    []
  );

  const canGoBack = navState.index > 0;
  const canGoForward = navState.index < navState.entries.length - 1;

  const goBack = useCallback(() => {
    const { entries, index } = navStateRef.current;
    if (index <= 0) return;
    const targetIdx = index - 1;
    const target = entries[targetIdx];
    const outgoing = entries[index];
    setNavState((prev) => {
      if (prev.index <= 0) return prev;
      const out = prev.entries[prev.index];
      const nextEntries = out
        ? prev.entries.map((entry, idx) =>
            idx === prev.index
              ? out.view === 'library'
                ? { ...entry, libraryScrollTop: libraryScrollTopRef.current }
                : { ...entry, scrollTop: viewScrollTopRef.current }
              : entry
          )
        : prev.entries;
      return { entries: nextEntries, index: prev.index - 1 };
    });
    if (
      target &&
      outgoing &&
      (target.view !== outgoing.view || target.selectedSeriesId !== outgoing.selectedSeriesId)
    ) {
      setSelectedKeys([]);
      setLastSelectedKey(null);
      lastSelectedKeyRef.current = null;
      lastSelectionActionRef.current = 'select';
    }
    if (target?.view === 'library') {
      setPendingLibraryScrollRestore(target.libraryScrollTop ?? 0);
    } else if (
      target?.view === 'series' ||
      target?.view === 'series_hub' ||
      target?.view === 'home'
    ) {
      setPendingViewScrollRestore({
        view: target.view,
        seriesId: target.selectedSeriesId,
        scrollTop: target.scrollTop ?? 0,
      });
    }
  }, []);

  const goForward = useCallback(() => {
    const { entries, index } = navStateRef.current;
    if (index >= entries.length - 1) return;
    const targetIdx = index + 1;
    const target = entries[targetIdx];
    const outgoing = entries[index];
    setNavState((prev) => {
      if (prev.index >= prev.entries.length - 1) return prev;
      const out = prev.entries[prev.index];
      const nextEntries = out
        ? prev.entries.map((entry, idx) =>
            idx === prev.index
              ? out.view === 'library'
                ? { ...entry, libraryScrollTop: libraryScrollTopRef.current }
                : { ...entry, scrollTop: viewScrollTopRef.current }
              : entry
          )
        : prev.entries;
      return { entries: nextEntries, index: prev.index + 1 };
    });
    if (
      target &&
      outgoing &&
      (target.view !== outgoing.view || target.selectedSeriesId !== outgoing.selectedSeriesId)
    ) {
      setSelectedKeys([]);
      setLastSelectedKey(null);
      lastSelectedKeyRef.current = null;
      lastSelectionActionRef.current = 'select';
    }
    if (target?.view === 'library') {
      setPendingLibraryScrollRestore(target.libraryScrollTop ?? 0);
    } else if (
      target?.view === 'series' ||
      target?.view === 'series_hub' ||
      target?.view === 'home'
    ) {
      setPendingViewScrollRestore({
        view: target.view,
        seriesId: target.selectedSeriesId,
        scrollTop: target.scrollTop ?? 0,
      });
    }
  }, []);

  const clearPendingLibraryScrollRestore = useCallback(() => {
    setPendingLibraryScrollRestore(null);
  }, []);

  const clearPendingViewScrollRestore = useCallback(() => {
    setPendingViewScrollRestore(null);
  }, []);

  // Global mouse Back/Forward buttons + Alt+ArrowLeft/Right
  useEffect(() => {
    const onMouseUp = (e: MouseEvent) => {
      if (hasOpenModalRef.current) return;
      if (e.button === 3) {
        e.preventDefault();
        goBack();
      } else if (e.button === 4) {
        e.preventDefault();
        goForward();
      }
    };
    const onAuxClick = (e: MouseEvent) => {
      if (e.button === 3 || e.button === 4) {
        e.preventDefault();
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (hasOpenModalRef.current) return;
      if (e.altKey && e.key === 'ArrowLeft') {
        e.preventDefault();
        goBack();
      } else if (e.altKey && e.key === 'ArrowRight') {
        e.preventDefault();
        goForward();
      }
    };
    window.addEventListener('mouseup', onMouseUp);
    window.addEventListener('auxclick', onAuxClick);
    window.addEventListener('keydown', onKeyDown);
    return () => {
      window.removeEventListener('mouseup', onMouseUp);
      window.removeEventListener('auxclick', onAuxClick);
      window.removeEventListener('keydown', onKeyDown);
    };
  }, [goBack, goForward]);

  const setActiveSettingsTab = useCallback((tab: SettingsTab) => {
    setNavState((prev) => ({
      ...prev,
      entries: prev.entries.map((entry, idx) =>
        idx === prev.index ? { ...entry, activeSettingsTab: tab } : entry
      ),
    }));
  }, []);

  const navigateLibrary = useCallback(
    (opts?: { resetSource?: boolean; resetCategory?: boolean; favoritesOnly?: boolean }) => {
      const prevFilters = filtersRef.current;
      const nextCategoryId = opts?.resetCategory ? null : prevFilters.category_id;
      const nextFavoritesOnly =
        opts?.favoritesOnly !== undefined ? opts.favoritesOnly : prevFilters.favorites_only;
      const filterViewChanged = Boolean(
        opts &&
          (nextCategoryId !== prevFilters.category_id ||
            nextFavoritesOnly !== prevFilters.favorites_only ||
            (opts.resetSource && prevFilters.sources.length > 0))
      );
      if (opts) {
        userMutatedFiltersRef.current = true;
        setFilters((prev) => ({
          ...prev,
          sources: opts.resetSource ? [] : prev.sources,
          category_id: opts.resetCategory ? null : prev.category_id,
          favorites_only: opts.favoritesOnly !== undefined ? opts.favoritesOnly : prev.favorites_only,
        }));
      }
      if (activeViewRef.current !== 'library') {
        if (filterViewChanged) {
          setPendingLibraryScrollRestore(null);
          libraryScrollTopRef.current = 0;
        } else {
          const { entries, index } = navStateRef.current;
          const lastLib = [...entries]
            .slice(0, index)
            .reverse()
            .find((h) => h.view === 'library');
          if (lastLib) {
            setPendingLibraryScrollRestore(lastLib.libraryScrollTop);
          }
        }
        pushNav({
          view: 'library',
          selectedGameId: null,
          selectedSeriesId: null,
          activeSettingsTab,
        });
      } else if (filterViewChanged) {
        setPendingLibraryScrollRestore(null);
        libraryScrollTopRef.current = 0;
      }
    },
    [activeSettingsTab, pushNav]
  );

  const navigateSeriesList = useCallback(() => {
    if (activeViewRef.current === 'series') return;
    const { entries, index } = navStateRef.current;
    const lastSeries = [...entries]
      .slice(0, index + 1)
      .reverse()
      .find((h) => h.view === 'series');
    if (lastSeries && (lastSeries.scrollTop ?? 0) > 0) {
      setPendingViewScrollRestore({
        view: 'series',
        seriesId: null,
        scrollTop: lastSeries.scrollTop ?? 0,
      });
    }
    pushNav({ view: 'series', selectedGameId: null, selectedSeriesId: null, activeSettingsTab });
  }, [activeSettingsTab, pushNav]);

  const navigateSeriesHub = useCallback(
    (
      seriesId: string,
      categoryId?: string | null,
      filterSnapshot?: LibraryFilterState | null,
      showHidden?: boolean
    ) => {
      const { entries, index } = navStateRef.current;
      if (
        activeViewRef.current === 'game_detail' &&
        categoryId === undefined &&
        filterSnapshot === undefined &&
        showHidden === undefined
      ) {
        let prev: NavEntry | undefined;
        for (let i = index - 1; i >= 0; i -= 1) {
          const entry = entries[i];
          if (entry && entry.view !== 'game_detail') {
            prev = entry;
            break;
          }
        }
        const parentId = seriesRef.current.find((s) => s.id === seriesId)?.parent_series_id;
        const matchesPrevHub =
          prev?.view === 'series_hub' &&
          (prev.selectedSeriesId === seriesId ||
            Boolean(parentId && prev.selectedSeriesId === parentId));
        if (matchesPrevHub && prev) {
          if (prev.selectedSeriesId === seriesId) {
            setPendingViewScrollRestore({
              view: 'series_hub',
              seriesId,
              scrollTop: prev.scrollTop ?? 0,
            });
          } else {
            setPendingViewScrollRestore(null);
          }
          pushNav({
            view: 'series_hub',
            selectedGameId: null,
            selectedSeriesId: seriesId,
            seriesHubCategoryId: prev.seriesHubCategoryId ?? null,
            seriesHubFilters: prev.seriesHubFilters ?? null,
            seriesHubShowHidden: Boolean(prev.seriesHubShowHidden),
            activeSettingsTab,
          });
          return;
        }
      }

      setPendingViewScrollRestore(null);
      pushNav({
        view: 'series_hub',
        selectedGameId: null,
        selectedSeriesId: seriesId,
        seriesHubCategoryId: categoryId ?? null,
        seriesHubFilters: filterSnapshot ?? null,
        seriesHubShowHidden:
          showHidden !== undefined ? showHidden : Boolean(filterSnapshot?.show_hidden),
        activeSettingsTab,
      });
    },
    [activeSettingsTab, pushNav]
  );

  const clearSeriesHubCategory = useCallback(() => {
    setNavState((prev) => ({
      ...prev,
      entries: prev.entries.map((entry, idx) =>
        idx === prev.index
          ? { ...entry, seriesHubCategoryId: null, seriesHubFilters: null }
          : entry
      ),
    }));
  }, []);

  const setSeriesHubShowHidden = useCallback((show: boolean) => {
    setNavState((prev) => ({
      ...prev,
      entries: prev.entries.map((entry, idx) =>
        idx === prev.index ? { ...entry, seriesHubShowHidden: show } : entry
      ),
    }));
  }, []);

  const isPreviousViewSeriesHub = useCallback(
    (seriesId: string, parentSeriesId?: string | null) => {
      if (navState.index <= 0) return false;
      const prev = navState.entries[navState.index - 1];
      if (!prev || prev.view !== 'series_hub') return false;
      return (
        prev.selectedSeriesId === seriesId ||
        Boolean(parentSeriesId && prev.selectedSeriesId === parentSeriesId)
      );
    },
    [navState]
  );

  const navigateGameDetail = useCallback(
    (gameId: string) => {
      pushNav({
        view: 'game_detail',
        selectedGameId: gameId,
        selectedSeriesId,
        activeSettingsTab,
      });
    },
    [activeSettingsTab, pushNav, selectedSeriesId]
  );

  const openSettingsModal = useCallback(
    (tab?: SettingsTab) => {
      if (tab) {
        setActiveSettingsTab(tab);
      }
      setSettingsModalOpen(true);
    },
    [setActiveSettingsTab]
  );

  const closeSettingsModal = useCallback(() => {
    setSettingsModalOpen(false);
  }, []);

  const navigateSettings = useCallback(
    (tab?: SettingsTab) => {
      openSettingsModal(tab);
    },
    [openSettingsModal]
  );

  const toggleDevMode = useCallback(() => {
    setDevMode((prev) => {
      const next = !prev;
      if (!next) {
        setFilters((f) =>
          f.metadata_filter && f.metadata_filter !== 'all'
            ? { ...f, metadata_filter: 'all' }
            : f
        );
      }
      return next;
    });
  }, []);

  const updateFilters = useCallback((patch: Partial<LibraryFilterState>) => {
    userMutatedFiltersRef.current = true;
    setFilters((prev) => {
      const next: LibraryFilterState = { ...prev, ...patch };
      if (patch.visibility_mode !== undefined) {
        next.show_hidden =
          patch.visibility_mode === 'hidden' || patch.visibility_mode === 'both';
      } else if (patch.show_hidden !== undefined) {
        if (patch.show_hidden) {
          next.visibility_mode = prev.visibility_mode === 'hidden' ? 'hidden' : 'both';
        } else {
          next.visibility_mode = 'visible';
        }
      }
      return next;
    });
  }, []);

  const resetFilters = useCallback((opts?: { includeSearch?: boolean }) => {
    userMutatedFiltersRef.current = true;
    setFilters((prev) => ({
      ...DEFAULT_FILTERS,
      view_mode: prev.view_mode,
      category_id: prev.category_id,
      favorites_only: prev.favorites_only,
      sort_by: prev.sort_by,
      search_query: opts?.includeSearch ? '' : prev.search_query,
    }));
  }, []);

  // Derived helpers
  const isGameInstalled = useCallback((game: Game): boolean => {
    const sources = game.sources ?? [];
    if (sources.length === 0) return false;
    return sources.some((s) => s.is_installed);
  }, []);

  const getSubSeries = useCallback(
    (parentId: string) =>
      series
        .filter((s) => s.parent_series_id === parentId)
        .sort((a, b) => compareNamesAZ(a.name, b.name)),
    [series]
  );

  const getSeriesMembers = useCallback(
    (seriesId: string, includeSubSeries = true): Game[] => {
      const ids = includeSubSeries
        ? collectSeriesSubtreeIds(seriesId, series)
        : new Set<string>([seriesId]);
      return games
        .filter((g) => g.series_id && ids.has(g.series_id))
        .sort((a, b) => a.series_position - b.series_position || a.sort_title.localeCompare(b.sort_title));
    },
    [games, series]
  );

  const getGameCategoryIds = useCallback(
    (gameId: string) => categoryItems.filter((ci) => ci.game_id === gameId).map((ci) => ci.category_id),
    [categoryItems]
  );

  const getCategoryGames = useCallback(
    (categoryId: string, includeHidden = false): Game[] => {
      const cat = categories.find((c) => c.id === categoryId);
      if (!cat) return [];
      if (cat.is_smart_filter) {
        return games.filter(
          (g) =>
            (includeHidden || !g.is_hidden) &&
            evaluateSmartCategory(g, cat.filter_rules_json, settings.generations)
        );
      }
      const memberIds = new Set(
        categoryItems.filter((ci) => ci.category_id === categoryId).map((ci) => ci.game_id)
      );
      return games.filter((g) => (includeHidden || !g.is_hidden) && memberIds.has(g.id));
    },
    [categories, categoryItems, games, settings.generations]
  );

  // Multi-select supporting both 'game:<id>' and 'series:<id>'
  const toggleSelectKey = useCallback(
    (key: string, opts?: { ctrl?: boolean; shift?: boolean; visibleKeys?: string[] }) => {
      const { ctrl = false, shift = false, visibleKeys = [] } = opts ?? {};
      const lastKey = lastSelectedKeyRef.current;
      if (shift && lastKey && visibleKeys.length > 0) {
        const start = visibleKeys.indexOf(lastKey);
        const end = visibleKeys.indexOf(key);
        if (start !== -1 && end !== -1) {
          const [lo, hi] = start < end ? [start, end] : [end, start];
          const range = visibleKeys.slice(lo, hi + 1);
          const current = selectedKeysRef.current;
          const shouldDeselect =
            current.includes(key) &&
            (lastSelectionActionRef.current === 'deselect' ||
              range.every((k) => current.includes(k)));
          if (shouldDeselect) {
            const removeSet = new Set(range);
            setSelectedKeys((prev) => prev.filter((k) => !removeSet.has(k)));
            lastSelectionActionRef.current = 'deselect';
          } else {
            setSelectedKeys((prev) => Array.from(new Set([...prev, ...range])));
            lastSelectionActionRef.current = 'select';
          }
          setLastSelectedKey(key);
          lastSelectedKeyRef.current = key;
          return;
        }
      }
      if (ctrl) {
        const wasSelected = selectedKeysRef.current.includes(key);
        setSelectedKeys((prev) =>
          prev.includes(key) ? prev.filter((k) => k !== key) : [...prev, key]
        );
        lastSelectionActionRef.current = wasSelected ? 'deselect' : 'select';
        setLastSelectedKey(key);
        lastSelectedKeyRef.current = key;
        return;
      }
      setSelectedKeys([key]);
      lastSelectionActionRef.current = 'select';
      setLastSelectedKey(key);
      lastSelectedKeyRef.current = key;
    },
    []
  );

  const selectAllKeys = useCallback((keys: string[]) => {
    const unique = Array.from(new Set(keys));
    setSelectedKeys(unique);
    lastSelectionActionRef.current = 'select';
    const last = unique[unique.length - 1] ?? null;
    setLastSelectedKey(last);
    lastSelectedKeyRef.current = last;
  }, []);

  const clearSelection = useCallback(() => {
    setSelectedKeys([]);
    lastSelectionActionRef.current = 'select';
    setLastSelectedKey(null);
    lastSelectedKeyRef.current = null;
  }, []);

  // Expand selected keys (including merged collections) into unique game IDs, optionally scoped to visible/matching games
  const expandSelectedGameIds = useCallback(
    (keys?: string[], scopedGameIds?: string[]): string[] => {
      const targetKeys = keys ?? selectedKeysRef.current;
      const scopeSet = scopedGameIds ? new Set(scopedGameIds) : null;
      const out = new Set<string>();
      for (const key of targetKeys) {
        if (key.startsWith('game:')) {
          const id = key.slice(5);
          if (!scopeSet || scopeSet.has(id)) {
            out.add(id);
          }
        } else if (key.startsWith('series:')) {
          const sid = key.slice(7);
          for (const m of getSeriesMembers(sid, true)) {
            if (!scopeSet || scopeSet.has(m.id)) {
              out.add(m.id);
            }
          }
        }
      }
      return Array.from(out);
    },
    [getSeriesMembers]
  );

  // Expand selected keys (including merged collections) into unique game IDs
  const selectedGameIds = useMemo(
    () => expandSelectedGameIds(selectedKeys),
    [selectedKeys, expandSelectedGameIds]
  );

  const requestRemoveGames = useCallback((gameIds: string[]) => {
    if (gameIds.length === 0) return;
    setRemoveConfirm({ gameIds });
  }, []);

  const closeRemoveConfirm = useCallback(() => {
    setRemoveConfirm(null);
  }, []);

  const openContextMenu = useCallback((x: number, y: number, gameId: string) => {
    setContextMenu({ kind: 'game', x, y, gameId });
  }, []);

  const openSeriesContextMenu = useCallback((x: number, y: number, seriesId: string) => {
    setContextMenu({ kind: 'series', x, y, seriesId });
  }, []);

  const closeContextMenu = useCallback(() => setContextMenu(null), []);

  // ── Real IPC Mutations ─────────────────────────────────────────────
  const addManualGame = useCallback(
    async (input: { title: string; executablePath: string; launchArgs: string; platform: string }) => {
      try {
        await arcusApi.createManualGame(input);
        await refreshLibrary();
        pushToast(`Added "${input.title}" to library`, 'success');
      } catch (err) {
        pushToast(`Failed to add game: ${errMessage(err)}`, 'error');
        throw err;
      }
    },
    [refreshLibrary, pushToast]
  );

  const updateGame = useCallback(
    async (updated: Game, categoryIds?: string[]) => {
      try {
        await arcusApi.updateGame(normalizeGame(updated));
        if (categoryIds !== undefined) {
          await arcusApi.setGameCategories(updated.id, categoryIds);
        }
        await refreshLibrary();
        pushToast(`Saved "${updated.title}"`, 'success');
      } catch (err) {
        pushToast(`Failed to save game: ${errMessage(err)}`, 'error');
        throw err;
      }
    },
    [refreshLibrary, pushToast]
  );

  const bulkUpdateGames = useCallback(
    async (req: BulkUpdateGamesRequest): Promise<boolean> => {
      try {
        await arcusApi.bulkUpdateGames(req);
        await refreshLibrary();
        pushToast(`Updated ${req.game_ids.length} game${req.game_ids.length === 1 ? '' : 's'}`, 'success');
        return true;
      } catch (err) {
        pushToast(`Bulk update failed: ${errMessage(err)}`, 'error');
        return false;
      }
    },
    [refreshLibrary, pushToast]
  );

  const mergeGames = useCallback(
    async (
      primaryGameId: string,
      secondaryGameIds: string[],
      sourceLabels?: Record<string, string>
    ): Promise<boolean> => {
      try {
        await arcusApi.mergeGames(primaryGameId, secondaryGameIds, sourceLabels);
        clearSelection();
        if (
          activeViewRef.current === 'game_detail' &&
          selectedGameIdRef.current &&
          secondaryGameIds.includes(selectedGameIdRef.current)
        ) {
          navigateGameDetail(primaryGameId);
        }
        await refreshLibrary();
        return true;
      } catch (err) {
        pushToast(`Failed to merge games: ${errMessage(err)}`, 'error');
        return false;
      }
    },
    [clearSelection, navigateGameDetail, refreshLibrary, pushToast]
  );

  const splitGameSource = useCallback(
    async (sourceId: string): Promise<string | null> => {
      try {
        const newGameId = await arcusApi.splitGameSource(sourceId);
        await refreshLibrary();
        return newGameId;
      } catch (err) {
        pushToast(`Failed to split game source: ${errMessage(err)}`, 'error');
        return null;
      }
    },
    [refreshLibrary, pushToast]
  );

  const bulkUpdateMetadata = useCallback(
    async (targetKind: 'store' | 'platform', targetValue: string, overwriteArtwork: boolean) => {
      try {
        await arcusApi.bulkUpdateMetadata(targetKind, targetValue, overwriteArtwork);
        await refreshLibrary();
        pushToast(
          `Metadata update complete for ${targetValue}`,
          'success'
        );
      } catch (err) {
        pushToast(`Metadata update failed: ${errMessage(err)}`, 'error');
      }
    },
    [refreshLibrary, pushToast]
  );

  const bulkUpdateSelectedMetadata = useCallback(
    async (request: BulkSelectedMetadataRequest): Promise<StoreSyncStatus | null> => {
      try {
        const status = await arcusApi.bulkUpdateSelectedMetadata(request);
        await refreshLibrary();
        if (status.phase === 'cancelled') {
          pushToast('Bulk metadata update cancelled', 'info');
        } else if (status.phase === 'error') {
          pushToast(
            `Bulk metadata update failed: ${status.error_message ?? 'Unknown error'}`,
            'error'
          );
        } else {
          pushToast(
            `Updated metadata for ${status.game_count} game${status.game_count === 1 ? '' : 's'}`,
            'success'
          );
        }
        return status;
      } catch (err) {
        pushToast(`Bulk metadata update failed: ${errMessage(err)}`, 'error');
        return null;
      }
    },
    [refreshLibrary, pushToast]
  );

  const navigateLibraryRef = useRef(navigateLibrary);
  navigateLibraryRef.current = navigateLibrary;
  const navigateSeriesListRef = useRef(navigateSeriesList);
  navigateSeriesListRef.current = navigateSeriesList;

  const setGameStatus = useCallback(
    async (gameId: string, status: CompletionStatus) => {
      const target = gamesRef.current.find((g) => g.id === gameId);
      if (!target) return;
      mutationVersionRef.current += 1;
      setGames((prev) =>
        prev.map((g) => (g.id === gameId ? { ...g, completion_status: status } : g))
      );
      let mutationError: unknown = null;
      inFlightMutationsRef.current += 1;
      try {
        await arcusApi.setGamesCompletionStatus([gameId], status);
      } catch (err) {
        mutationError = err;
      } finally {
        inFlightMutationsRef.current = Math.max(0, inFlightMutationsRef.current - 1);
      }
      if (mutationError !== null) {
        await refreshLibrary();
        pushToast(`Failed to update status: ${errMessage(mutationError)}`, 'error');
      }
    },
    [refreshLibrary, pushToast]
  );

  const toggleHideGame = useCallback(
    async (gameIds: string[], hidden: boolean) => {
      if (gameIds.length === 0) return;
      const idSet = new Set(gameIds);
      mutationVersionRef.current += 1;
      setGames((prev) =>
        prev.map((g) => (idSet.has(g.id) ? { ...g, is_hidden: hidden } : g))
      );
      clearSelection();
      pushToast(
        `${hidden ? 'Hidden' : 'Unhidden'} ${gameIds.length} game${gameIds.length === 1 ? '' : 's'}`,
        'info'
      );
      let mutationError: unknown = null;
      inFlightMutationsRef.current += 1;
      try {
        await arcusApi.setGamesHidden(gameIds, hidden);
      } catch (err) {
        mutationError = err;
      } finally {
        inFlightMutationsRef.current = Math.max(0, inFlightMutationsRef.current - 1);
      }
      if (mutationError !== null) {
        await refreshLibrary();
        pushToast(`Failed to update visibility: ${errMessage(mutationError)}`, 'error');
      }
    },
    [refreshLibrary, clearSelection, pushToast]
  );

  const hideSeries = useCallback(
    async (seriesId: string, hidden: boolean) => {
      const ids = collectSeriesSubtreeIds(seriesId, seriesRef.current);
      const memberIds = gamesRef.current
        .filter((g) => g.series_id && ids.has(g.series_id))
        .map((g) => g.id);
      if (memberIds.length === 0) return;
      await toggleHideGame(memberIds, hidden);
    },
    [toggleHideGame]
  );

  const removeOrBlacklistGames = useCallback(
    async (gameIds: string[], shouldBlacklist: boolean) => {
      if (gameIds.length === 0) return;
      const idSet = new Set(gameIds);

      // Build blacklist entries from current gamesRef BEFORE clearing local state
      const entries: BlacklistGameEntry[] = [];
      const removeOnlyGameIds: string[] = [];
      if (shouldBlacklist) {
        for (const id of gameIds) {
          const game = gamesRef.current.find((g) => g.id === id);
          const nonCustomSources = (game?.sources ?? []).filter(
            (s) => s.launcher_type !== 'custom'
          );
          if (nonCustomSources.length === 0) {
            removeOnlyGameIds.push(id);
            continue;
          }
          const gameEntries = nonCustomSources.flatMap((src): BlacklistGameEntry[] => {
            if (src.launcher_type === 'custom') return [];
            const sourceType: BlacklistSourceType =
              src.launcher_type === 'emulator' ? 'rom' : src.launcher_type;
            const identifier =
              src.external_app_id?.trim() ||
              src.rom_path?.trim() ||
              src.executable_path?.trim() ||
              '';
            if (!identifier) return [];
            return [
              {
                game_id: id,
                source_type: sourceType,
                identifier,
                title: game?.title ?? id,
              },
            ];
          });
          if (gameEntries.length === 0) {
            removeOnlyGameIds.push(id);
          } else {
            entries.push(...gameEntries);
          }
        }
      }

      // Immediate optimistic UI update
      mutationVersionRef.current += 1;
      setRemoveConfirm(null);
      clearSelection();
      setGames((prev) => prev.filter((g) => !idSet.has(g.id)));
      setCategoryItems((prev) => prev.filter((ci) => !idSet.has(ci.game_id)));
      if (selectedGameIdRef.current && idSet.has(selectedGameIdRef.current)) {
        navigateLibraryRef.current();
      }
      pushToast(
        shouldBlacklist && entries.length > 0
          ? removeOnlyGameIds.length > 0
            ? `Removed & blacklisted store/ROM sources; removed ${removeOnlyGameIds.length} manual game${removeOnlyGameIds.length === 1 ? '' : 's'} (files untouched)`
            : `Removed & blacklisted ${gameIds.length} game${gameIds.length === 1 ? '' : 's'} (files untouched)`
          : `Removed ${gameIds.length} game${gameIds.length === 1 ? '' : 's'} from Arcus`,
        'warning'
      );

      let mutationError: unknown = null;
      inFlightMutationsRef.current += 1;
      try {
        if (shouldBlacklist) {
          if (entries.length > 0) {
            const added = await arcusApi.blacklistGamesBatch(entries);
            if (added.length > 0) {
              setBlacklist((prev) => [...prev, ...added]);
            }
          }
          if (removeOnlyGameIds.length > 0) {
            await arcusApi.removeGamesBatch(removeOnlyGameIds);
          }
        } else {
          await arcusApi.removeGamesBatch(gameIds);
        }
      } catch (err) {
        mutationError = err;
      } finally {
        inFlightMutationsRef.current = Math.max(0, inFlightMutationsRef.current - 1);
      }
      if (mutationError !== null) {
        await refreshLibrary();
        pushToast(`Failed to remove game(s): ${errMessage(mutationError)}`, 'error');
      }
    },
    [refreshLibrary, clearSelection, pushToast]
  );

  const restoreBlacklistedItem = useCallback(
    async (itemId: string) => {
      try {
        await arcusApi.removeBlacklistedItem(itemId);
        await refreshLibrary();
        pushToast('Removed from blacklist — will reappear on next sync', 'success');
      } catch (err) {
        pushToast(`Failed to restore item: ${errMessage(err)}`, 'error');
      }
    },
    [refreshLibrary, pushToast]
  );

  const clearBlacklist = useCallback(async () => {
    try {
      const removed = await arcusApi.clearBlacklist();
      await refreshLibrary();
      pushToast(
        removed > 0
          ? `Cleared ${removed} blacklisted item${removed === 1 ? '' : 's'}`
          : 'Blacklist is already empty',
        'success'
      );
    } catch (err) {
      pushToast(`Failed to clear blacklist: ${errMessage(err)}`, 'error');
    }
  }, [refreshLibrary, pushToast]);

  const recomputeGenerations = useCallback(async () => {
    try {
      const updated = await arcusApi.recomputeGenerations();
      await refreshLibrary();
      pushToast(
        `Recomputed generations (${updated} game${updated === 1 ? '' : 's'} updated)`,
        'success'
      );
      return updated;
    } catch (err) {
      pushToast(`Failed to recompute generations: ${errMessage(err)}`, 'error');
      return 0;
    }
  }, [refreshLibrary, pushToast]);

  const createSeries = useCallback(
    async (name: string, parentSeriesId: string | null = null): Promise<Series | null> => {
      try {
        const trimmed = name.trim();
        const formattedName = parentSeriesId
          ? toSmartTitleCase(trimmed)
          : ensureCollectionSuffix(toSmartTitleCase(trimmed));
        const created = await arcusApi.createSeries(formattedName, parentSeriesId);
        setSeries((prev) =>
          [...prev, created].sort((a, b) => compareNamesAZ(a.name, b.name))
        );
        pushToast(`Created "${formattedName}"`, 'success');
        return created;
      } catch (err) {
        pushToast(`Failed to create collection: ${errMessage(err)}`, 'error');
        return null;
      }
    },
    [pushToast]
  );

  const updateSeries = useCallback(
    async (updated: Series, opts?: { markManualOverride?: boolean }) => {
      const nextSeries: Series = {
        ...updated,
        name: toSmartTitleCase(updated.name),
        is_manual_override: opts?.markManualOverride ?? updated.is_manual_override,
      };
      mutationVersionRef.current += 1;
      setSeries((prev) =>
        prev
          .map((s) => (s.id === updated.id ? nextSeries : s))
          .sort((a, b) => compareNamesAZ(a.name, b.name))
      );
      pushToast(`Updated "${nextSeries.name}"`, 'success');
      let mutationError: unknown = null;
      inFlightMutationsRef.current += 1;
      try {
        await arcusApi.updateSeries(nextSeries);
      } catch (err) {
        mutationError = err;
      } finally {
        inFlightMutationsRef.current = Math.max(0, inFlightMutationsRef.current - 1);
      }
      if (mutationError !== null) {
        await refreshLibrary();
        pushToast(`Failed to update collection: ${errMessage(mutationError)}`, 'error');
      }
    },
    [refreshLibrary, pushToast]
  );

  const deleteSeries = useCallback(
    async (seriesId: string) => {
      const targetParentId =
        seriesRef.current.find((s) => s.id === seriesId)?.parent_series_id ?? null;
      mutationVersionRef.current += 1;
      setSeries((prev) =>
        prev
          .filter((s) => s.id !== seriesId)
          .map((s) =>
            s.parent_series_id === seriesId
              ? { ...s, parent_series_id: targetParentId }
              : s
          )
      );
      setGames((prev) =>
        prev.map((g) => (g.series_id === seriesId ? { ...g, series_id: null } : g))
      );
      if (selectedSeriesIdRef.current === seriesId) {
        navigateSeriesListRef.current();
      }
      pushToast('Deleted collection', 'info');
      let mutationError: unknown = null;
      inFlightMutationsRef.current += 1;
      try {
        await arcusApi.deleteSeries(seriesId);
      } catch (err) {
        mutationError = err;
      } finally {
        inFlightMutationsRef.current = Math.max(0, inFlightMutationsRef.current - 1);
      }
      if (mutationError !== null) {
        await refreshLibrary();
        pushToast(`Failed to delete collection: ${errMessage(mutationError)}`, 'error');
      }
    },
    [refreshLibrary, pushToast]
  );

  const deleteUnusedSeries = useCallback(async (): Promise<number> => {
    try {
      const removed = await arcusApi.deleteUnusedSeries();
      await refreshLibrary();
      pushToast(
        removed > 0
          ? `Removed ${removed} unused collection${removed === 1 ? '' : 's'}`
          : 'No unused collections to remove',
        removed > 0 ? 'success' : 'info'
      );
      return removed;
    } catch (err) {
      pushToast(`Failed to remove unused collections: ${errMessage(err)}`, 'error');
      return 0;
    }
  }, [refreshLibrary, pushToast]);

  const unmergeSubSeries = useCallback(
    async (seriesId: string) => {
      const target = seriesRef.current.find((s) => s.id === seriesId);
      try {
        await arcusApi.unmergeSubSeries(seriesId);
        await refreshLibrary();
        pushToast(`Unmerged "${target?.name ?? 'Sub-Collection'}" to top-level Collection`, 'success');
      } catch (err) {
        pushToast(`Failed to unmerge sub-collection: ${errMessage(err)}`, 'error');
      }
    },
    [refreshLibrary, pushToast]
  );

  const moveGamesToSeries = useCallback(
    async (gameIds: string[], targetSeriesId: string | null) => {
      if (gameIds.length === 0) return;
      const idSet = new Set(gameIds);
      const dest = targetSeriesId
        ? seriesRef.current.find((s) => s.id === targetSeriesId)?.name ?? 'Collection'
        : 'Standalone';
      mutationVersionRef.current += 1;
      setGames((prev) =>
        prev.map((g) =>
          idSet.has(g.id)
            ? { ...g, series_id: targetSeriesId, is_series_manual_override: true }
            : g
        )
      );
      clearSelection();
      pushToast(`Moved ${gameIds.length} game${gameIds.length === 1 ? '' : 's'} to ${dest}`, 'success');
      let mutationError: unknown = null;
      inFlightMutationsRef.current += 1;
      try {
        await arcusApi.moveGamesToSeriesBatch(gameIds, targetSeriesId, true);
      } catch (err) {
        mutationError = err;
      } finally {
        inFlightMutationsRef.current = Math.max(0, inFlightMutationsRef.current - 1);
      }
      if (mutationError !== null) {
        await refreshLibrary();
        pushToast(`Failed to move game(s): ${errMessage(mutationError)}`, 'error');
      }
    },
    [refreshLibrary, clearSelection, pushToast]
  );

  const reorderGameInSeries = useCallback(
    async (
      seriesId: string,
      draggedId: string,
      targetId: string,
      displayedOrderIds?: string[]
    ) => {
      const members =
        displayedOrderIds && displayedOrderIds.length > 0
          ? displayedOrderIds
          : gamesRef.current
              .filter((g) => g.series_id === seriesId)
              .sort((a, b) => a.series_position - b.series_position)
              .map((g) => g.id);
      const fromIdx = members.indexOf(draggedId);
      const toIdx = members.indexOf(targetId);
      if (fromIdx === -1 || toIdx === -1 || fromIdx === toIdx) return;
      const reordered = [...members];
      const [moved] = reordered.splice(fromIdx, 1);
      reordered.splice(toIdx, 0, moved);
      try {
        const targetSeries = seriesRef.current.find((s) => s.id === seriesId);
        if (targetSeries && targetSeries.sort_mode !== 'custom') {
          await updateSeries({ ...targetSeries, sort_mode: 'custom' });
        }
        await arcusApi.reorderGamesInSeries(reordered);
        await refreshLibrary();
      } catch (err) {
        pushToast(`Failed to reorder: ${errMessage(err)}`, 'error');
      }
    },
    [updateSeries, refreshLibrary, pushToast]
  );

  const reorderSubSeries = useCallback(
    async (parentSeriesId: string, orderedSubIds: string[]) => {
      if (orderedSubIds.length === 0) return;
      const posMap = new Map<string, number>();
      orderedSubIds.forEach((id, idx) => posMap.set(id, idx));
      mutationVersionRef.current += 1;
      setSeries((prev) =>
        prev.map((s) => {
          const nextPos = posMap.get(s.id);
          if (nextPos !== undefined) {
            return { ...s, sort_position: nextPos };
          }
          if (s.id === parentSeriesId && !s.custom_sub_order) {
            return { ...s, custom_sub_order: true };
          }
          return s;
        })
      );
      let mutationError: unknown = null;
      inFlightMutationsRef.current += 1;
      try {
        await arcusApi.reorderSubSeries(orderedSubIds);
      } catch (err) {
        mutationError = err;
      } finally {
        inFlightMutationsRef.current = Math.max(0, inFlightMutationsRef.current - 1);
      }
      if (mutationError !== null) {
        pushToast(`Failed to reorder sub-collections: ${errMessage(mutationError)}`, 'error');
      }
      await refreshLibrary();
    },
    [refreshLibrary, pushToast]
  );

  const updateSettings = useCallback(
    async (patch: Partial<AppSettings>) => {
      if (patch.saved_library_filters_json !== undefined) {
        lastSavedFiltersJsonRef.current = patch.saved_library_filters_json;
      }
      const next = applySettingsPatch(settingsRef.current, patch);
      settingsRef.current = next;
      setSettings(next);
      if (patch.library_view_mode) {
        setFilters((f) => ({ ...f, view_mode: patch.library_view_mode! }));
      }
      scheduleSettingsSave(patch);
    },
    [scheduleSettingsSave]
  );

  const updateSettingsNow = useCallback(
    async (patch: Partial<AppSettings>): Promise<AppSettings> => {
      if (patch.saved_library_filters_json !== undefined) {
        lastSavedFiltersJsonRef.current = patch.saved_library_filters_json;
      }
      const next = applySettingsPatch(settingsRef.current, patch);
      settingsRef.current = next;
      setSettings(next);
      if (patch.library_view_mode) {
        setFilters((f) => ({ ...f, view_mode: patch.library_view_mode! }));
      }
      if (settingsSaveTimerRef.current !== null) {
        window.clearTimeout(settingsSaveTimerRef.current);
        settingsSaveTimerRef.current = null;
      }
      pendingSettingsPatchRef.current = pendingSettingsPatchRef.current
        ? mergeSettingsPatch(pendingSettingsPatchRef.current, patch)
        : { ...patch };
      if (!isTauriRuntime()) {
        pendingSettingsPatchRef.current = null;
        return settingsRef.current;
      }
      const callerEpoch = settingsEpochRef.current;
      while (pendingSettingsPatchRef.current !== null || settingsSaveInFlightRef.current !== null) {
        if (settingsEpochRef.current !== callerEpoch) {
          break;
        }
        if (settingsSaveInFlightRef.current) {
          await settingsSaveInFlightRef.current.catch(() => {});
        }
        if (settingsEpochRef.current !== callerEpoch) {
          break;
        }
        const mergedPatch = pendingSettingsPatchRef.current;
        if (!mergedPatch) continue;
        pendingSettingsPatchRef.current = null;
        const epoch = settingsEpochRef.current;
        let savePromise: Promise<void> | null = null;
        savePromise = (async () => {
          try {
            const saved = await arcusApi.patchAppSettings(mergedPatch);
            if (settingsEpochRef.current !== epoch) {
              return;
            }
            const norm = normalizeSettings(saved);
            const finalSettings = pendingSettingsPatchRef.current
              ? applySettingsPatch(norm, pendingSettingsPatchRef.current)
              : norm;
            settingsRef.current = finalSettings;
            setSettings(finalSettings);
          } catch (err) {
            if (settingsEpochRef.current !== epoch) {
              return;
            }
            pushToast(`Failed to save settings: ${errMessage(err)}`, 'error');
            // Refresh authoritative settings so optimistic state does not stay drifted (FE-04)
            try {
              const fresh = await arcusApi.loadLibrary();
              if (settingsEpochRef.current === epoch && fresh?.settings) {
                const norm = normalizeSettings(fresh.settings);
                const finalSettings = pendingSettingsPatchRef.current
                  ? applySettingsPatch(norm, pendingSettingsPatchRef.current)
                  : norm;
                settingsRef.current = finalSettings;
                setSettings(finalSettings);
              }
            } catch {
              // Best-effort rollback refresh
            }
            throw err;
          } finally {
            if (settingsSaveInFlightRef.current === savePromise) {
              settingsSaveInFlightRef.current = null;
            }
          }
        })();
        settingsSaveInFlightRef.current = savePromise;
        await savePromise;
      }
      return settingsRef.current;
    },
    [pushToast]
  );

  const toggleStoreEnabled = useCallback(
    async (store: StoreLauncherType, enabled: boolean) => {
      await updateSettings({
        stores: { [store]: { enabled } } as unknown as AppSettings['stores'],
      });
    },
    [updateSettings]
  );

  const connectStore = useCallback(
    async (store: StoreLauncherType) => {
      try {
        await arcusApi.openStoreLogin(store);
        pushToast(`Opened ${LAUNCHER_LABELS[store]} sign-in window`, 'info');
      } catch (err) {
        pushToast(`Failed to connect ${LAUNCHER_LABELS[store]}: ${errMessage(err)}`, 'error');
      }
    },
    [pushToast]
  );

  const disconnectStore = useCallback(
    async (store: StoreLauncherType) => {
      try {
        await arcusApi.disconnectStore(store);
        await refreshLibrary();
        pushToast(`Signed out of ${LAUNCHER_LABELS[store]}`, 'info');
      } catch (err) {
        pushToast(`Failed to disconnect ${LAUNCHER_LABELS[store]}: ${errMessage(err)}`, 'error');
      }
    },
    [refreshLibrary, pushToast]
  );

  const triggerSync = useCallback(
    async (target: LauncherType | 'all', includeOwned = true) => {
      if (syncStatusRef.current.is_syncing) {
        return;
      }
      setSyncStatus((prev) => ({
        ...prev,
        is_syncing: true,
        active_store: target,
        stores:
          target === 'all'
            ? prev.stores
            : {
                ...prev.stores,
                [target]: {
                  store: target,
                  phase: 'scanning_installed',
                  is_running: true,
                  progress_current: 0,
                  progress_total: 0,
                  last_synced_at: prev.stores[target]?.last_synced_at ?? null,
                  game_count: prev.stores[target]?.game_count ?? 0,
                  error_message: null,
                },
              },
      }));

      const resetRunningStores = (
        stores: Record<string, StoreSyncStatus>,
        fallbackPhase: StoreSyncStatus['phase']
      ): Record<string, StoreSyncStatus> => {
        const next: Record<string, StoreSyncStatus> = {};
        for (const [key, entry] of Object.entries(stores)) {
          next[key] =
            entry.is_running || entry.phase === 'cancelling'
              ? { ...entry, is_running: false, phase: fallbackPhase }
              : entry;
        }
        return next;
      };

      try {
        await flushPendingSettingsSaveAsync();
        const result = await arcusApi.syncStore(target, includeOwned);
        await refreshLibrary();
        const wasCancelled = Array.isArray(result)
          ? result.some((s) => s.phase === 'cancelled')
          : result?.phase === 'cancelled';
        setSyncStatus((prev) => ({
          ...prev,
          is_syncing: false,
          active_store: null,
          stores: resetRunningStores(prev.stores, wasCancelled ? 'cancelled' : 'complete'),
        }));
        if (wasCancelled) {
          pushToast('Sync cancelled', 'info');
        } else {
          pushToast(
            target === 'all'
              ? 'Library sync complete'
              : `${LAUNCHER_LABELS[target]} sync complete`,
            'success'
          );
        }
      } catch (err) {
        setSyncStatus((prev) => ({
          ...prev,
          is_syncing: false,
          active_store: null,
          stores: resetRunningStores(prev.stores, 'error'),
        }));
        pushToast(`Sync failed: ${errMessage(err)}`, 'error');
      }
    },
    [flushPendingSettingsSaveAsync, refreshLibrary, pushToast]
  );

  const cancelSync = useCallback(async () => {
    try {
      await arcusApi.cancelSync();
      // Keep is_syncing true with phase 'cancelling' until terminal 'cancelled' event arrives (CONF-06)
      setSyncStatus((prev) => {
        if (!prev.is_syncing) return prev;
        const nextStores = { ...prev.stores };
        for (const key of Object.keys(nextStores)) {
          if (nextStores[key].is_running) {
            nextStores[key] = { ...nextStores[key], phase: 'cancelling', is_running: true };
          }
        }
        return {
          ...prev,
          is_syncing: true,
          stores: nextStores,
        };
      });
      pushToast('Cancelling sync…', 'info');
    } catch (err) {
      setSyncStatus((prev) => {
        const nextStores: Record<string, StoreSyncStatus> = {};
        for (const [key, entry] of Object.entries(prev.stores)) {
          nextStores[key] =
            entry.is_running || entry.phase === 'cancelling'
              ? { ...entry, is_running: false, phase: 'error' }
              : entry;
        }
        return {
          ...prev,
          is_syncing: false,
          active_store: null,
          stores: nextStores,
        };
      });
      pushToast(`Failed to cancel sync: ${errMessage(err)}`, 'error');
    }
  }, [pushToast]);

  const launchGame = useCallback(
    async (gameId: string, sourceId?: string) => {
      const game = gamesRef.current.find((g) => g.id === gameId);
      try {
        await flushPendingSettingsSaveAsync();
        await arcusApi.launchGame(gameId, sourceId);
        pushToast(`Launching ${game?.title ?? 'game'}`, 'success');
      } catch (err) {
        pushToast(`Launch failed: ${errMessage(err)}`, 'error');
      }
    },
    [flushPendingSettingsSaveAsync, pushToast]
  );

  const installGame = useCallback(
    async (gameId: string, sourceId?: string) => {
      const game = gamesRef.current.find((g) => g.id === gameId);
      try {
        await arcusApi.installGame(gameId, sourceId);
        pushToast(`Opening installer for ${game?.title ?? 'game'}`, 'info');
      } catch (err) {
        pushToast(`Install failed: ${errMessage(err)}`, 'error');
      }
    },
    [pushToast]
  );

  const uninstallGame = useCallback(
    async (gameId: string, sourceId?: string) => {
      const game = gamesRef.current.find((g) => g.id === gameId);
      try {
        await arcusApi.uninstallGame(gameId, sourceId);
        pushToast(`Opening uninstaller for ${game?.title ?? 'game'}`, 'info');
      } catch (err) {
        pushToast(`Uninstall failed: ${errMessage(err)}`, 'error');
      }
    },
    [pushToast]
  );

  const openInstallFolder = useCallback(
    async (gameId: string, sourceId?: string) => {
      const game = gamesRef.current.find((g) => g.id === gameId);
      const sources = game?.sources ?? [];
      const targetSource = sourceId
        ? sources.find((s) => s.id === sourceId)
        : undefined;
      const candidate =
        targetSource ??
        sources.find((s) =>
          Boolean(s.install_dir?.trim() || s.executable_path?.trim() || s.rom_path?.trim())
        );
      const path =
        candidate?.install_dir?.trim() ||
        candidate?.executable_path?.trim() ||
        candidate?.rom_path?.trim() ||
        '';
      if (!path) {
        pushToast('No local install folder recorded for this game', 'warning');
        return;
      }
      try {
        await arcusApi.openInstallFolder(path);
      } catch (err) {
        pushToast(`Failed to open folder: ${errMessage(err)}`, 'error');
      }
    },
    [pushToast]
  );

  const saveEmulator = useCallback(
    async (emu: Emulator) => {
      try {
        await arcusApi.saveEmulator(emu);
        await refreshLibrary();
        pushToast(`Saved emulator "${emu.name}"`, 'success');
      } catch (err) {
        pushToast(`Failed to save emulator: ${errMessage(err)}`, 'error');
        throw err;
      }
    },
    [refreshLibrary, pushToast]
  );

  const deleteEmulator = useCallback(
    async (emuId: string) => {
      try {
        await arcusApi.deleteEmulator(emuId);
        await refreshLibrary();
        pushToast('Removed emulator profile', 'info');
      } catch (err) {
        pushToast(`Failed to delete emulator: ${errMessage(err)}`, 'error');
      }
    },
    [refreshLibrary, pushToast]
  );

  const scanEmulatorRoms = useCallback(
    async (emuId: string) => {
      try {
        const count = await arcusApi.scanEmulatorRoms(emuId);
        await refreshLibrary();
        pushToast(`Found ${count} ROM${count === 1 ? '' : 's'}`, 'success');
        return count;
      } catch (err) {
        pushToast(`ROM scan failed: ${errMessage(err)}`, 'error');
        return 0;
      }
    },
    [refreshLibrary, pushToast]
  );

  const syncValue = useMemo<SyncContextValue>(
    () => ({
      syncStatus,
      triggerSync,
      cancelSync,
    }),
    [syncStatus, triggerSync, cancelSync]
  );

  const contextMenuValue = useMemo<ContextMenuContextValue>(
    () => ({
      contextMenu,
      openContextMenu,
      openSeriesContextMenu,
      closeContextMenu,
    }),
    [
      contextMenu,
      openContextMenu,
      openSeriesContextMenu,
      closeContextMenu,
    ]
  );

  const bannerSettingsValue = useMemo<BannerSettingsContextValue>(
    () => ({
      showPlatformBanners: settings.show_platform_banners,
      bannerManifest,
      selectedPlatformBanners: settings.selected_platform_banners,
      customPlatformBanners: settings.custom_platform_banners ?? EMPTY_BANNER_MAP,
      coverAspectRatio: settings.cover_aspect_ratio,
      coverFitMode: settings.cover_fit_mode,
      dimUninstalledGames: settings.dim_uninstalled_games,
      showCollectionStackEdge: settings.show_collection_stack_edge !== false,
      showCollectionGameCount: settings.show_collection_game_count !== false,
    }),
    [
      settings.show_platform_banners,
      bannerManifest,
      settings.selected_platform_banners,
      settings.custom_platform_banners,
      settings.cover_aspect_ratio,
      settings.cover_fit_mode,
      settings.dim_uninstalled_games,
      settings.show_collection_stack_edge,
      settings.show_collection_game_count,
    ]
  );

  const toastsValue = useMemo<ToastsContextValue>(
    () => ({
      toasts,
      pushToast,
      dismissToast,
    }),
    [toasts, pushToast, dismissToast]
  );

  const collectionDropHoverValue = useMemo<CollectionDropHoverContextValue>(
    () => ({
      hoveredCollectionDropId,
      setHoveredCollectionDropId,
    }),
    [hoveredCollectionDropId]
  );

  const coreValue = useMemo<ArcusCoreContextValue>(
    () => ({
      isLoading,
      loadError,
      activeView,
      selectedGameId,
      selectedSeriesId,
      seriesHubCategoryId,
      seriesHubFilters,
      seriesHubShowHidden,
      setSeriesHubShowHidden,
      seriesListShowHidden,
      setSeriesListShowHidden,
      isPreviousViewSeriesHub,
      activeSettingsTab,
      setActiveSettingsTab,
      settingsModalOpen,
      openSettingsModal,
      closeSettingsModal,
      devMode,
      toggleDevMode,
      canGoBack,
      canGoForward,
      goBack,
      goForward,
      libraryScrollTopRef,
      pendingLibraryScrollRestore,
      clearPendingLibraryScrollRestore,
      viewScrollTopRef,
      pendingViewScrollRestore,
      clearPendingViewScrollRestore,
      navigateLibrary,
      navigateSeriesList,
      navigateSeriesHub,
      clearSeriesHubCategory,
      navigateGameDetail,
      navigateSettings,
      games,
      series,
      categories,
      categoryItems,
      emulators,
      blacklist,
      settings,
      bannerManifest,
      refreshLibrary,
      reloadLibrary: refreshLibrary,
      refreshBannerManifest,
      filters,
      updateFilters,
      resetFilters,
      selectedKeys,
      selectedGameIds,
      expandSelectedGameIds,
      toggleSelectKey,
      selectAllKeys,
      clearSelection,
      activeModal,
      setActiveModal,
      removeConfirm,
      requestRemoveGames,
      closeRemoveConfirm,
      appUpdate,
      checkingUpdate,
      installingUpdate,
      checkForUpdates,
      installAppUpdate,
      getSeriesMembers,
      getSubSeries,
      getGameCategoryIds,
      getCategoryGames,
      isGameInstalled,
      addManualGame,
      updateGame,
      bulkUpdateGames,
      mergeGames,
      splitGameSource,
      bulkUpdateMetadata,
      bulkUpdateSelectedMetadata,
      setGameStatus,
      toggleHideGame,
      hideSeries,
      removeOrBlacklistGames,
      restoreBlacklistedItem,
      clearBlacklist,
      recomputeGenerations,
      createSeries,
      updateSeries,
      deleteSeries,
      deleteUnusedSeries,
      unmergeSubSeries,
      moveGamesToSeries,
      reorderGameInSeries,
      reorderSubSeries,
      updateSettings,
      updateSettingsNow,
      cancelPendingSaves,
      registerBeforeExitFlush,
      toggleStoreEnabled,
      connectStore,
      disconnectStore,
      launchGame,
      installGame,
      uninstallGame,
      openInstallFolder,
      saveEmulator,
      deleteEmulator,
      scanEmulatorRoms,
    }),
    [
      isLoading,
      loadError,
      activeView,
      selectedGameId,
      selectedSeriesId,
      seriesHubCategoryId,
      seriesHubFilters,
      seriesHubShowHidden,
      setSeriesHubShowHidden,
      seriesListShowHidden,
      isPreviousViewSeriesHub,
      activeSettingsTab,
      setActiveSettingsTab,
      settingsModalOpen,
      openSettingsModal,
      closeSettingsModal,
      devMode,
      toggleDevMode,
      canGoBack,
      canGoForward,
      goBack,
      goForward,
      pendingLibraryScrollRestore,
      clearPendingLibraryScrollRestore,
      pendingViewScrollRestore,
      clearPendingViewScrollRestore,
      navigateLibrary,
      navigateSeriesList,
      navigateSeriesHub,
      clearSeriesHubCategory,
      navigateGameDetail,
      navigateSettings,
      games,
      series,
      categories,
      categoryItems,
      emulators,
      blacklist,
      settings,
      bannerManifest,
      refreshLibrary,
      refreshBannerManifest,
      filters,
      updateFilters,
      resetFilters,
      selectedKeys,
      selectedGameIds,
      expandSelectedGameIds,
      toggleSelectKey,
      selectAllKeys,
      clearSelection,
      activeModal,
      removeConfirm,
      requestRemoveGames,
      closeRemoveConfirm,
      appUpdate,
      checkingUpdate,
      installingUpdate,
      checkForUpdates,
      installAppUpdate,
      getSeriesMembers,
      getSubSeries,
      getGameCategoryIds,
      getCategoryGames,
      isGameInstalled,
      addManualGame,
      updateGame,
      bulkUpdateGames,
      mergeGames,
      splitGameSource,
      bulkUpdateMetadata,
      bulkUpdateSelectedMetadata,
      setGameStatus,
      toggleHideGame,
      hideSeries,
      removeOrBlacklistGames,
      restoreBlacklistedItem,
      clearBlacklist,
      recomputeGenerations,
      createSeries,
      updateSeries,
      deleteSeries,
      deleteUnusedSeries,
      unmergeSubSeries,
      moveGamesToSeries,
      reorderGameInSeries,
      reorderSubSeries,
      updateSettings,
      updateSettingsNow,
      cancelPendingSaves,
      registerBeforeExitFlush,
      toggleStoreEnabled,
      connectStore,
      disconnectStore,
      launchGame,
      installGame,
      uninstallGame,
      openInstallFolder,
      saveEmulator,
      deleteEmulator,
      scanEmulatorRoms,
    ]
  );

  return (
    <ArcusCoreContext.Provider value={coreValue}>
      <BannerSettingsContext.Provider value={bannerSettingsValue}>
        <SyncContext.Provider value={syncValue}>
          <ContextMenuContext.Provider value={contextMenuValue}>
            <ToastsContext.Provider value={toastsValue}>
              <CollectionDropHoverContext.Provider value={collectionDropHoverValue}>
                {children}
              </CollectionDropHoverContext.Provider>
            </ToastsContext.Provider>
          </ContextMenuContext.Provider>
        </SyncContext.Provider>
      </BannerSettingsContext.Provider>
    </ArcusCoreContext.Provider>
  );
}

export function useCollectionDropHover(): CollectionDropHoverContextValue {
  const ctx = useContext(CollectionDropHoverContext);
  if (!ctx) throw new Error('useCollectionDropHover must be used within ArcusProvider');
  return ctx;
}

export function useArcusSync(): SyncContextValue {
  const ctx = useContext(SyncContext);
  if (!ctx) throw new Error('useArcusSync must be used within ArcusProvider');
  return ctx;
}

export function useArcusContextMenu(): ContextMenuContextValue {
  const ctx = useContext(ContextMenuContext);
  if (!ctx) throw new Error('useArcusContextMenu must be used within ArcusProvider');
  return ctx;
}

export function useArcusBannerSettings(): BannerSettingsContextValue {
  const ctx = useContext(BannerSettingsContext);
  if (!ctx) throw new Error('useArcusBannerSettings must be used within ArcusProvider');
  return ctx;
}

export function useArcusToasts(): ToastsContextValue {
  const ctx = useContext(ToastsContext);
  if (!ctx) throw new Error('useArcusToasts must be used within ArcusProvider');
  return ctx;
}

export function useArcusCore(): ArcusCoreContextValue {
  const ctx = useContext(ArcusCoreContext);
  if (!ctx) throw new Error('useArcusCore must be used within ArcusProvider');
  return ctx;
}

export function useArcus(): ArcusContextValue {
  const core = useContext(ArcusCoreContext);
  const sync = useContext(SyncContext);
  const ctxMenu = useContext(ContextMenuContext);
  const toasts = useContext(ToastsContext);
  if (!core || !sync || !ctxMenu || !toasts) {
    throw new Error('useArcus must be used within ArcusProvider');
  }
  return useMemo<ArcusContextValue>(
    () => ({
      ...core,
      ...sync,
      ...ctxMenu,
      ...toasts,
    }),
    [core, sync, ctxMenu, toasts]
  );
}
