import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import {
  observeElementRect as defaultObserveElementRect,
  useVirtualizer,
} from '@tanstack/react-virtual';
import {
  BookmarkPlus,
  Check,
  ChevronDown,
  Cpu,
  Eye,
  EyeOff,
  Plus,
  RefreshCw,
  RotateCcw,
} from 'lucide-react';
import { useArcusCore, useArcusContextMenu } from '../store/ArcusStore';
import type {
  CompletionStatus,
  ControllerFilterMode,
  EditionTag,
  Game,
  LibrarySortField,
  Series,
  SmartCategoryRules,
} from '../types/arcus';
import {
  DEFAULT_GENERATIONS,
  doesGameMatchLibraryFilters,
  EDITION_TAG_LABELS,
  hasActiveLibraryFilters,
  STATUS_LABELS,
} from '../lib/format';
import { GamePosterCard, SeriesPosterCard } from '../components/PosterCard';

type GridItem =
  | {
      kind: 'series';
      key: string;
      sortTitle: string;
      releaseTs: number;
      addedTs: number;
      series: Series;
      matchingGames: Game[];
      visibleMembers: Game[];
      totalGames: number;
      hasInstalled: boolean;
      posters: string[];
    }
  | {
      kind: 'game';
      key: string;
      sortTitle: string;
      releaseTs: number;
      addedTs: number;
      game: Game;
      installed: boolean;
    };

const ALPHABET = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ'.split('');

const SORT_OPTIONS: { value: LibrarySortField; label: string }[] = [
  { value: 'title', label: 'Title (A–Z)' },
  { value: 'release_date_desc', label: 'Release Date (Newest First)' },
  { value: 'release_date_asc', label: 'Release Date (Oldest First)' },
  { value: 'recently_added', label: 'Recently Added' },
];

const CONTROLLER_OPTIONS: { value: ControllerFilterMode; label: string }[] = [
  { value: 'both', label: 'Both' },
  { value: 'controller', label: 'Controller Support' },
  { value: 'km_only', label: 'Keyboard & Mouse' },
];

function ts(iso: string | null | undefined): number {
  if (!iso) return 0;
  const n = new Date(iso).getTime();
  return Number.isNaN(n) ? 0 : n;
}

let lastMeasuredLibraryWidth = 1100;
let lastLibraryScopeKey: string | null = null;

export function LibraryView() {
  const {
    games,
    series,
    categories,
    categoryItems,
    filters,
    settings,
    selectedKeys,
    activeModal,
    removeConfirm,
    isLoading,
    libraryScrollTopRef,
    pendingLibraryScrollRestore,
    clearPendingLibraryScrollRestore,
    updateFilters,
    updateSettings,
    resetFilters,
    isGameInstalled,
    getCategoryGames,
    getSeriesMembers,
    requestRemoveGames,
    navigateGameDetail,
    navigateSeriesHub,
    navigateSettings,
    toggleSelectKey,
    selectAllKeys,
    clearSelection,
    launchGame,
    installGame,
    setActiveModal,
  } = useArcusCore();
  const { contextMenu, openContextMenu, openSeriesContextMenu } = useArcusContextMenu();

  const [openFilter, setOpenFilter] = useState<
    'none' | 'platform' | 'controller' | 'status' | 'generation' | 'edition' | 'sort'
  >('none');
  const [dropdownMaxHeight, setDropdownMaxHeight] = useState(520);
  const [activeLetter, setActiveLetter] = useState<string>('A');
  const scrollParentRef = useRef<HTMLDivElement>(null);
  const toolbarRef = useRef<HTMLDivElement>(null);
  const isRestoringScrollRef = useRef(false);
  const [containerWidth, setContainerWidth] = useState(lastMeasuredLibraryWidth);
  const scopeKey = `${filters.category_id ?? ''}|${filters.sources.join(',')}|${filters.favorites_only ? '1' : '0'}`;

  useEffect(() => {
    const onOutside = (e: MouseEvent) => {
      if (activeModal.type !== 'none' || removeConfirm !== null) return;
      if (toolbarRef.current && !toolbarRef.current.contains(e.target as Node)) {
        setOpenFilter('none');
      }
    };
    window.addEventListener('mousedown', onOutside);
    return () => window.removeEventListener('mousedown', onOutside);
  }, [activeModal.type, removeConfirm]);

  useLayoutEffect(() => {
    if (openFilter === 'none') return;
    const updateMaxHeight = () => {
      const bottom = toolbarRef.current?.getBoundingClientRect().bottom ?? 108;
      setDropdownMaxHeight(Math.max(160, Math.floor(window.innerHeight - bottom - 16)));
    };
    updateMaxHeight();
    window.addEventListener('resize', updateMaxHeight);
    return () => window.removeEventListener('resize', updateMaxHeight);
  }, [openFilter]);

  useLayoutEffect(() => {
    const el = scrollParentRef.current;
    if (!el) return;
    const w = el.clientWidth;
    if (w >= 100) {
      lastMeasuredLibraryWidth = w;
      setContainerWidth(Math.max(320, w));
    }
  }, []);

  useEffect(() => {
    const el = scrollParentRef.current;
    if (!el) return;
    const ro = new ResizeObserver((entries) => {
      const rect = entries[0]?.contentRect;
      if (!rect || rect.width < 100 || rect.height < 100 || document.hidden) return;
      lastMeasuredLibraryWidth = rect.width;
      setContainerWidth(Math.max(320, rect.width));
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  useEffect(() => {
    const el = scrollParentRef.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      if (e.ctrlKey || e.shiftKey) {
        e.preventDefault();
        const raw = e.deltaY !== 0 ? e.deltaY : e.deltaX;
        const scale = e.deltaMode === 1 ? 32 : e.deltaMode === 2 ? el.clientHeight : 1;
        el.scrollTop += raw * scale;
      }
    };
    el.addEventListener('wheel', onWheel, { passive: false });
    return () => el.removeEventListener('wheel', onWheel);
  }, []);

  const availablePlatforms = useMemo(() => {
    const set = new Set<string>();
    for (const g of games) {
      for (const s of g.sources ?? []) {
        if (s.platform_label) set.add(s.platform_label);
      }
    }
    return Array.from(set).sort();
  }, [games]);

  const availableGenerations = useMemo(
    () => (settings.generations && settings.generations.length > 0 ? settings.generations : DEFAULT_GENERATIONS),
    [settings.generations]
  );

  const seriesById = useMemo(() => {
    const map = new Map<string, Series>();
    for (const s of series) map.set(s.id, s);
    return map;
  }, [series]);

  const activeCategoryGameIds = useMemo<Set<string> | null>(() => {
    if (!filters.category_id) return null;
    const catGames = getCategoryGames(filters.category_id);
    return new Set(catGames.map((g) => g.id));
  }, [filters.category_id, getCategoryGames, categories, categoryItems, games, settings.generations]);

  const gameMatchesFilters = (game: Game): boolean =>
    doesGameMatchLibraryFilters(game, filters, {
      isGameInstalled,
      activeCategoryGameIds,
      availableGenerations,
      seriesById,
    });

  const gridItems = useMemo<GridItem[]>(() => {
    const viewMode = settings.library_view_mode;
    const items: GridItem[] = [];

    if (viewMode === 'series_merged') {
      const topSeries = series.filter((s) => s.parent_series_id === null);
      const handledGameIds = new Set<string>();

      for (const s of topSeries) {
        const allMembers = getSeriesMembers(s.id, true);
        const visiblePool = filters.show_hidden
          ? allMembers
          : allMembers.filter((g) => !g.is_hidden);
        const matching = visiblePool.filter(gameMatchesFilters);
        if (matching.length <= 1) continue;
        for (const m of allMembers) handledGameIds.add(m.id);

        const matchingSet = new Set(matching.map((g) => g.id));
        const directMembers = getSeriesMembers(s.id, false);
        const visibleDirectPosters = directMembers
          .filter((g) => (filters.show_hidden || !g.is_hidden) && matchingSet.has(g.id))
          .map((g) => g.poster_path)
          .filter(Boolean) as string[];
        const matchingPosters = matching.map((g) => g.poster_path).filter(Boolean) as string[];
        const directFallbackPosters = directMembers
          .map((g) => g.poster_path)
          .filter(Boolean) as string[];
        const posters =
          visibleDirectPosters.length > 0
            ? matchingPosters
            : directFallbackPosters.length > 0
            ? directFallbackPosters
            : matchingPosters;

        const releaseDates = matching.map((g) => ts(g.release_date)).filter(Boolean);
        const newestRelease = releaseDates.length ? Math.max(...releaseDates) : 0;
        const oldestRelease = releaseDates.length ? Math.min(...releaseDates) : 0;
        const added = Math.max(0, ...matching.map((g) => ts(g.added_at)));

        items.push({
          kind: 'series',
          key: `series:${s.id}`,
          sortTitle: s.sort_title || s.name,
          releaseTs: filters.sort_by === 'release_date_asc' ? oldestRelease : newestRelease,
          addedTs: added,
          series: s,
          matchingGames: matching,
          visibleMembers: matching,
          totalGames: matching.length,
          hasInstalled: matching.some((g) => isGameInstalled(g)),
          posters,
        });
      }

      for (const g of games) {
        if (handledGameIds.has(g.id)) continue;
        if (!gameMatchesFilters(g)) continue;
        items.push({
          kind: 'game',
          key: `game:${g.id}`,
          sortTitle: g.sort_title || g.title,
          releaseTs: ts(g.release_date),
          addedTs: ts(g.added_at),
          game: g,
          installed: isGameInstalled(g),
        });
      }
    } else {
      for (const g of games) {
        if (!gameMatchesFilters(g)) continue;
        items.push({
          kind: 'game',
          key: `game:${g.id}`,
          sortTitle: g.sort_title || g.title,
          releaseTs: ts(g.release_date),
          addedTs: ts(g.added_at),
          game: g,
          installed: isGameInstalled(g),
        });
      }
    }

    items.sort((a, b) => {
      switch (filters.sort_by) {
        case 'release_date_desc':
          return b.releaseTs - a.releaseTs || a.sortTitle.localeCompare(b.sortTitle);
        case 'release_date_asc':
          return a.releaseTs - b.releaseTs || a.sortTitle.localeCompare(b.sortTitle);
        case 'recently_added':
          return b.addedTs - a.addedTs || a.sortTitle.localeCompare(b.sortTitle);
        case 'title':
        default:
          return a.sortTitle.localeCompare(b.sortTitle);
      }
    });

    return items;
  }, [
    games,
    series,
    seriesById,
    filters,
    settings.library_view_mode,
    availableGenerations,
    activeCategoryGameIds,
    getCategoryGames,
    categories,
    categoryItems,
  ]);

  const visibleKeys = useMemo(() => gridItems.map((i) => i.key), [gridItems]);
  const selectedKeySet = useMemo(() => new Set(selectedKeys), [selectedKeys]);
  const selectedGameIds = useMemo(() => {
    const ids = new Set<string>();
    for (const key of selectedKeys) {
      if (key.startsWith('game:')) {
        ids.add(key.slice(5));
      } else if (key.startsWith('series:')) {
        const sId = key.slice(7);
        for (const m of getSeriesMembers(sId, true)) ids.add(m.id);
      }
    }
    return Array.from(ids);
  }, [selectedKeys, getSeriesMembers]);

  // Ctrl+A selects all visible games (not UI text); Delete removes selected; Escape clears selection
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (activeModal.type !== 'none' || removeConfirm !== null) return;
      const target = e.target as HTMLElement | null;
      if (
        target &&
        (target.tagName === 'INPUT' ||
          target.tagName === 'TEXTAREA' ||
          target.tagName === 'SELECT' ||
          target.isContentEditable)
      ) {
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'a') {
        e.preventDefault();
        selectAllKeys(visibleKeys);
      } else if (e.key === 'Delete' && selectedGameIds.length > 0) {
        e.preventDefault();
        requestRemoveGames(selectedGameIds);
      } else if (e.key === 'Escape' && selectedKeys.length > 0 && !contextMenu) {
        clearSelection();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [
    activeModal.type,
    removeConfirm,
    contextMenu,
    selectedKeys.length,
    selectedGameIds,
    visibleKeys,
    selectAllKeys,
    clearSelection,
    requestRemoveGames,
  ]);

  // Clear selection on plain left-click outside cards, context menu, and bulk action bar
  useEffect(() => {
    if (selectedKeys.length === 0 || activeModal.type !== 'none' || removeConfirm !== null) {
      return;
    }
    const onMouseDown = (e: MouseEvent) => {
      if (activeModal.type !== 'none' || removeConfirm !== null) return;
      if (e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey) return;
      if (
        !(e.target instanceof Element) ||
        !e.target.closest(
          '[data-bulk-action-bar], [data-context-menu], [data-selectable-card], [data-collection-play-menu]'
        )
      ) {
        clearSelection();
      }
    };
    window.addEventListener('mousedown', onMouseDown);
    return () => window.removeEventListener('mousedown', onMouseDown);
  }, [selectedKeys.length, activeModal.type, removeConfirm, clearSelection]);

  const cardWidth = settings.poster_zoom;
  const gap = cardWidth < 110 ? 10 : cardWidth < 150 ? 14 : 18;
  const horizontalPad = 48;
  const usableWidth = Math.max(240, containerWidth - horizontalPad);
  const cols = Math.max(2, Math.floor((usableWidth + gap) / (cardWidth + gap)));
  const exactCardWidth = (usableWidth - gap * (cols - 1)) / cols;
  const aspectMultiplier =
    settings.cover_aspect_ratio === '2:3'
      ? 1.5
      : settings.cover_aspect_ratio === '1:1'
      ? 1.0
      : 4 / 3;
  const rowHeight = Math.round(exactCardWidth * aspectMultiplier + 58);

  const rows = useMemo(() => {
    const out: GridItem[][] = [];
    for (let i = 0; i < gridItems.length; i += cols) {
      out.push(gridItems.slice(i, i + cols));
    }
    return out;
  }, [gridItems, cols]);

  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scrollParentRef.current,
    estimateSize: () => rowHeight,
    overscan: 5,
    observeElementRect: (instance, cb) =>
      defaultObserveElementRect(instance, (rect) => {
        if (rect.width < 100 || rect.height < 100 || document.hidden) return;
        cb(rect);
      }),
  });

  useEffect(() => {
    virtualizer.measure();
  }, [rowHeight, cols, virtualizer]);

  // Reset scroll to top when switching Category / Favorites / Store; otherwise restore exact scrollTop on Back
  useLayoutEffect(() => {
    const el = scrollParentRef.current;
    const scopeChanged = lastLibraryScopeKey !== null && lastLibraryScopeKey !== scopeKey;
    lastLibraryScopeKey = scopeKey;

    if (scopeChanged) {
      isRestoringScrollRef.current = false;
      if (el) el.scrollTop = 0;
      libraryScrollTopRef.current = 0;
      virtualizer.scrollToOffset(0);
      setActiveLetter('A');
      if (pendingLibraryScrollRestore !== null) {
        clearPendingLibraryScrollRestore();
      }
      return;
    }

    if (pendingLibraryScrollRestore === null || !el) return;
    const targetScroll = pendingLibraryScrollRestore;
    isRestoringScrollRef.current = true;
    virtualizer.measure();
    virtualizer.scrollToOffset(targetScroll);
    el.scrollTop = targetScroll;

    const raf = requestAnimationFrame(() => {
      const currentEl = scrollParentRef.current;
      if (currentEl) {
        currentEl.scrollTop = targetScroll;
        libraryScrollTopRef.current = currentEl.scrollTop;
      }
      isRestoringScrollRef.current = false;
      clearPendingLibraryScrollRestore();
    });

    return () => {
      cancelAnimationFrame(raf);
      isRestoringScrollRef.current = false;
    };
  }, [
    scopeKey,
    pendingLibraryScrollRestore,
    clearPendingLibraryScrollRestore,
    libraryScrollTopRef,
    virtualizer,
  ]);

  const handleJumpLetter = (letter: string) => {
    setActiveLetter(letter);
    const idx = gridItems.findIndex((item) =>
      item.sortTitle.trim().toUpperCase().startsWith(letter)
    );
    if (idx !== -1) {
      virtualizer.scrollToIndex(Math.floor(idx / cols), { align: 'start' });
    }
  };

  const togglePlatform = (val: string, multi: boolean) => {
    if (multi) {
      const next = filters.platforms.includes(val)
        ? filters.platforms.filter((p) => p !== val)
        : [...filters.platforms, val];
      updateFilters({ platforms: next });
      return;
    }
    const next =
      filters.platforms.length === 1 && filters.platforms[0] === val ? [] : [val];
    updateFilters({ platforms: next });
    setOpenFilter('none');
  };

  const toggleStatus = (val: CompletionStatus, multi: boolean) => {
    if (multi) {
      const next = filters.completion_statuses.includes(val)
        ? filters.completion_statuses.filter((s) => s !== val)
        : [...filters.completion_statuses, val];
      updateFilters({ completion_statuses: next });
      return;
    }
    const next =
      filters.completion_statuses.length === 1 && filters.completion_statuses[0] === val
        ? []
        : [val];
    updateFilters({ completion_statuses: next });
    setOpenFilter('none');
  };

  const toggleGeneration = (val: string, multi: boolean) => {
    if (multi) {
      const next = filters.generation_ids.includes(val)
        ? filters.generation_ids.filter((id) => id !== val)
        : [...filters.generation_ids, val];
      updateFilters({ generation_ids: next });
      return;
    }
    const next =
      filters.generation_ids.length === 1 && filters.generation_ids[0] === val ? [] : [val];
    updateFilters({ generation_ids: next });
    setOpenFilter('none');
  };

  const toggleEditionTag = (val: EditionTag, multi: boolean) => {
    if (multi) {
      const next = filters.edition_tags.includes(val)
        ? filters.edition_tags.filter((t) => t !== val)
        : [...filters.edition_tags, val];
      updateFilters({ edition_tags: next });
      return;
    }
    const next =
      filters.edition_tags.length === 1 && filters.edition_tags[0] === val ? [] : [val];
    updateFilters({ edition_tags: next });
    setOpenFilter('none');
  };

  const hasSaveableRuleFilter =
    filters.platforms.length > 0 ||
    filters.controller_mode !== 'both' ||
    filters.completion_statuses.length > 0 ||
    filters.generation_ids.length > 0 ||
    filters.edition_tags.length > 0;

  const hasActiveDropdownFilter =
    hasSaveableRuleFilter ||
    !filters.show_installed ||
    !filters.show_uninstalled ||
    filters.show_hidden;

  const handleSaveAsCategory = () => {
    const initialRules: SmartCategoryRules = {};
    if (filters.platforms.length > 0) initialRules.platforms = [...filters.platforms];
    if (filters.controller_mode !== 'both') initialRules.controller_mode = filters.controller_mode;
    if (filters.completion_statuses.length > 0) {
      initialRules.completion_statuses = [...filters.completion_statuses];
    }
    if (filters.generation_ids.length > 0) {
      initialRules.generation_ids = [...filters.generation_ids];
    }
    if (filters.edition_tags.length > 0) {
      initialRules.edition_tags = [...filters.edition_tags];
    }
    setActiveModal({ type: 'create_category', initialRules });
  };

  const currentSortLabel =
    SORT_OPTIONS.find((o) => o.value === filters.sort_by)?.label ?? 'Title (A–Z)';
  const platformLabel = `Platform: ${
    filters.platforms.length === 0
      ? 'All'
      : filters.platforms.length === 1
      ? filters.platforms[0]
      : `${filters.platforms[0]} +${filters.platforms.length - 1}`
  }`;
  const controllerLabel = `Controller: ${
    filters.controller_mode === 'controller'
      ? 'Controller Support'
      : filters.controller_mode === 'km_only'
      ? 'Keyboard & Mouse'
      : 'Both'
  }`;
  const statusLabel = `Status: ${
    filters.completion_statuses.length === 0
      ? 'All'
      : filters.completion_statuses.length === 1
      ? STATUS_LABELS[filters.completion_statuses[0]]
      : `${STATUS_LABELS[filters.completion_statuses[0]]} +${filters.completion_statuses.length - 1}`
  }`;
  const firstGenName =
    filters.generation_ids.length > 0
      ? availableGenerations.find((g) => g.id === filters.generation_ids[0])?.name ??
        filters.generation_ids[0]
      : '';
  const generationLabel = `Generation: ${
    filters.generation_ids.length === 0
      ? 'All'
      : filters.generation_ids.length === 1
      ? firstGenName
      : `${firstGenName} +${filters.generation_ids.length - 1}`
  }`;
  const editionLabel = `Type: ${
    filters.edition_tags.length === 0
      ? 'All'
      : filters.edition_tags.map((t) => EDITION_TAG_LABELS[t]).join(', ')
  }`;

  return (
    <div className="relative flex min-h-0 flex-1 flex-col bg-[#0E1015]">
      {/* Filter Toolbar */}
      <div
        ref={toolbarRef}
        className="flex shrink-0 flex-nowrap items-center justify-between gap-2 overflow-visible border-b border-white/[0.05] px-4 py-2"
      >
        <div className="flex min-w-0 flex-nowrap items-center gap-1.5">
          {/* Dual independent toggles */}
          <button
            type="button"
            onClick={() => updateFilters({ show_installed: !filters.show_installed })}
            className={`flex shrink-0 items-center gap-1 whitespace-nowrap rounded-lg border px-2 py-1 text-[11px] font-semibold transition-colors ${
              filters.show_installed
                ? 'border-[#06C8C8] bg-[#06C8C8] text-[#081214]'
                : 'border-white/10 bg-[#161B26] text-slate-400 hover:text-slate-200'
            }`}
          >
            {filters.show_installed && <Check className="h-3 w-3 shrink-0 stroke-[2.5]" />}
            Installed
          </button>

          <button
            type="button"
            onClick={() => updateFilters({ show_uninstalled: !filters.show_uninstalled })}
            className={`flex shrink-0 items-center gap-1 whitespace-nowrap rounded-lg border px-2 py-1 text-[11px] font-semibold transition-colors ${
              filters.show_uninstalled
                ? 'border-[#06C8C8] bg-[#06C8C8] text-[#081214]'
                : 'border-white/10 bg-[#161B26] text-slate-400 hover:text-slate-200'
            }`}
          >
            {filters.show_uninstalled && <Check className="h-3 w-3 shrink-0 stroke-[2.5]" />}
            Uninstalled
          </button>

          <div className="mx-0.5 h-4 w-px shrink-0 bg-white/10" />

          {/* Platform filter */}
          <div className="relative shrink-0">
            <button
              type="button"
              onClick={() => setOpenFilter((o) => (o === 'platform' ? 'none' : 'platform'))}
              className={`flex shrink-0 items-center gap-1 whitespace-nowrap rounded-lg border px-2 py-1 text-[11px] font-medium transition-colors ${
                filters.platforms.length > 0
                  ? 'border-[#06C8C8]/60 bg-[#06C8C8]/14 text-[#2DD4BF]'
                  : 'border-white/10 bg-[#161B26] text-slate-300 hover:border-white/20'
              }`}
              title={platformLabel}
            >
              <span className="max-w-[120px] truncate">{platformLabel}</span>
              <ChevronDown className="h-3 w-3 shrink-0 opacity-75" />
            </button>
            {openFilter === 'platform' && (
              <div
                style={{ maxHeight: dropdownMaxHeight }}
                className="arcus-animate-in absolute top-full left-0 z-30 mt-1.5 w-48 overflow-y-auto rounded-xl border border-white/12 bg-[#161B26] p-1.5 shadow-2xl"
              >
                <button
                  type="button"
                  onClick={() => {
                    updateFilters({ platforms: [] });
                    setOpenFilter('none');
                  }}
                  className={`flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-xs ${
                    filters.platforms.length === 0
                      ? 'bg-[#06C8C8]/14 text-[#2DD4BF]'
                      : 'text-slate-200 hover:bg-white/6'
                  }`}
                >
                  <span>All</span>
                  {filters.platforms.length === 0 && (
                    <Check className="h-3.5 w-3.5 shrink-0 text-[#06C8C8]" />
                  )}
                </button>
                {availablePlatforms.length === 0 ? (
                  <div className="px-2.5 py-1.5 text-[11px] text-slate-500">No platforms yet</div>
                ) : (
                  availablePlatforms.map((p) => {
                    const active = filters.platforms.includes(p);
                    return (
                      <button
                        key={p}
                        type="button"
                        onClick={(e) => togglePlatform(p, e.ctrlKey || e.metaKey)}
                        className="flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-xs text-slate-200 hover:bg-white/6"
                      >
                        <span className="truncate">{p}</span>
                        {active && <Check className="h-3.5 w-3.5 shrink-0 text-[#06C8C8]" />}
                      </button>
                    );
                  })
                )}
              </div>
            )}
          </div>

          {/* Simplified Controller filter: Both / Controller Support / Keyboard & Mouse */}
          <div className="relative shrink-0">
            <button
              type="button"
              onClick={() => setOpenFilter((o) => (o === 'controller' ? 'none' : 'controller'))}
              className={`flex shrink-0 items-center gap-1 whitespace-nowrap rounded-lg border px-2 py-1 text-[11px] font-medium transition-colors ${
                filters.controller_mode !== 'both'
                  ? 'border-[#06C8C8]/60 bg-[#06C8C8]/14 text-[#2DD4BF]'
                  : 'border-white/10 bg-[#161B26] text-slate-300 hover:border-white/20'
              }`}
              title={controllerLabel}
            >
              <span className="max-w-[120px] truncate">{controllerLabel}</span>
              <ChevronDown className="h-3 w-3 shrink-0 opacity-75" />
            </button>
            {openFilter === 'controller' && (
              <div
                style={{ maxHeight: dropdownMaxHeight }}
                className="arcus-animate-in absolute top-full left-0 z-30 mt-1.5 w-48 overflow-y-auto rounded-xl border border-white/12 bg-[#161B26] p-1.5 shadow-2xl"
              >
                {CONTROLLER_OPTIONS.map((opt) => {
                  const active = filters.controller_mode === opt.value;
                  return (
                    <button
                      key={opt.value}
                      type="button"
                      onClick={() => {
                        updateFilters({ controller_mode: opt.value });
                        setOpenFilter('none');
                      }}
                      className={`flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-xs ${
                        active
                          ? 'bg-[#06C8C8]/14 text-[#2DD4BF]'
                          : 'text-slate-200 hover:bg-white/6'
                      }`}
                    >
                      <span>{opt.label}</span>
                      {active && <Check className="h-3.5 w-3.5 shrink-0 text-[#06C8C8]" />}
                    </button>
                  );
                })}
              </div>
            )}
          </div>

          {/* Status filter */}
          <div className="relative shrink-0">
            <button
              type="button"
              onClick={() => setOpenFilter((o) => (o === 'status' ? 'none' : 'status'))}
              className={`flex shrink-0 items-center gap-1 whitespace-nowrap rounded-lg border px-2 py-1 text-[11px] font-medium transition-colors ${
                filters.completion_statuses.length > 0
                  ? 'border-[#06C8C8]/60 bg-[#06C8C8]/14 text-[#2DD4BF]'
                  : 'border-white/10 bg-[#161B26] text-slate-300 hover:border-white/20'
              }`}
              title={statusLabel}
            >
              <span className="max-w-[120px] truncate">{statusLabel}</span>
              <ChevronDown className="h-3 w-3 shrink-0 opacity-75" />
            </button>
            {openFilter === 'status' && (
              <div
                style={{ maxHeight: dropdownMaxHeight }}
                className="arcus-animate-in absolute top-full left-0 z-30 mt-1.5 w-44 overflow-y-auto rounded-xl border border-white/12 bg-[#161B26] p-1.5 shadow-2xl"
              >
                <button
                  type="button"
                  onClick={() => {
                    updateFilters({ completion_statuses: [] });
                    setOpenFilter('none');
                  }}
                  className={`flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-xs ${
                    filters.completion_statuses.length === 0
                      ? 'bg-[#06C8C8]/14 text-[#2DD4BF]'
                      : 'text-slate-200 hover:bg-white/6'
                  }`}
                >
                  <span>All</span>
                  {filters.completion_statuses.length === 0 && (
                    <Check className="h-3.5 w-3.5 shrink-0 text-[#06C8C8]" />
                  )}
                </button>
                {(['unplayed', 'playing', 'completed', 'dropped'] as CompletionStatus[]).map((st) => {
                  const active = filters.completion_statuses.includes(st);
                  return (
                    <button
                      key={st}
                      type="button"
                      onClick={(e) => toggleStatus(st, e.ctrlKey || e.metaKey)}
                      className="flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-xs text-slate-200 hover:bg-white/6"
                    >
                      <span>{STATUS_LABELS[st]}</span>
                      {active && <Check className="h-3.5 w-3.5 shrink-0 text-[#06C8C8]" />}
                    </button>
                  );
                })}
              </div>
            )}
          </div>

          {/* Generation filter */}
          <div className="relative shrink-0">
            <button
              type="button"
              onClick={() => setOpenFilter((o) => (o === 'generation' ? 'none' : 'generation'))}
              className={`flex shrink-0 items-center gap-1 whitespace-nowrap rounded-lg border px-2 py-1 text-[11px] font-medium transition-colors ${
                filters.generation_ids.length > 0
                  ? 'border-[#06C8C8]/60 bg-[#06C8C8]/14 text-[#2DD4BF]'
                  : 'border-white/10 bg-[#161B26] text-slate-300 hover:border-white/20'
              }`}
              title={generationLabel}
            >
              <span className="max-w-[120px] truncate">{generationLabel}</span>
              <ChevronDown className="h-3 w-3 shrink-0 opacity-75" />
            </button>
            {openFilter === 'generation' && (
              <div
                style={{ maxHeight: dropdownMaxHeight }}
                className="arcus-animate-in absolute top-full left-0 z-30 mt-1.5 w-52 overflow-y-auto rounded-xl border border-white/12 bg-[#161B26] p-1.5 shadow-2xl"
              >
                <button
                  type="button"
                  onClick={() => {
                    updateFilters({ generation_ids: [] });
                    setOpenFilter('none');
                  }}
                  className={`flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-xs ${
                    filters.generation_ids.length === 0
                      ? 'bg-[#06C8C8]/14 text-[#2DD4BF]'
                      : 'text-slate-200 hover:bg-white/6'
                  }`}
                >
                  <span>All</span>
                  {filters.generation_ids.length === 0 && (
                    <Check className="h-3.5 w-3.5 shrink-0 text-[#06C8C8]" />
                  )}
                </button>
                {availableGenerations.length === 0 ? (
                  <div className="px-2.5 py-1.5 text-[11px] text-slate-500">No generations</div>
                ) : (
                  availableGenerations.map((gen) => {
                    const active = filters.generation_ids.includes(gen.id);
                    return (
                      <button
                        key={gen.id}
                        type="button"
                        onClick={(e) => toggleGeneration(gen.id, e.ctrlKey || e.metaKey)}
                        className="flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-xs text-slate-200 hover:bg-white/6"
                      >
                        <span className="truncate">{gen.name}</span>
                        {active && <Check className="h-3.5 w-3.5 shrink-0 text-[#06C8C8]" />}
                      </button>
                    );
                  })
                )}
              </div>
            )}
          </div>

          {/* Release Type filter */}
          <div className="relative shrink-0">
            <button
              type="button"
              onClick={() => setOpenFilter((o) => (o === 'edition' ? 'none' : 'edition'))}
              className={`flex shrink-0 items-center gap-1 whitespace-nowrap rounded-lg border px-2 py-1 text-[11px] font-medium transition-colors ${
                filters.edition_tags.length > 0
                  ? 'border-[#06C8C8]/60 bg-[#06C8C8]/14 text-[#2DD4BF]'
                  : 'border-white/10 bg-[#161B26] text-slate-300 hover:border-white/20'
              }`}
              title={editionLabel}
            >
              <span className="max-w-[120px] truncate">{editionLabel}</span>
              <ChevronDown className="h-3 w-3 shrink-0 opacity-75" />
            </button>
            {openFilter === 'edition' && (
              <div
                style={{ maxHeight: dropdownMaxHeight }}
                className="arcus-animate-in absolute top-full left-0 z-30 mt-1.5 w-40 overflow-y-auto rounded-xl border border-white/12 bg-[#161B26] p-1.5 shadow-2xl"
              >
                <button
                  type="button"
                  onClick={() => {
                    updateFilters({ edition_tags: [] });
                    setOpenFilter('none');
                  }}
                  className={`flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-xs ${
                    filters.edition_tags.length === 0
                      ? 'bg-[#06C8C8]/14 text-[#2DD4BF]'
                      : 'text-slate-200 hover:bg-white/6'
                  }`}
                >
                  <span>All</span>
                  {filters.edition_tags.length === 0 && (
                    <Check className="h-3.5 w-3.5 shrink-0 text-[#06C8C8]" />
                  )}
                </button>
                {(['remaster', 'remake'] as EditionTag[]).map((tag) => {
                  const active = filters.edition_tags.includes(tag);
                  return (
                    <button
                      key={tag}
                      type="button"
                      onClick={(e) => toggleEditionTag(tag, e.ctrlKey || e.metaKey)}
                      className="flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-xs text-slate-200 hover:bg-white/6"
                    >
                      <span>{EDITION_TAG_LABELS[tag]}</span>
                      {active && <Check className="h-3.5 w-3.5 shrink-0 text-[#06C8C8]" />}
                    </button>
                  );
                })}
              </div>
            )}
          </div>

          {/* Show Hidden toggle */}
          <button
            type="button"
            onClick={() => updateFilters({ show_hidden: !filters.show_hidden })}
            className={`flex shrink-0 items-center gap-1 whitespace-nowrap rounded-lg border px-2 py-1 text-[11px] font-medium transition-colors ${
              filters.show_hidden
                ? 'border-[#06C8C8]/60 bg-[#06C8C8]/14 text-[#2DD4BF]'
                : 'border-white/10 bg-[#161B26] text-slate-400 hover:text-slate-200'
            }`}
            title="Show hidden games"
          >
            {filters.show_hidden ? (
              <Eye className="h-3 w-3 shrink-0" />
            ) : (
              <EyeOff className="h-3 w-3 shrink-0" />
            )}
            Show Hidden
          </button>

          {/* Save as Category (shown when Platform / Controller / Status / Generation filter is active) */}
          {hasSaveableRuleFilter && (
            <button
              type="button"
              onClick={handleSaveAsCategory}
              className="flex shrink-0 items-center gap-1 whitespace-nowrap rounded-lg border border-[#06C8C8]/50 bg-[#06C8C8]/12 px-2 py-1 text-[11px] font-medium text-[#2DD4BF] transition-colors hover:bg-[#06C8C8]/20"
              title="Save active filters as a Smart Category"
            >
              <BookmarkPlus className="h-3 w-3 shrink-0" />
              Save as Category
            </button>
          )}

          {hasActiveDropdownFilter && (
            <button
              type="button"
              onClick={resetFilters}
              className="flex shrink-0 items-center gap-1 whitespace-nowrap rounded-lg border border-transparent px-2 py-1 text-[11px] text-slate-400 hover:text-[#2DD4BF]"
            >
              <RotateCcw className="h-3 w-3 shrink-0" />
              Reset
            </button>
          )}
        </div>

        {/* Right: Sort + Poster Zoom Slider */}
        <div className="flex shrink-0 flex-nowrap items-center gap-2">
          <div className="relative shrink-0">
            <button
              type="button"
              onClick={() => setOpenFilter((o) => (o === 'sort' ? 'none' : 'sort'))}
              className="flex shrink-0 items-center gap-1 whitespace-nowrap rounded-lg border border-white/10 bg-[#161B26] px-2 py-1 text-[11px] text-slate-200 hover:border-white/20"
              title={`Sort: ${currentSortLabel}`}
            >
              <span className="text-slate-400">Sort:</span>
              <span className="max-w-[120px] truncate font-medium">{currentSortLabel}</span>
              <ChevronDown className="h-3 w-3 shrink-0 text-slate-400" />
            </button>
            {openFilter === 'sort' && (
              <div
                style={{ maxHeight: dropdownMaxHeight }}
                className="arcus-animate-in absolute top-full right-0 z-30 mt-1.5 w-56 overflow-y-auto rounded-xl border border-white/12 bg-[#161B26] p-1.5 shadow-2xl"
              >
                {SORT_OPTIONS.map((opt) => (
                  <button
                    key={opt.value}
                    type="button"
                    onClick={() => {
                      updateFilters({ sort_by: opt.value });
                      setOpenFilter('none');
                    }}
                    className={`flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-left text-xs transition-colors ${
                      filters.sort_by === opt.value
                        ? 'bg-[#06C8C8]/14 text-[#2DD4BF]'
                        : 'text-slate-200 hover:bg-white/6'
                    }`}
                  >
                    <span>{opt.label}</span>
                    {filters.sort_by === opt.value && <Check className="h-3.5 w-3.5 shrink-0" />}
                  </button>
                ))}
              </div>
            )}
          </div>

          <div className="flex shrink-0 items-center gap-2" title="Poster size">
            <input
              type="range"
              min={76}
              max={300}
              step={4}
              value={settings.poster_zoom}
              onChange={(e) => void updateSettings({ poster_zoom: Number(e.target.value) })}
              className="arcus-slider w-20"
              aria-label="Poster zoom"
            />
          </div>
        </div>
      </div>

      {/* Virtualized Grid + A–Z quick-jump strip */}
      <div className="relative flex min-h-0 flex-1 overflow-hidden">
        <div
          ref={scrollParentRef}
          onScroll={(e) => {
            if (isRestoringScrollRef.current || pendingLibraryScrollRestore !== null) return;
            libraryScrollTopRef.current = e.currentTarget.scrollTop;
          }}
          onClick={() => {
            if (selectedKeys.length > 0) clearSelection();
          }}
          className="flex-1 overflow-y-auto px-6 py-4 pr-11 select-none"
        >
          {isLoading ? (
            <div className="flex h-full items-center justify-center text-xs text-slate-500">
              Loading library...
            </div>
          ) : games.length === 0 ? (
            <div className="flex h-full flex-col items-center justify-center p-10 text-center">
              <div className="arcus-card max-w-lg p-8">
                <h2 className="text-lg font-bold text-slate-100">Your Library is Empty</h2>
                <p className="mt-2 text-xs leading-relaxed text-slate-400">
                  Connect your PC storefronts, add a standalone game, or configure emulators to start building your local Arcus library.
                </p>
                <div className="mt-6 flex flex-wrap items-center justify-center gap-2.5">
                  <button
                    type="button"
                    onClick={() => navigateSettings('sync')}
                    className="flex items-center gap-1.5 rounded-lg bg-[#06C8C8] px-4 py-2 text-xs font-semibold text-[#081214] shadow-[0_0_16px_rgba(6,200,200,0.3)] hover:bg-[#1ADADA]"
                  >
                    <RefreshCw className="h-3.5 w-3.5" />
                    Connect Stores
                  </button>
                  <button
                    type="button"
                    onClick={() => setActiveModal({ type: 'add_manual_game' })}
                    className="flex items-center gap-1.5 rounded-lg border border-white/12 bg-[#1A202E] px-4 py-2 text-xs font-medium text-slate-100 hover:border-[#06C8C8]/50"
                  >
                    <Plus className="h-3.5 w-3.5 text-[#06C8C8]" />
                    Add Manual Game
                  </button>
                  <button
                    type="button"
                    onClick={() => navigateSettings('emulators')}
                    className="flex items-center gap-1.5 rounded-lg border border-white/12 bg-[#1A202E] px-4 py-2 text-xs font-medium text-slate-100 hover:border-[#06C8C8]/50"
                  >
                    <Cpu className="h-3.5 w-3.5 text-[#06C8C8]" />
                    Configure Emulators
                  </button>
                </div>
              </div>
            </div>
          ) : gridItems.length === 0 ? (
            <div className="flex h-full flex-col items-center justify-center p-12 text-center">
              <div className="arcus-card max-w-md p-8">
                <h2 className="text-base font-semibold text-slate-100">No Matching Games</h2>
                <p className="mt-2 text-xs text-slate-400">
                  Adjust your Installed/Uninstalled toggles, search query, or filters to see games in your library.
                </p>
                <button
                  type="button"
                  onClick={resetFilters}
                  className="mt-4 rounded-lg bg-[#06C8C8] px-4 py-1.5 text-xs font-semibold text-[#081214]"
                >
                  Reset Filters
                </button>
              </div>
            </div>
          ) : (
            <div
              className="relative w-full select-none"
              style={{ height: `${virtualizer.getTotalSize() + 40}px` }}
            >
              {virtualizer.getVirtualItems().map((virtualRow) => {
                const rowItems = rows[virtualRow.index] ?? [];
                return (
                  <div
                    key={virtualRow.key}
                    className="absolute top-0 right-0 left-0 grid"
                    style={{
                      transform: `translateY(${virtualRow.start}px)`,
                      gridTemplateColumns: `repeat(${cols}, minmax(0, 1fr))`,
                      gap: `${gap}px`,
                    }}
                  >
                    {rowItems.map((item) => {
                      const selected = selectedKeySet.has(item.key);
                      if (item.kind === 'series') {
                        return (
                          <SeriesPosterCard
                            key={item.key}
                            seriesItem={item.series}
                            posters={item.posters}
                            badgeText={String(item.totalGames)}
                            installed={item.hasInstalled}
                            selected={selected}
                            isHidden={item.matchingGames.every((g) => g.is_hidden)}
                            memberGames={item.visibleMembers}
                            playMenuGames={item.visibleMembers}
                            isGameInstalledFn={isGameInstalled}
                            onPlayGame={(gameId) => void launchGame(gameId)}
                            onInstallGame={(gameId) => void installGame(gameId)}
                            onClick={(e) => {
                              e.stopPropagation();
                              if (e.ctrlKey || e.metaKey || e.shiftKey) {
                                toggleSelectKey(item.key, {
                                  ctrl: e.ctrlKey || e.metaKey,
                                  shift: e.shiftKey,
                                  visibleKeys,
                                });
                              } else if (selectedKeys.length > 0) {
                                clearSelection();
                              } else {
                                navigateSeriesHub(
                                  item.series.id,
                                  filters.category_id,
                                  hasActiveLibraryFilters(filters) ? { ...filters } : null
                                );
                              }
                            }}
                            onContextMenu={(e) => {
                              e.preventDefault();
                              e.stopPropagation();
                              openSeriesContextMenu(e.clientX, e.clientY, item.series.id);
                            }}
                          />
                        );
                      }

                      return (
                        <GamePosterCard
                          key={item.key}
                          game={item.game}
                          installed={item.installed}
                          selected={selected}
                          onClick={(e) => {
                            e.stopPropagation();
                            if (e.ctrlKey || e.metaKey || e.shiftKey) {
                              toggleSelectKey(item.key, {
                                ctrl: e.ctrlKey || e.metaKey,
                                shift: e.shiftKey,
                                visibleKeys,
                              });
                            } else if (selectedKeys.length > 0) {
                              clearSelection();
                            } else {
                              navigateGameDetail(item.game.id);
                            }
                          }}
                          onContextMenu={(e) => {
                            e.preventDefault();
                            e.stopPropagation();
                            openContextMenu(e.clientX, e.clientY, item.game.id);
                          }}
                          onPlay={() =>
                            item.installed
                              ? void launchGame(item.game.id)
                              : void installGame(item.game.id)
                          }
                          onEdit={() => setActiveModal({ type: 'edit_game', gameId: item.game.id })}
                        />
                      );
                    })}
                  </div>
                );
              })}
            </div>
          )}
        </div>

        {/* Right-edge A–Z quick-jump strip */}
        {games.length > 0 && (
          <div className="flex w-7 shrink-0 flex-col items-center justify-center py-2 text-[10px] font-semibold select-none">
            {ALPHABET.map((letter) => {
              const active = activeLetter === letter;
              return (
                <button
                  key={letter}
                  type="button"
                  onClick={() => handleJumpLetter(letter)}
                  className={`w-full py-[1.5px] text-center transition-colors ${
                    active ? 'text-[#06C8C8]' : 'text-slate-500 hover:text-slate-200'
                  }`}
                >
                  {letter}
                </button>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
}
