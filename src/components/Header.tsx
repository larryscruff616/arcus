import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { getCurrentWindow } from '@tauri-apps/api/window';
import {
  AlertTriangle,
  ArrowUpDown,
  ChevronDown,
  ChevronRight,
  Copy,
  CopyCheck,
  Filter,
  FolderSearch,
  Layers,
  Link2,
  Minus,
  Plus,
  RefreshCw,
  Search,
  Settings,
  Square,
  X,
} from 'lucide-react';
import { useArcusCore, useArcusSync, useArcusToasts } from '../store/ArcusStore';
import { arcusApi, isTauriRuntime } from '../lib/api';
import { toAssetUrl } from '../lib/artwork';
import {
  DEFAULT_GENERATIONS,
  extractYear,
  foldDiacritics,
  formatRelativeDate,
  LAUNCHER_LABELS,
  STORE_LAUNCHERS,
} from '../lib/format';
import type {
  CompletionStatus,
  ControllerFilterMode,
  EditionTag,
  LauncherType,
  LibrarySortField,
  MetadataDevFilter,
  VisibilityFilterMode,
} from '../types/arcus';
import { ArcusLogo } from './ArcusLogo';
import { StoreIcon } from './StoreIcons';

type FilterSubmenuKey =
  | 'visibility'
  | 'platform'
  | 'generation'
  | 'release_type'
  | 'controller'
  | 'completion'
  | 'source'
  | 'metadata';

const SORT_OPTIONS: { value: LibrarySortField; label: string }[] = [
  { value: 'title', label: 'Title (A–Z)' },
  { value: 'release_date_desc', label: 'Release Date (Newest)' },
  { value: 'release_date_asc', label: 'Release Date (Oldest)' },
  { value: 'recently_added', label: 'Recently Added' },
  { value: 'recently_played', label: 'Recently Played' },
];

const VISIBILITY_OPTIONS: { value: VisibilityFilterMode; label: string }[] = [
  { value: 'visible', label: 'Visible' },
  { value: 'hidden', label: 'Hidden' },
  { value: 'both', label: 'Both' },
];

const RELEASE_TYPE_OPTIONS: { value: EditionTag; label: string }[] = [
  { value: 'remaster', label: 'Remaster' },
  { value: 'remake', label: 'Remake' },
];

const CONTROLLER_OPTIONS: { value: ControllerFilterMode; label: string }[] = [
  { value: 'both', label: 'Both' },
  { value: 'controller', label: 'Controller Support' },
  { value: 'km_only', label: 'Keyboard & Mouse' },
];

const COMPLETION_OPTIONS: { value: CompletionStatus; label: string }[] = [
  { value: 'unplayed', label: 'Unplayed' },
  { value: 'playing', label: 'Playing' },
  { value: 'completed', label: 'Completed' },
];

const METADATA_OPTIONS: { value: MetadataDevFilter; label: string }[] = [
  { value: 'all', label: 'All' },
  { value: 'missing_cover', label: 'Missing Cover' },
  { value: 'missing_metadata', label: 'Missing Metadata' },
];

const ALL_SOURCE_TYPES: LauncherType[] = [
  ...STORE_LAUNCHERS,
  'emulator',
  'custom',
];

function toggleMultiValue<T>(list: T[], value: T, ctrlKey: boolean): T[] {
  if (ctrlKey) {
    return list.includes(value)
      ? list.filter((item) => item !== value)
      : [...list, value];
  }
  if (list.length === 1 && list[0] === value) {
    return [];
  }
  return [value];
}

function FilterFlyoutPanel({ children }: { children: React.ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  const [flipLeft, setFlipLeft] = useState(false);
  const [topOffset, setTopOffset] = useState(0);
  const [maxHeight, setMaxHeight] = useState(320);

  useLayoutEffect(() => {
    const el = ref.current;
    const parent = el?.parentElement;
    if (!el || !parent) return;
    const margin = 8;
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const parentRect = parent.getBoundingClientRect();
    const elWidth = el.offsetWidth || 224;
    const shouldFlip = parentRect.right + 1 + elWidth > vw - margin && parentRect.left - 1 - elWidth >= margin;
    setFlipLeft(shouldFlip);

    const nextMaxHeight = Math.max(120, Math.min(320, vh - margin * 2));
    setMaxHeight(nextMaxHeight);

    const naturalHeight = Math.min(el.scrollHeight, nextMaxHeight);
    const overflowBottom = parentRect.top + naturalHeight - (vh - margin);
    if (overflowBottom > 0) {
      const clampedTop = Math.max(-parentRect.top + margin, -overflowBottom);
      setTopOffset(clampedTop);
    } else {
      setTopOffset(0);
    }
  }, []);

  return (
    <div
      ref={ref}
      style={{ top: `${topOffset}px`, maxHeight: `${maxHeight}px` }}
      className={`absolute ${
        flipLeft ? 'right-full mr-px' : 'left-full ml-px'
      } z-50 w-56 overflow-y-auto rounded-none border border-white/10 bg-[#161B26] py-1 shadow-2xl`}
    >
      {children}
    </div>
  );
}

export function Header() {
  const {
    activeView,
    games,
    series,
    filters,
    settings,
    appUpdate,
    devMode,
    activeModal,
    settingsModalOpen,
    updateFilters,
    resetFilters,
    updateSettings,
    navigateLibrary,
    navigateSeriesList,
    navigateGameDetail,
    navigateSeriesHub,
    openSettingsModal,
    setActiveModal,
    isGameInstalled,
  } = useArcusCore();
  const { syncStatus, triggerSync, cancelSync } = useArcusSync();
  const { pushToast } = useArcusToasts();

  const [filtersOpen, setFiltersOpen] = useState(false);
  const [activeSubmenu, setActiveSubmenu] = useState<FilterSubmenuKey | null>(null);
  const [sortOpen, setSortOpen] = useState(false);
  const [addOpen, setAddOpen] = useState(false);
  const [addBusy, setAddBusy] = useState(false);
  const [syncOpen, setSyncOpen] = useState(false);
  const [searchFocused, setSearchFocused] = useState(false);
  const [activeResultIndex, setActiveResultIndex] = useState(-1);
  const [failedSearchThumbs, setFailedSearchThumbs] = useState<Set<string>>(() => new Set());
  const [isMaximized, setIsMaximized] = useState(false);

  const filtersRef = useRef<HTMLDivElement>(null);
  const sortRef = useRef<HTMLDivElement>(null);
  const addRef = useRef<HTMLDivElement>(null);
  const syncRef = useRef<HTMLDivElement>(null);
  const searchRef = useRef<HTMLDivElement>(null);
  const addBusyRef = useRef(false);
  const activeModalRef = useRef(activeModal);
  activeModalRef.current = activeModal;
  const settingsModalOpenRef = useRef(settingsModalOpen);
  settingsModalOpenRef.current = settingsModalOpen;

  const closeAllMenus = useCallback(() => {
    setFiltersOpen(false);
    setActiveSubmenu(null);
    setSortOpen(false);
    setAddOpen(false);
    setSyncOpen(false);
    setSearchFocused(false);
    setActiveResultIndex(-1);
  }, []);

  useEffect(() => {
    const onClickOutside = (e: MouseEvent) => {
      const target = e.target as Node;
      if (filtersRef.current && !filtersRef.current.contains(target)) {
        setFiltersOpen(false);
        setActiveSubmenu(null);
      }
      if (sortRef.current && !sortRef.current.contains(target)) {
        setSortOpen(false);
      }
      if (addRef.current && !addRef.current.contains(target)) {
        setAddOpen(false);
      }
      if (syncRef.current && !syncRef.current.contains(target)) {
        setSyncOpen(false);
      }
      if (searchRef.current && !searchRef.current.contains(target)) {
        setSearchFocused(false);
      }
    };
    window.addEventListener('mousedown', onClickOutside);
    return () => window.removeEventListener('mousedown', onClickOutside);
  }, []);

  // Participate in App.tsx Esc back-stack
  const anyMenuOpenRef = useRef(false);
  anyMenuOpenRef.current = filtersOpen || sortOpen || addOpen || syncOpen || searchFocused;

  useEffect(() => {
    const onCloseHeaderMenus = (e: Event) => {
      if (anyMenuOpenRef.current) {
        e.preventDefault();
        closeAllMenus();
      }
    };
    window.addEventListener('arcus:close-header-menus', onCloseHeaderMenus);
    return () => window.removeEventListener('arcus:close-header-menus', onCloseHeaderMenus);
  }, [closeAllMenus]);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    const win = getCurrentWindow();
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    void win.isMaximized().then((max) => {
      if (!cancelled) setIsMaximized(max);
    }).catch(() => {});
    void win
      .onResized(() => {
        void win.isMaximized().then((max) => {
          if (!cancelled) setIsMaximized(max);
        }).catch(() => {});
      })
      .then((fn) => {
        if (cancelled) {
          fn();
        } else {
          unlisten = fn;
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
      if (unlisten) unlisten();
    };
  }, []);

  const handleMinimize = () => {
    if (!isTauriRuntime()) return;
    void getCurrentWindow().minimize();
  };

  const handleToggleMaximize = () => {
    if (!isTauriRuntime()) return;
    void getCurrentWindow().toggleMaximize();
  };

  const handleClose = () => {
    if (!isTauriRuntime()) return;
    void getCurrentWindow().close();
  };

  const handleHeaderDoubleClick = (e: React.MouseEvent<HTMLElement>) => {
    const target = e.target as HTMLElement;
    if (target.closest('button, input, select, a, [data-no-drag]')) return;
    handleToggleMaximize();
  };

  const handleImportShortcut = async () => {
    if (addBusyRef.current) return;
    setAddOpen(false);
    addBusyRef.current = true;
    setAddBusy(true);
    try {
      const picked = await arcusApi.pickFiles('Select Shortcut(s) or Executable(s)', [
        'lnk',
        'url',
        'exe',
      ]);
      if (picked.length === 0) return;
      if (activeModalRef.current.type !== 'none' || settingsModalOpenRef.current) return;
      const items = await arcusApi.parseShortcuts(picked);
      if (activeModalRef.current.type !== 'none' || settingsModalOpenRef.current) return;
      if (items.length > 0) {
        setActiveModal({ type: 'shortcut_import', items });
      } else {
        pushToast('No importable shortcuts or executables found.', 'warning');
      }
    } catch (err) {
      pushToast(`Failed to import shortcut: ${String(err)}`, 'error');
    } finally {
      addBusyRef.current = false;
      setAddBusy(false);
    }
  };

  const handleScanCustomFolder = async () => {
    if (addBusyRef.current) return;
    setAddOpen(false);
    addBusyRef.current = true;
    setAddBusy(true);
    try {
      const folder = await arcusApi.pickFolder('Select Folder to Scan for PC Games');
      if (!folder) return;
      if (activeModalRef.current.type !== 'none' || settingsModalOpenRef.current) return;
      const items = await arcusApi.scanCustomGamesFolder(folder);
      if (activeModalRef.current.type !== 'none' || settingsModalOpenRef.current) return;
      if (items.length > 0) {
        setActiveModal({ type: 'shortcut_import', items });
      } else {
        pushToast('No game executables found in that folder.', 'info');
      }
    } catch (err) {
      pushToast(`Failed to scan folder: ${String(err)}`, 'error');
    } finally {
      addBusyRef.current = false;
      setAddBusy(false);
    }
  };

  // Derived filter options
  const availablePlatforms = useMemo(() => {
    const set = new Set<string>();
    for (const g of games) {
      for (const s of g.sources ?? []) {
        if (s.platform_label && s.platform_label.trim()) {
          set.add(s.platform_label.trim());
        }
      }
    }
    return Array.from(set).sort((a, b) => a.localeCompare(b));
  }, [games]);

  const availableGenerations = useMemo(() => {
    const source =
      settings.generations && settings.generations.length > 0
        ? settings.generations
        : DEFAULT_GENERATIONS;
    return [...source].sort((a, b) => a.start_date.localeCompare(b.start_date));
  }, [settings.generations]);

  const availableSources = useMemo(() => {
    const present = new Set<LauncherType>();
    for (const g of games) {
      for (const s of g.sources ?? []) {
        present.add(s.launcher_type);
      }
    }
    const ordered: LauncherType[] = [];
    for (const src of ALL_SOURCE_TYPES) {
      if (present.has(src) || STORE_LAUNCHERS.includes(src as typeof STORE_LAUNCHERS[number]) || src === 'emulator') {
        ordered.push(src);
      }
    }
    return ordered;
  }, [games]);

  const visibilityMode: VisibilityFilterMode =
    filters.visibility_mode ?? (filters.show_hidden ? 'both' : 'visible');
  const metadataFilter: MetadataDevFilter = filters.metadata_filter ?? 'all';

  const activeFilterCount = useMemo(() => {
    let count = 0;
    if (visibilityMode !== 'visible') count += 1;
    if (filters.platforms.length > 0) count += 1;
    if (filters.generation_ids.length > 0) count += 1;
    if (filters.edition_tags.length > 0) count += 1;
    if (filters.controller_mode !== 'both') count += 1;
    if (filters.completion_statuses.length > 0) count += 1;
    if (filters.sources.length > 0) count += 1;
    if (devMode && metadataFilter !== 'all') count += 1;
    return count;
  }, [
    devMode,
    filters.completion_statuses.length,
    filters.controller_mode,
    filters.edition_tags.length,
    filters.generation_ids.length,
    filters.platforms.length,
    filters.sources.length,
    metadataFilter,
    visibilityMode,
  ]);

  const currentSortLabel =
    SORT_OPTIONS.find((o) => o.value === filters.sort_by)?.label ?? 'Title (A–Z)';

  const searchResults = useMemo(() => {
    const q = foldDiacritics(filters.search_query.trim());
    if (!q) return { matchedSeries: [], matchedGames: [] };

    const childrenByParent = new Map<string, string[]>();
    for (const s of series) {
      if (!s.parent_series_id) continue;
      const list = childrenByParent.get(s.parent_series_id);
      if (list) list.push(s.id);
      else childrenByParent.set(s.parent_series_id, [s.id]);
    }
    const gamesBySeries = new Map<string, typeof games>();
    for (const g of games) {
      if (!g.series_id) continue;
      const list = gamesBySeries.get(g.series_id);
      if (list) list.push(g);
      else gamesBySeries.set(g.series_id, [g]);
    }
    const collectSeriesGames = (rootId: string) => {
      const visited = new Set<string>();
      const stack = [rootId];
      const members: typeof games = [];
      while (stack.length > 0) {
        const id = stack.pop()!;
        if (visited.has(id)) continue;
        visited.add(id);
        const direct = gamesBySeries.get(id);
        if (direct) members.push(...direct);
        const children = childrenByParent.get(id);
        if (children) stack.push(...children);
      }
      return members;
    };

    const matchedSeries = series
      .filter((s) => {
        if (!foldDiacritics(s.name).includes(q)) return false;
        if (visibilityMode === 'both') return true;
        const members = collectSeriesGames(s.id);
        if (visibilityMode === 'visible') {
          const allHidden = members.length > 0 && members.every((g) => g.is_hidden);
          return !allHidden;
        }
        return members.some((g) => g.is_hidden);
      })
      .slice(0, 4);
    const matchedGames = games
      .filter((g) => {
        if (visibilityMode === 'visible' && g.is_hidden) return false;
        if (visibilityMode === 'hidden' && !g.is_hidden) return false;
        return (
          foldDiacritics(g.title).includes(q) ||
          (g.sources ?? []).some((s) => foldDiacritics(s.platform_label).includes(q))
        );
      })
      .slice(0, 6);
    return { matchedSeries, matchedGames };
  }, [filters.search_query, games, series, visibilityMode]);

  const flatSearchResults = useMemo(
    () => [
      ...searchResults.matchedSeries.map((s) => ({ kind: 'series' as const, id: s.id })),
      ...searchResults.matchedGames.map((g) => ({ kind: 'game' as const, id: g.id })),
    ],
    [searchResults]
  );

  useEffect(() => {
    setActiveResultIndex(-1);
  }, [filters.search_query, searchFocused]);

  const showSearchDropdown =
    searchFocused &&
    filters.search_query.trim().length > 0 &&
    (searchResults.matchedSeries.length > 0 || searchResults.matchedGames.length > 0);

  const emulatorRomCount = useMemo(
    () =>
      games.filter((g) => (g.sources ?? []).some((s) => s.launcher_type === 'emulator')).length,
    [games]
  );

  const activeStoreStatus = useMemo(() => {
    if (!syncStatus.is_syncing) return null;
    if (syncStatus.active_store && syncStatus.active_store !== 'all') {
      return syncStatus.stores[syncStatus.active_store] ?? null;
    }
    return Object.values(syncStatus.stores).find((s) => s.is_running) ?? null;
  }, [syncStatus]);

  const activeSyncTitle = (() => {
    const store = activeStoreStatus?.store ?? syncStatus.active_store;
    if (!store || store === 'all') return 'Syncing Library';
    if (store === 'emulator') return 'Scanning ROMs';
    const label = (LAUNCHER_LABELS as Record<string, string>)[store] ?? store;
    return `Syncing ${label}`;
  })();

  const activePhaseLabel = (() => {
    switch (activeStoreStatus?.phase) {
      case 'scanning_installed':
        return 'Scanning installed';
      case 'syncing_owned':
        return 'Syncing owned games';
      case 'fetching_metadata':
        return 'Fetching metadata';
      case 'complete':
        return 'Complete';
      case 'cancelling':
        return 'Cancelling…';
      case 'cancelled':
        return 'Cancelled';
      case 'error':
        return 'Error';
      default:
        return 'Working';
    }
  })();

  const syncCurrent = activeStoreStatus?.progress_current ?? 0;
  const syncTotal = activeStoreStatus?.progress_total ?? 0;
  const syncPercent =
    syncTotal > 0 ? Math.min(100, Math.round((syncCurrent / syncTotal) * 100)) : null;

  const isCollectionsActive = activeView === 'series' || activeView === 'series_hub';
  const isLibraryActive = !isCollectionsActive;

  const visibilitySummary =
    VISIBILITY_OPTIONS.find((o) => o.value === visibilityMode)?.label ?? 'Visible';
  const platformSummary =
    filters.platforms.length === 0
      ? 'All'
      : filters.platforms.length === 1
      ? filters.platforms[0]
      : `${filters.platforms[0]} +${filters.platforms.length - 1}`;
  const generationSummary =
    filters.generation_ids.length === 0
      ? 'All'
      : (() => {
          const first =
            availableGenerations.find((g) => g.id === filters.generation_ids[0])?.name ??
            filters.generation_ids[0];
          return filters.generation_ids.length === 1
            ? first
            : `${first} +${filters.generation_ids.length - 1}`;
        })();
  const releaseTypeSummary =
    filters.edition_tags.length === 0
      ? 'All'
      : filters.edition_tags
          .map((t) => RELEASE_TYPE_OPTIONS.find((o) => o.value === t)?.label ?? t)
          .join(', ');
  const controllerSummary =
    CONTROLLER_OPTIONS.find((o) => o.value === filters.controller_mode)?.label ?? 'Both';
  const completionSummary =
    filters.completion_statuses.length === 0
      ? 'All'
      : filters.completion_statuses.length === 1
      ? COMPLETION_OPTIONS.find((o) => o.value === filters.completion_statuses[0])?.label ??
        filters.completion_statuses[0]
      : `${
          COMPLETION_OPTIONS.find((o) => o.value === filters.completion_statuses[0])?.label ??
          filters.completion_statuses[0]
        } +${filters.completion_statuses.length - 1}`;
  const sourceSummary =
    filters.sources.length === 0
      ? 'All'
      : filters.sources.length === 1
      ? LAUNCHER_LABELS[filters.sources[0]] ?? filters.sources[0]
      : `${LAUNCHER_LABELS[filters.sources[0]] ?? filters.sources[0]} +${
          filters.sources.length - 1
        }`;
  const metadataSummary =
    METADATA_OPTIONS.find((o) => o.value === metadataFilter)?.label ?? 'All';

  const filterRows: {
    key: FilterSubmenuKey;
    label: string;
    summary: string;
    active: boolean;
  }[] = [
    {
      key: 'visibility',
      label: 'Visibility',
      summary: visibilitySummary,
      active: visibilityMode !== 'visible',
    },
    {
      key: 'platform',
      label: 'Platform',
      summary: platformSummary,
      active: filters.platforms.length > 0,
    },
    {
      key: 'generation',
      label: 'Generation',
      summary: generationSummary,
      active: filters.generation_ids.length > 0,
    },
    {
      key: 'release_type',
      label: 'Release Type',
      summary: releaseTypeSummary,
      active: filters.edition_tags.length > 0,
    },
    {
      key: 'controller',
      label: 'Controller',
      summary: controllerSummary,
      active: filters.controller_mode !== 'both',
    },
    {
      key: 'completion',
      label: 'Completion',
      summary: completionSummary,
      active: filters.completion_statuses.length > 0,
    },
    {
      key: 'source',
      label: 'Source',
      summary: sourceSummary,
      active: filters.sources.length > 0,
    },
    ...(devMode
      ? [
          {
            key: 'metadata' as const,
            label: 'Metadata',
            summary: metadataSummary,
            active: metadataFilter !== 'all',
          },
        ]
      : []),
  ];

  const renderFilterFlyout = (key: FilterSubmenuKey) => {
    const itemCls = (selected: boolean) =>
      `flex w-full items-center justify-between gap-2 rounded-none px-3 py-1.5 text-left text-xs transition-colors ${
        selected
          ? 'bg-[#06C8C8]/18 font-semibold text-[#2DD4BF]'
          : 'text-slate-200 hover:bg-white/[0.06] hover:text-white'
      }`;

    if (key === 'visibility') {
      return (
        <FilterFlyoutPanel key={key}>
          {VISIBILITY_OPTIONS.map((opt) => (
            <button
              key={opt.value}
              type="button"
              onClick={() => updateFilters({ visibility_mode: opt.value })}
              className={itemCls(visibilityMode === opt.value)}
            >
              <span>{opt.label}</span>
              {visibilityMode === opt.value && (
                <span className="h-1.5 w-1.5 rounded-none bg-[#06C8C8]" />
              )}
            </button>
          ))}
        </FilterFlyoutPanel>
      );
    }

    if (key === 'platform') {
      return (
        <FilterFlyoutPanel key={key}>
          <button
            type="button"
            onClick={() => updateFilters({ platforms: [] })}
            className={itemCls(filters.platforms.length === 0)}
          >
            <span>All Platforms</span>
            {filters.platforms.length === 0 && (
              <span className="h-1.5 w-1.5 rounded-none bg-[#06C8C8]" />
            )}
          </button>
          {availablePlatforms.length > 0 && <div className="my-1 h-px bg-white/[0.06]" />}
          {availablePlatforms.map((plat) => {
            const selected = filters.platforms.includes(plat);
            return (
              <button
                key={plat}
                type="button"
                title="Click to select, Ctrl+Click for multi-select"
                onClick={(e) =>
                  updateFilters({
                    platforms: toggleMultiValue(filters.platforms, plat, e.ctrlKey || e.metaKey),
                  })
                }
                className={itemCls(selected)}
              >
                <span className="truncate">{plat}</span>
                {selected && <span className="h-1.5 w-1.5 shrink-0 rounded-none bg-[#06C8C8]" />}
              </button>
            );
          })}
          {availablePlatforms.length === 0 && (
            <div className="px-3 py-1.5 text-[11px] text-slate-500">No platforms found</div>
          )}
        </FilterFlyoutPanel>
      );
    }

    if (key === 'generation') {
      return (
        <FilterFlyoutPanel key={key}>
          <button
            type="button"
            onClick={() => updateFilters({ generation_ids: [] })}
            className={itemCls(filters.generation_ids.length === 0)}
          >
            <span>All Generations</span>
            {filters.generation_ids.length === 0 && (
              <span className="h-1.5 w-1.5 rounded-none bg-[#06C8C8]" />
            )}
          </button>
          {availableGenerations.length > 0 && <div className="my-1 h-px bg-white/[0.06]" />}
          {availableGenerations.map((gen) => {
            const selected = filters.generation_ids.includes(gen.id);
            return (
              <button
                key={gen.id}
                type="button"
                title="Click to select, Ctrl+Click for multi-select"
                onClick={(e) =>
                  updateFilters({
                    generation_ids: toggleMultiValue(
                      filters.generation_ids,
                      gen.id,
                      e.ctrlKey || e.metaKey
                    ),
                  })
                }
                className={itemCls(selected)}
              >
                <span className="truncate">{gen.name}</span>
                {selected && <span className="h-1.5 w-1.5 shrink-0 rounded-none bg-[#06C8C8]" />}
              </button>
            );
          })}
        </FilterFlyoutPanel>
      );
    }

    if (key === 'release_type') {
      return (
        <FilterFlyoutPanel key={key}>
          <button
            type="button"
            onClick={() => updateFilters({ edition_tags: [] })}
            className={itemCls(filters.edition_tags.length === 0)}
          >
            <span>All</span>
            {filters.edition_tags.length === 0 && (
              <span className="h-1.5 w-1.5 rounded-none bg-[#06C8C8]" />
            )}
          </button>
          <div className="my-1 h-px bg-white/[0.06]" />
          {RELEASE_TYPE_OPTIONS.map((opt) => {
            const selected = filters.edition_tags.includes(opt.value);
            return (
              <button
                key={opt.value}
                type="button"
                title="Click to select, Ctrl+Click for multi-select"
                onClick={(e) =>
                  updateFilters({
                    edition_tags: toggleMultiValue(
                      filters.edition_tags,
                      opt.value,
                      e.ctrlKey || e.metaKey
                    ),
                  })
                }
                className={itemCls(selected)}
              >
                <span>{opt.label}</span>
                {selected && <span className="h-1.5 w-1.5 rounded-none bg-[#06C8C8]" />}
              </button>
            );
          })}
        </FilterFlyoutPanel>
      );
    }

    if (key === 'controller') {
      return (
        <FilterFlyoutPanel key={key}>
          {CONTROLLER_OPTIONS.map((opt) => (
            <button
              key={opt.value}
              type="button"
              onClick={() => updateFilters({ controller_mode: opt.value })}
              className={itemCls(filters.controller_mode === opt.value)}
            >
              <span>{opt.label}</span>
              {filters.controller_mode === opt.value && (
                <span className="h-1.5 w-1.5 rounded-none bg-[#06C8C8]" />
              )}
            </button>
          ))}
        </FilterFlyoutPanel>
      );
    }

    if (key === 'completion') {
      return (
        <FilterFlyoutPanel key={key}>
          <button
            type="button"
            onClick={() => updateFilters({ completion_statuses: [] })}
            className={itemCls(filters.completion_statuses.length === 0)}
          >
            <span>All</span>
            {filters.completion_statuses.length === 0 && (
              <span className="h-1.5 w-1.5 rounded-none bg-[#06C8C8]" />
            )}
          </button>
          <div className="my-1 h-px bg-white/[0.06]" />
          {COMPLETION_OPTIONS.map((opt) => {
            const selected = filters.completion_statuses.includes(opt.value);
            return (
              <button
                key={opt.value}
                type="button"
                title="Click to select, Ctrl+Click for multi-select"
                onClick={(e) =>
                  updateFilters({
                    completion_statuses: toggleMultiValue(
                      filters.completion_statuses,
                      opt.value,
                      e.ctrlKey || e.metaKey
                    ),
                  })
                }
                className={itemCls(selected)}
              >
                <span>{opt.label}</span>
                {selected && <span className="h-1.5 w-1.5 rounded-none bg-[#06C8C8]" />}
              </button>
            );
          })}
        </FilterFlyoutPanel>
      );
    }

    if (key === 'source') {
      return (
        <FilterFlyoutPanel key={key}>
          <button
            type="button"
            onClick={() => updateFilters({ sources: [] })}
            className={itemCls(filters.sources.length === 0)}
          >
            <span>All Sources</span>
            {filters.sources.length === 0 && (
              <span className="h-1.5 w-1.5 rounded-none bg-[#06C8C8]" />
            )}
          </button>
          <div className="my-1 h-px bg-white/[0.06]" />
          {availableSources.map((src) => {
            const selected = filters.sources.includes(src);
            return (
              <button
                key={src}
                type="button"
                title="Click to select, Ctrl+Click for multi-select"
                onClick={(e) =>
                  updateFilters({
                    sources: toggleMultiValue(filters.sources, src, e.ctrlKey || e.metaKey),
                  })
                }
                className={itemCls(selected)}
              >
                <span className="flex items-center gap-2 truncate">
                  <StoreIcon store={src} className="h-3.5 w-3.5 shrink-0 text-slate-400" />
                  <span className="truncate">{LAUNCHER_LABELS[src] ?? src}</span>
                </span>
                {selected && <span className="h-1.5 w-1.5 shrink-0 rounded-none bg-[#06C8C8]" />}
              </button>
            );
          })}
        </FilterFlyoutPanel>
      );
    }

    return (
      <FilterFlyoutPanel key={key}>
        {METADATA_OPTIONS.map((opt) => (
          <button
            key={opt.value}
            type="button"
            onClick={() => updateFilters({ metadata_filter: opt.value })}
            className={itemCls(metadataFilter === opt.value)}
          >
            <span>{opt.label}</span>
            {metadataFilter === opt.value && (
              <span className="h-1.5 w-1.5 rounded-none bg-[#06C8C8]" />
            )}
          </button>
        ))}
      </FilterFlyoutPanel>
    );
  };

  return (
    <>
      <header className="relative z-30 flex shrink-0 flex-col select-none">
        {/* Strip 1: Titlebar drag strip + native sharp window controls */}
        <div
          data-tauri-drag-region
          onDoubleClick={handleHeaderDoubleClick}
          className="flex h-7 shrink-0 items-center justify-between border-b border-white/[0.05] bg-[#0B0D12] pl-3 pr-0"
        >
          <span
            data-tauri-drag-region
            className="text-[11px] font-medium tracking-wide text-slate-400"
          >
            Arcus
          </span>

          <div className="flex h-full items-center">
            <button
              type="button"
              onClick={handleMinimize}
              title="Minimize"
              aria-label="Minimize window"
              className="flex h-full w-10 items-center justify-center rounded-none text-slate-400 transition-colors hover:bg-white/[0.08] hover:text-white"
            >
              <Minus className="h-3 w-3" />
            </button>
            <button
              type="button"
              onClick={handleToggleMaximize}
              title={isMaximized ? 'Restore' : 'Maximize'}
              aria-label={isMaximized ? 'Restore window' : 'Maximize window'}
              className="flex h-full w-10 items-center justify-center rounded-none text-slate-400 transition-colors hover:bg-white/[0.08] hover:text-white"
            >
              {isMaximized ? (
                <Copy className="h-2.5 w-2.5 rotate-90" />
              ) : (
                <Square className="h-2.5 w-2.5" />
              )}
            </button>
            <button
              type="button"
              onClick={handleClose}
              title="Close"
              aria-label="Close window"
              className="flex h-full w-10 items-center justify-center rounded-none text-slate-400 transition-colors hover:bg-rose-600 hover:text-white"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          </div>
        </div>

        {/* Strip 2: Single-row sharp toolbar */}
        <div className="flex h-11 shrink-0 flex-nowrap items-center justify-between gap-2 overflow-visible border-b border-white/[0.08] bg-[#131722] px-3">
          {/* Left: Logo + Library | Collections + Filters + Sort + Zoom + Dev tools */}
          <div className="flex min-w-0 flex-nowrap items-center gap-2">
            <button
              type="button"
              onClick={() =>
                navigateLibrary({ resetSource: true, resetCategory: true, favoritesOnly: false })
              }
              title="Arcus Library"
              aria-label="Arcus Library"
              className="flex shrink-0 items-center justify-center rounded-none p-1 transition-opacity hover:opacity-85"
            >
              <ArcusLogo className="h-5 w-5 shrink-0" />
            </button>

            {/* Segmented switcher: Library | Collections */}
            <div className="flex shrink-0 items-center rounded-none border border-white/10 bg-[#0B0D12]">
              <button
                type="button"
                onClick={() => navigateLibrary()}
                className={`h-7 whitespace-nowrap rounded-none px-2.5 text-xs font-semibold transition-colors ${
                  isLibraryActive
                    ? 'bg-[#06C8C8] text-[#081214]'
                    : 'text-slate-300 hover:bg-white/[0.06] hover:text-white'
                }`}
              >
                Library
              </button>
              <button
                type="button"
                onClick={() => navigateSeriesList()}
                className={`h-7 whitespace-nowrap rounded-none border-l border-white/10 px-2.5 text-xs font-semibold transition-colors ${
                  isCollectionsActive
                    ? 'bg-[#06C8C8] text-[#081214]'
                    : 'text-slate-300 hover:bg-white/[0.06] hover:text-white'
                }`}
              >
                Collections
              </button>
            </div>

            <div className="h-4 w-px shrink-0 bg-white/10" />

            {/* Filters dropdown + 1-click Clear button */}
            <div ref={filtersRef} className="relative flex shrink-0 items-center">
              <button
                type="button"
                disabled={isCollectionsActive}
                title={isCollectionsActive ? 'Filters apply to Library view' : undefined}
                onClick={() => {
                  setFiltersOpen((prev) => {
                    const next = !prev;
                    if (!next) setActiveSubmenu(null);
                    return next;
                  });
                  setSortOpen(false);
                  setAddOpen(false);
                  setSyncOpen(false);
                }}
                className={`flex h-7 shrink-0 items-center gap-1.5 whitespace-nowrap rounded-none border px-2.5 text-xs font-medium transition-colors ${
                  isCollectionsActive
                    ? 'cursor-not-allowed border-white/10 bg-[#161B26] text-slate-500 opacity-50'
                    : filtersOpen || activeFilterCount > 0
                    ? 'border-[#06C8C8]/60 bg-[#06C8C8]/12 text-[#2DD4BF]'
                    : 'border-white/10 bg-[#161B26] text-slate-200 hover:border-white/20 hover:text-white'
                }`}
              >
                <Filter className="h-3.5 w-3.5 shrink-0" />
                <span>{activeFilterCount > 0 ? `Filters (${activeFilterCount})` : 'Filters'}</span>
                <ChevronDown className="h-3 w-3 shrink-0 opacity-80" />
              </button>

              {activeFilterCount > 0 && !isCollectionsActive && (
                <button
                  type="button"
                  onClick={() => {
                    resetFilters();
                    setActiveSubmenu(null);
                  }}
                  title="Clear all filters"
                  aria-label="Clear all filters"
                  className="flex h-7 w-7 shrink-0 items-center justify-center rounded-none border border-l-0 border-[#06C8C8]/60 bg-[#161B26] text-slate-300 transition-colors hover:bg-rose-500/20 hover:text-rose-200"
                >
                  <X className="h-3.5 w-3.5" />
                </button>
              )}

              {filtersOpen && !isCollectionsActive && (
                <div className="absolute top-full left-0 z-40 mt-1 w-60 rounded-none border border-white/10 bg-[#161B26] py-1 shadow-2xl">
                  {filterRows.map((row) => {
                    const isSubOpen = activeSubmenu === row.key;
                    return (
                      <div
                        key={row.key}
                        className="relative"
                        onMouseEnter={() => setActiveSubmenu(row.key)}
                      >
                        <button
                          type="button"
                          onClick={(e) => {
                            if (e.detail === 0) {
                              setActiveSubmenu((curr) => (curr === row.key ? null : row.key));
                            } else {
                              setActiveSubmenu(row.key);
                            }
                          }}
                          className={`flex w-full items-center justify-between gap-2 rounded-none px-3 py-1.5 text-left text-xs transition-colors ${
                            isSubOpen
                              ? 'bg-white/[0.08] text-white'
                              : 'text-slate-200 hover:bg-white/[0.06] hover:text-white'
                          }`}
                        >
                          <span className="flex min-w-0 items-center gap-2">
                            <span className="font-medium">{row.label}</span>
                            {row.active && (
                              <span className="h-1.5 w-1.5 shrink-0 rounded-none bg-[#06C8C8]" />
                            )}
                          </span>
                          <span className="flex min-w-0 items-center gap-1 text-[11px] text-slate-400">
                            <span className="max-w-[92px] truncate">{row.summary}</span>
                            <ChevronRight className="h-3 w-3 shrink-0" />
                          </span>
                        </button>
                        {isSubOpen && renderFilterFlyout(row.key)}
                      </div>
                    );
                  })}
                </div>
              )}
            </div>

            {/* Sort dropdown */}
            <div ref={sortRef} className="relative shrink-0">
              <button
                type="button"
                disabled={isCollectionsActive}
                title={isCollectionsActive ? 'Sort applies to Library view' : undefined}
                onClick={() => {
                  setSortOpen((prev) => !prev);
                  setFiltersOpen(false);
                  setActiveSubmenu(null);
                  setAddOpen(false);
                  setSyncOpen(false);
                }}
                className={`flex h-7 shrink-0 items-center gap-1.5 whitespace-nowrap rounded-none border px-2.5 text-xs font-medium transition-colors ${
                  isCollectionsActive
                    ? 'cursor-not-allowed border-white/10 bg-[#161B26] text-slate-500 opacity-50'
                    : sortOpen
                    ? 'border-[#06C8C8]/60 bg-[#06C8C8]/12 text-[#2DD4BF]'
                    : 'border-white/10 bg-[#161B26] text-slate-200 hover:border-white/20 hover:text-white'
                }`}
              >
                <ArrowUpDown className="h-3.5 w-3.5 shrink-0 text-slate-400" />
                <span className="hidden xl:inline">{currentSortLabel}</span>
                <span className="xl:hidden">Sort</span>
                <ChevronDown className="h-3 w-3 shrink-0 opacity-80" />
              </button>

              {sortOpen && !isCollectionsActive && (
                <div className="absolute top-full left-0 z-40 mt-1 w-52 rounded-none border border-white/10 bg-[#161B26] py-1 shadow-2xl">
                  {SORT_OPTIONS.map((opt) => {
                    const active = filters.sort_by === opt.value;
                    return (
                      <button
                        key={opt.value}
                        type="button"
                        onClick={() => {
                          updateFilters({ sort_by: opt.value });
                          setSortOpen(false);
                        }}
                        className={`flex w-full items-center justify-between rounded-none px-3 py-1.5 text-left text-xs transition-colors ${
                          active
                            ? 'bg-[#06C8C8]/18 font-semibold text-[#2DD4BF]'
                            : 'text-slate-200 hover:bg-white/[0.06] hover:text-white'
                        }`}
                      >
                        <span>{opt.label}</span>
                        {active && <span className="h-1.5 w-1.5 rounded-none bg-[#06C8C8]" />}
                      </button>
                    );
                  })}
                </div>
              )}
            </div>

            {/* Cover Zoom Slider */}
            <div
              className="flex shrink-0 items-center gap-1.5 px-1"
              title="Cover zoom (Ctrl + Wheel)"
            >
              <input
                type="range"
                min={76}
                max={300}
                step={4}
                value={settings.poster_zoom}
                onChange={(e) => void updateSettings({ poster_zoom: Number(e.target.value) })}
                className="arcus-slider w-20"
                aria-label="Cover zoom"
              />
            </div>

            {/* Dev Mode Tools */}
            {devMode && (
              <div className="flex shrink-0 items-center gap-1.5">
                <div className="h-4 w-px shrink-0 bg-white/10" />
                <span className="rounded-none border border-amber-400/40 bg-amber-500/15 px-1.5 py-0.5 text-[10px] font-bold tracking-wider text-amber-300 uppercase">
                  DEV
                </span>
                <button
                  type="button"
                  onClick={() => setActiveModal({ type: 'missing_files' })}
                  title="Missing Files"
                  aria-label="Missing Files"
                  className="flex h-7 shrink-0 items-center gap-1 whitespace-nowrap rounded-none border border-amber-400/30 bg-[#161B26] px-2 text-xs font-medium text-amber-200 transition-colors hover:border-amber-400/60 hover:bg-amber-500/15"
                >
                  <AlertTriangle className="h-3 w-3 shrink-0" />
                  <span className="hidden xl:inline">Missing Files</span>
                </button>
                <button
                  type="button"
                  onClick={() => setActiveModal({ type: 'duplicate_finder' })}
                  title="Duplicates"
                  aria-label="Duplicates"
                  className="flex h-7 shrink-0 items-center gap-1 whitespace-nowrap rounded-none border border-amber-400/30 bg-[#161B26] px-2 text-xs font-medium text-amber-200 transition-colors hover:border-amber-400/60 hover:bg-amber-500/15"
                >
                  <CopyCheck className="h-3 w-3 shrink-0" />
                  <span className="hidden xl:inline">Duplicates</span>
                </button>
              </div>
            )}
          </div>

          {/* Right: Search + Add dropdown + Sync dropdown + Settings */}
          <div className="flex min-w-0 flex-1 items-center justify-end gap-1.5">
            {/* Search */}
            <div ref={searchRef} className="relative min-w-0 flex-1 max-w-60">
              <div className="flex h-7 w-full items-center gap-1.5 rounded-none border border-white/10 bg-[#0B0D12] px-2 transition-colors focus-within:border-[#06C8C8]/60">
                <Search className="h-3.5 w-3.5 shrink-0 text-slate-400" />
                <input
                  type="text"
                  data-search-input="true"
                  role="combobox"
                  aria-expanded={showSearchDropdown}
                  aria-controls="header-search-listbox"
                  aria-autocomplete="list"
                  aria-activedescendant={
                    showSearchDropdown && activeResultIndex >= 0 && flatSearchResults[activeResultIndex]
                      ? `header-search-opt-${flatSearchResults[activeResultIndex].kind}-${flatSearchResults[activeResultIndex].id}`
                      : undefined
                  }
                  value={filters.search_query}
                  onFocus={() => setSearchFocused(true)}
                  onChange={(e) => {
                    setSearchFocused(true);
                    updateFilters({ search_query: e.target.value });
                  }}
                  onKeyDown={(e) => {
                    if (!showSearchDropdown || flatSearchResults.length === 0) return;
                    if (e.key === 'ArrowDown') {
                      e.preventDefault();
                      setActiveResultIndex((prev) =>
                        prev < flatSearchResults.length - 1 ? prev + 1 : 0
                      );
                    } else if (e.key === 'ArrowUp') {
                      e.preventDefault();
                      setActiveResultIndex((prev) =>
                        prev > 0 ? prev - 1 : flatSearchResults.length - 1
                      );
                    } else if (e.key === 'Enter' && activeResultIndex >= 0) {
                      const chosen = flatSearchResults[activeResultIndex];
                      if (!chosen) return;
                      e.preventDefault();
                      if (chosen.kind === 'series') {
                        navigateSeriesHub(
                          chosen.id,
                          undefined,
                          undefined,
                          visibilityMode !== 'visible'
                        );
                      } else {
                        navigateGameDetail(chosen.id);
                      }
                      setSearchFocused(false);
                      setActiveResultIndex(-1);
                    }
                  }}
                  placeholder="Search..."
                  className="w-full min-w-0 bg-transparent text-xs text-slate-100 placeholder-slate-500 outline-none"
                />
                {filters.search_query && (
                  <button
                    type="button"
                    onClick={() => updateFilters({ search_query: '' })}
                    className="rounded-none p-0.5 text-slate-500 hover:text-slate-200"
                    aria-label="Clear search"
                  >
                    <X className="h-3 w-3" />
                  </button>
                )}
              </div>

              {showSearchDropdown && (
                <div
                  id="header-search-listbox"
                  role="listbox"
                  className="absolute top-full right-0 z-40 mt-1 w-72 overflow-hidden rounded-none border border-white/10 bg-[#161B26] shadow-2xl"
                >
                  {searchResults.matchedSeries.length > 0 && (
                    <div className="border-b border-white/[0.06] p-1">
                      <div className="px-2 py-1 text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                        Collections
                      </div>
                      {searchResults.matchedSeries.map((s, idx) => {
                        const isActive = activeResultIndex === idx;
                        return (
                          <button
                            key={s.id}
                            id={`header-search-opt-series-${s.id}`}
                            role="option"
                            aria-selected={isActive}
                            type="button"
                            onMouseEnter={() => setActiveResultIndex(idx)}
                            onClick={() => {
                              navigateSeriesHub(
                                s.id,
                                undefined,
                                undefined,
                                visibilityMode !== 'visible'
                              );
                              setSearchFocused(false);
                              setActiveResultIndex(-1);
                            }}
                            className={`flex w-full items-center gap-2 rounded-none px-2 py-1.5 text-left text-xs text-slate-200 transition-colors ${
                              isActive ? 'bg-white/[0.1] text-white' : 'hover:bg-white/[0.06]'
                            }`}
                          >
                            <Layers className="h-3.5 w-3.5 shrink-0 text-[#06C8C8]" />
                            <span className="truncate font-medium">{s.name}</span>
                            {s.parent_series_id && (
                              <span className="ml-auto rounded-none bg-white/[0.06] px-1.5 py-0.5 text-[10px] text-slate-400">
                                Sub-Collection
                              </span>
                            )}
                          </button>
                        );
                      })}
                    </div>
                  )}
                  {searchResults.matchedGames.length > 0 && (
                    <div className="p-1">
                      <div className="px-2 py-1 text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                        Games
                      </div>
                      {searchResults.matchedGames.map((g, gIdx) => {
                        const flatIdx = searchResults.matchedSeries.length + gIdx;
                        const isActive = activeResultIndex === flatIdx;
                        const defaultSrc = g.sources?.find((s) => s.is_default) ?? g.sources?.[0];
                        const year = extractYear(g.release_date);
                        const plat = defaultSrc?.platform_label?.trim() ?? '';
                        const subtitle = [year, plat].filter(Boolean).join(' • ') || '—';
                        const posterPath = g.poster_path;
                        const thumbFailed = posterPath ? failedSearchThumbs.has(posterPath) : true;
                        return (
                          <button
                            key={g.id}
                            id={`header-search-opt-game-${g.id}`}
                            role="option"
                            aria-selected={isActive}
                            type="button"
                            onMouseEnter={() => setActiveResultIndex(flatIdx)}
                            onClick={() => {
                              navigateGameDetail(g.id);
                              setSearchFocused(false);
                              setActiveResultIndex(-1);
                            }}
                            className={`flex w-full items-center gap-2 rounded-none px-2 py-1 text-left text-xs text-slate-200 transition-colors ${
                              isActive ? 'bg-white/[0.1] text-white' : 'hover:bg-white/[0.06]'
                            }`}
                          >
                            <div className="h-7 w-5 shrink-0 overflow-hidden rounded-none bg-[#0B0D12]">
                              {posterPath && !thumbFailed && (
                                <img
                                  src={toAssetUrl(posterPath)}
                                  alt=""
                                  onError={() =>
                                    setFailedSearchThumbs((prev) => {
                                      if (prev.has(posterPath)) return prev;
                                      const next = new Set(prev);
                                      next.add(posterPath);
                                      return next;
                                    })
                                  }
                                  className="h-full w-full object-cover"
                                />
                              )}
                            </div>
                            <div className="min-w-0 flex-1">
                              <p className="truncate font-medium">{g.title}</p>
                              <p className="truncate text-[10px] text-slate-400">{subtitle}</p>
                            </div>
                            <span
                              className={`h-1.5 w-1.5 shrink-0 rounded-none ${
                                isGameInstalled(g) ? 'bg-[#06C8C8]' : 'bg-slate-600'
                              }`}
                            />
                          </button>
                        );
                      })}
                    </div>
                  )}
                </div>
              )}
            </div>

            {/* + Add dropdown */}
            <div ref={addRef} className="relative shrink-0">
              <button
                type="button"
                onClick={() => {
                  setAddOpen((prev) => !prev);
                  setFiltersOpen(false);
                  setActiveSubmenu(null);
                  setSortOpen(false);
                  setSyncOpen(false);
                }}
                title="Add game"
                aria-label="Add game menu"
                className={`flex h-7 items-center gap-1 whitespace-nowrap rounded-none border px-2 text-xs font-medium transition-colors ${
                  addOpen
                    ? 'border-[#06C8C8]/60 bg-[#06C8C8]/12 text-[#2DD4BF]'
                    : 'border-white/10 bg-[#161B26] text-slate-200 hover:border-white/20 hover:text-white'
                }`}
              >
                <Plus className="h-3.5 w-3.5 shrink-0" />
                <ChevronDown className="h-3 w-3 shrink-0 opacity-80" />
              </button>

              {addOpen && (
                <div className="absolute top-full right-0 z-40 mt-1 w-56 rounded-none border border-white/10 bg-[#161B26] py-1 shadow-2xl">
                  <button
                    type="button"
                    onClick={() => {
                      setAddOpen(false);
                      setActiveModal({ type: 'add_manual_game' });
                    }}
                    className="flex w-full items-center gap-2.5 rounded-none px-3 py-2 text-left text-xs text-slate-200 transition-colors hover:bg-white/[0.06] hover:text-white"
                  >
                    <Plus className="h-3.5 w-3.5 shrink-0 text-[#06C8C8]" />
                    <span>Add Manual Game</span>
                  </button>
                  <button
                    type="button"
                    disabled={addBusy}
                    onClick={() => void handleImportShortcut()}
                    className="flex w-full items-center gap-2.5 rounded-none px-3 py-2 text-left text-xs text-slate-200 transition-colors hover:bg-white/[0.06] hover:text-white disabled:cursor-not-allowed disabled:opacity-50"
                  >
                    <Link2 className="h-3.5 w-3.5 shrink-0 text-slate-400" />
                    <span>Import Shortcut(s)</span>
                  </button>
                  <button
                    type="button"
                    disabled={addBusy}
                    onClick={() => void handleScanCustomFolder()}
                    className="flex w-full items-center gap-2.5 rounded-none px-3 py-2 text-left text-xs text-slate-200 transition-colors hover:bg-white/[0.06] hover:text-white disabled:cursor-not-allowed disabled:opacity-50"
                  >
                    <FolderSearch className="h-3.5 w-3.5 shrink-0 text-slate-400" />
                    <span>Scan Folder for PC Games</span>
                  </button>
                </div>
              )}
            </div>

            {/* Sync dropdown */}
            <div ref={syncRef} className="relative shrink-0">
              <button
                type="button"
                onClick={() => {
                  setSyncOpen((prev) => !prev);
                  setFiltersOpen(false);
                  setActiveSubmenu(null);
                  setSortOpen(false);
                  setAddOpen(false);
                }}
                className="flex h-7 items-center gap-1.5 whitespace-nowrap rounded-none bg-[#06C8C8] px-2.5 text-xs font-semibold text-[#081214] transition-colors hover:bg-[#1ADADA]"
              >
                <RefreshCw
                  className={`h-3.5 w-3.5 shrink-0 ${syncStatus.is_syncing ? 'animate-spin' : ''}`}
                />
                <span>{syncStatus.is_syncing ? 'Syncing...' : 'Sync'}</span>
                <ChevronDown className="h-3 w-3 shrink-0 opacity-80" />
              </button>

              {syncOpen && (
                <div className="absolute top-full right-0 z-40 mt-1 w-72 overflow-hidden rounded-none border border-white/10 bg-[#161B26] p-1 shadow-2xl">
                  <button
                    type="button"
                    disabled={syncStatus.is_syncing}
                    onClick={() => {
                      void triggerSync('all');
                      setSyncOpen(false);
                    }}
                    className="flex w-full items-center justify-between rounded-none bg-[#06C8C8]/12 px-3 py-2 text-left text-xs font-semibold text-[#2DD4BF] transition-colors hover:bg-[#06C8C8]/20 disabled:cursor-not-allowed disabled:opacity-50"
                  >
                    <span className="flex items-center gap-2">
                      <RefreshCw
                        className={`h-3.5 w-3.5 ${syncStatus.is_syncing ? 'animate-spin' : ''}`}
                      />
                      All Sources
                    </span>
                  </button>

                  {syncStatus.is_syncing && (
                    <button
                      type="button"
                      onClick={() => {
                        void cancelSync();
                        setSyncOpen(false);
                      }}
                      className="mt-1 flex w-full items-center justify-center gap-1.5 rounded-none border border-rose-500/30 bg-rose-500/12 px-3 py-1.5 text-xs font-semibold text-rose-300 transition-colors hover:bg-rose-500/20 hover:text-rose-200"
                    >
                      <X className="h-3.5 w-3.5" />
                      Cancel Sync
                    </button>
                  )}

                  <div className="my-1 h-px bg-white/[0.06]" />

                  <div className="space-y-0.5">
                    {STORE_LAUNCHERS.map((store) => {
                      const cfg = settings.stores[store];
                      const st = syncStatus.stores[store];
                      return (
                        <button
                          key={store}
                          type="button"
                          disabled={syncStatus.is_syncing}
                          onClick={() => {
                            void triggerSync(store);
                            setSyncOpen(false);
                          }}
                          className="flex w-full items-center justify-between rounded-none px-2.5 py-1.5 text-left transition-colors hover:bg-white/[0.06] disabled:cursor-not-allowed disabled:opacity-50"
                        >
                          <div className="flex min-w-0 items-center gap-2.5">
                            <StoreIcon store={store} className="h-3.5 w-3.5 shrink-0 text-slate-400" />
                            <div className="min-w-0">
                              <p className="truncate text-xs font-medium text-slate-200">
                                {LAUNCHER_LABELS[store]}
                              </p>
                              <p className="truncate text-[10px] text-slate-500">
                                {cfg?.connected
                                  ? `${cfg.last_game_count ?? 0} games • ${formatRelativeDate(cfg.last_synced_at)}`
                                  : cfg?.enabled
                                  ? 'Enabled • local scan'
                                  : 'Not connected'}
                              </p>
                            </div>
                          </div>
                          <RefreshCw
                            className={`h-3 w-3 shrink-0 text-slate-500 ${
                              st?.is_running ? 'animate-spin text-[#06C8C8]' : ''
                            }`}
                          />
                        </button>
                      );
                    })}
                    <button
                      type="button"
                      disabled={syncStatus.is_syncing}
                      onClick={() => {
                        void triggerSync('emulator');
                        setSyncOpen(false);
                      }}
                      className="flex w-full items-center justify-between rounded-none px-2.5 py-1.5 text-left transition-colors hover:bg-white/[0.06] disabled:cursor-not-allowed disabled:opacity-50"
                    >
                      <div className="flex min-w-0 items-center gap-2.5">
                        <StoreIcon store="emulator" className="h-3.5 w-3.5 shrink-0 text-[#06C8C8]" />
                        <div className="min-w-0">
                          <p className="truncate text-xs font-medium text-slate-200">
                            Emulator ROMs
                          </p>
                          <p className="truncate text-[10px] text-slate-500">
                            {emulatorRomCount} ROM{emulatorRomCount === 1 ? '' : 's'} •{' '}
                            {formatRelativeDate(syncStatus.stores.emulator?.last_synced_at)}
                          </p>
                        </div>
                      </div>
                      <RefreshCw
                        className={`h-3 w-3 shrink-0 text-slate-500 ${
                          syncStatus.stores.emulator?.is_running ? 'animate-spin text-[#06C8C8]' : ''
                        }`}
                      />
                    </button>
                  </div>
                </div>
              )}
            </div>

            {/* Settings button */}
            <button
              type="button"
              onClick={() => openSettingsModal()}
              aria-label="Settings"
              title="Settings (Ctrl+,)"
              className={`relative flex h-7 w-7 shrink-0 items-center justify-center rounded-none border transition-colors ${
                settingsModalOpen
                  ? 'border-[#06C8C8]/60 bg-[#06C8C8]/15 text-[#06C8C8]'
                  : 'border-white/10 bg-[#161B26] text-slate-300 hover:border-[#06C8C8]/45 hover:text-white'
              }`}
            >
              <Settings className="h-3.5 w-3.5" />
              {appUpdate?.update_available && (
                <span className="absolute -top-0.5 -right-0.5 h-2 w-2 rounded-none bg-[#06C8C8]" />
              )}
            </button>
          </div>
        </div>
      </header>

      {syncStatus.is_syncing && (
        <div className="relative z-20 flex h-8 shrink-0 items-center gap-3 border-b border-[#06C8C8]/25 bg-[#101622] px-3 text-xs">
          <RefreshCw className="h-3.5 w-3.5 shrink-0 animate-spin text-[#06C8C8]" />
          <span className="shrink-0 font-semibold text-[#2DD4BF]">{activeSyncTitle}</span>
          <span className="shrink-0 text-slate-400">• {activePhaseLabel}</span>
          {activeStoreStatus?.detail_message && (
            <span className="min-w-0 truncate text-slate-300">
              {activeStoreStatus.detail_message}
            </span>
          )}
          <div className="flex-1" />
          {syncTotal > 0 && (
            <span className="shrink-0 font-mono text-[11px] text-slate-400">
              {syncCurrent} / {syncTotal}
            </span>
          )}
          <div className="h-1.5 w-32 shrink-0 overflow-hidden rounded-none bg-white/10">
            {syncPercent !== null ? (
              <div
                className="h-full rounded-none bg-[#06C8C8] transition-all duration-200"
                style={{ width: `${syncPercent}%` }}
              />
            ) : (
              <div className="h-full w-1/2 animate-pulse rounded-none bg-[#06C8C8]/80" />
            )}
          </div>
          <button
            type="button"
            onClick={() => void cancelSync()}
            className="shrink-0 rounded-none border border-white/12 bg-white/5 px-2 py-0.5 text-[11px] font-medium text-slate-200 transition-colors hover:border-rose-500/40 hover:bg-rose-500/15 hover:text-rose-200"
          >
            Cancel
          </button>
        </div>
      )}
    </>
  );
}
