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
  Emulator,
  Game,
  LauncherType,
  LibraryFilterState,
  Series,
  StoreLauncherType,
  StoreSyncStatus,
  SyncStatus,
} from '../types/arcus';
import { arcusApi, isTauriRuntime } from '../lib/api';
import {
  compareNamesAZ,
  ensureCollectionSuffix,
  evaluateSmartCategory,
  LAUNCHER_LABELS,
  STORE_LAUNCHERS,
  toSmartTitleCase,
} from '../lib/format';
import {
  collectSeriesSubtreeIds,
  DEFAULT_FILTERS,
  DEFAULT_SETTINGS,
  EMPTY_BANNER_MAP,
  EMPTY_SYNC_STATUS,
  errMessage,
  normalizeGame,
  normalizeSettings,
  parsePersistedFilters,
  readStartupCache,
  writeStartupCache,
} from './defaults';
import type {
  ArcusContextValue,
  ArcusCoreContextValue,
  BannerSettingsContextValue,
  CollectionDropHoverContextValue,
  ContextMenuContextValue,
  ContextMenuState,
  StartupCacheSnapshot,
  SyncContextValue,
  ToastMessage,
  ToastsContextValue,
} from './types';
import { useNavigation } from './useNavigation';
import { useSettingsPersistence } from './useSettingsPersistence';

export type {
  ActiveModal,
  ActiveView,
  ContextMenuState,
  PendingViewScrollRestore,
  SettingsTab,
  ToastMessage,
} from './types';

const ArcusCoreContext = createContext<ArcusCoreContextValue | null>(null);
const SyncContext = createContext<SyncContextValue | null>(null);
const ContextMenuContext = createContext<ContextMenuContextValue | null>(null);
const BannerSettingsContext = createContext<BannerSettingsContextValue | null>(null);
const ToastsContext = createContext<ToastsContextValue | null>(null);
const CollectionDropHoverContext = createContext<CollectionDropHoverContextValue | null>(null);

export function ArcusProvider({ children }: { children: React.ReactNode }) {
  const initialCacheRef = useRef<StartupCacheSnapshot | null | undefined>(undefined);
  if (initialCacheRef.current === undefined) {
    initialCacheRef.current = readStartupCache();
  }
  const initialCache = initialCacheRef.current;

  const [isLoading, setIsLoading] = useState(initialCache === null);
  const [loadError, setLoadError] = useState<string | null>(null);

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
  const [devMode, setDevMode] = useState(false);
  const [hoveredCollectionDropId, setHoveredCollectionDropId] = useState<string | null>(null);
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
  const filtersRef = useRef<LibraryFilterState>(filters);
  filtersRef.current = filters;
  const syncStatusRef = useRef<SyncStatus>(syncStatus);
  syncStatusRef.current = syncStatus;
  const hasHydratedFiltersRef = useRef(false);
  const userMutatedFiltersRef = useRef(false);
  const lastSavedFiltersJsonRef = useRef<string | null>(
    initialCache?.settings.saved_library_filters_json ?? null
  );
  const mutationVersionRef = useRef<number>(0);
  const inFlightMutationsRef = useRef<number>(0);
  const lastReconcileRef = useRef<number>(0);

  const refreshInFlightRef = useRef<Promise<void> | null>(null);
  const refreshQueuedRef = useRef(false);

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

  const {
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
    activeModal,
    setActiveModal,
    removeConfirm,
    setRemoveConfirm,
    requestRemoveGames,
    closeRemoveConfirm,
    hasOpenModal,
    canGoBack,
    goBack,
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
    activeViewRef,
    selectedGameIdRef,
    selectedSeriesIdRef,
    navigateLibraryRef,
    navigateSeriesListRef,
  } = useNavigation({
    seriesRef,
    filtersRef,
    setFilters,
    userMutatedFiltersRef,
    setSelectedKeys,
    setLastSelectedKey,
    lastSelectedKeyRef,
    lastSelectionActionRef,
  });

  const {
    settingsSaveTimerRef,
    pendingSettingsPatchRef,
    settingsSaveInFlightRef,
    flushPendingSettingsSaveAsync,
    cancelPendingSaves,
    registerBeforeExitFlush,
    updateSettings,
    updateSettingsNow,
  } = useSettingsPersistence({
    settings,
    setSettings,
    settingsRef,
    settingsLoadedFromBackend,
    filters,
    setFilters,
    filtersRef,
    hasHydratedFiltersRef,
    userMutatedFiltersRef,
    lastSavedFiltersJsonRef,
    pushToast,
  });

  useEffect(() => {
    if (hasOpenModal) {
      setContextMenu(null);
    }
  }, [hasOpenModal]);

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
  }, [pushToast, settingsSaveTimerRef, settingsSaveInFlightRef, pendingSettingsPatchRef]);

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

  const openContextMenu = useCallback((x: number, y: number, gameId: string) => {
    setContextMenu({ kind: 'game', x, y, gameId });
  }, []);

  const openSeriesContextMenu = useCallback((x: number, y: number, seriesId: string) => {
    setContextMenu({ kind: 'series', x, y, seriesId });
  }, []);

  const closeContextMenu = useCallback(() => setContextMenu(null), []);

  // ── Real IPC Mutations ─────────────────────────────────────────────
  const runLibraryMutation = useCallback(
    async <T, F = T>(
      fn: () => Promise<T>,
      opts: {
        errorPrefix: string;
        successToast?: (res: T) => string | { message: string; tone?: ToastMessage['tone'] } | null;
        rethrow?: boolean;
        fallback?: F;
      }
    ): Promise<T | F> => {
      try {
        const res = await fn();
        await refreshLibrary();
        const toast = opts.successToast?.(res);
        if (toast) {
          if (typeof toast === 'string') pushToast(toast, 'success');
          else pushToast(toast.message, toast.tone ?? 'success');
        }
        return res;
      } catch (err) {
        pushToast(`${opts.errorPrefix}: ${errMessage(err)}`, 'error');
        if (opts.rethrow) throw err;
        return opts.fallback as F;
      }
    },
    [refreshLibrary, pushToast]
  );

  const runOptimisticMutation = useCallback(
    async (
      fn: () => Promise<void>,
      errorPrefix: string,
      alwaysRefresh = false
    ) => {
      let mutationError: unknown = null;
      inFlightMutationsRef.current += 1;
      try {
        await fn();
      } catch (err) {
        mutationError = err;
      } finally {
        inFlightMutationsRef.current = Math.max(0, inFlightMutationsRef.current - 1);
      }
      if (mutationError !== null) {
        if (!alwaysRefresh) await refreshLibrary();
        pushToast(`${errorPrefix}: ${errMessage(mutationError)}`, 'error');
      }
      if (alwaysRefresh) await refreshLibrary();
    },
    [refreshLibrary, pushToast]
  );

  const addManualGame = useCallback(
    (input: { title: string; executablePath: string; launchArgs: string; platform: string }) =>
      runLibraryMutation(() => arcusApi.createManualGame(input), {
        successToast: () => `Added "${input.title}" to library`,
        errorPrefix: 'Failed to add game',
        rethrow: true,
      }).then(() => undefined),
    [runLibraryMutation]
  );

  const updateGame = useCallback(
    (updated: Game, categoryIds?: string[]) =>
      runLibraryMutation(
        async () => {
          await arcusApi.updateGame(normalizeGame(updated));
          if (categoryIds !== undefined) {
            await arcusApi.setGameCategories(updated.id, categoryIds);
          }
        },
        {
          successToast: () => `Saved "${updated.title}"`,
          errorPrefix: 'Failed to save game',
          rethrow: true,
        }
      ),
    [runLibraryMutation]
  );

  const bulkUpdateGames = useCallback(
    (req: BulkUpdateGamesRequest): Promise<boolean> =>
      runLibraryMutation(
        async () => {
          await arcusApi.bulkUpdateGames(req);
          return true;
        },
        {
          successToast: () => `Updated ${req.game_ids.length} game${req.game_ids.length === 1 ? '' : 's'}`,
          errorPrefix: 'Bulk update failed',
          fallback: false,
        }
      ),
    [runLibraryMutation]
  );

  const mergeGames = useCallback(
    (
      primaryGameId: string,
      secondaryGameIds: string[],
      sourceLabels?: Record<string, string>
    ): Promise<boolean> =>
      runLibraryMutation(
        async () => {
          await arcusApi.mergeGames(primaryGameId, secondaryGameIds, sourceLabels);
          clearSelection();
          if (
            activeViewRef.current === 'game_detail' &&
            selectedGameIdRef.current &&
            secondaryGameIds.includes(selectedGameIdRef.current)
          ) {
            navigateGameDetail(primaryGameId);
          }
          return true;
        },
        { errorPrefix: 'Failed to merge games', fallback: false }
      ),
    [activeViewRef, clearSelection, navigateGameDetail, runLibraryMutation, selectedGameIdRef]
  );

  const splitGameSource = useCallback(
    (sourceId: string): Promise<string | null> =>
      runLibraryMutation(() => arcusApi.splitGameSource(sourceId), {
        errorPrefix: 'Failed to split game source',
        fallback: null,
      }),
    [runLibraryMutation]
  );

  const bulkUpdateMetadata = useCallback(
    (targetKind: 'store' | 'platform', targetValue: string, overwriteArtwork: boolean) =>
      runLibraryMutation(
        () => arcusApi.bulkUpdateMetadata(targetKind, targetValue, overwriteArtwork),
        {
          successToast: () => `Metadata update complete for ${targetValue}`,
          errorPrefix: 'Metadata update failed',
        }
      ).then(() => undefined),
    [runLibraryMutation]
  );

  const bulkUpdateSelectedMetadata = useCallback(
    (request: BulkSelectedMetadataRequest): Promise<StoreSyncStatus | null> =>
      runLibraryMutation(() => arcusApi.bulkUpdateSelectedMetadata(request), {
        errorPrefix: 'Bulk metadata update failed',
        fallback: null,
        successToast: (status) => {
          if (status.phase === 'cancelled') {
            return { message: 'Bulk metadata update cancelled', tone: 'info' };
          }
          if (status.phase === 'error') {
            return {
              message: `Bulk metadata update failed: ${status.error_message ?? 'Unknown error'}`,
              tone: 'error',
            };
          }
          return {
            message: `Updated metadata for ${status.game_count} game${status.game_count === 1 ? '' : 's'}`,
            tone: 'success',
          };
        },
      }),
    [runLibraryMutation]
  );

  const setGameStatus = useCallback(
    async (gameId: string, status: CompletionStatus) => {
      if (!gamesRef.current.find((g) => g.id === gameId)) return;
      mutationVersionRef.current += 1;
      setGames((prev) =>
        prev.map((g) => (g.id === gameId ? { ...g, completion_status: status } : g))
      );
      await runOptimisticMutation(
        () => arcusApi.setGamesCompletionStatus([gameId], status),
        'Failed to update status'
      );
    },
    [runOptimisticMutation]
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
      await runOptimisticMutation(
        () => arcusApi.setGamesHidden(gameIds, hidden),
        'Failed to update visibility'
      );
    },
    [runOptimisticMutation, clearSelection, pushToast]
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

      await runOptimisticMutation(async () => {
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
      }, 'Failed to remove game(s)');
    },
    [clearSelection, navigateLibraryRef, pushToast, runOptimisticMutation, selectedGameIdRef, setRemoveConfirm]
  );

  const restoreBlacklistedItem = useCallback(
    (itemId: string) =>
      runLibraryMutation(() => arcusApi.removeBlacklistedItem(itemId), {
        successToast: () => 'Removed from blacklist — will reappear on next sync',
        errorPrefix: 'Failed to restore item',
      }),
    [runLibraryMutation]
  );

  const clearBlacklist = useCallback(
    () =>
      runLibraryMutation(() => arcusApi.clearBlacklist(), {
        successToast: (removed) =>
          removed > 0
            ? `Cleared ${removed} blacklisted item${removed === 1 ? '' : 's'}`
            : 'Blacklist is already empty',
        errorPrefix: 'Failed to clear blacklist',
      }).then(() => undefined),
    [runLibraryMutation]
  );

  const recomputeGenerations = useCallback(
    () =>
      runLibraryMutation(() => arcusApi.recomputeGenerations(), {
        successToast: (updated) =>
          `Recomputed generations (${updated} game${updated === 1 ? '' : 's'} updated)`,
        errorPrefix: 'Failed to recompute generations',
        fallback: 0,
      }),
    [runLibraryMutation]
  );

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
      await runOptimisticMutation(
        () => arcusApi.updateSeries(nextSeries),
        'Failed to update collection'
      );
    },
    [runOptimisticMutation, pushToast]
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
      await runOptimisticMutation(
        () => arcusApi.deleteSeries(seriesId),
        'Failed to delete collection'
      );
    },
    [navigateSeriesListRef, pushToast, runOptimisticMutation, selectedSeriesIdRef]
  );

  const deleteUnusedSeries = useCallback(
    (): Promise<number> =>
      runLibraryMutation(() => arcusApi.deleteUnusedSeries(), {
        successToast: (removed) =>
          removed > 0
            ? {
                message: `Removed ${removed} unused collection${removed === 1 ? '' : 's'}`,
                tone: 'success',
              }
            : { message: 'No unused collections to remove', tone: 'info' },
        errorPrefix: 'Failed to remove unused collections',
        fallback: 0,
      }),
    [runLibraryMutation]
  );

  const unmergeSubSeries = useCallback(
    (seriesId: string) => {
      const target = seriesRef.current.find((s) => s.id === seriesId);
      return runLibraryMutation(() => arcusApi.unmergeSubSeries(seriesId), {
        successToast: () =>
          `Unmerged "${target?.name ?? 'Sub-Collection'}" to top-level Collection`,
        errorPrefix: 'Failed to unmerge sub-collection',
      });
    },
    [runLibraryMutation]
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
      await runOptimisticMutation(
        () => arcusApi.moveGamesToSeriesBatch(gameIds, targetSeriesId, true),
        'Failed to move game(s)'
      );
    },
    [runOptimisticMutation, clearSelection, pushToast]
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
      await runLibraryMutation(
        async () => {
          const targetSeries = seriesRef.current.find((s) => s.id === seriesId);
          if (targetSeries && targetSeries.sort_mode !== 'custom') {
            await updateSeries({ ...targetSeries, sort_mode: 'custom' });
          }
          await arcusApi.reorderGamesInSeries(reordered);
        },
        { errorPrefix: 'Failed to reorder' }
      );
    },
    [updateSeries, runLibraryMutation]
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
      await runOptimisticMutation(
        () => arcusApi.reorderSubSeries(orderedSubIds),
        'Failed to reorder sub-collections',
        true
      );
    },
    [runOptimisticMutation]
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
    (store: StoreLauncherType) =>
      runLibraryMutation(() => arcusApi.disconnectStore(store), {
        successToast: () => ({ message: `Signed out of ${LAUNCHER_LABELS[store]}`, tone: 'info' }),
        errorPrefix: `Failed to disconnect ${LAUNCHER_LABELS[store]}`,
      }),
    [runLibraryMutation]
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
    (emu: Emulator) =>
      runLibraryMutation(() => arcusApi.saveEmulator(emu), {
        successToast: () => `Saved emulator "${emu.name}"`,
        errorPrefix: 'Failed to save emulator',
        rethrow: true,
      }).then(() => undefined),
    [runLibraryMutation]
  );

  const deleteEmulator = useCallback(
    (emuId: string) =>
      runLibraryMutation(() => arcusApi.deleteEmulator(emuId), {
        successToast: () => ({ message: 'Removed emulator profile', tone: 'info' }),
        errorPrefix: 'Failed to delete emulator',
      }),
    [runLibraryMutation]
  );

  const scanEmulatorRoms = useCallback(
    (emuId: string) =>
      runLibraryMutation(() => arcusApi.scanEmulatorRoms(emuId), {
        successToast: (count) => `Found ${count} ROM${count === 1 ? '' : 's'}`,
        errorPrefix: 'ROM scan failed',
        fallback: 0,
      }),
    [runLibraryMutation]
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
      goBack,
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
      goBack,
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
