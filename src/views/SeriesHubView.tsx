import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import {
  ArrowDown,
  ArrowLeft,
  ArrowUp,
  ChevronDown,
  ChevronRight,
  Eye,
  EyeOff,
  Pencil,
  Plus,
} from 'lucide-react';
import { useArcusCore, useArcusContextMenu, useCollectionDropHover } from '../store/ArcusStore';
import { toAssetUrl } from '../lib/artwork';
import type { Game, LibraryFilterState, Series, SeriesSortMode } from '../types/arcus';
import {
  DEFAULT_GENERATIONS,
  compareNamesAZ,
  describeActiveLibraryFilters,
  doesGameMatchLibraryFilters,
  extractYear,
  hasActiveLibraryFilters,
  parseDDMMYYYYToIso,
  toSmartTitleCase,
} from '../lib/format';
import { GamePosterCard, SeriesPosterCard } from '../components/PosterCard';

type HubSortOption = SeriesSortMode | 'recently_played';

const EMPTY_SERIES: Series[] = [];

function BackToTopButton({
  visible,
  onClick,
}: {
  visible: boolean;
  onClick: () => void;
}) {
  if (!visible) return null;
  return (
    <button
      type="button"
      onClick={(e) => {
        e.stopPropagation();
        onClick();
      }}
      title="Back to top"
      aria-label="Back to top"
      className="fixed right-6 bottom-6 z-30 flex h-9 w-9 items-center justify-center rounded-none border border-white/15 bg-[#161B26]/90 text-slate-200 shadow-xl backdrop-blur-sm transition-colors hover:border-[#06C8C8]/60 hover:bg-[#1E2534] hover:text-[#2DD4BF]"
    >
      <ArrowUp className="h-4 w-4" />
    </button>
  );
}

function CollectionDropPoster({
  seriesId,
  name,
  posterPath,
  fallbackPosters,
}: {
  seriesId: string;
  name: string;
  posterPath: string | null | undefined;
  fallbackPosters: string[];
}) {
  const { hoveredCollectionDropId } = useCollectionDropHover();
  const isDropHovered = hoveredCollectionDropId === seriesId;
  const [failedUrls, setFailedUrls] = useState<Set<string>>(() => new Set());
  const markFailed = (url: string) =>
    setFailedUrls((prev) => {
      if (prev.has(url)) return prev;
      const next = new Set(prev);
      next.add(url);
      return next;
    });
  const coverUrl = posterPath ? toAssetUrl(posterPath) : undefined;
  const validCoverUrl = coverUrl && !failedUrls.has(coverUrl) ? coverUrl : undefined;
  const collageUrls = useMemo(
    () =>
      fallbackPosters
        .map((p) => toAssetUrl(p))
        .filter((u): u is string => Boolean(u) && !failedUrls.has(u!))
        .slice(0, 4),
    [fallbackPosters, failedUrls]
  );

  return (
    <div
      data-collection-drop-id={seriesId}
      className="relative w-40 shrink-0 pb-1.5 pr-1.5 sm:w-44"
    >
      {/* Subtle stacked collection card edges */}
      <div className="pointer-events-none absolute top-1.5 right-0 bottom-0 left-1.5 rounded-none border border-white/10 bg-[#1A202E]" />
      <div className="pointer-events-none absolute top-0.5 right-0.5 bottom-0.5 left-0.5 rounded-none border border-white/12 bg-[#161B26]" />

      {/* Main sharp 0px poster frame */}
      <div className="relative aspect-[264/374] w-full overflow-hidden rounded-none border border-white/15 bg-[#161B26] shadow-2xl">
        {validCoverUrl ? (
          <img
            src={validCoverUrl}
            alt={name}
            onError={() => markFailed(validCoverUrl)}
            className="h-full w-full object-cover"
          />
        ) : collageUrls.length >= 2 ? (
          <div className="grid h-full w-full grid-cols-2 grid-rows-2 gap-[2px] bg-[#0E1015]">
            {[0, 1, 2, 3].map((idx) => {
              const src = collageUrls[idx % collageUrls.length];
              return (
                <img
                  key={`${src}-${idx}`}
                  src={src}
                  alt=""
                  onError={() => markFailed(src)}
                  className="h-full w-full object-cover"
                />
              );
            })}
          </div>
        ) : collageUrls.length > 0 ? (
          <img
            src={collageUrls[0]}
            alt={name}
            onError={() => markFailed(collageUrls[0])}
            className="h-full w-full object-cover"
          />
        ) : (
          <div className="flex h-full w-full items-center justify-center p-4 text-center text-sm font-semibold text-slate-300">
            {name}
          </div>
        )}

        {/* Drag-and-drop cover overlay */}
        {isDropHovered && (
          <div className="pointer-events-none absolute inset-0 flex items-center justify-center rounded-none border-2 border-white bg-white/28 backdrop-blur-[1px]">
            <Plus className="h-10 w-10 stroke-[2.75] text-white drop-shadow-md" />
          </div>
        )}
      </div>
    </div>
  );
}

export function SeriesListView() {
  const {
    games,
    series,
    settings,
    selectedKeys,
    activeModal,
    settingsModalOpen,
    removeConfirm,
    viewScrollTopRef,
    pendingViewScrollRestore,
    clearPendingViewScrollRestore,
    isGameInstalled,
    seriesListShowHidden,
    setSeriesListShowHidden,
    expandSelectedGameIds,
    requestRemoveGames,
    navigateSeriesHub,
    toggleSelectKey,
    selectAllKeys,
    clearSelection,
    launchGame,
    installGame,
    setActiveModal,
  } = useArcusCore();
  const { contextMenu, openSeriesContextMenu } = useArcusContextMenu();
  const showHidden = seriesListShowHidden;
  const setShowHidden = (val: boolean | ((prev: boolean) => boolean)) =>
    setSeriesListShowHidden(typeof val === 'function' ? val(seriesListShowHidden) : val);
  const [showBackToTop, setShowBackToTop] = useState(false);
  const scrollContainerRef = useRef<HTMLDivElement>(null);
  const [containerWidth, setContainerWidth] = useState(
    () => scrollContainerRef.current?.clientWidth || 1100
  );

  useLayoutEffect(() => {
    const el = scrollContainerRef.current;
    if (!el) return;
    if (el.clientWidth >= 100) {
      setContainerWidth(Math.max(320, el.clientWidth));
    }
  }, []);

  useEffect(() => {
    const el = scrollContainerRef.current;
    if (!el) return;
    const ro = new ResizeObserver(() => {
      const w = el.clientWidth;
      if (w < 100 || document.hidden) return;
      setContainerWidth(Math.max(320, w));
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const cardWidth = settings.poster_zoom;
  const gap = cardWidth < 110 ? 10 : cardWidth < 150 ? 14 : 18;
  const usableWidth = Math.max(240, containerWidth - 48);
  const cols = Math.max(2, Math.floor((usableWidth + gap) / (cardWidth + gap)));

  useLayoutEffect(() => {
    const el = scrollContainerRef.current;
    if (!el) return;
    if (pendingViewScrollRestore?.view === 'series') {
      const target = Math.max(0, pendingViewScrollRestore.scrollTop);
      el.scrollTop = target;
      viewScrollTopRef.current = target;
      setShowBackToTop(target > 360);
      const raf = requestAnimationFrame(() => {
        if (scrollContainerRef.current) {
          scrollContainerRef.current.scrollTop = target;
          viewScrollTopRef.current = target;
          setShowBackToTop(target > 360);
        }
        clearPendingViewScrollRestore();
      });
      return () => cancelAnimationFrame(raf);
    }
    viewScrollTopRef.current = el.scrollTop;
    setShowBackToTop(el.scrollTop > 360);
  }, [pendingViewScrollRestore, clearPendingViewScrollRestore, viewScrollTopRef]);

  useEffect(() => {
    const el = scrollContainerRef.current;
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
      list.sort((a, b) => a.sort_position - b.sort_position || compareNamesAZ(a.name, b.name));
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

  const topSeriesCount = useMemo(
    () => series.filter((s) => s.parent_series_id === null).length,
    [series]
  );

  const visibleSeriesEntries = useMemo(() => {
    const collectMembers = (rootId: string, includeSub: boolean): Game[] => {
      if (!includeSub) return gamesBySeriesId.get(rootId) ?? [];
      const visited = new Set<string>();
      const queue = [rootId];
      const out: Game[] = [];
      while (queue.length > 0) {
        const cur = queue.shift()!;
        if (visited.has(cur)) continue;
        visited.add(cur);
        const direct = gamesBySeriesId.get(cur);
        if (direct) {
          for (const g of direct) out.push(g);
        }
        const children = childrenByParentId.get(cur);
        if (children) {
          for (const c of children) {
            if (!visited.has(c.id)) queue.push(c.id);
          }
        }
      }
      return out;
    };

    return series
      .filter((s) => s.parent_series_id === null)
      .sort((a, b) => compareNamesAZ(a.name, b.name))
      .map((s) => {
        const rawMembers = collectMembers(s.id, true);
        const visibleMembers = showHidden
          ? rawMembers
          : rawMembers.filter((g) => !g.is_hidden);
        const directMembers = collectMembers(s.id, false);
        const visibleDirectPosters = directMembers
          .filter((g) => showHidden || !g.is_hidden)
          .map((g) => g.poster_path)
          .filter(Boolean) as string[];
        const visiblePosters = visibleMembers
          .map((m) => m.poster_path)
          .filter(Boolean) as string[];
        const posters =
          visibleDirectPosters.length > 0 ? visibleDirectPosters : visiblePosters;
        const allHidden = rawMembers.length > 0 && rawMembers.every((g) => g.is_hidden);
        return { s, rawMembers, visibleMembers, posters, allHidden };
      })
      .filter((entry) => {
        if (!showHidden && entry.allHidden) {
          return false;
        }
        return true;
      });
  }, [series, gamesBySeriesId, childrenByParentId, showHidden]);

  const visibleSeriesKeys = useMemo(
    () => visibleSeriesEntries.map(({ s }) => `series:${s.id}`),
    [visibleSeriesEntries]
  );

  const scopedVisibleGameIds = useMemo(() => {
    const ids = new Set<string>();
    for (const entry of visibleSeriesEntries) {
      for (const g of entry.visibleMembers) ids.add(g.id);
    }
    return Array.from(ids);
  }, [visibleSeriesEntries]);

  const selectedSeriesGameIds = useMemo(
    () => expandSelectedGameIds(selectedKeys, scopedVisibleGameIds),
    [selectedKeys, scopedVisibleGameIds, expandSelectedGameIds]
  );

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (activeModal.type !== 'none' || settingsModalOpen || removeConfirm !== null) return;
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
        selectAllKeys(visibleSeriesKeys);
      } else if (e.key === 'Delete' && selectedSeriesGameIds.length > 0) {
        e.preventDefault();
        requestRemoveGames(selectedSeriesGameIds);
      } else if (e.key === 'Escape') {
        if (e.defaultPrevented) return;
        if (selectedKeys.length > 0 && !contextMenu) {
          clearSelection();
        }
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
    selectedSeriesGameIds,
    visibleSeriesKeys,
    selectAllKeys,
    clearSelection,
    requestRemoveGames,
  ]);

  // Clear selection on plain left-click outside cards, context menu, play menu, and bulk action bar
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

  return (
    <div
      ref={scrollContainerRef}
      onScroll={(e) => {
        const top = e.currentTarget.scrollTop;
        viewScrollTopRef.current = top;
        setShowBackToTop(top > 360);
      }}
      onClick={() => {
        if (selectedKeys.length > 0) clearSelection();
      }}
      className="relative flex-1 overflow-y-auto bg-[#0E1015] px-6 py-6 select-none"
    >
      <div className="mb-6 flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-xl font-bold tracking-tight text-slate-100">Collections</h1>
          <p className="mt-1 text-xs text-slate-400">
            {visibleSeriesEntries.length} collection hub{visibleSeriesEntries.length === 1 ? '' : 's'}
          </p>
        </div>
        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={() => setShowHidden((prev) => !prev)}
            className={`flex h-8 items-center gap-1.5 rounded-none border px-2.5 text-xs font-medium transition-colors ${
              showHidden
                ? 'border-[#06C8C8]/60 bg-[#06C8C8]/14 text-[#2DD4BF]'
                : 'border-white/10 bg-[#161B26] text-slate-300 hover:border-white/25 hover:text-white'
            }`}
            title="Show hidden games and collections"
          >
            {showHidden ? <Eye className="h-3.5 w-3.5" /> : <EyeOff className="h-3.5 w-3.5" />}
            Show Hidden
          </button>
          <button
            type="button"
            onClick={() => setActiveModal({ type: 'create_sub_series', parentSeriesId: '' })}
            className="flex h-8 items-center gap-1.5 rounded-none bg-[#06C8C8] px-3.5 text-xs font-semibold text-[#081214] transition-colors hover:bg-[#1ADADA]"
          >
            <Plus className="h-3.5 w-3.5" />
            New Collection
          </button>
        </div>
      </div>

      {visibleSeriesEntries.length === 0 ? (
        <div className="flex h-64 items-center justify-center rounded-none border border-dashed border-white/10 p-8 text-center">
          <div>
            {!showHidden && topSeriesCount > 0 ? (
              <>
                <p className="text-sm font-semibold text-slate-200">All Collections Are Hidden</p>
                <p className="mt-1 text-xs text-slate-500">
                  Enable Show Hidden to view hidden collections and their games.
                </p>
                <button
                  type="button"
                  onClick={() => setShowHidden(true)}
                  className="mt-4 inline-flex items-center gap-1.5 rounded-none bg-[#06C8C8] px-3.5 py-1.5 text-xs font-semibold text-[#081214] hover:bg-[#1ADADA]"
                >
                  <Eye className="h-3.5 w-3.5" />
                  Show Hidden
                </button>
              </>
            ) : (
              <>
                <p className="text-sm font-semibold text-slate-200">No Collections Yet</p>
                <p className="mt-1 text-xs text-slate-500">
                  Sync a store to auto-group franchises, or create a collection manually.
                </p>
              </>
            )}
          </div>
        </div>
      ) : (
        <div
          className="grid"
          style={{
            gridTemplateColumns: `repeat(${cols}, minmax(0, 1fr))`,
            gap: `${gap}px`,
          }}
        >
          {visibleSeriesEntries.map(({ s, visibleMembers, posters, allHidden }) => {
            const key = `series:${s.id}`;
            const selected = selectedKeys.includes(key);
            return (
              <SeriesPosterCard
                key={s.id}
                seriesItem={s}
                subSeries={childrenByParentId.get(s.id) ?? EMPTY_SERIES}
                posters={posters}
                badgeText={String(visibleMembers.length)}
                subtitle={`${visibleMembers.length} game${visibleMembers.length === 1 ? '' : 's'}`}
                installed={visibleMembers.some((m) => isGameInstalled(m))}
                isHidden={allHidden}
                selected={selected}
                memberGames={visibleMembers}
                playMenuGames={visibleMembers}
                isGameInstalledFn={isGameInstalled}
                onPlayGame={(id) => void launchGame(id)}
                onInstallGame={(id) => void installGame(id)}
                onEdit={() => setActiveModal({ type: 'edit_series', seriesId: s.id })}
                onClick={(e) => {
                  e.stopPropagation();
                  if (e.ctrlKey || e.metaKey || e.shiftKey) {
                    toggleSelectKey(key, {
                      ctrl: e.ctrlKey || e.metaKey,
                      shift: e.shiftKey,
                      visibleKeys: visibleSeriesKeys,
                    });
                  } else if (selectedKeys.length > 0) {
                    clearSelection();
                  } else {
                    navigateSeriesHub(s.id, undefined, undefined, showHidden);
                  }
                }}
                onContextMenu={(e) => {
                  e.preventDefault();
                  e.stopPropagation();
                  openSeriesContextMenu(e.clientX, e.clientY, s.id);
                }}
              />
            );
          })}
        </div>
      )}

      <BackToTopButton
        visible={showBackToTop}
        onClick={() => scrollContainerRef.current?.scrollTo({ top: 0, behavior: 'smooth' })}
      />
    </div>
  );
}

export function SeriesHubView({
  seriesId,
  categoryId,
  libraryFilters,
}: {
  seriesId: string;
  categoryId?: string | null;
  libraryFilters?: LibraryFilterState | null;
}) {
  const {
    games,
    series,
    categories,
    settings,
    selectedKeys,
    activeModal,
    settingsModalOpen,
    removeConfirm,
    viewScrollTopRef,
    pendingViewScrollRestore,
    clearPendingViewScrollRestore,
    getCategoryGames,
    getSeriesMembers,
    getSubSeries,
    isGameInstalled,
    requestRemoveGames,
    canGoBack,
    goBack,
    seriesHubShowHidden,
    setSeriesHubShowHidden,
    navigateLibrary,
    navigateSeriesList,
    navigateSeriesHub,
    clearSeriesHubCategory,
    navigateGameDetail,
    toggleSelectKey,
    selectAllKeys,
    clearSelection,
    launchGame,
    installGame,
    updateSeries,
    unmergeSubSeries,
    moveGamesToSeries,
    reorderGameInSeries,
    reorderSubSeries,
    setActiveModal,
  } = useArcusCore();
  const { contextMenu, openContextMenu } = useArcusContextMenu();
  const showHidden = seriesHubShowHidden;
  const setShowHidden = (val: boolean | ((prev: boolean) => boolean)) =>
    setSeriesHubShowHidden(typeof val === 'function' ? val(seriesHubShowHidden) : val);

  const scrollContainerRef = useRef<HTMLDivElement>(null);
  const prevSeriesIdRef = useRef<string | null>(null);
  const [containerWidth, setContainerWidth] = useState(
    () => scrollContainerRef.current?.clientWidth || 1100
  );
  const [showBackToTop, setShowBackToTop] = useState(false);
  const [logoFailed, setLogoFailed] = useState(false);
  const [failedHeroSrc, setFailedHeroSrc] = useState<string | null>(null);
  const [unmergingSubId, setUnmergingSubId] = useState<string | null>(null);
  const [localSortOverride, setLocalSortOverride] = useState<'recently_played' | null>(null);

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

  useEffect(() => {
    setLocalSortOverride(null);
    setLogoFailed(false);
  }, [seriesId]);

  useLayoutEffect(() => {
    const el = scrollContainerRef.current;
    if (!el) return;
    if (
      pendingViewScrollRestore?.view === 'series_hub' &&
      pendingViewScrollRestore.seriesId === seriesId
    ) {
      prevSeriesIdRef.current = seriesId;
      const target = Math.max(0, pendingViewScrollRestore.scrollTop);
      el.scrollTop = target;
      viewScrollTopRef.current = target;
      setShowBackToTop(target > 360);
      const raf = requestAnimationFrame(() => {
        if (scrollContainerRef.current) {
          scrollContainerRef.current.scrollTop = target;
          viewScrollTopRef.current = target;
          setShowBackToTop(target > 360);
        }
        clearPendingViewScrollRestore();
      });
      return () => cancelAnimationFrame(raf);
    }
    if (prevSeriesIdRef.current !== seriesId) {
      prevSeriesIdRef.current = seriesId;
      el.scrollTop = 0;
      viewScrollTopRef.current = 0;
      setShowBackToTop(false);
    }
  }, [seriesId, pendingViewScrollRestore, clearPendingViewScrollRestore, viewScrollTopRef]);

  const currentSeries = series.find((s) => s.id === seriesId);

  useEffect(() => {
    setLogoFailed(false);
  }, [currentSeries?.logo_path]);

  useLayoutEffect(() => {
    const el = scrollContainerRef.current;
    if (!el) return;
    if (el.clientWidth >= 100) {
      setContainerWidth(Math.max(320, el.clientWidth));
    }
  }, [currentSeries]);

  useEffect(() => {
    const el = scrollContainerRef.current;
    if (!el) return;
    const ro = new ResizeObserver(() => {
      const w = el.clientWidth;
      if (w < 100 || document.hidden) return;
      setContainerWidth(Math.max(320, w));
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, [currentSeries]);

  const cardWidth = settings.poster_zoom;
  const gap = cardWidth < 110 ? 10 : cardWidth < 150 ? 14 : 18;
  const usableWidth = Math.max(240, containerWidth - 48);
  const cols = Math.max(2, Math.floor((usableWidth + gap) / (cardWidth + gap)));
  const parentSeries = currentSeries?.parent_series_id
    ? series.find((s) => s.id === currentSeries.parent_series_id)
    : null;
  const availableGenerations = useMemo(
    () =>
      settings.generations && settings.generations.length > 0
        ? settings.generations
        : DEFAULT_GENERATIONS,
    [settings.generations]
  );

  const seriesById = useMemo(
    () => new Map(series.map((s) => [s.id, s])),
    [series]
  );

  const effectiveCategoryId = categoryId ?? libraryFilters?.category_id ?? null;

  const activeCategory = effectiveCategoryId
    ? categories.find((c) => c.id === effectiveCategoryId) ?? null
    : null;

  const allowedCategoryGameIds = useMemo<Set<string> | null>(
    () =>
      effectiveCategoryId
        ? new Set(getCategoryGames(effectiveCategoryId, showHidden).map((g) => g.id))
        : null,
    [effectiveCategoryId, getCategoryGames, showHidden]
  );

  const hasActiveFilterScope = Boolean(
    effectiveCategoryId || (libraryFilters && hasActiveLibraryFilters(libraryFilters))
  );

  const activeFilterLabels = useMemo(() => {
    if (!libraryFilters) return [];
    const labels = describeActiveLibraryFilters(
      libraryFilters,
      categories,
      availableGenerations
    );
    if (activeCategory) {
      const idx = labels.indexOf(activeCategory.name);
      if (idx !== -1) {
        return [...labels.slice(0, idx), ...labels.slice(idx + 1)];
      }
    }
    return labels;
  }, [libraryFilters, categories, availableGenerations, activeCategory]);

  const filterMatchCtx = useMemo(
    () => ({
      isGameInstalled,
      activeCategoryGameIds: allowedCategoryGameIds,
      availableGenerations,
      seriesById,
      ignoreHidden: true,
    }),
    [isGameInstalled, allowedCategoryGameIds, availableGenerations, seriesById]
  );

  const scopeGames = (list: Game[]): Game[] => {
    const pool = libraryFilters
      ? list.filter((g) => doesGameMatchLibraryFilters(g, libraryFilters, filterMatchCtx))
      : allowedCategoryGameIds
        ? list.filter((g) => allowedCategoryGameIds.has(g.id))
        : list;
    if (libraryFilters?.visibility_mode === 'hidden') {
      return showHidden ? pool.filter((g) => g.is_hidden) : [];
    }
    if (!showHidden) {
      return pool.filter((g) => !g.is_hidden);
    }
    return pool;
  };

  useEffect(() => {
    const el = scrollContainerRef.current;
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
  }, [currentSeries]);

  const [draggedGameId, setDraggedGameId] = useState<string | null>(null);
  const [draggedSubId, setDraggedSubId] = useState<string | null>(null);
  const [collapsedSubs, setCollapsedSubs] = useState<Record<string, boolean>>({});

  useEffect(() => {
    if (!draggedGameId && !draggedSubId) return;
    const onDragEnd = () => {
      setDraggedGameId(null);
      setDraggedSubId(null);
    };
    window.addEventListener('dragend', onDragEnd);
    return () => window.removeEventListener('dragend', onDragEnd);
  }, [draggedGameId, draggedSubId]);

  const subSeriesList = useMemo(
    () => (currentSeries ? getSubSeries(currentSeries.id) : []),
    [currentSeries, getSubSeries]
  );
  const rawAllMembers = useMemo(
    () => (currentSeries ? getSeriesMembers(currentSeries.id, true) : []),
    [currentSeries, getSeriesMembers]
  );
  const rawDirectMembers = useMemo(
    () => (currentSeries ? getSeriesMembers(currentSeries.id, false) : []),
    [currentSeries, getSeriesMembers]
  );
  const allMembers = useMemo(
    () => scopeGames(rawAllMembers),
    [rawAllMembers, libraryFilters, filterMatchCtx, allowedCategoryGameIds, showHidden]
  );
  const directMembers = useMemo(
    () => scopeGames(rawDirectMembers),
    [rawDirectMembers, libraryFilters, filterMatchCtx, allowedCategoryGameIds, showHidden]
  );

  // Automatic hero fallback: use series.hero_path if set, else first member game (main or sub-series) with hero_path
  const resolvedHeroPath = useMemo(() => {
    if (currentSeries?.hero_path) return currentSeries.hero_path;
    const visibleFirst = [
      ...directMembers,
      ...allMembers,
      ...(showHidden ? rawDirectMembers : rawDirectMembers.filter((g) => !g.is_hidden)),
      ...(showHidden ? rawAllMembers : rawAllMembers.filter((g) => !g.is_hidden)),
    ];
    for (const g of visibleFirst) {
      if (g.hero_path) return g.hero_path;
    }
    return null;
  }, [currentSeries?.hero_path, directMembers, allMembers, rawDirectMembers, rawAllMembers, showHidden]);

  const fallbackPosters = useMemo(
    () => allMembers.map((g) => g.poster_path).filter(Boolean) as string[],
    [allMembers]
  );

  const visibleSubSeriesEntries = useMemo(() => {
    const hasCustomSubOrder = Boolean(currentSeries?.custom_sub_order);
    return subSeriesList
      .map((sub) => {
        const rawSubGames = getSeriesMembers(sub.id, true);
        const scopedSubGames = libraryFilters
          ? rawSubGames.filter((g) => doesGameMatchLibraryFilters(g, libraryFilters, filterMatchCtx))
          : allowedCategoryGameIds
            ? rawSubGames.filter((g) => allowedCategoryGameIds.has(g.id))
            : rawSubGames;
        const visibleSubGames =
          libraryFilters?.visibility_mode === 'hidden'
            ? showHidden
              ? scopedSubGames.filter((g) => g.is_hidden)
              : []
            : !showHidden
              ? scopedSubGames.filter((g) => !g.is_hidden)
              : scopedSubGames;
        const allHidden = scopedSubGames.length > 0 && scopedSubGames.every((g) => g.is_hidden);
        return { sub, rawSubGames: scopedSubGames, visibleSubGames, allHidden };
      })
      .filter((entry) => {
        if (hasActiveFilterScope && entry.visibleSubGames.length === 0) {
          return false;
        }
        if (entry.rawSubGames.length > 0 && entry.visibleSubGames.length === 0 && !showHidden) {
          return false;
        }
        return true;
      })
      .sort((a, b) => {
        if (hasCustomSubOrder) {
          return (
            a.sub.sort_position - b.sub.sort_position ||
            compareNamesAZ(a.sub.name, b.sub.name)
          );
        }
        return compareNamesAZ(a.sub.name, b.sub.name);
      });
  }, [
    subSeriesList,
    getSeriesMembers,
    currentSeries?.custom_sub_order,
    libraryFilters,
    filterMatchCtx,
    allowedCategoryGameIds,
    hasActiveFilterScope,
    showHidden,
  ]);

  const buildFullSubOrder = (): string[] => {
    const hasCustomSubOrder = Boolean(currentSeries?.custom_sub_order);
    return [...subSeriesList]
      .sort((a, b) =>
        hasCustomSubOrder
          ? a.sort_position - b.sort_position || compareNamesAZ(a.name, b.name)
          : compareNamesAZ(a.name, b.name)
      )
      .map((s) => s.id);
  };

  const moveSubSeriesOrder = (draggedId: string, targetId: string) => {
    if (!currentSeries || draggedId === targetId) return;
    const ids = buildFullSubOrder();
    const fromIdx = ids.indexOf(draggedId);
    const toIdx = ids.indexOf(targetId);
    if (fromIdx === -1 || toIdx === -1 || fromIdx === toIdx) return;
    const [moved] = ids.splice(fromIdx, 1);
    ids.splice(toIdx, 0, moved);
    void reorderSubSeries(currentSeries.id, ids);
  };

  const shiftSubSeries = (subId: string, delta: -1 | 1) => {
    if (!currentSeries) return;
    const visibleIds = visibleSubSeriesEntries.map((e) => e.sub.id);
    const idx = visibleIds.indexOf(subId);
    const nextIdx = idx + delta;
    if (idx === -1 || nextIdx < 0 || nextIdx >= visibleIds.length) return;
    moveSubSeriesOrder(subId, visibleIds[nextIdx]);
  };

  const activeSort: HubSortOption = localSortOverride ?? currentSeries?.sort_mode ?? 'release_date';

  const sortGames = useCallback((list: Game[]): Game[] => {
    const copy = [...list];
    if (!currentSeries) return copy;
    if (activeSort === 'recently_played') {
      return copy.sort((a, b) => {
        const ta = a.last_played_at ? new Date(a.last_played_at).getTime() : Number.NaN;
        const tb = b.last_played_at ? new Date(b.last_played_at).getTime() : Number.NaN;
        const aValid = Number.isFinite(ta);
        const bValid = Number.isFinite(tb);
        if (aValid && bValid && ta !== tb) return tb - ta;
        if (aValid && !bValid) return -1;
        if (!aValid && bValid) return 1;
        return compareNamesAZ(a.sort_title || a.title, b.sort_title || b.title);
      });
    }
    if (activeSort === 'custom') {
      return copy.sort((a, b) => a.series_position - b.series_position);
    }
    if (activeSort === 'release_date') {
      return copy.sort((a, b) => {
        const isoA = a.release_date ? parseDDMMYYYYToIso(a.release_date) : null;
        const isoB = b.release_date ? parseDDMMYYYYToIso(b.release_date) : null;
        const ta = isoA ? new Date(`${isoA}T00:00:00Z`).getTime() : Number.NaN;
        const tb = isoB ? new Date(`${isoB}T00:00:00Z`).getTime() : Number.NaN;
        const aValid = Number.isFinite(ta);
        const bValid = Number.isFinite(tb);
        if (aValid && bValid && ta !== tb) return ta - tb;
        if (aValid && !bValid) return -1;
        if (!aValid && bValid) return 1;
        return compareNamesAZ(a.sort_title || a.title, b.sort_title || b.title);
      });
    }
    return copy.sort((a, b) => compareNamesAZ(a.sort_title || a.title, b.sort_title || b.title));
  }, [currentSeries, activeSort]);

  const mainGames = useMemo(
    () => (currentSeries ? sortGames(directMembers) : []),
    [currentSeries, sortGames, directMembers]
  );

  const visibleGameKeys = useMemo(() => {
    if (!currentSeries) return [];
    const keys: string[] = [];
    for (const g of mainGames) keys.push(`game:${g.id}`);
    for (const { sub, visibleSubGames } of visibleSubSeriesEntries) {
      if (collapsedSubs[sub.id]) continue;
      const subGames = sortGames(visibleSubGames);
      for (const g of subGames) keys.push(`game:${g.id}`);
    }
    return keys;
  }, [currentSeries, visibleSubSeriesEntries, collapsedSubs, mainGames, sortGames]);

  const selectedGameIds = useMemo(
    () => selectedKeys.filter((k) => k.startsWith('game:')).map((k) => k.slice(5)),
    [selectedKeys]
  );

  useEffect(() => {
    if (!currentSeries) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (activeModal.type !== 'none' || settingsModalOpen || removeConfirm !== null) return;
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
        selectAllKeys(visibleGameKeys);
      } else if (e.key === 'Delete' && selectedGameIds.length > 0) {
        e.preventDefault();
        requestRemoveGames(selectedGameIds);
      } else if (e.key === 'Escape') {
        if (e.defaultPrevented) return;
        if (selectedKeys.length > 0 && !contextMenu) {
          clearSelection();
        }
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [
    currentSeries,
    activeModal.type,
    settingsModalOpen,
    removeConfirm,
    contextMenu,
    selectedKeys.length,
    selectedGameIds,
    visibleGameKeys,
    selectAllKeys,
    clearSelection,
    requestRemoveGames,
  ]);

  // Clear selection on plain left-click outside cards, context menu, and bulk action bar
  useEffect(() => {
    if (
      !currentSeries ||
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
  }, [
    currentSeries,
    selectedKeys.length,
    activeModal.type,
    settingsModalOpen,
    removeConfirm,
    clearSelection,
  ]);

  if (!currentSeries) {
    return (
      <div className="flex flex-1 flex-col items-center justify-center gap-4 bg-[#0E1015] p-8 text-center">
        <p className="text-sm text-slate-400">Collection not found.</p>
        <button
          type="button"
          onClick={() => {
            if (canGoBack) goBack();
            else navigateSeriesList();
          }}
          className="inline-flex items-center gap-1.5 rounded-none border border-white/15 bg-[#161B26] px-3.5 py-1.5 text-xs font-medium text-slate-100 transition-colors hover:border-[#06C8C8]/60 hover:text-white"
        >
          <ArrowLeft className="h-3.5 w-3.5 text-[#2DD4BF]" />
          <span>{canGoBack ? 'Back' : 'Collections'}</span>
        </button>
      </div>
    );
  }

  const completedCount = allMembers.filter((g) => g.completion_status === 'completed').length;
  const progressPct = allMembers.length > 0 ? Math.round((completedCount / allMembers.length) * 100) : 0;
  const displaySeriesName = toSmartTitleCase(currentSeries.name) || currentSeries.name;
  const heroSrc = resolvedHeroPath ? toAssetUrl(resolvedHeroPath) : undefined;
  const logoSrc = currentSeries.logo_path ? toAssetUrl(currentSeries.logo_path) : undefined;

  const handleSortChange = (mode: HubSortOption) => {
    if (mode === 'recently_played') {
      setLocalSortOverride('recently_played');
      return;
    }
    setLocalSortOverride(null);
    void updateSeries({ ...currentSeries, sort_mode: mode });
  };

  const handleGameDropOnTarget = (targetSeriesId: string, targetGameId?: string) => {
    if (!draggedGameId) return;
    if (draggedGameId === targetGameId) {
      setDraggedGameId(null);
      return;
    }
    const targetMembers =
      targetSeriesId === currentSeries.id
        ? rawDirectMembers
        : getSeriesMembers(targetSeriesId, false);
    const belongsToTarget = targetMembers.some((g) => g.id === draggedGameId);
    if (!belongsToTarget) {
      void moveGamesToSeries([draggedGameId], targetSeriesId);
    } else if (targetGameId) {
      if (localSortOverride !== null) setLocalSortOverride(null);
      const displayedOrderIds =
        targetSeriesId === currentSeries.id
          ? mainGames.map((g) => g.id)
          : (() => {
              const entry = visibleSubSeriesEntries.find((e) => e.sub.id === targetSeriesId);
              return entry ? sortGames(entry.visibleSubGames).map((g) => g.id) : undefined;
            })();
      void reorderGameInSeries(targetSeriesId, draggedGameId, targetGameId, displayedOrderIds);
    }
    setDraggedGameId(null);
  };

  return (
    <div
      ref={scrollContainerRef}
      onScroll={(e) => {
        const top = e.currentTarget.scrollTop;
        viewScrollTopRef.current = top;
        setShowBackToTop(top > 360);
      }}
      className="relative flex-1 overflow-y-auto bg-[#0E1015] select-none"
      onClick={() => {
        if (selectedKeys.length > 0) clearSelection();
      }}
    >
      {/* Hero Header (integrated breadcrumb + translucent controls over hero, no separate bar above) */}
      <div className="relative overflow-hidden border-b border-white/[0.06]">
        {heroSrc && failedHeroSrc !== heroSrc ? (
          <>
            <img
              src={heroSrc}
              alt=""
              onError={() => setFailedHeroSrc(heroSrc)}
              className="pointer-events-none absolute inset-0 h-full w-full object-cover object-center opacity-50"
            />
            <div className="pointer-events-none absolute inset-0 bg-gradient-to-t from-[#0E1015] via-[#0E1015]/60 to-[#0E1015]/35" />
            <div className="pointer-events-none absolute inset-0 bg-gradient-to-r from-[#0E1015] via-[#0E1015]/65 to-[#0E1015]/20" />
          </>
        ) : (
          <div className="pointer-events-none absolute inset-0 bg-gradient-to-br from-[#161E2E] via-[#10141E] to-[#0E1015]" />
        )}

        {/* Top overlay row: breadcrumb + translucent sharp 0px controls */}
        <div className="relative z-10 flex flex-wrap items-center justify-between gap-3 px-7 pt-4">
          <div className="flex flex-wrap items-center gap-2 text-xs">
            <button
              type="button"
              onClick={() => {
                if (hasActiveFilterScope) {
                  navigateLibrary();
                } else {
                  navigateSeriesList();
                }
              }}
              className="inline-flex items-center gap-1.5 rounded-none border border-white/12 bg-[#0E1015]/60 px-2.5 py-1 font-medium text-slate-100 backdrop-blur-sm transition-colors hover:border-white/25 hover:bg-[#161B26]/80"
            >
              <ArrowLeft className="h-3.5 w-3.5 text-[#2DD4BF]" />
              <span>
                {hasActiveFilterScope ? (activeCategory ? activeCategory.name : 'Library') : 'Collections'}
              </span>
            </button>
            <span className="text-slate-500">/</span>
            {parentSeries && (
              <>
                <button
                  type="button"
                  onClick={() =>
                    navigateSeriesHub(parentSeries.id, categoryId, libraryFilters, showHidden)
                  }
                  className="rounded-none border border-white/10 bg-[#0E1015]/45 px-2 py-1 text-slate-200 backdrop-blur-sm transition-colors hover:border-white/25 hover:text-white"
                >
                  {toSmartTitleCase(parentSeries.name) || parentSeries.name}
                </button>
                <span className="text-slate-500">/</span>
              </>
            )}
            <span className="font-semibold text-slate-100">{displaySeriesName}</span>

            {hasActiveFilterScope && (
              <>
                {activeFilterLabels.map((label, idx) => (
                  <span
                    key={`${idx}-${label}`}
                    className="rounded-none border border-white/12 bg-[#0E1015]/60 px-2 py-0.5 text-[11px] font-medium text-slate-300 backdrop-blur-sm"
                  >
                    {label}
                  </span>
                ))}
                <button
                  type="button"
                  onClick={() => clearSeriesHubCategory()}
                  className="rounded-none border border-[#06C8C8]/45 bg-[#06C8C8]/15 px-2 py-0.5 text-[11px] font-medium text-[#2DD4BF] backdrop-blur-sm transition-colors hover:bg-[#06C8C8]/25"
                >
                  Show all games
                </button>
              </>
            )}
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              onClick={() => setShowHidden((prev) => !prev)}
              className={`flex h-8 items-center gap-1.5 rounded-none border px-2.5 text-xs font-medium backdrop-blur-sm transition-colors ${
                showHidden
                  ? 'border-[#06C8C8]/60 bg-[#06C8C8]/18 text-[#2DD4BF]'
                  : 'border-white/12 bg-[#0E1015]/60 text-slate-200 hover:border-white/25 hover:bg-[#161B26]/80'
              }`}
              title="Show hidden games and sub-collections"
            >
              {showHidden ? <Eye className="h-3.5 w-3.5" /> : <EyeOff className="h-3.5 w-3.5" />}
              <span>Show Hidden</span>
            </button>

            {!parentSeries && (
              <button
                type="button"
                onClick={() =>
                  setActiveModal({ type: 'create_sub_series', parentSeriesId: currentSeries.id })
                }
                className="flex h-8 items-center gap-1.5 rounded-none border border-white/12 bg-[#0E1015]/60 px-2.5 text-xs font-medium text-slate-100 backdrop-blur-sm transition-colors hover:border-[#06C8C8]/50 hover:bg-[#161B26]/80"
              >
                <Plus className="h-3.5 w-3.5" />
                <span>Sub-Collection</span>
              </button>
            )}

            <button
              type="button"
              onClick={() => setActiveModal({ type: 'edit_series', seriesId: currentSeries.id })}
              className="flex h-8 items-center gap-1.5 rounded-none border border-white/12 bg-[#0E1015]/60 px-2.5 text-xs font-medium text-slate-100 backdrop-blur-sm transition-colors hover:border-[#06C8C8]/50 hover:bg-[#161B26]/80"
            >
              <Pencil className="h-3.5 w-3.5" />
              <span>Edit</span>
            </button>

            <label className="relative flex h-8 items-center rounded-none border border-white/12 bg-[#0E1015]/60 px-2.5 text-xs text-slate-100 backdrop-blur-sm transition-colors hover:border-white/25">
              <span className="mr-1.5 text-slate-400">Sort:</span>
              <select
                value={activeSort}
                onChange={(e) => handleSortChange(e.target.value as HubSortOption)}
                className="cursor-pointer appearance-none bg-transparent pr-5 text-xs font-medium text-slate-100 outline-none"
              >
                <option value="chronological" className="bg-[#161B26]">Numbered / Chronological</option>
                <option value="release_date" className="bg-[#161B26]">Release Date</option>
                <option value="recently_played" className="bg-[#161B26]">Recently Played</option>
                <option value="custom" className="bg-[#161B26]">Custom Order</option>
              </select>
              <ChevronDown className="pointer-events-none absolute right-2 h-3.5 w-3.5 text-slate-400" />
            </label>
          </div>
        </div>

        {/* Hero main content: stacked drop-target poster + Title/Clear Logo + Overview + Completion bar */}
        <div className="relative z-10 flex flex-col gap-6 px-7 pt-6 pb-8 sm:flex-row sm:items-end">
          <CollectionDropPoster
            seriesId={currentSeries.id}
            name={displaySeriesName}
            posterPath={currentSeries.poster_path}
            fallbackPosters={fallbackPosters}
          />

          <div className="min-w-0 flex-1 pb-1">
            {logoSrc && !logoFailed ? (
              <img
                src={logoSrc}
                alt={displaySeriesName}
                onError={() => setLogoFailed(true)}
                className="mb-2.5 max-h-11 w-auto max-w-full object-contain object-left"
              />
            ) : (
              <h1 className="mb-2 text-3xl font-extrabold tracking-tight text-white">
                {displaySeriesName}
              </h1>
            )}

            {currentSeries.overview && (
              <p className="mb-4 max-w-2xl text-xs leading-relaxed text-slate-300">
                {currentSeries.overview}
              </p>
            )}

            <div className="flex flex-wrap items-center gap-x-2.5 gap-y-1 text-xs text-slate-300">
              <span>
                <strong className="text-white">{completedCount} / {allMembers.length}</strong> Completed
              </span>
              <span className="text-slate-600">·</span>
              <span className="font-medium text-[#2DD4BF]">{progressPct}%</span>
            </div>

            <div className="mt-2 h-1.5 w-72 max-w-full overflow-hidden rounded-none bg-white/12">
              <div
                className="h-full rounded-none bg-[#06C8C8] transition-all duration-300"
                style={{ width: `${progressPct}%` }}
              />
            </div>
          </div>
        </div>
      </div>

      {/* Content Sections */}
      <div className="space-y-8 px-6 py-6">
        {/* Main Series Games */}
        {mainGames.length === 0 && visibleSubSeriesEntries.length > 0 ? (
          draggedGameId !== null && (
            <section
              onDragOver={(e) => e.preventDefault()}
              onDrop={() => {
                if (draggedGameId && !rawDirectMembers.some((g) => g.id === draggedGameId)) {
                  void moveGamesToSeries([draggedGameId], currentSeries.id);
                }
                setDraggedGameId(null);
              }}
              className="rounded-none border border-dashed border-[#06C8C8]/50 bg-[#06C8C8]/6 px-4 py-3 text-center text-xs font-medium text-[#2DD4BF]"
            >
              Drop game here to move into {displaySeriesName}
            </section>
          )
        ) : (
          <section
            onDragOver={(e) => e.preventDefault()}
            onDrop={() => {
              if (draggedGameId && !rawDirectMembers.some((g) => g.id === draggedGameId)) {
                void moveGamesToSeries([draggedGameId], currentSeries.id);
              }
              setDraggedGameId(null);
            }}
          >
            <div className="mb-3 flex items-center justify-between gap-2">
              <h2 className="text-[13px] font-semibold text-slate-200">
                {displaySeriesName} — {mainGames.length} game{mainGames.length === 1 ? '' : 's'}
              </h2>
              <span className="text-[11px] text-slate-500">
                Drag cards to reorder or drop onto a Sub-Collection
              </span>
            </div>

            {mainGames.length === 0 ? (
              <div className="rounded-none border border-dashed border-white/10 p-10 text-center text-xs text-slate-500">
                {hasActiveFilterScope && rawDirectMembers.length > 0 ? (
                  <>
                    <p className="text-slate-300">No games in this collection match the active filters.</p>
                    <button
                      type="button"
                      onClick={() => clearSeriesHubCategory()}
                      className="mt-3 rounded-none border border-[#06C8C8]/45 bg-[#06C8C8]/15 px-3 py-1 text-[11px] font-medium text-[#2DD4BF] transition-colors hover:bg-[#06C8C8]/25"
                    >
                      Show all games
                    </button>
                  </>
                ) : !showHidden && rawDirectMembers.some((g) => g.is_hidden) ? (
                  <>
                    <p className="text-slate-300">All games directly in this collection are hidden.</p>
                    <button
                      type="button"
                      onClick={() => setShowHidden(true)}
                      className="mt-3 inline-flex items-center gap-1.5 rounded-none border border-[#06C8C8]/45 bg-[#06C8C8]/15 px-3 py-1 text-[11px] font-medium text-[#2DD4BF] transition-colors hover:bg-[#06C8C8]/25"
                    >
                      <Eye className="h-3 w-3" />
                      Show Hidden
                    </button>
                  </>
                ) : (
                  'No games directly in this collection yet. Drag games here or use Edit Game → Collection.'
                )}
              </div>
            ) : (
              <div
                className="grid"
                style={{
                  gridTemplateColumns: `repeat(${cols}, minmax(0, 1fr))`,
                  gap: `${gap}px`,
                }}
              >
                {mainGames.map((game) => {
                  const key = `game:${game.id}`;
                  const selected = selectedKeys.includes(key);
                  return (
                    <GamePosterCard
                      key={game.id}
                      game={game}
                      installed={isGameInstalled(game)}
                      selected={selected}
                      subtitle={extractYear(game.release_date)}
                      draggable
                      onDragStart={(e) => {
                        if (e.button !== 0 && e.buttons !== 1) {
                          e.preventDefault();
                          return;
                        }
                        setDraggedGameId(game.id);
                      }}
                      onDragOver={(e) => e.preventDefault()}
                      onDrop={(e) => {
                        e.stopPropagation();
                        handleGameDropOnTarget(currentSeries.id, game.id);
                      }}
                      onClick={(e) => {
                        e.stopPropagation();
                        if (e.ctrlKey || e.metaKey || e.shiftKey) {
                          toggleSelectKey(key, {
                            ctrl: e.ctrlKey || e.metaKey,
                            shift: e.shiftKey,
                            visibleKeys: visibleGameKeys,
                          });
                        } else if (selectedKeys.length > 0) {
                          clearSelection();
                        } else {
                          navigateGameDetail(game.id);
                        }
                      }}
                      onContextMenu={(e) => {
                        e.preventDefault();
                        e.stopPropagation();
                        openContextMenu(e.clientX, e.clientY, game.id);
                      }}
                      onPlay={() =>
                        void (isGameInstalled(game) ? launchGame(game.id) : installGame(game.id))
                      }
                      onPlaySource={(sourceId) => void launchGame(game.id, sourceId)}
                      onInstallSource={(sourceId) => void installGame(game.id, sourceId)}
                      onEdit={() => setActiveModal({ type: 'edit_game', gameId: game.id })}
                    />
                  );
                })}
              </div>
            )}
          </section>
        )}

        {/* Inline Sections Mode for Sub-Collections */}
        {visibleSubSeriesEntries.length > 0 &&
          visibleSubSeriesEntries.map(({ sub, visibleSubGames }, subIdx) => {
            const subGames = sortGames(visibleSubGames);
            const collapsed = collapsedSubs[sub.id] ?? false;
            const subDisplayName = toSmartTitleCase(sub.name) || sub.name;
            return (
              <section
                key={sub.id}
                onDragOver={(e) => e.preventDefault()}
                onDrop={() => {
                  if (draggedSubId && draggedSubId !== sub.id) {
                    moveSubSeriesOrder(draggedSubId, sub.id);
                    setDraggedSubId(null);
                  } else if (draggedGameId) {
                    if (!(gamesBySeriesId.get(sub.id) ?? []).some((g) => g.id === draggedGameId)) {
                      void moveGamesToSeries([draggedGameId], sub.id);
                    }
                    setDraggedGameId(null);
                  }
                }}
              >
                <div
                  className="mb-3 flex items-center justify-between"
                  draggable
                  onDragStart={(e) => {
                    if (e.button !== 0 && e.buttons !== 1) {
                      e.preventDefault();
                      return;
                    }
                    setDraggedSubId(sub.id);
                    setDraggedGameId(null);
                  }}
                  onDragEnd={() => setDraggedSubId(null)}
                  onDragOver={(e) => e.preventDefault()}
                  onDrop={(e) => {
                    if (draggedSubId && draggedSubId !== sub.id) {
                      e.stopPropagation();
                      moveSubSeriesOrder(draggedSubId, sub.id);
                    } else if (draggedGameId) {
                      e.stopPropagation();
                      if (!(gamesBySeriesId.get(sub.id) ?? []).some((g) => g.id === draggedGameId)) {
                        void moveGamesToSeries([draggedGameId], sub.id);
                      }
                      setDraggedGameId(null);
                    }
                    setDraggedSubId(null);
                  }}
                >
                  <button
                    type="button"
                    onClick={() =>
                      setCollapsedSubs((prev) => ({ ...prev, [sub.id]: !collapsed }))
                    }
                    className="flex items-center gap-2 text-[13px] font-semibold text-slate-200 hover:text-white"
                  >
                    {collapsed ? (
                      <ChevronRight className="h-4 w-4 text-[#06C8C8]" />
                    ) : (
                      <ChevronDown className="h-4 w-4 text-[#06C8C8]" />
                    )}
                    <span>
                      {subDisplayName} — {subGames.length} game{subGames.length === 1 ? '' : 's'}
                    </span>
                  </button>
                  <div className="flex items-center gap-1">
                    {visibleSubSeriesEntries.length > 1 && (
                      <>
                        <button
                          type="button"
                          disabled={subIdx === 0}
                          onClick={() => shiftSubSeries(sub.id, -1)}
                          title="Move sub-collection up"
                          className="rounded-none border border-white/10 bg-[#161B26] p-1 text-slate-300 hover:border-[#06C8C8]/50 hover:text-[#2DD4BF] disabled:cursor-not-allowed disabled:opacity-35"
                        >
                          <ArrowUp className="h-3 w-3" />
                        </button>
                        <button
                          type="button"
                          disabled={subIdx === visibleSubSeriesEntries.length - 1}
                          onClick={() => shiftSubSeries(sub.id, 1)}
                          title="Move sub-collection down"
                          className="rounded-none border border-white/10 bg-[#161B26] p-1 text-slate-300 hover:border-[#06C8C8]/50 hover:text-[#2DD4BF] disabled:cursor-not-allowed disabled:opacity-35"
                        >
                          <ArrowDown className="h-3 w-3" />
                        </button>
                      </>
                    )}
                    <button
                      type="button"
                      disabled={unmergingSubId !== null}
                      onClick={() => {
                        if (unmergingSubId !== null) return;
                        setUnmergingSubId(sub.id);
                        void unmergeSubSeries(sub.id).finally(() => {
                          setUnmergingSubId((curr) => (curr === sub.id ? null : curr));
                        });
                      }}
                      className="rounded-none border border-white/10 bg-[#161B26] px-2.5 py-1 text-[11px] text-slate-300 hover:border-[#06C8C8]/50 hover:text-[#2DD4BF] disabled:cursor-not-allowed disabled:opacity-45"
                    >
                      {unmergingSubId === sub.id ? 'Unmerging...' : 'Unmerge'}
                    </button>
                  </div>
                </div>
                {!collapsed && (
                  <div
                    className="grid"
                    style={{
                      gridTemplateColumns: `repeat(${cols}, minmax(0, 1fr))`,
                      gap: `${gap}px`,
                    }}
                  >
                    {subGames.map((game) => {
                      const key = `game:${game.id}`;
                      const selected = selectedKeys.includes(key);
                      return (
                        <GamePosterCard
                          key={game.id}
                          game={game}
                          installed={isGameInstalled(game)}
                          selected={selected}
                          subtitle={extractYear(game.release_date)}
                          draggable
                          onDragStart={(e) => {
                            if (e.button !== 0 && e.buttons !== 1) {
                              e.preventDefault();
                              return;
                            }
                            setDraggedGameId(game.id);
                          }}
                          onDragOver={(e) => e.preventDefault()}
                          onDrop={(e) => {
                            if (draggedGameId !== null) {
                              e.stopPropagation();
                              handleGameDropOnTarget(sub.id, game.id);
                            }
                          }}
                          onClick={(e) => {
                            e.stopPropagation();
                            if (e.ctrlKey || e.metaKey || e.shiftKey) {
                              toggleSelectKey(key, {
                                ctrl: e.ctrlKey || e.metaKey,
                                shift: e.shiftKey,
                                visibleKeys: visibleGameKeys,
                              });
                            } else if (selectedKeys.length > 0) {
                              clearSelection();
                            } else {
                              navigateGameDetail(game.id);
                            }
                          }}
                          onContextMenu={(e) => {
                            e.preventDefault();
                            e.stopPropagation();
                            openContextMenu(e.clientX, e.clientY, game.id);
                          }}
                          onPlay={() =>
                            void (isGameInstalled(game) ? launchGame(game.id) : installGame(game.id))
                          }
                          onPlaySource={(sourceId) => void launchGame(game.id, sourceId)}
                          onInstallSource={(sourceId) => void installGame(game.id, sourceId)}
                          onEdit={() => setActiveModal({ type: 'edit_game', gameId: game.id })}
                        />
                      );
                    })}
                  </div>
                )}
              </section>
            );
          })}
      </div>

      <BackToTopButton
        visible={showBackToTop}
        onClick={() => scrollContainerRef.current?.scrollTo({ top: 0, behavior: 'smooth' })}
      />
    </div>
  );
}
