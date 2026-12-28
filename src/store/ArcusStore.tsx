import React, {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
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
  CoverAspectRatio,
  CoverFitMode,
  Emulator,
  Game,
  LauncherType,
  LibraryFilterState,
  MetadataSourceId,
  Series,
  SidebarLayoutSettings,
  SmartCategoryRules,
  StoreLauncherType,
  StoreSyncStatus,
  SyncStatus,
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
  | 'collections'
  | 'sync'
  | 'metadata'
  | 'emulators'
  | 'generations'
  | 'backup'
  | 'blacklist';

export type ActiveModal =
  | { type: 'none' }
  | { type: 'edit_game'; gameId: string }
  | { type: 'bulk_edit_games'; gameIds: string[] }
  | { type: 'bulk_search_metadata'; gameIds: string[] }
  | { type: 'merge_games'; gameIds: string[] }
  | { type: 'edit_series'; seriesId: string }
  | { type: 'edit_category'; categoryId: string }
  | { type: 'add_manual_game' }
  | { type: 'create_sub_series'; parentSeriesId: string }
  | { type: 'create_category'; initialRules?: SmartCategoryRules }
  | { type: 'search_metadata'; gameId: string; initialSource: MetadataSourceId };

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
  category_id: null,
  sort_by: 'title',
  view_mode: 'series_merged',
};

function normalizeGame(g: Game): Game {
  return {
    ...g,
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
        sourceMetadataRoutes[key] = {
          ...DEFAULT_SOURCE_METADATA_ROUTES[key],
          ...incoming.source_metadata_routes[key],
        };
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
    cover_aspect_ratio:
      incoming.cover_aspect_ratio === 'igdb' ||
      incoming.cover_aspect_ratio === '3:4' ||
      incoming.cover_aspect_ratio === '2:3' ||
      incoming.cover_aspect_ratio === '1:1'
        ? incoming.cover_aspect_ratio
        : 'igdb',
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
        // Ignore if even compact snapshot exceeds quota
      }
    }
  }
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
  openCategoryContextMenu: (x: number, y: number, categoryId: string) => void;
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
  pushToast: (message: string, tone?: ToastMessage['tone']) => void;
  dismissToast: (id: string) => void;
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
  isPreviousViewSeriesHub: (seriesId: string, parentSeriesId?: string | null) => boolean;
  activeSettingsTab: SettingsTab;
  setActiveSettingsTab: (tab: SettingsTab) => void;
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
  navigateHome: () => void;
  navigateSeriesList: () => void;
  navigateSeriesHub: (
    seriesId: string,
    categoryId?: string | null,
    filterSnapshot?: LibraryFilterState | null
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
  refreshBannerManifest: () => Promise<void>;

  // Filters & Selection
  filters: LibraryFilterState;
  updateFilters: (patch: Partial<LibraryFilterState>) => void;
  resetFilters: () => void;
  selectedKeys: string[];
  selectedGameIds: string[];
  toggleSelectKey: (key: string, opts?: { ctrl?: boolean; shift?: boolean; visibleKeys?: string[] }) => void;
  selectAllKeys: (keys: string[]) => void;
  clearSelection: () => void;

  // Modals / Remove Confirm
  activeModal: ActiveModal;
  setActiveModal: (modal: ActiveModal) => void;
  removeConfirm: { gameIds: string[] } | null;
  requestRemoveGames: (gameIds: string[]) => void;
  closeRemoveConfirm: () => void;

  // Sidebar Edit Mode & Collapse
  isEditingSidebar: boolean;
  setIsEditingSidebar: (editing: boolean) => void;
  updateSidebarLayout: (layout: SidebarLayoutSettings) => Promise<void>;
  sidebarCollapsed: boolean;
  toggleSidebarCollapsed: () => void;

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
  getCategoryGameCount: (categoryId: string) => number;
  isGameInstalled: (game: Game) => boolean;

  // Real IPC Mutations
  addManualGame: (input: { title: string; executablePath: string; launchArgs: string; platform: string }) => Promise<void>;
  updateGame: (game: Game, categoryIds?: string[]) => Promise<void>;
  bulkUpdateGames: (req: BulkUpdateGamesRequest) => Promise<void>;
  mergeGames: (
    primaryGameId: string,
    secondaryGameIds: string[],
    sourceLabels?: Record<string, string>
  ) => Promise<void>;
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
  toggleFavorite: (gameId: string) => Promise<void>;
  toggleHideGame: (gameIds: string[], hidden: boolean) => Promise<void>;
  hideSeries: (seriesId: string, hidden: boolean) => Promise<void>;
  removeOrBlacklistGames: (gameIds: string[], blacklist: boolean) => Promise<void>;
  restoreBlacklistedItem: (itemId: string) => Promise<void>;
  clearBlacklist: () => Promise<void>;
  recomputeGenerations: () => Promise<number>;

  createSeries: (name: string, parentSeriesId?: string | null) => Promise<Series | null>;
  updateSeries: (seriesItem: Series) => Promise<void>;
  deleteSeries: (seriesId: string) => Promise<void>;
  deleteUnusedSeries: () => Promise<number>;
  unmergeSubSeries: (seriesId: string) => Promise<void>;
  moveGamesToSeries: (gameIds: string[], seriesId: string | null) => Promise<void>;
  reorderGameInSeries: (seriesId: string, draggedId: string, targetId: string) => Promise<void>;
  reorderSubSeries: (parentSeriesId: string, orderedSubIds: string[]) => Promise<void>;

  createCategory: (
    name: string,
    opts?: { isSmartFilter?: boolean; filterRulesJson?: string | null; pinToHome?: boolean }
  ) => Promise<Category | null>;
  updateCategory: (cat: Category) => Promise<void>;
  deleteCategory: (categoryId: string) => Promise<void>;
  addGamesToCategory: (gameIds: string[], categoryId: string) => Promise<void>;

  updateSettings: (patch: Partial<AppSettings>) => Promise<void>;
  toggleStoreEnabled: (store: StoreLauncherType, enabled: boolean) => Promise<void>;
  connectStore: (store: StoreLauncherType) => Promise<void>;
  disconnectStore: (store: StoreLauncherType) => Promise<void>;

  launchGame: (gameId: string, sourceId?: string) => Promise<void>;
  installGame: (gameId: string, sourceId?: string) => Promise<void>;
  uninstallGame: (gameId: string, sourceId?: string) => Promise<void>;
  openInstallFolder: (gameId: string) => Promise<void>;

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

  // Navigation history stack
  const [history, setHistory] = useState<NavEntry[]>([
    {
      view: 'library',
      selectedGameId: null,
      selectedSeriesId: null,
      activeSettingsTab: 'general',
      libraryScrollTop: 0,
    },
  ]);
  const [historyIndex, setHistoryIndex] = useState(0);
  const libraryScrollTopRef = useRef(0);
  const [pendingLibraryScrollRestore, setPendingLibraryScrollRestore] = useState<number | null>(null);
  const viewScrollTopRef = useRef(0);
  const [pendingViewScrollRestore, setPendingViewScrollRestore] =
    useState<PendingViewScrollRestore | null>(null);

  const currentNav = history[historyIndex] ?? history[0];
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

  const [filters, setFilters] = useState<LibraryFilterState>(() =>
    initialCache
      ? { ...DEFAULT_FILTERS, view_mode: initialCache.settings.library_view_mode }
      : DEFAULT_FILTERS
  );
  const [selectedKeys, setSelectedKeys] = useState<string[]>([]);
  const [lastSelectedKey, setLastSelectedKey] = useState<string | null>(null);
  const [activeModal, setActiveModal] = useState<ActiveModal>({ type: 'none' });
  const [removeConfirm, setRemoveConfirm] = useState<{ gameIds: string[] } | null>(null);
  const [isEditingSidebar, setIsEditingSidebar] = useState(false);
  const [contextMenu, setContextMenu] = useState<ContextMenuState | null>(null);
  const [toasts, setToasts] = useState<ToastMessage[]>([]);
  const [appUpdate, setAppUpdate] = useState<AppUpdateInfo | null>(null);
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [installingUpdate, setInstallingUpdate] = useState(false);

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
  const selectedGameIdRef = useRef<string | null>(selectedGameId);
  selectedGameIdRef.current = selectedGameId;
  const selectedSeriesIdRef = useRef<string | null>(selectedSeriesId);
  selectedSeriesIdRef.current = selectedSeriesId;
  const filtersRef = useRef<LibraryFilterState>(filters);
  filtersRef.current = filters;
  const isEditingSidebarRef = useRef<boolean>(isEditingSidebar);
  isEditingSidebarRef.current = isEditingSidebar;
  const hasOpenModal = activeModal.type !== 'none' || removeConfirm !== null;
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

  const pushToast = useCallback((message: string, tone: ToastMessage['tone'] = 'info') => {
    if (tone === 'success' || tone === 'info') return;
    const id = `toast-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`;
    setToasts((prev) => [...prev.slice(-3), { id, message, tone }]);
    window.setTimeout(() => {
      setToasts((prev) => prev.filter((t) => t.id !== id));
    }, tone === 'error' ? 5500 : 3200);
  }, []);

  const dismissToast = useCallback((id: string) => {
    setToasts((prev) => prev.filter((t) => t.id !== id));
  }, []);

  const refreshLibrary = useCallback(async () => {
    if (!isTauriRuntime()) {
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
          const payload = await arcusApi.loadLibrary();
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
          setSettings(normSettings);
          setFilters((f) => ({ ...f, view_mode: normSettings.library_view_mode }));
          if (payload.sync_status) {
            setSyncStatus(payload.sync_status);
          }
          setLoadError(null);
          writeStartupCache({
            games: normGames,
            series: nextSeries,
            categories: nextCategories,
            category_items: nextCategoryItems,
            settings: normSettings,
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

    void listen<StoreSyncStatus>('sync-progress', (event) => {
      const payload = event.payload;
      setSyncStatus((prev) => {
        const nextStores = { ...prev.stores, [payload.store]: payload };
        const runningEntry = Object.values(nextStores).find((s) => s.is_running);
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
      setHistory((prev) => {
        const sliced = prev.slice(0, historyIndex + 1);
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
        return [...sliced.slice(-49), entry];
      });
      setHistoryIndex((i) => Math.min(49, i + 1));
      if (next.view !== 'library') {
        setSelectedKeys([]);
        setLastSelectedKey(null);
      }
    },
    [historyIndex]
  );

  const canGoBack = historyIndex > 0;
  const canGoForward = historyIndex < history.length - 1;

  const goBack = useCallback(() => {
    if (historyIndex <= 0) return;
    const targetIdx = historyIndex - 1;
    const target = history[targetIdx];
    const outgoing = history[historyIndex];
    if (outgoing) {
      setHistory((prev) =>
        prev.map((entry, idx) =>
          idx === historyIndex
            ? outgoing.view === 'library'
              ? { ...entry, libraryScrollTop: libraryScrollTopRef.current }
              : { ...entry, scrollTop: viewScrollTopRef.current }
            : entry
        )
      );
    }
    setHistoryIndex(targetIdx);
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
  }, [history, historyIndex]);

  const goForward = useCallback(() => {
    if (historyIndex >= history.length - 1) return;
    const targetIdx = historyIndex + 1;
    const target = history[targetIdx];
    const outgoing = history[historyIndex];
    if (outgoing) {
      setHistory((prev) =>
        prev.map((entry, idx) =>
          idx === historyIndex
            ? outgoing.view === 'library'
              ? { ...entry, libraryScrollTop: libraryScrollTopRef.current }
              : { ...entry, scrollTop: viewScrollTopRef.current }
            : entry
        )
      );
    }
    setHistoryIndex(targetIdx);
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
  }, [history, historyIndex]);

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

  const setActiveSettingsTab = useCallback(
    (tab: SettingsTab) => {
      setHistory((prev) =>
        prev.map((entry, idx) =>
          idx === historyIndex ? { ...entry, activeSettingsTab: tab } : entry
        )
      );
    },
    [historyIndex]
  );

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
        setFilters((prev) => ({
          ...prev,
          sources: opts.resetSource ? [] : prev.sources,
          category_id: opts.resetCategory ? null : prev.category_id,
          favorites_only: opts.favoritesOnly !== undefined ? opts.favoritesOnly : prev.favorites_only,
        }));
      }
      if (activeView !== 'library') {
        if (filterViewChanged) {
          setPendingLibraryScrollRestore(null);
          libraryScrollTopRef.current = 0;
        } else {
          const lastLib = [...history]
            .slice(0, historyIndex)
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
    [activeView, activeSettingsTab, history, historyIndex, pushNav]
  );

  const navigateHome = useCallback(() => {
    if (activeView !== 'home') {
      const lastHome = [...history]
        .slice(0, historyIndex + 1)
        .reverse()
        .find((h) => h.view === 'home');
      if (lastHome && (lastHome.scrollTop ?? 0) > 0) {
        setPendingViewScrollRestore({
          view: 'home',
          seriesId: null,
          scrollTop: lastHome.scrollTop ?? 0,
        });
      }
    }
    pushNav({ view: 'home', selectedGameId: null, selectedSeriesId: null, activeSettingsTab });
  }, [activeView, activeSettingsTab, history, historyIndex, pushNav]);

  const navigateSeriesList = useCallback(() => {
    if (activeView !== 'series') {
      const lastSeries = [...history]
        .slice(0, historyIndex + 1)
        .reverse()
        .find((h) => h.view === 'series');
      if (lastSeries && (lastSeries.scrollTop ?? 0) > 0) {
        setPendingViewScrollRestore({
          view: 'series',
          seriesId: null,
          scrollTop: lastSeries.scrollTop ?? 0,
        });
      }
    }
    pushNav({ view: 'series', selectedGameId: null, selectedSeriesId: null, activeSettingsTab });
  }, [activeView, activeSettingsTab, history, historyIndex, pushNav]);

  const navigateSeriesHub = useCallback(
    (
      seriesId: string,
      categoryId?: string | null,
      filterSnapshot?: LibraryFilterState | null
    ) => {
      if (
        activeView === 'game_detail' &&
        categoryId === undefined &&
        filterSnapshot === undefined
      ) {
        let prev: NavEntry | undefined;
        for (let i = historyIndex - 1; i >= 0; i -= 1) {
          const entry = history[i];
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
        seriesHubShowHidden: Boolean(filterSnapshot?.show_hidden),
        activeSettingsTab,
      });
    },
    [activeView, activeSettingsTab, history, historyIndex, pushNav]
  );

  const clearSeriesHubCategory = useCallback(() => {
    setHistory((prev) =>
      prev.map((entry, idx) =>
        idx === historyIndex
          ? { ...entry, seriesHubCategoryId: null, seriesHubFilters: null }
          : entry
      )
    );
  }, [historyIndex]);

  const setSeriesHubShowHidden = useCallback(
    (show: boolean) => {
      setHistory((prev) =>
        prev.map((entry, idx) =>
          idx === historyIndex ? { ...entry, seriesHubShowHidden: show } : entry
        )
      );
    },
    [historyIndex]
  );

  const isPreviousViewSeriesHub = useCallback(
    (seriesId: string, parentSeriesId?: string | null) => {
      if (historyIndex <= 0) return false;
      const prev = history[historyIndex - 1];
      if (!prev || prev.view !== 'series_hub') return false;
      return (
        prev.selectedSeriesId === seriesId ||
        Boolean(parentSeriesId && prev.selectedSeriesId === parentSeriesId)
      );
    },
    [history, historyIndex]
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

  const navigateSettings = useCallback(
    (tab?: SettingsTab) => {
      pushNav({
        view: 'settings',
        selectedGameId,
        selectedSeriesId,
        activeSettingsTab: tab ?? activeSettingsTab,
      });
    },
    [activeSettingsTab, pushNav, selectedGameId, selectedSeriesId]
  );

  const updateFilters = useCallback((patch: Partial<LibraryFilterState>) => {
    setFilters((prev) => ({ ...prev, ...patch }));
  }, []);

  const resetFilters = useCallback(() => {
    setFilters((prev) => ({
      ...DEFAULT_FILTERS,
      view_mode: prev.view_mode,
      category_id: prev.category_id,
      favorites_only: prev.favorites_only,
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
      const ids = new Set<string>([seriesId]);
      if (includeSubSeries) {
        for (const s of series) {
          if (s.parent_series_id === seriesId) ids.add(s.id);
        }
      }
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

  const getCategoryGameCount = useCallback(
    (categoryId: string) => getCategoryGames(categoryId).length,
    [getCategoryGames]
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

  // Expand selected keys (including merged collections) into unique game IDs
  const selectedGameIds = useMemo(() => {
    const out = new Set<string>();
    for (const key of selectedKeys) {
      if (key.startsWith('game:')) {
        out.add(key.slice(5));
      } else if (key.startsWith('series:')) {
        const sid = key.slice(7);
        for (const m of getSeriesMembers(sid, true)) {
          out.add(m.id);
        }
      }
    }
    return Array.from(out);
  }, [selectedKeys, getSeriesMembers]);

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

  const openCategoryContextMenu = useCallback((x: number, y: number, categoryId: string) => {
    setContextMenu({ kind: 'category', x, y, categoryId });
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
    async (req: BulkUpdateGamesRequest) => {
      try {
        await arcusApi.bulkUpdateGames(req);
        await refreshLibrary();
        pushToast(`Updated ${req.game_ids.length} game${req.game_ids.length === 1 ? '' : 's'}`, 'success');
      } catch (err) {
        pushToast(`Bulk update failed: ${errMessage(err)}`, 'error');
        throw err;
      }
    },
    [refreshLibrary, pushToast]
  );

  const mergeGames = useCallback(
    async (
      primaryGameId: string,
      secondaryGameIds: string[],
      sourceLabels?: Record<string, string>
    ) => {
      try {
        await arcusApi.mergeGames(primaryGameId, secondaryGameIds, sourceLabels);
        clearSelection();
        await refreshLibrary();
      } catch (err) {
        pushToast(`Failed to merge games: ${errMessage(err)}`, 'error');
        throw err;
      }
    },
    [clearSelection, refreshLibrary, pushToast]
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
        throw err;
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
        throw err;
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
      const updated = { ...target, completion_status: status };
      setGames((prev) => prev.map((g) => (g.id === gameId ? updated : g)));
      try {
        await arcusApi.updateGame(updated);
      } catch (err) {
        await refreshLibrary();
        pushToast(`Failed to update status: ${errMessage(err)}`, 'error');
      }
    },
    [refreshLibrary, pushToast]
  );

  const toggleFavorite = useCallback(
    async (gameId: string) => {
      const target = gamesRef.current.find((g) => g.id === gameId);
      if (!target) return;
      const updated = { ...target, is_favorite: !target.is_favorite };
      setGames((prev) => prev.map((g) => (g.id === gameId ? updated : g)));
      try {
        await arcusApi.updateGame(updated);
      } catch (err) {
        await refreshLibrary();
        pushToast(`Failed to toggle favorite: ${errMessage(err)}`, 'error');
      }
    },
    [refreshLibrary, pushToast]
  );

  const toggleHideGame = useCallback(
    async (gameIds: string[], hidden: boolean) => {
      if (gameIds.length === 0) return;
      const idSet = new Set(gameIds);
      setGames((prev) =>
        prev.map((g) => (idSet.has(g.id) ? { ...g, is_hidden: hidden } : g))
      );
      clearSelection();
      pushToast(
        `${hidden ? 'Hidden' : 'Unhidden'} ${gameIds.length} game${gameIds.length === 1 ? '' : 's'}`,
        'info'
      );
      try {
        await arcusApi.setGamesHidden(gameIds, hidden);
      } catch (err) {
        await refreshLibrary();
        pushToast(`Failed to update visibility: ${errMessage(err)}`, 'error');
      }
    },
    [refreshLibrary, clearSelection, pushToast]
  );

  const hideSeries = useCallback(
    async (seriesId: string, hidden: boolean) => {
      const ids = new Set<string>([seriesId]);
      for (const s of seriesRef.current) {
        if (s.parent_series_id === seriesId) {
          ids.add(s.id);
        }
      }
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
      const entries: BlacklistGameEntry[] = shouldBlacklist
        ? gameIds.map((id) => {
            const game = gamesRef.current.find((g) => g.id === id);
            const src = game?.sources?.[0];
            const sourceType: BlacklistSourceType =
              src?.launcher_type === 'emulator'
                ? 'rom'
                : !src || src.launcher_type === 'custom'
                  ? 'steam'
                  : src.launcher_type;
            const identifier =
              src?.external_app_id ?? src?.rom_path ?? src?.executable_path ?? id;
            return {
              game_id: id,
              source_type: sourceType,
              identifier,
              title: game?.title ?? id,
            };
          })
        : [];

      // Immediate optimistic UI update
      setRemoveConfirm(null);
      clearSelection();
      setGames((prev) => prev.filter((g) => !idSet.has(g.id)));
      setCategoryItems((prev) => prev.filter((ci) => !idSet.has(ci.game_id)));
      if (selectedGameIdRef.current && idSet.has(selectedGameIdRef.current)) {
        navigateLibraryRef.current();
      }
      pushToast(
        shouldBlacklist
          ? `Removed & blacklisted ${gameIds.length} game${gameIds.length === 1 ? '' : 's'} (files untouched)`
          : `Removed ${gameIds.length} game${gameIds.length === 1 ? '' : 's'} from Arcus`,
        'warning'
      );

      try {
        if (shouldBlacklist) {
          const added = await arcusApi.blacklistGamesBatch(entries);
          if (added.length > 0) {
            setBlacklist((prev) => [...prev, ...added]);
          }
        } else {
          await arcusApi.removeGamesBatch(gameIds);
        }
      } catch (err) {
        await refreshLibrary();
        pushToast(`Failed to remove game(s): ${errMessage(err)}`, 'error');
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
    async (updated: Series) => {
      const nextSeries: Series = {
        ...updated,
        name: toSmartTitleCase(updated.name),
        is_manual_override: true,
      };
      setSeries((prev) => prev.map((s) => (s.id === updated.id ? nextSeries : s)));
      pushToast(`Updated "${nextSeries.name}"`, 'success');
      try {
        await arcusApi.updateSeries(nextSeries);
      } catch (err) {
        await refreshLibrary();
        pushToast(`Failed to update collection: ${errMessage(err)}`, 'error');
      }
    },
    [refreshLibrary, pushToast]
  );

  const deleteSeries = useCallback(
    async (seriesId: string) => {
      setSeries((prev) => prev.filter((s) => s.id !== seriesId));
      setGames((prev) =>
        prev.map((g) => (g.series_id === seriesId ? { ...g, series_id: null } : g))
      );
      if (selectedSeriesIdRef.current === seriesId) {
        navigateSeriesListRef.current();
      }
      pushToast('Deleted collection', 'info');
      try {
        await arcusApi.deleteSeries(seriesId);
      } catch (err) {
        await refreshLibrary();
        pushToast(`Failed to delete collection: ${errMessage(err)}`, 'error');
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
      setGames((prev) =>
        prev.map((g) =>
          idSet.has(g.id)
            ? { ...g, series_id: targetSeriesId, is_series_manual_override: true }
            : g
        )
      );
      clearSelection();
      pushToast(`Moved ${gameIds.length} game${gameIds.length === 1 ? '' : 's'} to ${dest}`, 'success');
      try {
        await arcusApi.moveGamesToSeriesBatch(gameIds, targetSeriesId, true);
      } catch (err) {
        await refreshLibrary();
        pushToast(`Failed to move game(s): ${errMessage(err)}`, 'error');
      }
    },
    [refreshLibrary, clearSelection, pushToast]
  );

  const reorderGameInSeries = useCallback(
    async (seriesId: string, draggedId: string, targetId: string) => {
      const members = gamesRef.current
        .filter((g) => g.series_id === seriesId)
        .sort((a, b) => a.series_position - b.series_position);
      const fromIdx = members.findIndex((g) => g.id === draggedId);
      const toIdx = members.findIndex((g) => g.id === targetId);
      if (fromIdx === -1 || toIdx === -1 || fromIdx === toIdx) return;
      const reordered = [...members];
      const [moved] = reordered.splice(fromIdx, 1);
      reordered.splice(toIdx, 0, moved);
      try {
        await arcusApi.reorderGamesInSeries(reordered.map((g) => g.id));
        await refreshLibrary();
      } catch (err) {
        pushToast(`Failed to reorder: ${errMessage(err)}`, 'error');
      }
    },
    [refreshLibrary, pushToast]
  );

  const reorderSubSeries = useCallback(
    async (parentSeriesId: string, orderedSubIds: string[]) => {
      if (orderedSubIds.length === 0) return;
      const posMap = new Map<string, number>();
      orderedSubIds.forEach((id, idx) => posMap.set(id, idx));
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
      try {
        await arcusApi.reorderSubSeries(orderedSubIds);
        await refreshLibrary();
      } catch (err) {
        pushToast(`Failed to reorder sub-collections: ${errMessage(err)}`, 'error');
        await refreshLibrary();
      }
    },
    [refreshLibrary, pushToast]
  );

  const createCategory = useCallback(
    async (
      name: string,
      opts?: { isSmartFilter?: boolean; filterRulesJson?: string | null; pinToHome?: boolean }
    ): Promise<Category | null> => {
      try {
        const formattedName = toSmartTitleCase(name);
        const isSmartFilter = Boolean(opts?.isSmartFilter);
        const filterRulesJson = opts?.filterRulesJson ?? null;
        const pinToHome = Boolean(opts?.pinToHome);
        let created: Category;
        if (isSmartFilter || filterRulesJson !== null) {
          if (!isTauriRuntime()) {
            throw new Error('Tauri desktop runtime is required for "create_category".');
          }
          created = await invoke<Category>('create_category', {
            name: formattedName,
            isSmartFilter,
            filterRulesJson,
            pinToHome,
          });
        } else {
          created = await arcusApi.createCategory(formattedName, pinToHome);
        }
        setCategories((prev) => [...prev, created]);
        pushToast(`Created category "${formattedName}"`, 'success');
        return created;
      } catch (err) {
        pushToast(`Failed to create category: ${errMessage(err)}`, 'error');
        return null;
      }
    },
    [pushToast]
  );

  const updateCategory = useCallback(
    async (cat: Category) => {
      const nextCat: Category = { ...cat, name: toSmartTitleCase(cat.name) };
      setCategories((prev) => prev.map((c) => (c.id === cat.id ? nextCat : c)));
      pushToast(`Updated category "${nextCat.name}"`, 'success');
      try {
        await arcusApi.updateCategory(nextCat);
      } catch (err) {
        await refreshLibrary();
        pushToast(`Failed to update category: ${errMessage(err)}`, 'error');
      }
    },
    [refreshLibrary, pushToast]
  );

  const deleteCategory = useCallback(
    async (categoryId: string) => {
      setCategories((prev) => prev.filter((c) => c.id !== categoryId));
      setCategoryItems((prev) => prev.filter((ci) => ci.category_id !== categoryId));
      if (filtersRef.current.category_id === categoryId) {
        setFilters((f) => ({ ...f, category_id: null }));
      }
      pushToast('Deleted category', 'info');
      try {
        await arcusApi.deleteCategory(categoryId);
      } catch (err) {
        await refreshLibrary();
        pushToast(`Failed to delete category: ${errMessage(err)}`, 'error');
      }
    },
    [refreshLibrary, pushToast]
  );

  const addGamesToCategory = useCallback(
    async (gameIds: string[], categoryId: string) => {
      try {
        await arcusApi.addGamesToCategory(gameIds, categoryId);
        await refreshLibrary();
        clearSelection();
        const catName = categoriesRef.current.find((c) => c.id === categoryId)?.name ?? 'Category';
        pushToast(`Added ${gameIds.length} game${gameIds.length === 1 ? '' : 's'} to ${catName}`, 'success');
      } catch (err) {
        pushToast(`Failed to add to category: ${errMessage(err)}`, 'error');
      }
    },
    [refreshLibrary, clearSelection, pushToast]
  );

  const updateSettings = useCallback(
    async (patch: Partial<AppSettings>) => {
      const next: AppSettings = { ...settingsRef.current, ...patch };
      settingsRef.current = next;
      setSettings(next);
      if (patch.library_view_mode) {
        setFilters((f) => ({ ...f, view_mode: patch.library_view_mode! }));
      }
      if (!isTauriRuntime()) return;
      try {
        await arcusApi.saveSettings(next);
      } catch (err) {
        pushToast(`Failed to save settings: ${errMessage(err)}`, 'error');
      }
    },
    [pushToast]
  );

  const sidebarCollapsed = settings.sidebar_collapsed;

  const toggleSidebarCollapsed = useCallback(() => {
    const nextCollapsed = !settingsRef.current.sidebar_collapsed;
    if (nextCollapsed && isEditingSidebarRef.current) {
      setIsEditingSidebar(false);
    }
    void updateSettings({ sidebar_collapsed: nextCollapsed });
  }, [updateSettings]);

  const updateSidebarLayout = useCallback(
    async (layout: SidebarLayoutSettings) => {
      await updateSettings({ sidebar_layout: layout });
    },
    [updateSettings]
  );

  const toggleStoreEnabled = useCallback(
    async (store: StoreLauncherType, enabled: boolean) => {
      const nextStores = {
        ...settings.stores,
        [store]: { ...settings.stores[store], enabled },
      };
      await updateSettings({ stores: nextStores });
    },
    [settings.stores, updateSettings]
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

      try {
        await arcusApi.syncStore(target, includeOwned);
        await refreshLibrary();
        setSyncStatus((prev) => ({ ...prev, is_syncing: false, active_store: null }));
        pushToast(
          target === 'all'
            ? 'Library sync complete'
            : `${LAUNCHER_LABELS[target]} sync complete`,
          'success'
        );
      } catch (err) {
        setSyncStatus((prev) => ({ ...prev, is_syncing: false, active_store: null }));
        pushToast(`Sync failed: ${errMessage(err)}`, 'error');
      }
    },
    [refreshLibrary, pushToast]
  );

  const cancelSync = useCallback(async () => {
    try {
      await arcusApi.cancelSync();
      setSyncStatus((prev) => ({ ...prev, is_syncing: false, active_store: null }));
      pushToast('Sync cancelled', 'info');
    } catch (err) {
      pushToast(`Failed to cancel sync: ${errMessage(err)}`, 'error');
    }
  }, [pushToast]);

  const launchGame = useCallback(
    async (gameId: string, sourceId?: string) => {
      const game = gamesRef.current.find((g) => g.id === gameId);
      try {
        await arcusApi.launchGame(gameId, sourceId);
        pushToast(`Launching ${game?.title ?? 'game'}`, 'success');
      } catch (err) {
        pushToast(`Launch failed: ${errMessage(err)}`, 'error');
      }
    },
    [pushToast]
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
    async (gameId: string) => {
      const game = gamesRef.current.find((g) => g.id === gameId);
      const src = game?.sources?.find((s) => s.install_dir || s.executable_path || s.rom_path);
      const path = src?.install_dir ?? src?.executable_path ?? src?.rom_path;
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
      openCategoryContextMenu,
      closeContextMenu,
    }),
    [
      contextMenu,
      openContextMenu,
      openSeriesContextMenu,
      openCategoryContextMenu,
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
      isPreviousViewSeriesHub,
      activeSettingsTab,
      setActiveSettingsTab,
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
      navigateHome,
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
      toggleSelectKey,
      selectAllKeys,
      clearSelection,
      activeModal,
      setActiveModal,
      removeConfirm,
      requestRemoveGames,
      closeRemoveConfirm,
      isEditingSidebar,
      setIsEditingSidebar,
      updateSidebarLayout,
      sidebarCollapsed,
      toggleSidebarCollapsed,
      appUpdate,
      checkingUpdate,
      installingUpdate,
      checkForUpdates,
      installAppUpdate,
      getSeriesMembers,
      getSubSeries,
      getGameCategoryIds,
      getCategoryGames,
      getCategoryGameCount,
      isGameInstalled,
      addManualGame,
      updateGame,
      bulkUpdateGames,
      mergeGames,
      splitGameSource,
      bulkUpdateMetadata,
      bulkUpdateSelectedMetadata,
      setGameStatus,
      toggleFavorite,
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
      createCategory,
      updateCategory,
      deleteCategory,
      addGamesToCategory,
      updateSettings,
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
      isPreviousViewSeriesHub,
      activeSettingsTab,
      setActiveSettingsTab,
      canGoBack,
      canGoForward,
      goBack,
      goForward,
      pendingLibraryScrollRestore,
      clearPendingLibraryScrollRestore,
      pendingViewScrollRestore,
      clearPendingViewScrollRestore,
      navigateLibrary,
      navigateHome,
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
      toggleSelectKey,
      selectAllKeys,
      clearSelection,
      activeModal,
      removeConfirm,
      requestRemoveGames,
      closeRemoveConfirm,
      isEditingSidebar,
      updateSidebarLayout,
      sidebarCollapsed,
      toggleSidebarCollapsed,
      appUpdate,
      checkingUpdate,
      installingUpdate,
      checkForUpdates,
      installAppUpdate,
      getSeriesMembers,
      getSubSeries,
      getGameCategoryIds,
      getCategoryGames,
      getCategoryGameCount,
      isGameInstalled,
      addManualGame,
      updateGame,
      bulkUpdateGames,
      mergeGames,
      splitGameSource,
      bulkUpdateMetadata,
      bulkUpdateSelectedMetadata,
      setGameStatus,
      toggleFavorite,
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
      createCategory,
      updateCategory,
      deleteCategory,
      addGamesToCategory,
      updateSettings,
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
              {children}
            </ToastsContext.Provider>
          </ContextMenuContext.Provider>
        </SyncContext.Provider>
      </BannerSettingsContext.Provider>
    </ArcusCoreContext.Provider>
  );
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
