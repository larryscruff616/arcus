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
import type {
  AppSettings,
  BannerManifest,
  BlacklistedItem,
  BulkUpdateGamesRequest,
  Category,
  CategoryItem,
  CompletionStatus,
  Emulator,
  Game,
  LauncherType,
  LibraryFilterState,
  Series,
  StoreLauncherType,
  SyncStatus,
} from '../types/arcus';
import { arcusApi, isTauriRuntime } from '../lib/api';
import {
  DEFAULT_METADATA_SOURCES,
  LAUNCHER_LABELS,
  normalizeControllerSupport,
  STORE_LAUNCHERS,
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
  | 'sync'
  | 'metadata'
  | 'emulators'
  | 'backup'
  | 'blacklist';

export type ActiveModal =
  | { type: 'none' }
  | { type: 'edit_game'; gameId: string }
  | { type: 'bulk_edit_games'; gameIds: string[] }
  | { type: 'edit_series'; seriesId: string }
  | { type: 'edit_category'; categoryId: string }
  | { type: 'add_manual_game' }
  | { type: 'create_sub_series'; parentSeriesId: string }
  | { type: 'create_category' };

export interface ContextMenuState {
  x: number;
  y: number;
  gameId: string;
}

export interface ToastMessage {
  id: string;
  message: string;
  tone: 'info' | 'success' | 'warning' | 'error';
}

interface NavEntry {
  view: ActiveView;
  selectedGameId: string | null;
  selectedSeriesId: string | null;
  activeSettingsTab: SettingsTab;
  libraryScrollTop: number;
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
  show_platform_banners: true,
  selected_platform_banners: {},
  custom_platform_banners: {},
  poster_zoom: 165,
  metadata_sources: DEFAULT_METADATA_SOURCES,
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
  completion_statuses: [],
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
  return {
    ...DEFAULT_SETTINGS,
    ...incoming,
    metadata_sources: metadataSources,
    stores,
    selected_platform_banners: incoming.selected_platform_banners ?? {},
    custom_platform_banners: incoming.custom_platform_banners ?? {},
  };
}

interface ArcusContextValue {
  // Hydration status
  isLoading: boolean;
  loadError: string | null;

  // Navigation & history
  activeView: ActiveView;
  selectedGameId: string | null;
  selectedSeriesId: string | null;
  activeSettingsTab: SettingsTab;
  setActiveSettingsTab: (tab: SettingsTab) => void;
  canGoBack: boolean;
  canGoForward: boolean;
  goBack: () => void;
  goForward: () => void;
  libraryScrollTopRef: React.MutableRefObject<number>;
  pendingLibraryScrollRestore: number | null;
  clearPendingLibraryScrollRestore: () => void;

  navigateLibrary: (opts?: { resetSource?: boolean; resetCategory?: boolean; favoritesOnly?: boolean }) => void;
  navigateHome: () => void;
  navigateSeriesList: () => void;
  navigateSeriesHub: (seriesId: string) => void;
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
  syncStatus: SyncStatus;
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
  clearSelection: () => void;

  // Modals / Context Menu / Toasts
  activeModal: ActiveModal;
  setActiveModal: (modal: ActiveModal) => void;
  contextMenu: ContextMenuState | null;
  openContextMenu: (x: number, y: number, gameId: string) => void;
  closeContextMenu: () => void;
  toasts: ToastMessage[];
  pushToast: (message: string, tone?: ToastMessage['tone']) => void;
  dismissToast: (id: string) => void;

  // Derived helpers
  getSeriesMembers: (seriesId: string, includeSubSeries?: boolean) => Game[];
  getSubSeries: (parentId: string) => Series[];
  getGameCategoryIds: (gameId: string) => string[];
  getCategoryGameCount: (categoryId: string) => number;
  isGameInstalled: (game: Game) => boolean;

  // Real IPC Mutations
  addManualGame: (input: { title: string; executablePath: string; launchArgs: string; platform: string }) => Promise<void>;
  updateGame: (game: Game, categoryIds?: string[]) => Promise<void>;
  bulkUpdateGames: (req: BulkUpdateGamesRequest) => Promise<void>;
  setGameStatus: (gameId: string, status: CompletionStatus) => Promise<void>;
  toggleFavorite: (gameId: string) => Promise<void>;
  toggleHideGame: (gameIds: string[], hidden: boolean) => Promise<void>;
  removeOrBlacklistGames: (gameIds: string[], blacklist: boolean) => Promise<void>;
  restoreBlacklistedItem: (itemId: string) => Promise<void>;

  createSeries: (name: string, parentSeriesId?: string | null) => Promise<void>;
  updateSeries: (seriesItem: Series) => Promise<void>;
  deleteSeries: (seriesId: string) => Promise<void>;
  unmergeSubSeries: (seriesId: string) => Promise<void>;
  moveGamesToSeries: (gameIds: string[], seriesId: string | null) => Promise<void>;
  reorderGameInSeries: (seriesId: string, draggedId: string, targetId: string) => Promise<void>;

  createCategory: (name: string) => Promise<void>;
  updateCategory: (cat: Category) => Promise<void>;
  deleteCategory: (categoryId: string) => Promise<void>;
  addGamesToCategory: (gameIds: string[], categoryId: string) => Promise<void>;

  updateSettings: (patch: Partial<AppSettings>) => Promise<void>;
  toggleStoreEnabled: (store: StoreLauncherType, enabled: boolean) => Promise<void>;
  connectStore: (store: StoreLauncherType) => Promise<void>;
  disconnectStore: (store: StoreLauncherType) => Promise<void>;
  triggerSync: (target: LauncherType | 'all', includeOwned?: boolean) => Promise<void>;

  launchGame: (gameId: string, sourceId?: string) => Promise<void>;
  installGame: (gameId: string, sourceId?: string) => Promise<void>;
  openInstallFolder: (gameId: string) => Promise<void>;

  saveEmulator: (emu: Emulator) => Promise<void>;
  deleteEmulator: (emuId: string) => Promise<void>;
  scanEmulatorRoms: (emuId: string) => Promise<number>;
}

const ArcusContext = createContext<ArcusContextValue | null>(null);

function errMessage(err: unknown): string {
  if (typeof err === 'string') return err;
  if (err && typeof err === 'object' && 'message' in err) {
    return String((err as { message: unknown }).message);
  }
  return String(err);
}

export function ArcusProvider({ children }: { children: React.ReactNode }) {
  const [isLoading, setIsLoading] = useState(true);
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

  const currentNav = history[historyIndex] ?? history[0];
  const activeView = currentNav.view;
  const selectedGameId = currentNav.selectedGameId;
  const selectedSeriesId = currentNav.selectedSeriesId;
  const activeSettingsTab = currentNav.activeSettingsTab;

  // Real SQLite-backed state (starts completely empty)
  const [games, setGames] = useState<Game[]>([]);
  const [series, setSeries] = useState<Series[]>([]);
  const [categories, setCategories] = useState<Category[]>([]);
  const [categoryItems, setCategoryItems] = useState<CategoryItem[]>([]);
  const [emulators, setEmulators] = useState<Emulator[]>([]);
  const [blacklist, setBlacklist] = useState<BlacklistedItem[]>([]);
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [syncStatus, setSyncStatus] = useState<SyncStatus>(EMPTY_SYNC_STATUS);
  const [bannerManifest, setBannerManifest] = useState<BannerManifest | null>(null);

  const [filters, setFilters] = useState<LibraryFilterState>(DEFAULT_FILTERS);
  const [selectedKeys, setSelectedKeys] = useState<string[]>([]);
  const [lastSelectedKey, setLastSelectedKey] = useState<string | null>(null);
  const [activeModal, setActiveModal] = useState<ActiveModal>({ type: 'none' });
  const [contextMenu, setContextMenu] = useState<ContextMenuState | null>(null);
  const [toasts, setToasts] = useState<ToastMessage[]>([]);

  const pushToast = useCallback((message: string, tone: ToastMessage['tone'] = 'info') => {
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
    try {
      const payload = await arcusApi.loadLibrary();
      setGames((payload.games ?? []).map(normalizeGame));
      setSeries(payload.series ?? []);
      setCategories(payload.categories ?? []);
      setCategoryItems(payload.category_items ?? []);
      setEmulators(payload.emulators ?? []);
      setBlacklist(payload.blacklist ?? []);
      const normSettings = normalizeSettings(payload.settings);
      setSettings(normSettings);
      setFilters((f) => ({ ...f, view_mode: normSettings.library_view_mode }));
      if (payload.sync_status) {
        setSyncStatus(payload.sync_status);
      }
      setLoadError(null);
    } catch (err) {
      const msg = errMessage(err);
      setLoadError(msg);
      pushToast(`Failed to load library: ${msg}`, 'error');
    } finally {
      setIsLoading(false);
    }
  }, [pushToast]);

  const refreshBannerManifest = useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      const manifest = await arcusApi.loadBannerManifest();
      setBannerManifest(manifest);
    } catch (err) {
      console.warn('[Arcus] Banner manifest load failed:', err);
    }
  }, []);

  useEffect(() => {
    void refreshLibrary();
    void refreshBannerManifest();
  }, [refreshLibrary, refreshBannerManifest]);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    let unlisten: (() => void) | undefined;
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
        if (active) {
          unlisten = fn;
        } else {
          fn();
        }
      })
      .catch(() => {});
    return () => {
      active = false;
      if (unlisten) unlisten();
    };
  }, [refreshLibrary, pushToast]);

  // Helper to push a new history entry while capturing current Library scroll position
  const pushNav = useCallback(
    (next: Omit<NavEntry, 'libraryScrollTop'>) => {
      setHistory((prev) => {
        const sliced = prev.slice(0, historyIndex + 1);
        const current = sliced[sliced.length - 1];
        if (current && current.view === 'library') {
          sliced[sliced.length - 1] = {
            ...current,
            libraryScrollTop: libraryScrollTopRef.current,
          };
        }
        const entry: NavEntry = {
          ...next,
          libraryScrollTop: next.view === 'library' ? 0 : libraryScrollTopRef.current,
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
    setHistoryIndex(targetIdx);
    if (target?.view === 'library') {
      setPendingLibraryScrollRestore(target.libraryScrollTop ?? 0);
    }
  }, [history, historyIndex]);

  const goForward = useCallback(() => {
    if (historyIndex >= history.length - 1) return;
    const targetIdx = historyIndex + 1;
    const target = history[targetIdx];
    setHistoryIndex(targetIdx);
    if (target?.view === 'library') {
      setPendingLibraryScrollRestore(target.libraryScrollTop ?? 0);
    }
  }, [history, historyIndex]);

  const clearPendingLibraryScrollRestore = useCallback(() => {
    setPendingLibraryScrollRestore(null);
  }, []);

  // Global mouse Back/Forward buttons + Alt+ArrowLeft/Right
  useEffect(() => {
    const onMouseUp = (e: MouseEvent) => {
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
      if (opts) {
        setFilters((prev) => ({
          ...prev,
          sources: opts.resetSource ? [] : prev.sources,
          category_id: opts.resetCategory ? null : prev.category_id,
          favorites_only: opts.favoritesOnly !== undefined ? opts.favoritesOnly : prev.favorites_only,
        }));
      }
      if (activeView !== 'library') {
        const lastLib = [...history]
          .slice(0, historyIndex)
          .reverse()
          .find((h) => h.view === 'library');
        if (lastLib) {
          setPendingLibraryScrollRestore(lastLib.libraryScrollTop);
        }
        pushNav({
          view: 'library',
          selectedGameId: null,
          selectedSeriesId: null,
          activeSettingsTab,
        });
      }
    },
    [activeView, activeSettingsTab, history, historyIndex, pushNav]
  );

  const navigateHome = useCallback(() => {
    pushNav({ view: 'home', selectedGameId: null, selectedSeriesId: null, activeSettingsTab });
  }, [activeSettingsTab, pushNav]);

  const navigateSeriesList = useCallback(() => {
    pushNav({ view: 'series', selectedGameId: null, selectedSeriesId: null, activeSettingsTab });
  }, [activeSettingsTab, pushNav]);

  const navigateSeriesHub = useCallback(
    (seriesId: string) => {
      pushNav({
        view: 'series_hub',
        selectedGameId: null,
        selectedSeriesId: seriesId,
        activeSettingsTab,
      });
    },
    [activeSettingsTab, pushNav]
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
        .sort((a, b) => a.sort_position - b.sort_position || a.name.localeCompare(b.name)),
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

  const getCategoryGameCount = useCallback(
    (categoryId: string) => categoryItems.filter((ci) => ci.category_id === categoryId).length,
    [categoryItems]
  );

  // Multi-select supporting both 'game:<id>' and 'series:<id>'
  const toggleSelectKey = useCallback(
    (key: string, opts?: { ctrl?: boolean; shift?: boolean; visibleKeys?: string[] }) => {
      const { ctrl = false, shift = false, visibleKeys = [] } = opts ?? {};
      if (shift && lastSelectedKey && visibleKeys.length > 0) {
        const start = visibleKeys.indexOf(lastSelectedKey);
        const end = visibleKeys.indexOf(key);
        if (start !== -1 && end !== -1) {
          const [lo, hi] = start < end ? [start, end] : [end, start];
          const range = visibleKeys.slice(lo, hi + 1);
          setSelectedKeys((prev) => Array.from(new Set([...prev, ...range])));
          setLastSelectedKey(key);
          return;
        }
      }
      if (ctrl) {
        setSelectedKeys((prev) =>
          prev.includes(key) ? prev.filter((k) => k !== key) : [...prev, key]
        );
        setLastSelectedKey(key);
        return;
      }
      setSelectedKeys([key]);
      setLastSelectedKey(key);
    },
    [lastSelectedKey]
  );

  const clearSelection = useCallback(() => {
    setSelectedKeys([]);
    setLastSelectedKey(null);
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

  const openContextMenu = useCallback((x: number, y: number, gameId: string) => {
    const clampedX = Math.min(x, window.innerWidth - 230);
    const clampedY = Math.min(y, window.innerHeight - 280);
    setContextMenu({ x: clampedX, y: clampedY, gameId });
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

  const setGameStatus = useCallback(
    async (gameId: string, status: CompletionStatus) => {
      const target = games.find((g) => g.id === gameId);
      if (!target) return;
      try {
        await arcusApi.updateGame({ ...target, completion_status: status });
        await refreshLibrary();
      } catch (err) {
        pushToast(`Failed to update status: ${errMessage(err)}`, 'error');
      }
    },
    [games, refreshLibrary, pushToast]
  );

  const toggleFavorite = useCallback(
    async (gameId: string) => {
      const target = games.find((g) => g.id === gameId);
      if (!target) return;
      try {
        await arcusApi.updateGame({ ...target, is_favorite: !target.is_favorite });
        await refreshLibrary();
      } catch (err) {
        pushToast(`Failed to toggle favorite: ${errMessage(err)}`, 'error');
      }
    },
    [games, refreshLibrary, pushToast]
  );

  const toggleHideGame = useCallback(
    async (gameIds: string[], hidden: boolean) => {
      try {
        for (const id of gameIds) {
          const target = games.find((g) => g.id === id);
          if (target) {
            await arcusApi.updateGame({ ...target, is_hidden: hidden });
          }
        }
        await refreshLibrary();
        clearSelection();
        pushToast(
          `${hidden ? 'Hidden' : 'Unhidden'} ${gameIds.length} game${gameIds.length === 1 ? '' : 's'}`,
          'info'
        );
      } catch (err) {
        pushToast(`Failed to update visibility: ${errMessage(err)}`, 'error');
      }
    },
    [games, refreshLibrary, clearSelection, pushToast]
  );

  const removeOrBlacklistGames = useCallback(
    async (gameIds: string[], shouldBlacklist: boolean) => {
      try {
        for (const id of gameIds) {
          if (shouldBlacklist) {
            const game = games.find((g) => g.id === id);
            const src = game?.sources?.[0];
            const sourceType = src?.launcher_type === 'emulator' ? 'rom' : (src?.launcher_type ?? 'steam');
            const identifier = src?.external_app_id ?? src?.rom_path ?? src?.executable_path ?? id;
            await arcusApi.blacklistGame({
              gameId: id,
              sourceType,
              identifier,
              title: game?.title ?? id,
            });
          } else {
            await arcusApi.removeGame(id);
          }
        }
        await refreshLibrary();
        clearSelection();
        if (selectedGameId && gameIds.includes(selectedGameId)) {
          navigateLibrary();
        }
        pushToast(
          shouldBlacklist
            ? `Removed & blacklisted ${gameIds.length} game${gameIds.length === 1 ? '' : 's'} (files untouched)`
            : `Removed ${gameIds.length} game${gameIds.length === 1 ? '' : 's'} from Arcus`,
          'warning'
        );
      } catch (err) {
        pushToast(`Failed to remove game(s): ${errMessage(err)}`, 'error');
      }
    },
    [games, refreshLibrary, clearSelection, selectedGameId, navigateLibrary, pushToast]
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

  const createSeries = useCallback(
    async (name: string, parentSeriesId: string | null = null) => {
      try {
        await arcusApi.createSeries(name.trim(), parentSeriesId);
        await refreshLibrary();
        pushToast(`Created "${name}"`, 'success');
      } catch (err) {
        pushToast(`Failed to create collection: ${errMessage(err)}`, 'error');
      }
    },
    [refreshLibrary, pushToast]
  );

  const updateSeries = useCallback(
    async (updated: Series) => {
      try {
        await arcusApi.updateSeries({ ...updated, is_manual_override: true });
        await refreshLibrary();
        pushToast(`Updated "${updated.name}"`, 'success');
      } catch (err) {
        pushToast(`Failed to update collection: ${errMessage(err)}`, 'error');
      }
    },
    [refreshLibrary, pushToast]
  );

  const deleteSeries = useCallback(
    async (seriesId: string) => {
      try {
        await arcusApi.deleteSeries(seriesId);
        await refreshLibrary();
        if (selectedSeriesId === seriesId) navigateSeriesList();
        pushToast('Deleted collection', 'info');
      } catch (err) {
        pushToast(`Failed to delete collection: ${errMessage(err)}`, 'error');
      }
    },
    [refreshLibrary, selectedSeriesId, navigateSeriesList, pushToast]
  );

  const unmergeSubSeries = useCallback(
    async (seriesId: string) => {
      const target = series.find((s) => s.id === seriesId);
      try {
        await arcusApi.unmergeSubSeries(seriesId);
        await refreshLibrary();
        pushToast(`Unmerged "${target?.name ?? 'Sub-Collection'}" to top-level Collection`, 'success');
      } catch (err) {
        pushToast(`Failed to unmerge sub-collection: ${errMessage(err)}`, 'error');
      }
    },
    [series, refreshLibrary, pushToast]
  );

  const moveGamesToSeries = useCallback(
    async (gameIds: string[], targetSeriesId: string | null) => {
      try {
        for (const gid of gameIds) {
          await arcusApi.moveGameToSeries(gid, targetSeriesId, true);
        }
        await refreshLibrary();
        clearSelection();
        const dest = targetSeriesId
          ? series.find((s) => s.id === targetSeriesId)?.name ?? 'Collection'
          : 'Standalone';
        pushToast(`Moved ${gameIds.length} game${gameIds.length === 1 ? '' : 's'} to ${dest}`, 'success');
      } catch (err) {
        pushToast(`Failed to move game(s): ${errMessage(err)}`, 'error');
      }
    },
    [series, refreshLibrary, clearSelection, pushToast]
  );

  const reorderGameInSeries = useCallback(
    async (seriesId: string, draggedId: string, targetId: string) => {
      const members = games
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
    [games, refreshLibrary, pushToast]
  );

  const createCategory = useCallback(
    async (name: string) => {
      try {
        await arcusApi.createCategory(name.trim(), false);
        await refreshLibrary();
        pushToast(`Created category "${name}"`, 'success');
      } catch (err) {
        pushToast(`Failed to create category: ${errMessage(err)}`, 'error');
      }
    },
    [refreshLibrary, pushToast]
  );

  const updateCategory = useCallback(
    async (cat: Category) => {
      try {
        await arcusApi.updateCategory(cat);
        await refreshLibrary();
        pushToast(`Updated category "${cat.name}"`, 'success');
      } catch (err) {
        pushToast(`Failed to update category: ${errMessage(err)}`, 'error');
      }
    },
    [refreshLibrary, pushToast]
  );

  const deleteCategory = useCallback(
    async (categoryId: string) => {
      try {
        await arcusApi.deleteCategory(categoryId);
        await refreshLibrary();
        if (filters.category_id === categoryId) {
          setFilters((f) => ({ ...f, category_id: null }));
        }
        pushToast('Deleted category', 'info');
      } catch (err) {
        pushToast(`Failed to delete category: ${errMessage(err)}`, 'error');
      }
    },
    [refreshLibrary, filters.category_id, pushToast]
  );

  const addGamesToCategory = useCallback(
    async (gameIds: string[], categoryId: string) => {
      try {
        await arcusApi.addGamesToCategory(gameIds, categoryId);
        await refreshLibrary();
        clearSelection();
        const catName = categories.find((c) => c.id === categoryId)?.name ?? 'Category';
        pushToast(`Added ${gameIds.length} game${gameIds.length === 1 ? '' : 's'} to ${catName}`, 'success');
      } catch (err) {
        pushToast(`Failed to add to category: ${errMessage(err)}`, 'error');
      }
    },
    [categories, refreshLibrary, clearSelection, pushToast]
  );

  const updateSettings = useCallback(
    async (patch: Partial<AppSettings>) => {
      const next: AppSettings = { ...settings, ...patch };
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
    [settings, pushToast]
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

  const launchGame = useCallback(
    async (gameId: string, sourceId?: string) => {
      const game = games.find((g) => g.id === gameId);
      try {
        await arcusApi.launchGame(gameId, sourceId);
        pushToast(`Launching ${game?.title ?? 'game'}`, 'success');
      } catch (err) {
        pushToast(`Launch failed: ${errMessage(err)}`, 'error');
      }
    },
    [games, pushToast]
  );

  const installGame = useCallback(
    async (gameId: string, sourceId?: string) => {
      const game = games.find((g) => g.id === gameId);
      try {
        await arcusApi.installGame(gameId, sourceId);
        pushToast(`Opening installer for ${game?.title ?? 'game'}`, 'info');
      } catch (err) {
        pushToast(`Install failed: ${errMessage(err)}`, 'error');
      }
    },
    [games, pushToast]
  );

  const openInstallFolder = useCallback(
    async (gameId: string) => {
      const game = games.find((g) => g.id === gameId);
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
    [games, pushToast]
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

  const value = useMemo<ArcusContextValue>(
    () => ({
      isLoading,
      loadError,
      activeView,
      selectedGameId,
      selectedSeriesId,
      activeSettingsTab,
      setActiveSettingsTab,
      canGoBack,
      canGoForward,
      goBack,
      goForward,
      libraryScrollTopRef,
      pendingLibraryScrollRestore,
      clearPendingLibraryScrollRestore,
      navigateLibrary,
      navigateHome,
      navigateSeriesList,
      navigateSeriesHub,
      navigateGameDetail,
      navigateSettings,
      games,
      series,
      categories,
      categoryItems,
      emulators,
      blacklist,
      settings,
      syncStatus,
      bannerManifest,
      refreshLibrary,
      refreshBannerManifest,
      filters,
      updateFilters,
      resetFilters,
      selectedKeys,
      selectedGameIds,
      toggleSelectKey,
      clearSelection,
      activeModal,
      setActiveModal,
      contextMenu,
      openContextMenu,
      closeContextMenu,
      toasts,
      pushToast,
      dismissToast,
      getSeriesMembers,
      getSubSeries,
      getGameCategoryIds,
      getCategoryGameCount,
      isGameInstalled,
      addManualGame,
      updateGame,
      bulkUpdateGames,
      setGameStatus,
      toggleFavorite,
      toggleHideGame,
      removeOrBlacklistGames,
      restoreBlacklistedItem,
      createSeries,
      updateSeries,
      deleteSeries,
      unmergeSubSeries,
      moveGamesToSeries,
      reorderGameInSeries,
      createCategory,
      updateCategory,
      deleteCategory,
      addGamesToCategory,
      updateSettings,
      toggleStoreEnabled,
      connectStore,
      disconnectStore,
      triggerSync,
      launchGame,
      installGame,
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
      activeSettingsTab,
      setActiveSettingsTab,
      canGoBack,
      canGoForward,
      goBack,
      goForward,
      pendingLibraryScrollRestore,
      clearPendingLibraryScrollRestore,
      navigateLibrary,
      navigateHome,
      navigateSeriesList,
      navigateSeriesHub,
      navigateGameDetail,
      navigateSettings,
      games,
      series,
      categories,
      categoryItems,
      emulators,
      blacklist,
      settings,
      syncStatus,
      bannerManifest,
      refreshLibrary,
      refreshBannerManifest,
      filters,
      updateFilters,
      resetFilters,
      selectedKeys,
      selectedGameIds,
      toggleSelectKey,
      clearSelection,
      activeModal,
      contextMenu,
      openContextMenu,
      closeContextMenu,
      toasts,
      pushToast,
      dismissToast,
      getSeriesMembers,
      getSubSeries,
      getGameCategoryIds,
      getCategoryGameCount,
      isGameInstalled,
      addManualGame,
      updateGame,
      bulkUpdateGames,
      setGameStatus,
      toggleFavorite,
      toggleHideGame,
      removeOrBlacklistGames,
      restoreBlacklistedItem,
      createSeries,
      updateSeries,
      deleteSeries,
      unmergeSubSeries,
      moveGamesToSeries,
      reorderGameInSeries,
      createCategory,
      updateCategory,
      deleteCategory,
      addGamesToCategory,
      updateSettings,
      toggleStoreEnabled,
      connectStore,
      disconnectStore,
      triggerSync,
      launchGame,
      installGame,
      openInstallFolder,
      saveEmulator,
      deleteEmulator,
      scanEmulatorRoms,
    ]
  );

  return <ArcusContext.Provider value={value}>{children}</ArcusContext.Provider>;
}

export function useArcus(): ArcusContextValue {
  const ctx = useContext(ArcusContext);
  if (!ctx) throw new Error('useArcus must be used within ArcusProvider');
  return ctx;
}
