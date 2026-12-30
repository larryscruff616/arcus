import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import {
  observeElementRect as defaultObserveElementRect,
  useVirtualizer,
} from '@tanstack/react-virtual';
import { ArrowUp, Cpu, Plus, RefreshCw } from 'lucide-react';
import { useArcusCore, useArcusContextMenu } from '../store/ArcusStore';
import type { Game, Series, VisibilityFilterMode } from '../types/arcus';
import {
  DEFAULT_GENERATIONS,
  compareNamesAZ,
  doesGameMatchLibraryFilters,
  getCoverHeightMultiplier,
  hasActiveLibraryFilters,
  parseDDMMYYYYToIso,
  shouldShowCollectionsInView,
} from '../lib/format';
import { GamePosterCard, SeriesPosterCard } from '../components/PosterCard';

type GridItem =
  | {
      kind: 'series';
      key: string;
      sortTitle: string;
      releaseTs: number | null;
      addedTs: number;
      lastPlayedTs: number;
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
      releaseTs: number | null;
      addedTs: number;
      lastPlayedTs: number;
      game: Game;
      installed: boolean;
    };

const ALPHABET = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ'.split('');
const EMPTY_SERIES: Series[] = [];

function ts(iso: string | null | undefined): number {
  if (!iso) return 0;
  const n = new Date(iso).getTime();
  return Number.isNaN(n) ? 0 : n;
}

function parseReleaseTs(raw: string | null | undefined): number | null {
  if (!raw) return null;
  const iso = parseDDMMYYYYToIso(raw);
  if (!iso) return null;
  const n = new Date(`${iso}T00:00:00Z`).getTime();
  return Number.isFinite(n) ? n : null;
}

function isEditableElement(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return (
    target.tagName === 'INPUT' ||
    target.tagName === 'TEXTAREA' ||
    target.tagName === 'SELECT' ||
    target.isContentEditable
  );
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
    settingsModalOpen,
    removeConfirm,
    devMode,
    isLoading,
    loadError,
    reloadLibrary,
    canGoBack,
    goBack,
    libraryScrollTopRef,
    pendingLibraryScrollRestore,
    clearPendingLibraryScrollRestore,
    updateFilters,
    resetFilters,
    isGameInstalled,
    getCategoryGames,
    expandSelectedGameIds,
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

  const [activeLetter, setActiveLetter] = useState<string>('A');
  const [showBackToTop, setShowBackToTop] = useState(false);
  const [focusedKey, setFocusedKey] = useState<string | null>(null);
  const scrollParentRef = useRef<HTMLDivElement>(null);
  const isRestoringScrollRef = useRef(false);
  const [containerWidth, setContainerWidth] = useState(lastMeasuredLibraryWidth);
  const scopeKey = JSON.stringify({
    category_id: filters.category_id ?? '',
    search_query: filters.search_query,
    sources: filters.sources,
    platforms: filters.platforms,
    generation_ids: filters.generation_ids,
    edition_tags: filters.edition_tags,
    completion_statuses: filters.completion_statuses,
    controller_mode: filters.controller_mode,
    favorites_only: filters.favorites_only,
    show_hidden: filters.show_hidden,
    visibility_mode: filters.visibility_mode ?? null,
    metadata_filter: filters.metadata_filter ?? null,
    sort_by: filters.sort_by,
    view_mode: filters.view_mode,
  });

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
    const ro = new ResizeObserver(() => {
      const w = el.clientWidth;
      const h = el.clientHeight;
      if (w < 100 || h < 100 || document.hidden) return;
      lastMeasuredLibraryWidth = w;
      setContainerWidth(Math.max(320, w));
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  useEffect(() => {
    const el = scrollParentRef.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      if (e.shiftKey) {
        e.preventDefault();
        const raw = e.deltaY !== 0 ? e.deltaY : e.deltaX;
        const scale = e.deltaMode === 1 ? 32 : e.deltaMode === 2 ? el.clientHeight : 1;
        el.scrollTop += raw * scale;
      }
    };
    el.addEventListener('wheel', onWheel, { passive: false });
    return () => el.removeEventListener('wheel', onWheel);
  }, []);

  const availableGenerations = useMemo(
    () =>
      settings.generations && settings.generations.length > 0
        ? settings.generations
        : DEFAULT_GENERATIONS,
    [settings.generations]
  );

  const seriesById = useMemo(() => {
    const map = new Map<string, Series>();
    for (const s of series) map.set(s.id, s);
    return map;
  }, [series]);

  const childrenByParentId = useMemo(() => {
    const map = new Map<string, Series[]>();
    for (const s of series) {
      if (!s.parent_series_id) continue;
      let list = map.get(s.parent_series_id);
      if (!list) {
        list = [];
        map.set(s.parent_series_id, list);
      }
      list.push(s);
    }
    for (const list of map.values()) {
      list.sort((a, b) => a.sort_position - b.sort_position || a.name.localeCompare(b.name));
    }
    return map;
  }, [series]);

  const gamesBySeriesId = useMemo(() => {
    const map = new Map<string, Game[]>();
    for (const g of games) {
      if (!g.series_id) continue;
      let list = map.get(g.series_id);
      if (!list) {
        list = [];
        map.set(g.series_id, list);
      }
      list.push(g);
    }
    return map;
  }, [games]);

  const activeCategoryGameIds = useMemo<Set<string> | null>(() => {
    if (!filters.category_id) return null;
    const catGames = getCategoryGames(filters.category_id, true);
    return new Set(catGames.map((g) => g.id));
  }, [filters.category_id, getCategoryGames, categories, categoryItems, games, settings.generations]);

  // Effective filters: always show both installed & uninstalled games; apply metadata_filter only in devMode.
  const effectiveFilters = useMemo(() => {
    const visMode: VisibilityFilterMode =
      filters.visibility_mode ?? (filters.show_hidden ? 'both' : 'visible');
    return {
      ...filters,
      show_installed: true,
      show_uninstalled: true,
      visibility_mode: visMode,
      metadata_filter: devMode ? (filters.metadata_filter ?? 'all') : 'all',
    };
  }, [filters, devMode]);

  const gridItems = useMemo<GridItem[]>(() => {
    const items: GridItem[] = [];
    const visMode = effectiveFilters.visibility_mode;
    const matchesVisibility = (g: Game) => {
      if (visMode === 'visible') return !g.is_hidden;
      if (visMode === 'hidden') return g.is_hidden;
      return true;
    };
    const gameMatchesFilters = (game: Game): boolean =>
      doesGameMatchLibraryFilters(game, effectiveFilters, {
        isGameInstalled,
        activeCategoryGameIds,
        availableGenerations,
        seriesById,
      });

    const collectSeriesMembers = (rootId: string, includeSubSeries: boolean): Game[] => {
      if (!includeSubSeries) return gamesBySeriesId.get(rootId) ?? [];
      const visited = new Set<string>();
      const queue = [rootId];
      const members: Game[] = [];
      while (queue.length > 0) {
        const cur = queue.shift()!;
        if (visited.has(cur)) continue;
        visited.add(cur);
        const direct = gamesBySeriesId.get(cur);
        if (direct) {
          for (const g of direct) members.push(g);
        }
        const children = childrenByParentId.get(cur);
        if (children) {
          for (const c of children) {
            if (!visited.has(c.id)) queue.push(c.id);
          }
        }
      }
      return members;
    };

    if (shouldShowCollectionsInView(settings, effectiveFilters, categories)) {
      const minCollectionGames = Math.max(
        2,
        settings.collection_visibility?.min_games_for_collection ?? 2
      );
      const topSeries = series.filter((s) => s.parent_series_id === null);
      const handledGameIds = new Set<string>();

      for (const s of topSeries) {
        const allMembers = collectSeriesMembers(s.id, true);
        const visiblePool = allMembers.filter(matchesVisibility);
        const matching = visiblePool.filter(gameMatchesFilters);
        if (matching.length < minCollectionGames) continue;
        for (const m of allMembers) handledGameIds.add(m.id);

        const matchingSet = new Set(matching.map((g) => g.id));
        const directMembers = collectSeriesMembers(s.id, false);
        const visibleDirectPosters = directMembers
          .filter((g) => matchesVisibility(g) && matchingSet.has(g.id))
          .map((g) => g.poster_path)
          .filter(Boolean) as string[];
        const matchingPosters = matching.map((g) => g.poster_path).filter(Boolean) as string[];
        const posters =
          visibleDirectPosters.length > 0 ? visibleDirectPosters : matchingPosters;

        const releaseDates = matching
          .map((g) => parseReleaseTs(g.release_date))
          .filter((n): n is number => n !== null);
        const newestRelease = releaseDates.length ? Math.max(...releaseDates) : null;
        const oldestRelease = releaseDates.length ? Math.min(...releaseDates) : null;
        const added = Math.max(0, ...matching.map((g) => ts(g.added_at)));
        const maxLastPlayed = Math.max(0, ...matching.map((g) => ts(g.last_played_at)));

        items.push({
          kind: 'series',
          key: `series:${s.id}`,
          sortTitle: s.sort_title || s.name,
          releaseTs:
            effectiveFilters.sort_by === 'release_date_asc' ? oldestRelease : newestRelease,
          addedTs: added,
          lastPlayedTs: maxLastPlayed,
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
          releaseTs: parseReleaseTs(g.release_date),
          addedTs: ts(g.added_at),
          lastPlayedTs: ts(g.last_played_at),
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
          releaseTs: parseReleaseTs(g.release_date),
          addedTs: ts(g.added_at),
          lastPlayedTs: ts(g.last_played_at),
          game: g,
          installed: isGameInstalled(g),
        });
      }
    }

    items.sort((a, b) => {
      switch (effectiveFilters.sort_by) {
        case 'recently_played':
          return b.lastPlayedTs - a.lastPlayedTs || compareNamesAZ(a.sortTitle, b.sortTitle);
        case 'release_date_desc': {
          const ra = a.releaseTs ?? Number.NEGATIVE_INFINITY;
          const rb = b.releaseTs ?? Number.NEGATIVE_INFINITY;
          return (ra === rb ? 0 : rb - ra) || compareNamesAZ(a.sortTitle, b.sortTitle);
        }
        case 'release_date_asc': {
          const ra = a.releaseTs ?? Number.POSITIVE_INFINITY;
          const rb = b.releaseTs ?? Number.POSITIVE_INFINITY;
          return (ra === rb ? 0 : ra - rb) || compareNamesAZ(a.sortTitle, b.sortTitle);
        }
        case 'recently_added':
          return b.addedTs - a.addedTs || compareNamesAZ(a.sortTitle, b.sortTitle);
        case 'title':
        default:
          return compareNamesAZ(a.sortTitle, b.sortTitle);
      }
    });

    return items;
  }, [
    games,
    series,
    seriesById,
    gamesBySeriesId,
    childrenByParentId,
    effectiveFilters,
    settings.library_view_mode,
    settings.collection_visibility,
    availableGenerations,
    activeCategoryGameIds,
    isGameInstalled,
    categories,
  ]);

  const visibleKeys = useMemo(() => gridItems.map((i) => i.key), [gridItems]);
  const selectedKeySet = useMemo(() => new Set(selectedKeys), [selectedKeys]);
  const scopedVisibleGameIds = useMemo(() => {
    const ids = new Set<string>();
    for (const item of gridItems) {
      if (item.kind === 'game') {
        ids.add(item.game.id);
      } else {
        for (const m of item.visibleMembers) ids.add(m.id);
      }
    }
    return Array.from(ids);
  }, [gridItems]);
  const selectedGameIds = useMemo(
    () => expandSelectedGameIds(selectedKeys, scopedVisibleGameIds),
    [selectedKeys, scopedVisibleGameIds, expandSelectedGameIds]
  );

  const cardWidth = settings.poster_zoom;
  const gap = cardWidth < 110 ? 10 : cardWidth < 150 ? 14 : 18;
  const showAlphabetStrip = gridItems.length > 0 && filters.sort_by === 'title';
  const horizontalPad = showAlphabetStrip ? 68 : 48;
  const usableWidth = Math.max(240, containerWidth - horizontalPad);
  const cols = Math.max(2, Math.floor((usableWidth + gap) / (cardWidth + gap)));
  const exactCardWidth = (usableWidth - gap * (cols - 1)) / cols;
  const aspectMultiplier = getCoverHeightMultiplier(settings.cover_aspect_ratio);
  const bannerExtra = settings.show_platform_banners ? exactCardWidth / 6 : 0;
  const collectionSubtitleExtra = settings.show_collection_game_count !== false ? 16 : 0;
  const rowHeight = Math.round(
    exactCardWidth * aspectMultiplier + bannerExtra + 58 + collectionSubtitleExtra
  );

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

  // Clear stale focusedKey if item is filtered out
  useEffect(() => {
    if (focusedKey && !visibleKeys.includes(focusedKey)) {
      setFocusedKey(null);
    }
  }, [focusedKey, visibleKeys]);

  // Keyboard ergonomics: Ctrl+A, Delete, Escape, Arrow grid nav, Enter/Shift+Enter, Backspace, Type-to-search
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (activeModal.type !== 'none' || settingsModalOpen || removeConfirm !== null) return;
      if (isEditableElement(e.target) || isEditableElement(document.activeElement)) return;
      if (contextMenu) return;

      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'a') {
        e.preventDefault();
        selectAllKeys(visibleKeys);
        return;
      }
      if (e.key === 'Delete' && selectedGameIds.length > 0) {
        e.preventDefault();
        requestRemoveGames(selectedGameIds);
        return;
      }
      if (e.key === 'Escape') {
        if (e.defaultPrevented) return;
        if (selectedKeys.length > 0) {
          clearSelection();
        } else if (focusedKey) {
          setFocusedKey(null);
        }
        return;
      }

      // Arrow-key grid navigation
      if (
        (e.key === 'ArrowLeft' ||
          e.key === 'ArrowRight' ||
          e.key === 'ArrowUp' ||
          e.key === 'ArrowDown') &&
        !e.ctrlKey &&
        !e.altKey &&
        !e.metaKey
      ) {
        if (gridItems.length === 0) return;
        e.preventDefault();
        const curIdx = focusedKey ? gridItems.findIndex((it) => it.key === focusedKey) : -1;
        let nextIdx = 0;
        if (curIdx === -1) {
          nextIdx = 0;
        } else if (e.key === 'ArrowLeft') {
          nextIdx = Math.max(0, curIdx - 1);
        } else if (e.key === 'ArrowRight') {
          nextIdx = Math.min(gridItems.length - 1, curIdx + 1);
        } else if (e.key === 'ArrowUp') {
          nextIdx = curIdx < cols ? curIdx : curIdx - cols;
        } else if (e.key === 'ArrowDown') {
          nextIdx = Math.min(gridItems.length - 1, curIdx + cols);
        }
        const nextItem = gridItems[nextIdx];
        if (nextItem) {
          setFocusedKey(nextItem.key);
          virtualizer.scrollToIndex(Math.floor(nextIdx / cols), { align: 'auto' });
        }
        return;
      }

      // Enter opens focused item; Shift+Enter launches/installs game
      if (e.key === 'Enter' && focusedKey) {
        const activeTag = (document.activeElement as HTMLElement | null)?.tagName;
        if (activeTag === 'BUTTON' || activeTag === 'A') return;
        const item = gridItems.find((it) => it.key === focusedKey);
        if (!item) return;
        e.preventDefault();
        if (item.kind === 'series') {
          navigateSeriesHub(
            item.series.id,
            filters.category_id,
            hasActiveLibraryFilters(effectiveFilters) ? { ...effectiveFilters } : null,
            effectiveFilters.visibility_mode !== 'visible'
          );
        } else if (e.shiftKey) {
          void (item.installed ? launchGame(item.game.id) : installGame(item.game.id));
        } else {
          navigateGameDetail(item.game.id);
        }
        return;
      }

      // Backspace clears search query or navigates back when no input is focused
      if (e.key === 'Backspace' && !e.ctrlKey && !e.altKey && !e.metaKey) {
        e.preventDefault();
        if (filters.search_query.length > 0) {
          updateFilters({ search_query: '' });
        } else if (canGoBack) {
          goBack();
        }
        return;
      }

      // Type-to-search: focus [data-search-input="true"] and append/set printable character
      if (
        e.key.length === 1 &&
        !e.ctrlKey &&
        !e.altKey &&
        !e.metaKey &&
        (e.key !== ' ' || filters.search_query.length > 0)
      ) {
        const activeTag = (document.activeElement as HTMLElement | null)?.tagName;
        if (e.key === ' ' && activeTag === 'BUTTON') return;
        if (
          document.querySelector(
            '[data-collection-play-menu], [data-game-play-menu], [data-portal-dropdown], [role="menu"], [role="listbox"]'
          )
        ) {
          return;
        }
        const searchInput = document.querySelector<HTMLInputElement>('[data-search-input="true"]');
        if (!searchInput) return;
        e.preventDefault();
        const nextQuery = `${filters.search_query}${e.key}`;
        searchInput.value = nextQuery;
        searchInput.focus();
        const len = nextQuery.length;
        try {
          searchInput.setSelectionRange(len, len);
        } catch {
          // Ignore selection errors on unsupported input types
        }
        updateFilters({ search_query: nextQuery });
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [
    activeModal.type,
    settingsModalOpen,
    removeConfirm,
    contextMenu,
    selectedKeys.length,
    selectedGameIds,
    visibleKeys,
    gridItems,
    focusedKey,
    cols,
    filters.search_query,
    filters.category_id,
    effectiveFilters,
    canGoBack,
    goBack,
    updateFilters,
    selectAllKeys,
    clearSelection,
    requestRemoveGames,
    navigateGameDetail,
    navigateSeriesHub,
    launchGame,
    installGame,
    virtualizer,
  ]);

  // Clear selection on plain left-click outside cards, context menu, and bulk action bar
  useEffect(() => {
    if (
      selectedKeys.length === 0 ||
      activeModal.type !== 'none' ||
      settingsModalOpen ||
      removeConfirm !== null
    ) {
      return;
    }
    const onMouseDown = (e: MouseEvent) => {
      if (activeModal.type !== 'none' || settingsModalOpen || removeConfirm !== null) return;
      if (e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey) return;
      if (
        !(e.target instanceof Element) ||
        !e.target.closest(
          '[data-bulk-action-bar], [data-context-menu], [data-selectable-card], [data-collection-play-menu], [data-game-play-menu]'
        )
      ) {
        clearSelection();
      }
    };
    window.addEventListener('mousedown', onMouseDown);
    return () => window.removeEventListener('mousedown', onMouseDown);
  }, [selectedKeys.length, activeModal.type, settingsModalOpen, removeConfirm, clearSelection]);

  // Reset scroll to top when switching Category / Favorites / Store; otherwise restore exact scrollTop on Back
  useLayoutEffect(() => {
    const el = scrollParentRef.current;
    const scopeChanged = lastLibraryScopeKey !== null && lastLibraryScopeKey !== scopeKey;
    lastLibraryScopeKey = scopeKey;

    if (scopeChanged) {
      isRestoringScrollRef.current = false;
      if (el) el.scrollTop = 0;
      libraryScrollTopRef.current = 0;
      setShowBackToTop(false);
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
    setShowBackToTop(targetScroll > 360);

    const raf = requestAnimationFrame(() => {
      const currentEl = scrollParentRef.current;
      if (currentEl) {
        currentEl.scrollTop = targetScroll;
        libraryScrollTopRef.current = currentEl.scrollTop;
        setShowBackToTop(currentEl.scrollTop > 360);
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
    const idx = gridItems.findIndex((item) => {
      const normalized = item.sortTitle
        .trim()
        .normalize('NFD')
        .replace(/[\u0300-\u036f]/g, '')
        .toUpperCase();
      return normalized.startsWith(letter);
    });
    if (idx !== -1) {
      setActiveLetter(letter);
      virtualizer.scrollToIndex(Math.floor(idx / cols), { align: 'start' });
    }
  };

  const handleBackToTop = () => {
    const el = scrollParentRef.current;
    if (!el) return;
    el.scrollTo({ top: 0, behavior: 'smooth' });
  };

  return (
    <div className="relative flex min-h-0 flex-1 flex-col bg-[#0E1015]">
      {/* Virtualized Grid + A–Z quick-jump strip (auto-hidden when sort_by !== 'title') */}
      <div className="relative flex min-h-0 flex-1 overflow-hidden">
        <div
          ref={scrollParentRef}
          onScroll={(e) => {
            if (isRestoringScrollRef.current || pendingLibraryScrollRestore !== null) return;
            const nextTop = e.currentTarget.scrollTop;
            libraryScrollTopRef.current = nextTop;
            setShowBackToTop((prev) => {
              const shouldShow = nextTop > 360;
              return prev === shouldShow ? prev : shouldShow;
            });
          }}
          onClick={() => {
            if (selectedKeys.length > 0) clearSelection();
          }}
          className={`flex-1 overflow-y-auto px-6 py-4 select-none ${
            showAlphabetStrip ? 'pr-11' : 'pr-6'
          }`}
        >
          {isLoading ? (
            <div className="flex h-full items-center justify-center text-xs text-slate-500">
              Loading library...
            </div>
          ) : loadError && games.length === 0 ? (
            <div className="flex h-full flex-col items-center justify-center p-10 text-center">
              <div className="arcus-card max-w-md rounded-none p-8">
                <h2 className="text-base font-bold text-slate-100">Failed to Load Library</h2>
                <p className="mt-2 text-xs leading-relaxed text-slate-400">
                  {loadError}
                </p>
                <button
                  type="button"
                  onClick={() => void reloadLibrary()}
                  className="mt-5 inline-flex items-center gap-1.5 rounded-none bg-[#06C8C8] px-4 py-2 text-xs font-semibold text-[#081214] shadow-[0_0_16px_rgba(6,200,200,0.3)] hover:bg-[#1ADADA]"
                >
                  <RefreshCw className="h-3.5 w-3.5" />
                  Retry
                </button>
              </div>
            </div>
          ) : games.length === 0 ? (
            <div className="flex h-full flex-col items-center justify-center p-10 text-center">
              <div className="arcus-card max-w-lg rounded-none p-8">
                <h2 className="text-lg font-bold text-slate-100">Your Library is Empty</h2>
                <p className="mt-2 text-xs leading-relaxed text-slate-400">
                  Connect your PC storefronts, add a standalone game, or configure emulators to start building your local Arcus library.
                </p>
                <div className="mt-6 flex flex-wrap items-center justify-center gap-2.5">
                  <button
                    type="button"
                    onClick={() => navigateSettings('stores')}
                    className="flex items-center gap-1.5 rounded-none bg-[#06C8C8] px-4 py-2 text-xs font-semibold text-[#081214] shadow-[0_0_16px_rgba(6,200,200,0.3)] hover:bg-[#1ADADA]"
                  >
                    <RefreshCw className="h-3.5 w-3.5" />
                    Connect Stores
                  </button>
                  <button
                    type="button"
                    onClick={() => setActiveModal({ type: 'add_manual_game' })}
                    className="flex items-center gap-1.5 rounded-none border border-white/12 bg-[#1A202E] px-4 py-2 text-xs font-medium text-slate-100 hover:border-[#06C8C8]/50"
                  >
                    <Plus className="h-3.5 w-3.5 text-[#06C8C8]" />
                    Add Manual Game
                  </button>
                  <button
                    type="button"
                    onClick={() => navigateSettings('emulators')}
                    className="flex items-center gap-1.5 rounded-none border border-white/12 bg-[#1A202E] px-4 py-2 text-xs font-medium text-slate-100 hover:border-[#06C8C8]/50"
                  >
                    <Cpu className="h-3.5 w-3.5 text-[#06C8C8]" />
                    Configure Emulators
                  </button>
                </div>
              </div>
            </div>
          ) : gridItems.length === 0 ? (
            <div className="flex h-full flex-col items-center justify-center p-12 text-center">
              <div className="arcus-card max-w-md rounded-none p-8">
                <h2 className="text-base font-semibold text-slate-100">No Matching Games</h2>
                <p className="mt-2 text-xs text-slate-400">
                  Adjust your search query or filters to see games in your library.
                </p>
                <button
                  type="button"
                  onClick={() => resetFilters({ includeSearch: true })}
                  className="mt-4 rounded-none bg-[#06C8C8] px-4 py-1.5 text-xs font-semibold text-[#081214]"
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
                      const focused = focusedKey === item.key;
                      if (item.kind === 'series') {
                        return (
                          <SeriesPosterCard
                            key={item.key}
                            seriesItem={item.series}
                            subSeries={childrenByParentId.get(item.series.id) ?? EMPTY_SERIES}
                            posters={item.posters}
                            badgeText={String(item.totalGames)}
                            subtitle={`${item.totalGames} game${item.totalGames === 1 ? '' : 's'}`}
                            installed={item.hasInstalled}
                            selected={selected}
                            focused={focused}
                            isHidden={
                              item.matchingGames.length > 0 &&
                              item.matchingGames.every((g) => g.is_hidden)
                            }
                            memberGames={item.visibleMembers}
                            playMenuGames={item.visibleMembers}
                            isGameInstalledFn={isGameInstalled}
                            onPlayGame={(gameId) => void launchGame(gameId)}
                            onInstallGame={(gameId) => void installGame(gameId)}
                            onEdit={() =>
                              setActiveModal({ type: 'edit_series', seriesId: item.series.id })
                            }
                            onClick={(e) => {
                              e.stopPropagation();
                              setFocusedKey(item.key);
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
                                  hasActiveLibraryFilters(effectiveFilters)
                                    ? { ...effectiveFilters }
                                    : null,
                                  effectiveFilters.visibility_mode !== 'visible'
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
                          focused={focused}
                          onClick={(e) => {
                            e.stopPropagation();
                            setFocusedKey(item.key);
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
                          onPlaySource={(sourceId) => void launchGame(item.game.id, sourceId)}
                          onInstallSource={(sourceId) => void installGame(item.game.id, sourceId)}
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

        {/* Right-edge A–Z quick-jump strip (shown only when sorting by title) */}
        {showAlphabetStrip && (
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

        {/* Subtle sharp 0px Back-to-Top button */}
        {showBackToTop && (
          <button
            type="button"
            onClick={handleBackToTop}
            aria-label="Back to top"
            title="Back to top"
            className={`fixed bottom-5 z-30 flex h-9 w-9 items-center justify-center rounded-none border border-white/15 bg-[#161B26]/92 text-slate-200 shadow-lg backdrop-blur transition-colors hover:border-[#06C8C8] hover:text-[#2DD4BF] ${
              showAlphabetStrip ? 'right-10' : 'right-5'
            }`}
          >
            <ArrowUp className="h-4 w-4" />
          </button>
        )}
      </div>
    </div>
  );
}
