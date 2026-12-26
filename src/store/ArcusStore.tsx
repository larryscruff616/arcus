import React, { createContext, useCallback, useContext, useMemo, useRef, useState } from 'react';
import type {
  AppSettings,
  BannerManifest,
  BlacklistedItem,
  BlacklistSourceType,
  Category,
  CategoryItem,
  CompletionStatus,
  Emulator,
  Game,
  LauncherType,
  LibraryFilterState,
  PlaySession,
  Series,
  SyncStatus,
} from '../types/arcus';
import { arcusApi } from '../lib/api';
import { makeHero, makePoster } from '../lib/artwork';
import { LAUNCHER_LABELS, STORE_LAUNCHERS } from '../lib/format';
import { createInitialMockData } from '../lib/mockData';

export type AppView = 'library' | 'home' | 'series' | 'series_hub' | 'game_detail' | 'settings';

export type SettingsTab = 'general' | 'sync' | 'emulators' | 'metadata' | 'backup';

export interface ToastItem {
  id: string;
  title: string;
  description?: string;
  tone: 'info' | 'success' | 'warning';
}

export interface ContextMenuState {
  x: number;
  y: number;
  gameId: string;
}

export type ActiveModal =
  | { type: 'none' }
  | { type: 'edit_game'; gameId: string }
  | { type: 'edit_series'; seriesId: string }
  | { type: 'edit_category'; categoryId: string }
  | { type: 'add_manual_game' }
  | { type: 'create_sub_series'; parentSeriesId: string }
  | { type: 'create_category' };

const DEFAULT_FILTERS: LibraryFilterState = {
  search_query: '',
  show_installed: true,
  show_uninstalled: true,
  controller_support: [],
  sources: [],
  platforms: [],
  completion_statuses: [],
  favorites_only: false,
  show_hidden: false,
  category_id: null,
  sort_by: 'title',
  view_mode: 'series_merged',
};

interface ArcusContextValue {
  // Navigation
  activeView: AppView;
  selectedGameId: string | null;
  selectedSeriesId: string | null;
  activeSettingsTab: SettingsTab;
  navigateLibrary: (opts?: { resetSource?: boolean; resetCategory?: boolean; favoritesOnly?: boolean }) => void;
  navigateHome: () => void;
  navigateSeriesList: () => void;
  navigateSeriesHub: (seriesId: string) => void;
  navigateGameDetail: (gameId: string) => void;
  navigateSettings: (tab?: SettingsTab) => void;
  setActiveSettingsTab: (tab: SettingsTab) => void;

  // Data
  games: Game[];
  series: Series[];
  categories: Category[];
  categoryItems: CategoryItem[];
  playSessions: PlaySession[];
  emulators: Emulator[];
  blacklist: BlacklistedItem[];
  settings: AppSettings;
  bannerManifest: BannerManifest;
  syncStatus: SyncStatus;

  // Filters & Selection
  filters: LibraryFilterState;
  updateFilters: (patch: Partial<LibraryFilterState>) => void;
  resetFilters: () => void;
  selectedGameIds: string[];
  toggleSelectGame: (gameId: string, opts: { ctrl: boolean; shift: boolean; visibleIds?: string[] }) => void;
  clearSelection: () => void;

  // Modals / Popovers / Toasts
  activeModal: ActiveModal;
  setActiveModal: (modal: ActiveModal) => void;
  contextMenu: ContextMenuState | null;
  openContextMenu: (x: number, y: number, gameId: string) => void;
  closeContextMenu: () => void;
  toasts: ToastItem[];
  pushToast: (title: string, description?: string, tone?: ToastItem['tone']) => void;
  dismissToast: (id: string) => void;

  // Helper queries
  isGameInstalled: (game: Game) => boolean;
  getGameCategoryIds: (gameId: string) => string[];
  getCategoryGameCount: (categoryId: string) => number;
  getSeriesMembers: (seriesId: string, includeSubSeries?: boolean) => Game[];
  getSubSeries: (parentSeriesId: string) => Series[];

  // Game & Series actions
  launchGame: (gameId: string, sourceId?: string) => void;
  installGame: (gameId: string, sourceId?: string) => void;
  openInstallFolder: (gameId: string) => void;
  updateGame: (game: Game) => void;
  addManualGame: (payload: { title: string; executablePath: string; launchArgs: string; platform: string }) => void;
  toggleFavorite: (gameId: string) => void;
  setGameStatus: (gameId: string, status: CompletionStatus) => void;
  toggleHideGame: (gameIds: string[], hide: boolean) => void;
  removeOrBlacklistGames: (gameIds: string[], blacklist: boolean) => void;
  restoreBlacklistedItem: (id: string) => void;

  // Series & Categories mutations
  moveGamesToSeries: (gameIds: string[], targetSeriesId: string | null) => void;
  reorderGameInSeries: (seriesId: string, draggedGameId: string, targetGameId: string) => void;
  createSeries: (name: string, parentSeriesId?: string | null) => Series;
  updateSeries: (series: Series) => void;
  unmergeSubSeries: (seriesId: string) => void;
  createCategory: (name: string) => Category;
  updateCategory: (category: Category) => void;
  deleteCategory: (categoryId: string) => void;
  setGameCategories: (gameId: string, categoryIds: string[]) => void;
  addGamesToCategory: (gameIds: string[], categoryId: string) => void;

  // Settings, Sync & Emulators
  updateSettings: (patch: Partial<AppSettings>) => void;
  toggleStoreEnabled: (store: Exclude<LauncherType, 'emulator' | 'custom'>) => void;
  toggleStoreConnected: (store: Exclude<LauncherType, 'emulator' | 'custom'>) => void;
  triggerSync: (store: LauncherType | 'all') => void;
  checkBannerUpdates: () => void;
  saveEmulator: (emulator: Emulator) => void;
  deleteEmulator: (emulatorId: string) => void;
  addDetectedEmulators: (emulators: Emulator[]) => void;
}

const ArcusContext = createContext<ArcusContextValue | null>(null);

export function ArcusProvider({ children }: { children: React.ReactNode }) {
  const initial = useMemo(() => createInitialMockData(), []);

  const [activeView, setActiveView] = useState<AppView>('library');
  const [selectedGameId, setSelectedGameId] = useState<string | null>(null);
  const [selectedSeriesId, setSelectedSeriesId] = useState<string | null>(null);
  const [activeSettingsTab, setActiveSettingsTab] = useState<SettingsTab>('general');

  const [games, setGames] = useState<Game[]>(initial.games);
  const [series, setSeries] = useState<Series[]>(initial.series);
  const [categories, setCategories] = useState<Category[]>(initial.categories);
  const [categoryItems, setCategoryItems] = useState<CategoryItem[]>(initial.categoryItems);
  const [playSessions, setPlaySessions] = useState<PlaySession[]>(initial.playSessions);
  const [emulators, setEmulators] = useState<Emulator[]>(initial.emulators);
  const [blacklist, setBlacklist] = useState<BlacklistedItem[]>(initial.blacklist);
  const [settings, setSettings] = useState<AppSettings>(initial.settings);
  const [bannerManifest, setBannerManifest] = useState<BannerManifest>(initial.bannerManifest);
  const [syncStatus, setSyncStatus] = useState<SyncStatus>(initial.syncStatus);

  const [filters, setFilters] = useState<LibraryFilterState>({
    ...DEFAULT_FILTERS,
    view_mode: initial.settings.library_view_mode,
  });
  const [selectedGameIds, setSelectedGameIds] = useState<string[]>([]);
  const lastClickedIdRef = useRef<string | null>(null);

  const [activeModal, setActiveModal] = useState<ActiveModal>({ type: 'none' });
  const [contextMenu, setContextMenu] = useState<ContextMenuState | null>(null);
  const [toasts, setToasts] = useState<ToastItem[]>([]);

  const pushToast = useCallback((title: string, description?: string, tone: ToastItem['tone'] = 'info') => {
    const id = `toast-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`;
    setToasts((prev) => [...prev.slice(-3), { id, title, description, tone }]);
    window.setTimeout(() => {
      setToasts((prev) => prev.filter((t) => t.id !== id));
    }, 3400);
  }, []);

  const dismissToast = useCallback((id: string) => {
    setToasts((prev) => prev.filter((t) => t.id !== id));
  }, []);

  const updateFilters = useCallback((patch: Partial<LibraryFilterState>) => {
    setFilters((prev) => ({ ...prev, ...patch }));
  }, []);

  const resetFilters = useCallback(() => {
    setFilters((prev) => ({
      ...DEFAULT_FILTERS,
      view_mode: settings.library_view_mode,
      search_query: prev.search_query,
    }));
  }, [settings.library_view_mode]);

  const navigateLibrary = useCallback(
    (opts?: { resetSource?: boolean; resetCategory?: boolean; favoritesOnly?: boolean }) => {
      setActiveView('library');
      setSelectedGameId(null);
      setSelectedSeriesId(null);
      setContextMenu(null);
      if (opts) {
        setFilters((prev) => ({
          ...prev,
          sources: opts.resetSource ? [] : prev.sources,
          category_id: opts.resetCategory ? null : prev.category_id,
          favorites_only: opts.favoritesOnly ?? false,
        }));
      }
    },
    []
  );

  const navigateHome = useCallback(() => {
    setActiveView('home');
    setContextMenu(null);
  }, []);

  const navigateSeriesList = useCallback(() => {
    setActiveView('series');
    setContextMenu(null);
  }, []);

  const navigateSeriesHub = useCallback((seriesId: string) => {
    setSelectedSeriesId(seriesId);
    setActiveView('series_hub');
    setContextMenu(null);
    setSelectedGameIds([]);
  }, []);

  const navigateGameDetail = useCallback((gameId: string) => {
    setSelectedGameId(gameId);
    setActiveView('game_detail');
    setContextMenu(null);
  }, []);

  const navigateSettings = useCallback((tab?: SettingsTab) => {
    if (tab) setActiveSettingsTab(tab);
    setActiveView('settings');
    setContextMenu(null);
  }, []);

  const openContextMenu = useCallback((x: number, y: number, gameId: string) => {
    const clampedX = Math.min(x, window.innerWidth - 235);
    const clampedY = Math.min(y, window.innerHeight - 310);
    setContextMenu({ x: Math.max(8, clampedX), y: Math.max(8, clampedY), gameId });
  }, []);

  const closeContextMenu = useCallback(() => {
    setContextMenu(null);
  }, []);

  const toggleSelectGame = useCallback(
    (gameId: string, opts: { ctrl: boolean; shift: boolean; visibleIds?: string[] }) => {
      if (opts.shift && lastClickedIdRef.current && opts.visibleIds?.length) {
        const start = opts.visibleIds.indexOf(lastClickedIdRef.current);
        const end = opts.visibleIds.indexOf(gameId);
        if (start !== -1 && end !== -1) {
          const [from, to] = start < end ? [start, end] : [end, start];
          const range = opts.visibleIds.slice(from, to + 1);
          setSelectedGameIds((prev) => Array.from(new Set([...prev, ...range])));
          return;
        }
      }
      lastClickedIdRef.current = gameId;
      if (opts.ctrl) {
        setSelectedGameIds((prev) =>
          prev.includes(gameId) ? prev.filter((id) => id !== gameId) : [...prev, gameId]
        );
      } else {
        setSelectedGameIds([gameId]);
      }
    },
    []
  );

  const clearSelection = useCallback(() => {
    setSelectedGameIds([]);
    lastClickedIdRef.current = null;
  }, []);

  const isGameInstalled = useCallback((game: Game) => {
    return (game.sources ?? []).some((s) => s.is_installed);
  }, []);

  const getGameCategoryIds = useCallback(
    (gameId: string) => categoryItems.filter((ci) => ci.game_id === gameId).map((ci) => ci.category_id),
    [categoryItems]
  );

  const getCategoryGameCount = useCallback(
    (categoryId: string) => categoryItems.filter((ci) => ci.category_id === categoryId).length,
    [categoryItems]
  );

  const getSubSeries = useCallback(
    (parentSeriesId: string) =>
      series
        .filter((s) => s.parent_series_id === parentSeriesId)
        .sort((a, b) => a.sort_position - b.sort_position || a.name.localeCompare(b.name)),
    [series]
  );

  const getSeriesMembers = useCallback(
    (seriesId: string, includeSubSeries = true) => {
      const subIds = includeSubSeries
        ? series.filter((s) => s.parent_series_id === seriesId).map((s) => s.id)
        : [];
      const targetIds = new Set([seriesId, ...subIds]);
      return games.filter((g) => g.series_id && targetIds.has(g.series_id));
    },
    [games, series]
  );

  const launchGame = useCallback(
    (gameId: string, sourceId?: string) => {
      const game = games.find((g) => g.id === gameId);
      if (!game) return;
      const source = (game.sources ?? []).find((s) => s.id === sourceId) ?? (game.sources ?? []).find((s) => s.is_default) ?? game.sources?.[0];
      void arcusApi.launchGame(gameId, source?.id);
      const now = new Date().toISOString();
      setGames((prev) =>
        prev.map((g) => (g.id === gameId ? { ...g, last_played_at: now } : g))
      );
      if (source) {
        setPlaySessions((prev) => [
          {
            id: `ps-${Date.now()}`,
            game_id: gameId,
            source_id: source.id,
            started_at: now,
            ended_at: now,
            duration_sec: 120,
          },
          ...prev,
        ]);
      }
      pushToast(`Launching ${game.title}`, source ? `via ${LAUNCHER_LABELS[source.launcher_type]}` : undefined, 'success');
    },
    [games, pushToast]
  );

  const installGame = useCallback(
    (gameId: string, sourceId?: string) => {
      const game = games.find((g) => g.id === gameId);
      if (!game) return;
      const source = (game.sources ?? []).find((s) => s.id === sourceId) ?? game.sources?.[0];
      void arcusApi.installGame(gameId, source?.id);
      setGames((prev) =>
        prev.map((g) => {
          if (g.id !== gameId) return g;
          return {
            ...g,
            sources: (g.sources ?? []).map((s) =>
              !source || s.id === source.id ? { ...s, is_installed: true } : s
            ),
          };
        })
      );
      pushToast(`Installing ${game.title}`, source ? `Queued in ${LAUNCHER_LABELS[source.launcher_type]}` : 'Marked installed', 'info');
    },
    [games, pushToast]
  );

  const openInstallFolder = useCallback(
    (gameId: string) => {
      const game = games.find((g) => g.id === gameId);
      const dir = game?.sources?.find((s) => s.install_dir)?.install_dir;
      if (dir) {
        void arcusApi.openInstallFolder(dir);
        pushToast('Opening install folder', dir, 'info');
      } else {
        pushToast('No local folder', 'Game is not installed locally yet.', 'warning');
      }
    },
    [games, pushToast]
  );

  const updateGame = useCallback(
    (updated: Game) => {
      void arcusApi.saveGame(updated);
      setGames((prev) => prev.map((g) => (g.id === updated.id ? updated : g)));
      pushToast('Saved changes', updated.title, 'success');
    },
    [pushToast]
  );

  const addManualGame = useCallback(
    (payload: { title: string; executablePath: string; launchArgs: string; platform: string }) => {
      const id = `game-manual-${Date.now()}`;
      const newGame: Game = {
        id,
        series_id: null,
        series_position: 0,
        title: payload.title.trim(),
        sort_title: payload.title.trim(),
        description: 'Added manually as a standalone executable.',
        release_date: new Date().toISOString().slice(0, 10),
        developer: 'Custom',
        publisher: 'Local',
        controller_support: 'full',
        completion_status: 'unplayed',
        is_favorite: false,
        is_hidden: false,
        total_playtime_sec: 0,
        last_played_at: null,
        poster_path: makePoster({
          title: payload.title.trim(),
          subtitle: payload.platform,
          year: String(new Date().getFullYear()),
          accentA: '#06C8C8',
          accentB: '#1E293B',
          motif: 'sigil',
        }),
        hero_path: makeHero({ title: payload.title.trim(), accentA: '#06C8C8', accentB: '#1E293B' }),
        logo_path: null,
        metadata_json: null,
        added_at: new Date().toISOString(),
        sources: [
          {
            id: `src-${id}`,
            game_id: id,
            launcher_type: 'custom',
            external_app_id: null,
            edition_label: 'Standalone .exe',
            platform_label: payload.platform || 'PC',
            emulator_id: null,
            rom_path: null,
            install_dir: payload.executablePath.replace(/\\[^\\]+$/, ''),
            executable_path: payload.executablePath,
            launch_uri: null,
            install_uri: null,
            launch_args: payload.launchArgs || null,
            is_installed: true,
            is_default: true,
            install_size_bytes: null,
          },
        ],
      };
      setGames((prev) => [newGame, ...prev]);
      pushToast('Added manual game', newGame.title, 'success');
    },
    [pushToast]
  );

  const toggleFavorite = useCallback((gameId: string) => {
    setGames((prev) =>
      prev.map((g) => (g.id === gameId ? { ...g, is_favorite: !g.is_favorite } : g))
    );
  }, []);

  const setGameStatus = useCallback(
    (gameId: string, status: CompletionStatus) => {
      setGames((prev) =>
        prev.map((g) => (g.id === gameId ? { ...g, completion_status: status } : g))
      );
      pushToast('Status updated', undefined, 'info');
    },
    [pushToast]
  );

  const toggleHideGame = useCallback(
    (gameIds: string[], hide: boolean) => {
      const idSet = new Set(gameIds);
      setGames((prev) =>
        prev.map((g) => (idSet.has(g.id) ? { ...g, is_hidden: hide } : g))
      );
      setSelectedGameIds([]);
      pushToast(
        hide ? `Hidden ${gameIds.length} game${gameIds.length > 1 ? 's' : ''}` : `Unhidden ${gameIds.length} game${gameIds.length > 1 ? 's' : ''}`,
        hide ? 'Toggle "Show Hidden" in Library to view.' : undefined,
        'info'
      );
    },
    [pushToast]
  );

  const removeOrBlacklistGames = useCallback(
    (gameIds: string[], shouldBlacklist: boolean) => {
      const idSet = new Set(gameIds);
      const targets = games.filter((g) => idSet.has(g.id));
      if (shouldBlacklist) {
        const newEntries: BlacklistedItem[] = targets.map((g) => {
          const defaultSource = g.sources?.[0];
          const sourceType: BlacklistSourceType =
            defaultSource?.launcher_type === 'emulator'
              ? 'rom'
              : defaultSource?.launcher_type === 'custom'
              ? 'steam'
              : defaultSource?.launcher_type ?? 'steam';
          return {
            id: `bl-${Date.now()}-${g.id}`,
            source_type: sourceType,
            identifier: defaultSource?.external_app_id ?? defaultSource?.rom_path ?? g.id,
            title: g.title,
            added_at: new Date().toISOString(),
          };
        });
        setBlacklist((prev) => [...newEntries, ...prev]);
      }
      setGames((prev) => prev.filter((g) => !idSet.has(g.id)));
      setCategoryItems((prev) => prev.filter((ci) => !idSet.has(ci.game_id)));
      setSelectedGameIds([]);
      if (selectedGameId && idSet.has(selectedGameId)) {
        setActiveView('library');
        setSelectedGameId(null);
      }
      pushToast(
        shouldBlacklist ? 'Removed & blacklisted' : 'Removed from library',
        'Local disk files were never deleted.',
        'warning'
      );
    },
    [games, pushToast, selectedGameId]
  );

  const restoreBlacklistedItem = useCallback(
    (id: string) => {
      setBlacklist((prev) => prev.filter((b) => b.id !== id));
      pushToast('Restored from blacklist', 'Will reappear on next manual sync.', 'success');
    },
    [pushToast]
  );

  const moveGamesToSeries = useCallback(
    (gameIds: string[], targetSeriesId: string | null) => {
      const idSet = new Set(gameIds);
      setGames((prev) =>
        prev.map((g) =>
          idSet.has(g.id) ? { ...g, series_id: targetSeriesId } : g
        )
      );
      if (targetSeriesId) {
        setSeries((prev) =>
          prev.map((s) => (s.id === targetSeriesId ? { ...s, is_manual_override: true } : s))
        );
      }
      const targetName = targetSeriesId ? series.find((s) => s.id === targetSeriesId)?.name ?? 'Series' : 'Standalone';
      pushToast(`Moved ${gameIds.length} game${gameIds.length > 1 ? 's' : ''}`, `Destination: ${targetName}`, 'success');
      setSelectedGameIds([]);
    },
    [pushToast, series]
  );

  const reorderGameInSeries = useCallback(
    (seriesId: string, draggedGameId: string, targetGameId: string) => {
      if (draggedGameId === targetGameId) return;
      setGames((prev) => {
        const members = prev
          .filter((g) => g.series_id === seriesId)
          .sort((a, b) => a.series_position - b.series_position);
        const fromIdx = members.findIndex((g) => g.id === draggedGameId);
        const toIdx = members.findIndex((g) => g.id === targetGameId);
        if (fromIdx === -1 || toIdx === -1) return prev;
        const nextOrder = [...members];
        const [moved] = nextOrder.splice(fromIdx, 1);
        nextOrder.splice(toIdx, 0, moved);
        const posMap = new Map(nextOrder.map((g, idx) => [g.id, idx + 1]));
        return prev.map((g) => (posMap.has(g.id) ? { ...g, series_position: posMap.get(g.id)! } : g));
      });
      setSeries((prev) =>
        prev.map((s) => (s.id === seriesId ? { ...s, sort_mode: 'custom', is_manual_override: true } : s))
      );
    },
    []
  );

  const createSeries = useCallback(
    (name: string, parentSeriesId: string | null = null): Series => {
      const clean = name.trim();
      const newSeries: Series = {
        id: `series-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
        parent_series_id: parentSeriesId,
        name: clean,
        sort_title: clean,
        overview: null,
        display_mode: 'cards',
        sort_mode: 'release_date',
        sort_position: series.length + 1,
        poster_path: null,
        hero_path: null,
        logo_path: null,
        external_franchise_id: null,
        is_manual_override: true,
        collapse_in_library: true,
      };
      setSeries((prev) => [...prev, newSeries]);
      pushToast(parentSeriesId ? 'Sub-Series created' : 'Series created', clean, 'success');
      return newSeries;
    },
    [pushToast, series.length]
  );

  const updateSeries = useCallback(
    (updated: Series) => {
      void arcusApi.saveSeries(updated);
      setSeries((prev) => prev.map((s) => (s.id === updated.id ? updated : s)));
      pushToast('Series updated', updated.name, 'success');
    },
    [pushToast]
  );

  const unmergeSubSeries = useCallback(
    (seriesId: string) => {
      void arcusApi.unmergeSubSeries(seriesId);
      const target = series.find((s) => s.id === seriesId);
      setSeries((prev) =>
        prev.map((s) =>
          s.id === seriesId ? { ...s, parent_series_id: null, is_manual_override: true } : s
        )
      );
      pushToast('Unmerged sub-series', `${target?.name ?? 'Sub-series'} is now a top-level Series in Library.`, 'success');
    },
    [pushToast, series]
  );

  const createCategory = useCallback(
    (name: string): Category => {
      const clean = name.trim();
      const newCat: Category = {
        id: `cat-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
        name: clean,
        is_smart_filter: false,
        filter_rules_json: null,
        pin_to_home: false,
      };
      setCategories((prev) => [...prev, newCat]);
      pushToast('Category created', clean, 'success');
      return newCat;
    },
    [pushToast]
  );

  const updateCategory = useCallback(
    (updated: Category) => {
      setCategories((prev) => prev.map((c) => (c.id === updated.id ? updated : c)));
      pushToast('Category updated', updated.name, 'success');
    },
    [pushToast]
  );

  const deleteCategory = useCallback(
    (categoryId: string) => {
      setCategories((prev) => prev.filter((c) => c.id !== categoryId));
      setCategoryItems((prev) => prev.filter((ci) => ci.category_id !== categoryId));
      if (filters.category_id === categoryId) {
        setFilters((prev) => ({ ...prev, category_id: null }));
      }
      pushToast('Category deleted', undefined, 'info');
    },
    [filters.category_id, pushToast]
  );

  const setGameCategories = useCallback((gameId: string, categoryIds: string[]) => {
    setCategoryItems((prev) => {
      const rest = prev.filter((ci) => ci.game_id !== gameId);
      const next = categoryIds.map((catId, idx) => ({
        category_id: catId,
        game_id: gameId,
        position: idx + 1,
      }));
      return [...rest, ...next];
    });
  }, []);

  const addGamesToCategory = useCallback(
    (gameIds: string[], categoryId: string) => {
      setCategoryItems((prev) => {
        const existing = new Set(prev.filter((ci) => ci.category_id === categoryId).map((ci) => ci.game_id));
        const additions = gameIds
          .filter((id) => !existing.has(id))
          .map((game_id, idx) => ({ category_id: categoryId, game_id, position: existing.size + idx + 1 }));
        return [...prev, ...additions];
      });
      const catName = categories.find((c) => c.id === categoryId)?.name ?? 'Category';
      pushToast(`Added to ${catName}`, `${gameIds.length} game${gameIds.length > 1 ? 's' : ''}`, 'success');
      setSelectedGameIds([]);
    },
    [categories, pushToast]
  );

  const updateSettings = useCallback(
    (patch: Partial<AppSettings>) => {
      setSettings((prev) => {
        const next = { ...prev, ...patch };
        void arcusApi.saveSettings(next);
        if (patch.library_view_mode) {
          setFilters((f) => ({ ...f, view_mode: patch.library_view_mode! }));
        }
        return next;
      });
    },
    []
  );

  const toggleStoreEnabled = useCallback((store: Exclude<LauncherType, 'emulator' | 'custom'>) => {
    setSettings((prev) => ({
      ...prev,
      stores: {
        ...prev.stores,
        [store]: { ...prev.stores[store], enabled: !prev.stores[store].enabled },
      },
    }));
  }, []);

  const toggleStoreConnected = useCallback(
    (store: Exclude<LauncherType, 'emulator' | 'custom'>) => {
      setSettings((prev) => {
        const current = prev.stores[store];
        const nextConnected = !current.connected;
        pushToast(
          nextConnected ? `Signed in to ${LAUNCHER_LABELS[store]}` : `Signed out of ${LAUNCHER_LABELS[store]}`,
          nextConnected ? 'Token stored securely in Windows Credential Manager (DPAPI).' : undefined,
          nextConnected ? 'success' : 'info'
        );
        return {
          ...prev,
          stores: {
            ...prev.stores,
            [store]: {
              ...current,
              enabled: nextConnected ? true : current.enabled,
              connected: nextConnected,
              last_game_count: nextConnected ? Math.max(current.last_game_count, 24) : 0,
            },
          },
        };
      });
    },
    [pushToast]
  );

  const triggerSync = useCallback(
    (store: LauncherType | 'all') => {
      void arcusApi.syncStore(store);
      const targets =
        store === 'all'
          ? [...STORE_LAUNCHERS.filter((s) => settings.stores[s].enabled), 'emulator' as LauncherType]
          : [store];

      setSyncStatus((prev) => {
        const nextStores = { ...prev.stores };
        for (const t of targets) {
          nextStores[t] = {
            ...(nextStores[t] ?? {
              store: t,
              phase: 'idle',
              is_running: false,
              progress_current: 0,
              progress_total: 0,
              last_synced_at: null,
              game_count: 0,
              error_message: null,
            }),
            phase: 'syncing_owned',
            is_running: true,
          };
        }
        return { is_syncing: true, active_store: store, stores: nextStores };
      });

      window.setTimeout(() => {
        const now = new Date().toISOString();
        setSyncStatus((prev) => {
          const nextStores = { ...prev.stores };
          for (const t of targets) {
            nextStores[t] = {
              ...nextStores[t],
              phase: 'complete',
              is_running: false,
              last_synced_at: now,
            };
          }
          return { is_syncing: false, active_store: null, stores: nextStores };
        });
        setSettings((prev) => {
          const nextStores = { ...prev.stores };
          for (const t of targets) {
            if (t !== 'emulator' && t !== 'custom') {
              nextStores[t] = { ...nextStores[t], last_synced_at: now };
            }
          }
          return { ...prev, stores: nextStores };
        });
        pushToast(
          store === 'all' ? 'Library sync complete' : `${LAUNCHER_LABELS[store]} synced`,
          'All installed games and owned titles are up to date.',
          'success'
        );
      }, 950);
    },
    [pushToast, settings.stores]
  );

  const checkBannerUpdates = useCallback(() => {
    void arcusApi.checkBannerUpdates();
    setBannerManifest((prev) => ({ ...prev, updated_at: new Date().toISOString() }));
    pushToast('Platform banners up to date', 'Checked Banner Depot (EU defaults preserved).', 'success');
  }, [pushToast]);

  const saveEmulator = useCallback(
    (emulator: Emulator) => {
      setEmulators((prev) => {
        const exists = prev.some((e) => e.id === emulator.id);
        return exists ? prev.map((e) => (e.id === emulator.id ? emulator : e)) : [...prev, emulator];
      });
      pushToast('Emulator saved', emulator.name, 'success');
    },
    [pushToast]
  );

  const deleteEmulator = useCallback(
    (emulatorId: string) => {
      setEmulators((prev) => prev.filter((e) => e.id !== emulatorId));
      pushToast('Emulator removed', undefined, 'info');
    },
    [pushToast]
  );

  const addDetectedEmulators = useCallback(
    (detected: Emulator[]) => {
      setEmulators((prev) => {
        const existingNames = new Set(prev.map((e) => e.name.toLowerCase()));
        const fresh = detected.filter((d) => !existingNames.has(d.name.toLowerCase()));
        return [...prev, ...fresh];
      });
      pushToast(`Added ${detected.length} emulator${detected.length === 1 ? '' : 's'}`, 'Presets applied offline from emulators.json.', 'success');
    },
    [pushToast]
  );

  const value: ArcusContextValue = {
    activeView,
    selectedGameId,
    selectedSeriesId,
    activeSettingsTab,
    navigateLibrary,
    navigateHome,
    navigateSeriesList,
    navigateSeriesHub,
    navigateGameDetail,
    navigateSettings,
    setActiveSettingsTab,
    games,
    series,
    categories,
    categoryItems,
    playSessions,
    emulators,
    blacklist,
    settings,
    bannerManifest,
    syncStatus,
    filters,
    updateFilters,
    resetFilters,
    selectedGameIds,
    toggleSelectGame,
    clearSelection,
    activeModal,
    setActiveModal,
    contextMenu,
    openContextMenu,
    closeContextMenu,
    toasts,
    pushToast,
    dismissToast,
    isGameInstalled,
    getGameCategoryIds,
    getCategoryGameCount,
    getSeriesMembers,
    getSubSeries,
    launchGame,
    installGame,
    openInstallFolder,
    updateGame,
    addManualGame,
    toggleFavorite,
    setGameStatus,
    toggleHideGame,
    removeOrBlacklistGames,
    restoreBlacklistedItem,
    moveGamesToSeries,
    reorderGameInSeries,
    createSeries,
    updateSeries,
    unmergeSubSeries,
    createCategory,
    updateCategory,
    deleteCategory,
    setGameCategories,
    addGamesToCategory,
    updateSettings,
    toggleStoreEnabled,
    toggleStoreConnected,
    triggerSync,
    checkBannerUpdates,
    saveEmulator,
    deleteEmulator,
    addDetectedEmulators,
  };

  return <ArcusContext.Provider value={value}>{children}</ArcusContext.Provider>;
}

export function useArcus(): ArcusContextValue {
  const ctx = useContext(ArcusContext);
  if (!ctx) throw new Error('useArcus must be used within ArcusProvider');
  return ctx;
}
