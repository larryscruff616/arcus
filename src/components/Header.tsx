import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import type { ReactNode } from 'react';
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

type MenuKey = 'filters' | 'sort' | 'add' | 'sync';

interface OptionItem<T extends string> {
  value: T;
  label: string;
  icon?: ReactNode;
}

const SORT_OPTIONS: OptionItem<LibrarySortField>[] = [
  { value: 'title', label: 'Title (A–Z)' },
  { value: 'release_date_desc', label: 'Release Date (Newest)' },
  { value: 'release_date_asc', label: 'Release Date (Oldest)' },
  { value: 'recently_added', label: 'Recently Added' },
  { value: 'recently_played', label: 'Recently Played' },
];

const VISIBILITY_OPTIONS: OptionItem<VisibilityFilterMode>[] = [
  { value: 'visible', label: 'Visible' },
  { value: 'hidden', label: 'Hidden' },
  { value: 'both', label: 'Both' },
];

const RELEASE_TYPE_OPTIONS: OptionItem<EditionTag>[] = [
  { value: 'remaster', label: 'Remaster' },
  { value: 'remake', label: 'Remake' },
];

const CONTROLLER_OPTIONS: OptionItem<ControllerFilterMode>[] = [
  { value: 'both', label: 'Both' },
  { value: 'controller', label: 'Controller Support' },
  { value: 'km_only', label: 'Keyboard & Mouse' },
];

const COMPLETION_OPTIONS: OptionItem<CompletionStatus>[] = [
  { value: 'unplayed', label: 'Unplayed' },
  { value: 'playing', label: 'Playing' },
  { value: 'completed', label: 'Completed' },
];

const METADATA_OPTIONS: OptionItem<MetadataDevFilter>[] = [
  { value: 'all', label: 'All' },
  { value: 'missing_cover', label: 'Missing Cover' },
  { value: 'missing_metadata', label: 'Missing Metadata' },
];

const ALL_SOURCE_TYPES: LauncherType[] = [...STORE_LAUNCHERS, 'emulator', 'custom'];

const SYNC_PHASE_LABELS: Record<string, string> = {
  scanning_installed: 'Scanning installed',
  syncing_owned: 'Syncing owned games',
  fetching_metadata: 'Fetching metadata',
  complete: 'Complete',
  cancelling: 'Cancelling…',
  cancelled: 'Cancelled',
  error: 'Error',
};

const MENU_ITEM_CLS = (selected: boolean) =>
  `flex w-full items-center justify-between gap-2 rounded-none px-3 py-1.5 text-left text-xs transition-colors ${
    selected
      ? 'bg-[#06C8C8]/18 font-semibold text-[#2DD4BF]'
      : 'text-slate-200 hover:bg-white/[0.06] hover:text-white'
  }`;

const TOOLBAR_TRIGGER_CLS = (disabled: boolean, active: boolean) =>
  `flex h-7 shrink-0 items-center gap-1.5 whitespace-nowrap rounded-none border px-2.5 text-xs font-medium transition-colors ${
    disabled
      ? 'cursor-not-allowed border-white/10 bg-[#161B26] text-slate-500 opacity-50'
      : active
      ? 'border-[#06C8C8]/60 bg-[#06C8C8]/12 text-[#2DD4BF]'
      : 'border-white/10 bg-[#161B26] text-slate-200 hover:border-white/20 hover:text-white'
  }`;

const WIN_CTRL_BTN_CLS =
  'flex h-full w-10 items-center justify-center rounded-none text-slate-400 transition-colors hover:bg-white/[0.08] hover:text-white';

const DEV_TOOL_BTN_CLS =
  'flex h-7 shrink-0 items-center gap-1 whitespace-nowrap rounded-none border border-amber-400/30 bg-[#161B26] px-2 text-xs font-medium text-amber-200 transition-colors hover:border-amber-400/60 hover:bg-amber-500/15';

function toggleMultiValue<T>(list: T[], value: T, ctrlKey: boolean): T[] {
  if (ctrlKey) {
    return list.includes(value) ? list.filter((item) => item !== value) : [...list, value];
  }
  return list.length === 1 && list[0] === value ? [] : [value];
}

function summarizeMulti(values: string[], labelFor: (v: string) => string = (v) => v): string {
  if (values.length === 0) return 'All';
  const first = labelFor(values[0]);
  return values.length === 1 ? first : `${first} +${values.length - 1}`;
}

function FilterFlyoutPanel({ children }: { children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  const [layout, setLayout] = useState({ flipLeft: false, topOffset: 0, maxHeight: 320 });

  useLayoutEffect(() => {
    const el = ref.current;
    const parent = el?.parentElement;
    if (!el || !parent) return;
    const margin = 8;
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const parentRect = parent.getBoundingClientRect();
    const elWidth = el.offsetWidth || 224;
    const flipLeft = parentRect.right + 1 + elWidth > vw - margin && parentRect.left - 1 - elWidth >= margin;
    const maxHeight = Math.max(120, Math.min(320, vh - margin * 2));
    const overflowBottom = parentRect.top + Math.min(el.scrollHeight, maxHeight) - (vh - margin);
    const topOffset = overflowBottom > 0 ? Math.max(-parentRect.top + margin, -overflowBottom) : 0;
    setLayout({ flipLeft, topOffset, maxHeight });
  }, []);

  return (
    <div
      ref={ref}
      style={{ top: `${layout.topOffset}px`, maxHeight: `${layout.maxHeight}px` }}
      className={`absolute ${
        layout.flipLeft ? 'right-full mr-px' : 'left-full ml-px'
      } z-50 w-56 overflow-y-auto rounded-none border border-white/10 bg-[#161B26] py-1 shadow-2xl`}
    >
      {children}
    </div>
  );
}

function FilterOptionList<T extends string>({
  options,
  selectedValues,
  onSelect,
  allOption,
  multiSelect = false,
  emptyMessage,
}: {
  options: OptionItem<T>[];
  selectedValues: T[];
  onSelect: (value: T, ctrlKey: boolean) => void;
  allOption?: { label: string; onClear: () => void };
  multiSelect?: boolean;
  emptyMessage?: string;
}) {
  return (
    <FilterFlyoutPanel>
      {allOption && (
        <>
          <button
            type="button"
            onClick={allOption.onClear}
            className={MENU_ITEM_CLS(selectedValues.length === 0)}
          >
            <span>{allOption.label}</span>
            {selectedValues.length === 0 && (
              <span className="h-1.5 w-1.5 shrink-0 rounded-none bg-[#06C8C8]" />
            )}
          </button>
          {options.length > 0 && <div className="my-1 h-px bg-white/[0.06]" />}
        </>
      )}
      {options.map((opt) => {
        const selected = selectedValues.includes(opt.value);
        return (
          <button
            key={opt.value}
            type="button"
            title={multiSelect ? 'Click to select, Ctrl+Click for multi-select' : undefined}
            onClick={(e) => onSelect(opt.value, e.ctrlKey || e.metaKey)}
            className={MENU_ITEM_CLS(selected)}
          >
            {opt.icon ? (
              <span className="flex items-center gap-2 truncate">
                {opt.icon}
                <span className="truncate">{opt.label}</span>
              </span>
            ) : (
              <span className="truncate">{opt.label}</span>
            )}
            {selected && <span className="h-1.5 w-1.5 shrink-0 rounded-none bg-[#06C8C8]" />}
          </button>
        );
      })}
      {options.length === 0 && emptyMessage && (
        <div className="px-3 py-1.5 text-[11px] text-slate-500">{emptyMessage}</div>
      )}
    </FilterFlyoutPanel>
  );
}

function SyncSourceRow({
  store,
  label,
  subtitle,
  isRunning,
  disabled,
  iconClassName,
  onClick,
}: {
  store: LauncherType;
  label: string;
  subtitle: string;
  isRunning: boolean;
  disabled: boolean;
  iconClassName?: string;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      disabled={disabled}
      onClick={onClick}
      className="flex w-full items-center justify-between rounded-none px-2.5 py-1.5 text-left transition-colors hover:bg-white/[0.06] disabled:cursor-not-allowed disabled:opacity-50"
    >
      <div className="flex min-w-0 items-center gap-2.5">
        <StoreIcon store={store} className={iconClassName ?? 'h-3.5 w-3.5 shrink-0 text-slate-400'} />
        <div className="min-w-0">
          <p className="truncate text-xs font-medium text-slate-200">{label}</p>
          <p className="truncate text-[10px] text-slate-500">{subtitle}</p>
        </div>
      </div>
      <RefreshCw
        className={`h-3 w-3 shrink-0 text-slate-500 ${isRunning ? 'animate-spin text-[#06C8C8]' : ''}`}
      />
    </button>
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

  const [openMenu, setOpenMenu] = useState<MenuKey | null>(null);
  const [activeSubmenu, setActiveSubmenu] = useState<FilterSubmenuKey | null>(null);
  const [addBusy, setAddBusy] = useState(false);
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
    setOpenMenu(null);
    setActiveSubmenu(null);
    setSearchFocused(false);
    setActiveResultIndex(-1);
  }, []);

  const toggleMenu = (key: MenuKey) => {
    setOpenMenu((prev) => {
      const next = prev === key ? null : key;
      if (next !== 'filters') setActiveSubmenu(null);
      return next;
    });
  };

  useEffect(() => {
    const onClickOutside = (e: MouseEvent) => {
      const target = e.target as Node;
      const menuRefs: Record<MenuKey, React.RefObject<HTMLDivElement | null>> = {
        filters: filtersRef,
        sort: sortRef,
        add: addRef,
        sync: syncRef,
      };
      setOpenMenu((curr) => {
        if (!curr) return null;
        const ref = menuRefs[curr].current;
        if (ref && !ref.contains(target)) {
          if (curr === 'filters') setActiveSubmenu(null);
          return null;
        }
        return curr;
      });
      if (searchRef.current && !searchRef.current.contains(target)) {
        setSearchFocused(false);
      }
    };
    window.addEventListener('mousedown', onClickOutside);
    return () => window.removeEventListener('mousedown', onClickOutside);
  }, []);

  // Participate in App.tsx Esc back-stack
  const anyMenuOpenRef = useRef(false);
  anyMenuOpenRef.current = openMenu !== null || searchFocused;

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
    const syncMax = () => {
      void win
        .isMaximized()
        .then((max) => {
          if (!cancelled) setIsMaximized(max);
        })
        .catch(() => {});
    };
    syncMax();
    void win
      .onResized(syncMax)
      .then((fn) => {
        if (cancelled) fn();
        else unlisten = fn;
      })
      .catch(() => {});
    return () => {
      cancelled = true;
      if (unlisten) unlisten();
    };
  }, []);

  const handleToggleMaximize = () => {
    if (isTauriRuntime()) void getCurrentWindow().toggleMaximize();
  };

  const runAddAction = async (
    label: string,
    action: () => Promise<Awaited<ReturnType<typeof arcusApi.parseShortcuts>> | null>,
    emptyMessage: string,
    emptyLevel: 'warning' | 'info'
  ) => {
    if (addBusyRef.current) return;
    setOpenMenu(null);
    addBusyRef.current = true;
    setAddBusy(true);
    try {
      const items = await action();
      if (items === null) return;
      if (activeModalRef.current.type !== 'none' || settingsModalOpenRef.current) return;
      if (items.length > 0) {
        setActiveModal({ type: 'shortcut_import', items });
      } else {
        pushToast(emptyMessage, emptyLevel);
      }
    } catch (err) {
      pushToast(`Failed to ${label}: ${String(err)}`, 'error');
    } finally {
      addBusyRef.current = false;
      setAddBusy(false);
    }
  };

  const handleImportShortcut = () =>
    runAddAction(
      'import shortcut',
      async () => {
        const picked = await arcusApi.pickFiles('Select Shortcut(s) or Executable(s)', ['lnk', 'url', 'exe']);
        if (picked.length === 0) return null;
        if (activeModalRef.current.type !== 'none' || settingsModalOpenRef.current) return null;
        return arcusApi.parseShortcuts(picked);
      },
      'No importable shortcuts or executables found.',
      'warning'
    );

  const handleScanCustomFolder = () =>
    runAddAction(
      'scan folder',
      async () => {
        const folder = await arcusApi.pickFolder('Select Folder to Scan for PC Games');
        if (!folder) return null;
        if (activeModalRef.current.type !== 'none' || settingsModalOpenRef.current) return null;
        return arcusApi.scanCustomGamesFolder(folder);
      },
      'No game executables found in that folder.',
      'info'
    );

  // Derived filter options
  const availablePlatforms = useMemo(() => {
    const set = new Set<string>();
    for (const g of games) {
      for (const s of g.sources ?? []) {
        const lbl = s.platform_label?.trim();
        if (lbl) set.add(lbl);
      }
    }
    return Array.from(set).sort((a, b) => a.localeCompare(b));
  }, [games]);

  const availableGenerations = useMemo(() => {
    const source = settings.generations?.length ? settings.generations : DEFAULT_GENERATIONS;
    return [...source].sort((a, b) => a.start_date.localeCompare(b.start_date));
  }, [settings.generations]);

  const availableSources = useMemo(() => {
    const present = new Set<LauncherType>();
    for (const g of games) {
      for (const s of g.sources ?? []) present.add(s.launcher_type);
    }
    return ALL_SOURCE_TYPES.filter(
      (src) =>
        present.has(src) ||
        STORE_LAUNCHERS.includes(src as (typeof STORE_LAUNCHERS)[number]) ||
        src === 'emulator'
    );
  }, [games]);

  const visibilityMode: VisibilityFilterMode =
    filters.visibility_mode ?? (filters.show_hidden ? 'both' : 'visible');
  const metadataFilter: MetadataDevFilter = filters.metadata_filter ?? 'all';

  const filterConfigs: {
    key: FilterSubmenuKey;
    label: string;
    summary: string;
    active: boolean;
    options: OptionItem<string>[];
    selectedValues: string[];
    multiSelect?: boolean;
    allOption?: { label: string; onClear: () => void };
    emptyMessage?: string;
    onSelect: (value: string, ctrlKey: boolean) => void;
  }[] = [
    {
      key: 'visibility',
      label: 'Visibility',
      summary: VISIBILITY_OPTIONS.find((o) => o.value === visibilityMode)?.label ?? 'Visible',
      active: visibilityMode !== 'visible',
      options: VISIBILITY_OPTIONS,
      selectedValues: [visibilityMode],
      onSelect: (value) => updateFilters({ visibility_mode: value as VisibilityFilterMode }),
    },
    {
      key: 'platform',
      label: 'Platform',
      summary: summarizeMulti(filters.platforms),
      active: filters.platforms.length > 0,
      options: availablePlatforms.map((plat) => ({ value: plat, label: plat })),
      selectedValues: filters.platforms,
      multiSelect: true,
      allOption: { label: 'All Platforms', onClear: () => updateFilters({ platforms: [] }) },
      emptyMessage: 'No platforms found',
      onSelect: (plat, ctrl) => updateFilters({ platforms: toggleMultiValue(filters.platforms, plat, ctrl) }),
    },
    {
      key: 'generation',
      label: 'Generation',
      summary: summarizeMulti(filters.generation_ids, (id) => availableGenerations.find((g) => g.id === id)?.name ?? id),
      active: filters.generation_ids.length > 0,
      options: availableGenerations.map((gen) => ({ value: gen.id, label: gen.name })),
      selectedValues: filters.generation_ids,
      multiSelect: true,
      allOption: { label: 'All Generations', onClear: () => updateFilters({ generation_ids: [] }) },
      onSelect: (id, ctrl) => updateFilters({ generation_ids: toggleMultiValue(filters.generation_ids, id, ctrl) }),
    },
    {
      key: 'release_type',
      label: 'Release Type',
      summary: filters.edition_tags.length === 0 ? 'All' : filters.edition_tags.map((t) => RELEASE_TYPE_OPTIONS.find((o) => o.value === t)?.label ?? t).join(', '),
      active: filters.edition_tags.length > 0,
      options: RELEASE_TYPE_OPTIONS,
      selectedValues: filters.edition_tags,
      multiSelect: true,
      allOption: { label: 'All', onClear: () => updateFilters({ edition_tags: [] }) },
      onSelect: (tag, ctrl) => updateFilters({ edition_tags: toggleMultiValue(filters.edition_tags, tag as EditionTag, ctrl) }),
    },
    {
      key: 'controller',
      label: 'Controller',
      summary: CONTROLLER_OPTIONS.find((o) => o.value === filters.controller_mode)?.label ?? 'Both',
      active: filters.controller_mode !== 'both',
      options: CONTROLLER_OPTIONS,
      selectedValues: [filters.controller_mode],
      onSelect: (value) => updateFilters({ controller_mode: value as ControllerFilterMode }),
    },
    {
      key: 'completion',
      label: 'Completion',
      summary: summarizeMulti(filters.completion_statuses, (v) => COMPLETION_OPTIONS.find((o) => o.value === v)?.label ?? v),
      active: filters.completion_statuses.length > 0,
      options: COMPLETION_OPTIONS,
      selectedValues: filters.completion_statuses,
      multiSelect: true,
      allOption: { label: 'All', onClear: () => updateFilters({ completion_statuses: [] }) },
      onSelect: (status, ctrl) => updateFilters({ completion_statuses: toggleMultiValue(filters.completion_statuses, status as CompletionStatus, ctrl) }),
    },
    {
      key: 'source',
      label: 'Source',
      summary: summarizeMulti(filters.sources, (s) => LAUNCHER_LABELS[s as LauncherType] ?? s),
      active: filters.sources.length > 0,
      options: availableSources.map((src) => ({
        value: src,
        label: LAUNCHER_LABELS[src] ?? src,
        icon: <StoreIcon store={src} className="h-3.5 w-3.5 shrink-0 text-slate-400" />,
      })),
      selectedValues: filters.sources,
      multiSelect: true,
      allOption: { label: 'All Sources', onClear: () => updateFilters({ sources: [] }) },
      onSelect: (src, ctrl) => updateFilters({ sources: toggleMultiValue(filters.sources, src as LauncherType, ctrl) }),
    },
    ...(devMode
      ? [
          {
            key: 'metadata' as const,
            label: 'Metadata',
            summary: METADATA_OPTIONS.find((o) => o.value === metadataFilter)?.label ?? 'All',
            active: metadataFilter !== 'all',
            options: METADATA_OPTIONS,
            selectedValues: [metadataFilter],
            onSelect: (value: string) => updateFilters({ metadata_filter: value as MetadataDevFilter }),
          },
        ]
      : []),
  ];

  const activeFilterCount = filterConfigs.reduce((n, row) => n + (row.active ? 1 : 0), 0);
  const currentSortLabel = SORT_OPTIONS.find((o) => o.value === filters.sort_by)?.label ?? 'Title (A–Z)';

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
        return visibilityMode === 'visible'
          ? !(members.length > 0 && members.every((g) => g.is_hidden))
          : members.some((g) => g.is_hidden);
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
    flatSearchResults.length > 0;

  const emulatorRomCount = useMemo(
    () => games.filter((g) => (g.sources ?? []).some((s) => s.launcher_type === 'emulator')).length,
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
    return `Syncing ${(LAUNCHER_LABELS as Record<string, string>)[store] ?? store}`;
  })();

  const activePhaseLabel = SYNC_PHASE_LABELS[activeStoreStatus?.phase ?? ''] ?? 'Working';
  const syncCurrent = activeStoreStatus?.progress_current ?? 0;
  const syncTotal = activeStoreStatus?.progress_total ?? 0;
  const syncPercent = syncTotal > 0 ? Math.min(100, Math.round((syncCurrent / syncTotal) * 100)) : null;

  const isCollectionsActive = activeView === 'series' || activeView === 'series_hub';
  const isLibraryActive = !isCollectionsActive;

  const selectSearchResult = (kind: 'series' | 'game', id: string) => {
    if (kind === 'series') {
      navigateSeriesHub(id, undefined, undefined, visibilityMode !== 'visible');
    } else {
      navigateGameDetail(id);
    }
    setSearchFocused(false);
    setActiveResultIndex(-1);
  };


  return (
    <>
      <header className="relative z-30 flex shrink-0 flex-col select-none">
        {/* Strip 1: Titlebar drag strip + native sharp window controls */}
        <div
          data-tauri-drag-region
          onDoubleClick={(e) => {
            if ((e.target as HTMLElement).closest('button, input, select, a, [data-no-drag]')) return;
            handleToggleMaximize();
          }}
          className="flex h-7 shrink-0 items-center justify-between border-b border-white/[0.05] bg-[#0B0D12] pl-3 pr-0"
        >
          <span data-tauri-drag-region className="text-[11px] font-medium tracking-wide text-slate-400">
            Arcus
          </span>

          <div className="flex h-full items-center">
            <button
              type="button"
              onClick={() => isTauriRuntime() && void getCurrentWindow().minimize()}
              title="Minimize"
              aria-label="Minimize window"
              className={WIN_CTRL_BTN_CLS}
            >
              <Minus className="h-3 w-3" />
            </button>
            <button
              type="button"
              onClick={handleToggleMaximize}
              title={isMaximized ? 'Restore' : 'Maximize'}
              aria-label={isMaximized ? 'Restore window' : 'Maximize window'}
              className={WIN_CTRL_BTN_CLS}
            >
              {isMaximized ? <Copy className="h-2.5 w-2.5 rotate-90" /> : <Square className="h-2.5 w-2.5" />}
            </button>
            <button
              type="button"
              onClick={() => isTauriRuntime() && void getCurrentWindow().close()}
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
              onClick={() => navigateLibrary({ resetSource: true, resetCategory: true, favoritesOnly: false })}
              title="Arcus Library"
              aria-label="Arcus Library"
              className="flex shrink-0 items-center justify-center rounded-none p-1 transition-opacity hover:opacity-85"
            >
              <ArcusLogo className="h-5 w-5 shrink-0" />
            </button>

            <div className="flex shrink-0 items-center rounded-none border border-white/10 bg-[#0B0D12]">
              {([
                { label: 'Library', active: isLibraryActive, onClick: () => navigateLibrary(), border: '' },
                {
                  label: 'Collections',
                  active: isCollectionsActive,
                  onClick: () => navigateSeriesList(),
                  border: 'border-l border-white/10',
                },
              ] as const).map((tab) => (
                <button
                  key={tab.label}
                  type="button"
                  onClick={tab.onClick}
                  className={`h-7 whitespace-nowrap rounded-none ${tab.border} px-2.5 text-xs font-semibold transition-colors ${
                    tab.active ? 'bg-[#06C8C8] text-[#081214]' : 'text-slate-300 hover:bg-white/[0.06] hover:text-white'
                  }`}
                >
                  {tab.label}
                </button>
              ))}
            </div>

            <div className="h-4 w-px shrink-0 bg-white/10" />

            {/* Filters dropdown + 1-click Clear button */}
            <div ref={filtersRef} className="relative flex shrink-0 items-center">
              <button
                type="button"
                disabled={isCollectionsActive}
                title={isCollectionsActive ? 'Filters apply to Library view' : undefined}
                onClick={() => toggleMenu('filters')}
                className={TOOLBAR_TRIGGER_CLS(isCollectionsActive, openMenu === 'filters' || activeFilterCount > 0)}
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

              {openMenu === 'filters' && !isCollectionsActive && (
                <div className="absolute top-full left-0 z-40 mt-1 w-60 rounded-none border border-white/10 bg-[#161B26] py-1 shadow-2xl">
                  {filterConfigs.map((row) => {
                    const isSubOpen = activeSubmenu === row.key;
                    return (
                      <div
                        key={row.key}
                        className="relative"
                        onMouseEnter={() => setActiveSubmenu(row.key)}
                      >
                        <button
                          type="button"
                          onClick={(e) =>
                            setActiveSubmenu((curr) => (e.detail === 0 && curr === row.key ? null : row.key))
                          }
                          className={`flex w-full items-center justify-between gap-2 rounded-none px-3 py-1.5 text-left text-xs transition-colors ${
                            isSubOpen ? 'bg-white/[0.08] text-white' : 'text-slate-200 hover:bg-white/[0.06] hover:text-white'
                          }`}
                        >
                          <span className="flex min-w-0 items-center gap-2">
                            <span className="font-medium">{row.label}</span>
                            {row.active && <span className="h-1.5 w-1.5 shrink-0 rounded-none bg-[#06C8C8]" />}
                          </span>
                          <span className="flex min-w-0 items-center gap-1 text-[11px] text-slate-400">
                            <span className="max-w-[92px] truncate">{row.summary}</span>
                            <ChevronRight className="h-3 w-3 shrink-0" />
                          </span>
                        </button>
                        {isSubOpen && (
                          <FilterOptionList
                            options={row.options}
                            selectedValues={row.selectedValues}
                            multiSelect={row.multiSelect}
                            allOption={row.allOption}
                            emptyMessage={row.emptyMessage}
                            onSelect={row.onSelect}
                          />
                        )}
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
                onClick={() => toggleMenu('sort')}
                className={TOOLBAR_TRIGGER_CLS(isCollectionsActive, openMenu === 'sort')}
              >
                <ArrowUpDown className="h-3.5 w-3.5 shrink-0 text-slate-400" />
                <span className="hidden xl:inline">{currentSortLabel}</span>
                <span className="xl:hidden">Sort</span>
                <ChevronDown className="h-3 w-3 shrink-0 opacity-80" />
              </button>

              {openMenu === 'sort' && !isCollectionsActive && (
                <div className="absolute top-full left-0 z-40 mt-1 w-52 rounded-none border border-white/10 bg-[#161B26] py-1 shadow-2xl">
                  {SORT_OPTIONS.map((opt) => {
                    const active = filters.sort_by === opt.value;
                    return (
                      <button
                        key={opt.value}
                        type="button"
                        onClick={() => {
                          updateFilters({ sort_by: opt.value });
                          setOpenMenu(null);
                        }}
                        className={MENU_ITEM_CLS(active)}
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
            <div className="flex shrink-0 items-center gap-1.5 px-1" title="Cover zoom (Ctrl + Wheel)">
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
                  className={DEV_TOOL_BTN_CLS}
                >
                  <AlertTriangle className="h-3 w-3 shrink-0" />
                  <span className="hidden xl:inline">Missing Files</span>
                </button>
                <button
                  type="button"
                  onClick={() => setActiveModal({ type: 'duplicate_finder' })}
                  title="Duplicates"
                  aria-label="Duplicates"
                  className={DEV_TOOL_BTN_CLS}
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
                    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
                      e.preventDefault();
                      const delta = e.key === 'ArrowDown' ? 1 : -1;
                      setActiveResultIndex((prev) =>
                        prev === -1
                          ? delta === 1
                            ? 0
                            : flatSearchResults.length - 1
                          : (prev + delta + flatSearchResults.length) % flatSearchResults.length
                      );
                    } else if (e.key === 'Enter' && activeResultIndex >= 0) {
                      const chosen = flatSearchResults[activeResultIndex];
                      if (!chosen) return;
                      e.preventDefault();
                      selectSearchResult(chosen.kind, chosen.id);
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
                            onClick={() => selectSearchResult('series', s.id)}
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
                        const subtitle =
                          [extractYear(g.release_date), defaultSrc?.platform_label?.trim()]
                            .filter(Boolean)
                            .join(' • ') || '—';
                        const posterPath = g.poster_path;
                        const showThumb = Boolean(posterPath && !failedSearchThumbs.has(posterPath));
                        return (
                          <button
                            key={g.id}
                            id={`header-search-opt-game-${g.id}`}
                            role="option"
                            aria-selected={isActive}
                            type="button"
                            onMouseEnter={() => setActiveResultIndex(flatIdx)}
                            onClick={() => selectSearchResult('game', g.id)}
                            className={`flex w-full items-center gap-2 rounded-none px-2 py-1 text-left text-xs text-slate-200 transition-colors ${
                              isActive ? 'bg-white/[0.1] text-white' : 'hover:bg-white/[0.06]'
                            }`}
                          >
                            <div className="h-7 w-5 shrink-0 overflow-hidden rounded-none bg-[#0B0D12]">
                              {showThumb && posterPath && (
                                <img
                                  src={toAssetUrl(posterPath)}
                                  alt=""
                                  onError={() =>
                                    setFailedSearchThumbs((prev) =>
                                      prev.has(posterPath) ? prev : new Set(prev).add(posterPath)
                                    )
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
                onClick={() => toggleMenu('add')}
                title="Add game"
                aria-label="Add game menu"
                className={`${TOOLBAR_TRIGGER_CLS(false, openMenu === 'add')} px-2`}
              >
                <Plus className="h-3.5 w-3.5 shrink-0" />
                <ChevronDown className="h-3 w-3 shrink-0 opacity-80" />
              </button>

              {openMenu === 'add' && (
                <div className="absolute top-full right-0 z-40 mt-1 w-56 rounded-none border border-white/10 bg-[#161B26] py-1 shadow-2xl">
                  {[
                    {
                      label: 'Add Manual Game',
                      icon: <Plus className="h-3.5 w-3.5 shrink-0 text-[#06C8C8]" />,
                      disabled: false,
                      onClick: () => {
                        setOpenMenu(null);
                        setActiveModal({ type: 'add_manual_game' });
                      },
                    },
                    {
                      label: 'Import Shortcut(s)',
                      icon: <Link2 className="h-3.5 w-3.5 shrink-0 text-slate-400" />,
                      disabled: addBusy,
                      onClick: () => void handleImportShortcut(),
                    },
                    {
                      label: 'Scan Folder for PC Games',
                      icon: <FolderSearch className="h-3.5 w-3.5 shrink-0 text-slate-400" />,
                      disabled: addBusy,
                      onClick: () => void handleScanCustomFolder(),
                    },
                  ].map((item) => (
                    <button
                      key={item.label}
                      type="button"
                      disabled={item.disabled}
                      onClick={item.onClick}
                      className="flex w-full items-center gap-2.5 rounded-none px-3 py-2 text-left text-xs text-slate-200 transition-colors hover:bg-white/[0.06] hover:text-white disabled:cursor-not-allowed disabled:opacity-50"
                    >
                      {item.icon}
                      <span>{item.label}</span>
                    </button>
                  ))}
                </div>
              )}
            </div>

            {/* Sync dropdown */}
            <div ref={syncRef} className="relative shrink-0">
              <button
                type="button"
                onClick={() => toggleMenu('sync')}
                className="flex h-7 items-center gap-1.5 whitespace-nowrap rounded-none bg-[#06C8C8] px-2.5 text-xs font-semibold text-[#081214] transition-colors hover:bg-[#1ADADA]"
              >
                <RefreshCw className={`h-3.5 w-3.5 shrink-0 ${syncStatus.is_syncing ? 'animate-spin' : ''}`} />
                <span>{syncStatus.is_syncing ? 'Syncing...' : 'Sync'}</span>
                <ChevronDown className="h-3 w-3 shrink-0 opacity-80" />
              </button>

              {openMenu === 'sync' && (
                <div className="absolute top-full right-0 z-40 mt-1 w-72 overflow-hidden rounded-none border border-white/10 bg-[#161B26] p-1 shadow-2xl">
                  <button
                    type="button"
                    disabled={syncStatus.is_syncing}
                    onClick={() => {
                      void triggerSync('all');
                      setOpenMenu(null);
                    }}
                    className="flex w-full items-center justify-between rounded-none bg-[#06C8C8]/12 px-3 py-2 text-left text-xs font-semibold text-[#2DD4BF] transition-colors hover:bg-[#06C8C8]/20 disabled:cursor-not-allowed disabled:opacity-50"
                  >
                    <span className="flex items-center gap-2">
                      <RefreshCw className={`h-3.5 w-3.5 ${syncStatus.is_syncing ? 'animate-spin' : ''}`} />
                      All Sources
                    </span>
                  </button>

                  {syncStatus.is_syncing && (
                    <button
                      type="button"
                      onClick={() => {
                        void cancelSync();
                        setOpenMenu(null);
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
                      const subtitle = cfg?.connected
                        ? `${cfg.last_game_count ?? 0} games • ${formatRelativeDate(cfg.last_synced_at)}`
                        : cfg?.enabled
                        ? 'Enabled • local scan'
                        : 'Not connected';
                      return (
                        <SyncSourceRow
                          key={store}
                          store={store}
                          label={LAUNCHER_LABELS[store]}
                          subtitle={subtitle}
                          isRunning={Boolean(syncStatus.stores[store]?.is_running)}
                          disabled={syncStatus.is_syncing}
                          onClick={() => {
                            void triggerSync(store);
                            setOpenMenu(null);
                          }}
                        />
                      );
                    })}
                    <SyncSourceRow
                      store="emulator"
                      label="Emulator ROMs"
                      subtitle={`${emulatorRomCount} ROM${emulatorRomCount === 1 ? '' : 's'} • ${formatRelativeDate(syncStatus.stores.emulator?.last_synced_at)}`}
                      isRunning={Boolean(syncStatus.stores.emulator?.is_running)}
                      disabled={syncStatus.is_syncing}
                      iconClassName="h-3.5 w-3.5 shrink-0 text-[#06C8C8]"
                      onClick={() => {
                        void triggerSync('emulator');
                        setOpenMenu(null);
                      }}
                    />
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
            <span className="min-w-0 truncate text-slate-300">{activeStoreStatus.detail_message}</span>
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
