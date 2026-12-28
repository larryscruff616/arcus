import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import {
  ArrowDown,
  ArrowLeft,
  ArrowUp,
  ChevronDown,
  ChevronRight,
  Eye,
  EyeOff,
  LayoutGrid,
  List,
  Pencil,
  Plus,
} from 'lucide-react';
import { useArcusCore, useArcusContextMenu } from '../store/ArcusStore';
import { toAssetUrl } from '../lib/artwork';
import type { Game, SeriesSortMode } from '../types/arcus';
import { compareNamesAZ, extractYear } from '../lib/format';
import { GamePosterCard, SeriesPosterCard } from '../components/PosterCard';

export function SeriesListView() {
  const {
    series,
    viewScrollTopRef,
    pendingViewScrollRestore,
    clearPendingViewScrollRestore,
    isGameInstalled,
    getSeriesMembers,
    navigateSeriesHub,
    setActiveModal,
  } = useArcusCore();
  const { openSeriesContextMenu } = useArcusContextMenu();
  const [showHidden, setShowHidden] = useState(false);
  const scrollContainerRef = useRef<HTMLDivElement>(null);

  useLayoutEffect(() => {
    const el = scrollContainerRef.current;
    if (!el) return;
    if (pendingViewScrollRestore?.view === 'series') {
      const target = Math.max(0, pendingViewScrollRestore.scrollTop);
      el.scrollTop = target;
      viewScrollTopRef.current = target;
      clearPendingViewScrollRestore();
      requestAnimationFrame(() => {
        if (scrollContainerRef.current) {
          scrollContainerRef.current.scrollTop = target;
          viewScrollTopRef.current = target;
        }
      });
      return;
    }
    viewScrollTopRef.current = el.scrollTop;
  }, [pendingViewScrollRestore, clearPendingViewScrollRestore, viewScrollTopRef]);

  useEffect(() => {
    const el = scrollContainerRef.current;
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

  const visibleSeriesEntries = useMemo(() => {
    return series
      .filter((s) => s.parent_series_id === null)
      .sort((a, b) => compareNamesAZ(a.name, b.name))
      .map((s) => {
        const rawMembers = getSeriesMembers(s.id, true);
        const visibleMembers = showHidden
          ? rawMembers
          : rawMembers.filter((g) => !g.is_hidden);
        const allHidden = rawMembers.length > 0 && rawMembers.every((g) => g.is_hidden);
        return { s, rawMembers, visibleMembers, allHidden };
      })
      .filter((entry) => {
        if (!showHidden && entry.visibleMembers.length < 2) {
          return false;
        }
        return true;
      });
  }, [series, showHidden, getSeriesMembers]);

  return (
    <div
      ref={scrollContainerRef}
      onScroll={(e) => {
        viewScrollTopRef.current = e.currentTarget.scrollTop;
      }}
      className="flex-1 overflow-y-auto bg-[#0E1015] px-7 py-6"
    >
      <div className="mb-6 flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-xl font-bold tracking-tight text-slate-100">Collections</h1>
          <p className="mt-1 text-xs text-slate-400">
            {visibleSeriesEntries.length} collection hub{visibleSeriesEntries.length === 1 ? '' : 's'} with franchise-grouped games and customizable sub-collections.
          </p>
        </div>
        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={() => setShowHidden((prev) => !prev)}
            className={`flex items-center gap-1.5 rounded-lg border px-2.5 py-2 text-xs font-medium transition-colors ${
              showHidden
                ? 'border-[#06C8C8]/60 bg-[#06C8C8]/14 text-[#2DD4BF]'
                : 'border-white/10 bg-[#161B26] text-slate-400 hover:text-slate-200'
            }`}
            title="Show hidden games and collections"
          >
            {showHidden ? <Eye className="h-3.5 w-3.5" /> : <EyeOff className="h-3.5 w-3.5" />}
            Show Hidden
          </button>
          <button
            type="button"
            onClick={() => setActiveModal({ type: 'create_sub_series', parentSeriesId: '' })}
            className="flex items-center gap-1.5 rounded-lg bg-[#06C8C8] px-3.5 py-2 text-xs font-semibold text-[#081214] hover:bg-[#1ADADA]"
          >
            <Plus className="h-3.5 w-3.5" />
            New Collection
          </button>
        </div>
      </div>

      {visibleSeriesEntries.length === 0 ? (
        <div className="flex h-64 items-center justify-center rounded-xl border border-dashed border-white/10 p-8 text-center">
          <div>
            <p className="text-sm font-semibold text-slate-200">No Collections Yet</p>
            <p className="mt-1 text-xs text-slate-500">
              Sync a store to auto-group franchises, or create a collection manually.
            </p>
          </div>
        </div>
      ) : (
        <div className="grid grid-cols-2 gap-5 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6">
          {visibleSeriesEntries.map(({ s, visibleMembers, allHidden }) => (
            <SeriesPosterCard
              key={s.id}
              seriesItem={s}
              posters={visibleMembers.map((m) => m.poster_path).filter(Boolean) as string[]}
              badgeText={String(visibleMembers.length)}
              subtitle={`${visibleMembers.length} game${visibleMembers.length === 1 ? '' : 's'}`}
              installed={visibleMembers.some((m) => isGameInstalled(m))}
              isHidden={allHidden}
              memberGames={visibleMembers}
              onClick={() => navigateSeriesHub(s.id)}
              onContextMenu={(e) => {
                e.preventDefault();
                e.stopPropagation();
                openSeriesContextMenu(e.clientX, e.clientY, s.id);
              }}
            />
          ))}
        </div>
      )}
    </div>
  );
}

export function SeriesHubView({
  seriesId,
  categoryId,
}: {
  seriesId: string;
  categoryId?: string | null;
}) {
  const {
    series,
    categories,
    selectedKeys,
    activeModal,
    removeConfirm,
    viewScrollTopRef,
    pendingViewScrollRestore,
    clearPendingViewScrollRestore,
    getCategoryGames,
    getSeriesMembers,
    getSubSeries,
    isGameInstalled,
    requestRemoveGames,
    goBack,
    navigateLibrary,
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
  const { contextMenu, openContextMenu, openSeriesContextMenu } = useArcusContextMenu();
  const [showHidden, setShowHidden] = useState(false);

  useEffect(() => {
    setShowHidden(false);
  }, [seriesId]);

  const scrollContainerRef = useRef<HTMLDivElement>(null);
  const prevSeriesIdRef = useRef<string | null>(null);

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
      clearPendingViewScrollRestore();
      requestAnimationFrame(() => {
        if (scrollContainerRef.current) {
          scrollContainerRef.current.scrollTop = target;
          viewScrollTopRef.current = target;
        }
      });
      return;
    }
    if (prevSeriesIdRef.current !== seriesId) {
      prevSeriesIdRef.current = seriesId;
      el.scrollTop = 0;
      viewScrollTopRef.current = 0;
    }
  }, [seriesId, pendingViewScrollRestore, clearPendingViewScrollRestore, viewScrollTopRef]);
  const currentSeries = series.find((s) => s.id === seriesId);
  const parentSeries = currentSeries?.parent_series_id
    ? series.find((s) => s.id === currentSeries.parent_series_id)
    : null;
  const activeCategory = categoryId
    ? categories.find((c) => c.id === categoryId) ?? null
    : null;

  const allowedCategoryGameIds = useMemo<Set<string> | null>(
    () => (categoryId ? new Set(getCategoryGames(categoryId).map((g) => g.id)) : null),
    [categoryId, getCategoryGames]
  );

  useEffect(() => {
    const el = scrollContainerRef.current;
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
  }, [currentSeries]);

  const [draggedGameId, setDraggedGameId] = useState<string | null>(null);
  const [draggedSubId, setDraggedSubId] = useState<string | null>(null);
  const [collapsedSubs, setCollapsedSubs] = useState<Record<string, boolean>>({});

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
  const allMembers = useMemo(() => {
    const pool = allowedCategoryGameIds
      ? rawAllMembers.filter((g) => allowedCategoryGameIds.has(g.id))
      : rawAllMembers;
    return showHidden ? pool : pool.filter((g) => !g.is_hidden);
  }, [rawAllMembers, allowedCategoryGameIds, showHidden]);
  const directMembers = useMemo(() => {
    const pool = allowedCategoryGameIds
      ? rawDirectMembers.filter((g) => allowedCategoryGameIds.has(g.id))
      : rawDirectMembers;
    return showHidden ? pool : pool.filter((g) => !g.is_hidden);
  }, [rawDirectMembers, allowedCategoryGameIds, showHidden]);

  const visibleSubSeriesEntries = useMemo(() => {
    const isCustom = currentSeries?.sort_mode === 'custom';
    return subSeriesList
      .map((sub) => {
        const rawSubGames = getSeriesMembers(sub.id, false);
        const scopedSubGames = allowedCategoryGameIds
          ? rawSubGames.filter((g) => allowedCategoryGameIds.has(g.id))
          : rawSubGames;
        const visibleSubGames = showHidden
          ? scopedSubGames
          : scopedSubGames.filter((g) => !g.is_hidden);
        const allHidden = scopedSubGames.length > 0 && scopedSubGames.every((g) => g.is_hidden);
        return { sub, rawSubGames: scopedSubGames, visibleSubGames, allHidden };
      })
      .filter((entry) => {
        if (allowedCategoryGameIds && entry.visibleSubGames.length === 0) {
          return false;
        }
        if (entry.rawSubGames.length > 0 && entry.visibleSubGames.length === 0 && !showHidden) {
          return false;
        }
        return true;
      })
      .sort((a, b) => {
        if (isCustom) {
          return (
            a.sub.sort_position - b.sub.sort_position ||
            compareNamesAZ(a.sub.name, b.sub.name)
          );
        }
        return compareNamesAZ(a.sub.name, b.sub.name);
      });
  }, [
    subSeriesList,
    currentSeries?.sort_mode,
    getSeriesMembers,
    allowedCategoryGameIds,
    showHidden,
  ]);

  const buildFullSubOrder = (): string[] => {
    const visibleIds = visibleSubSeriesEntries.map((e) => e.sub.id);
    const visibleSet = new Set(visibleIds);
    const hiddenRest = [...subSeriesList]
      .filter((s) => !visibleSet.has(s.id))
      .sort((a, b) => a.sort_position - b.sort_position || compareNamesAZ(a.name, b.name))
      .map((s) => s.id);
    return [...visibleIds, ...hiddenRest];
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

  const sortGames = (list: Game[]): Game[] => {
    const copy = [...list];
    if (!currentSeries) return copy;
    if (currentSeries.sort_mode === 'custom') {
      return copy.sort((a, b) => a.series_position - b.series_position);
    }
    if (currentSeries.sort_mode === 'release_date') {
      return copy.sort((a, b) => (a.release_date ?? '').localeCompare(b.release_date ?? ''));
    }
    return copy.sort((a, b) => a.sort_title.localeCompare(b.sort_title));
  };

  const mainGames = currentSeries ? sortGames(directMembers) : [];

  const visibleGameKeys = useMemo(() => {
    if (!currentSeries) return [];
    const keys: string[] = [];
    for (const g of mainGames) keys.push(`game:${g.id}`);
    if (currentSeries.display_mode === 'sections') {
      for (const { sub, visibleSubGames } of visibleSubSeriesEntries) {
        if (collapsedSubs[sub.id]) continue;
        const subGames = sortGames(visibleSubGames);
        for (const g of subGames) keys.push(`game:${g.id}`);
      }
    }
    return keys;
  }, [currentSeries, visibleSubSeriesEntries, collapsedSubs, mainGames]);

  const selectedGameIds = useMemo(
    () => selectedKeys.filter((k) => k.startsWith('game:')).map((k) => k.slice(5)),
    [selectedKeys]
  );

  useEffect(() => {
    if (!currentSeries) return;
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
        selectAllKeys(visibleGameKeys);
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
    currentSeries,
    activeModal.type,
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
    if (!currentSeries || selectedKeys.length === 0 || activeModal.type !== 'none' || removeConfirm !== null) {
      return;
    }
    const onMouseDown = (e: MouseEvent) => {
      if (activeModal.type !== 'none' || removeConfirm !== null) return;
      if (e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey) return;
      if (
        !(e.target instanceof Element) ||
        !e.target.closest('[data-bulk-action-bar], [data-context-menu], [data-selectable-card]')
      ) {
        clearSelection();
      }
    };
    window.addEventListener('mousedown', onMouseDown);
    return () => window.removeEventListener('mousedown', onMouseDown);
  }, [currentSeries, selectedKeys.length, activeModal.type, removeConfirm, clearSelection]);

  if (!currentSeries) {
    return (
      <div className="flex flex-1 items-center justify-center bg-[#0E1015] text-sm text-slate-400">
        Collection not found.
      </div>
    );
  }

  const completedCount = allMembers.filter((g) => g.completion_status === 'completed').length;
  const progressPct = allMembers.length > 0 ? Math.round((completedCount / allMembers.length) * 100) : 0;

  const handleSortChange = (mode: SeriesSortMode) => {
    void updateSeries({ ...currentSeries, sort_mode: mode });
  };

  const handleDisplayMode = (mode: 'cards' | 'sections') => {
    void updateSeries({ ...currentSeries, display_mode: mode });
  };

  return (
    <div
      ref={scrollContainerRef}
      onScroll={(e) => {
        viewScrollTopRef.current = e.currentTarget.scrollTop;
      }}
      className="flex-1 overflow-y-auto bg-[#0E1015] select-none"
      onClick={() => {
        if (selectedKeys.length > 0) clearSelection();
      }}
    >
      {/* Top Action / Breadcrumb Bar */}
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-white/[0.05] px-7 py-3">
        <div className="flex flex-wrap items-center gap-2 text-sm">
          {activeCategory ? (
            <button
              type="button"
              onClick={() => goBack()}
              className="flex items-center gap-1.5 text-[#2DD4BF] transition-colors hover:text-[#5EEAD4]"
            >
              <ArrowLeft className="h-4 w-4" />
              {activeCategory.name}
            </button>
          ) : (
            <button
              type="button"
              onClick={() => navigateLibrary()}
              className="flex items-center gap-1.5 text-[#2DD4BF] transition-colors hover:text-[#5EEAD4]"
            >
              <ArrowLeft className="h-4 w-4" />
              Library
            </button>
          )}
          <span className="text-slate-600">/</span>
          {parentSeries && (
            <>
              <button
                type="button"
                onClick={() => navigateSeriesHub(parentSeries.id, categoryId)}
                className="text-slate-300 hover:text-white"
              >
                {parentSeries.name}
              </button>
              <span className="text-slate-600">/</span>
            </>
          )}
          <span className="font-semibold text-slate-100">{currentSeries.name}</span>
          {activeCategory && (
            <button
              type="button"
              onClick={() => clearSeriesHubCategory()}
              className="ml-2 rounded-full border border-[#06C8C8]/40 bg-[#06C8C8]/12 px-2.5 py-0.5 text-[11px] font-medium text-[#2DD4BF] transition-colors hover:border-[#06C8C8]/70 hover:bg-[#06C8C8]/20"
            >
              Show all games
            </button>
          )}
        </div>

        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={() => setShowHidden((prev) => !prev)}
            className={`flex items-center gap-1.5 rounded-lg border px-2.5 py-1.5 text-xs font-medium transition-colors ${
              showHidden
                ? 'border-[#06C8C8]/60 bg-[#06C8C8]/14 text-[#2DD4BF]'
                : 'border-white/10 bg-[#161B26] text-slate-400 hover:text-slate-200'
            }`}
            title="Show hidden games and sub-collections"
          >
            {showHidden ? <Eye className="h-3.5 w-3.5" /> : <EyeOff className="h-3.5 w-3.5" />}
            Show Hidden
          </button>

          {!parentSeries && (
            <button
              type="button"
              onClick={() =>
                setActiveModal({ type: 'create_sub_series', parentSeriesId: currentSeries.id })
              }
              className="flex items-center gap-1.5 rounded-lg border border-white/10 bg-[#161B26] px-3 py-1.5 text-xs font-medium text-slate-200 hover:border-[#06C8C8]/50"
            >
              <Plus className="h-3.5 w-3.5" />
              New Sub-Collection
            </button>
          )}

          <button
            type="button"
            onClick={() => setActiveModal({ type: 'edit_series', seriesId: currentSeries.id })}
            className="flex items-center gap-1.5 rounded-lg border border-white/10 bg-[#161B26] px-3 py-1.5 text-xs font-medium text-slate-200 hover:border-[#06C8C8]/50"
          >
            <Pencil className="h-3.5 w-3.5" />
            Edit Collection
          </button>

          {/* [Cards | Sections] toggle */}
          {!parentSeries && (
            <div className="flex overflow-hidden rounded-lg border border-white/10 bg-[#161B26] p-0.5">
              <button
                type="button"
                onClick={() => handleDisplayMode('cards')}
                className={`flex items-center gap-1 rounded-md px-2.5 py-1 text-xs font-medium transition-colors ${
                  currentSeries.display_mode === 'cards'
                    ? 'bg-white/10 text-white'
                    : 'text-slate-400 hover:text-slate-200'
                }`}
              >
                <LayoutGrid className="h-3.5 w-3.5" />
                Cards
              </button>
              <button
                type="button"
                onClick={() => handleDisplayMode('sections')}
                className={`flex items-center gap-1 rounded-md px-2.5 py-1 text-xs font-medium transition-colors ${
                  currentSeries.display_mode === 'sections'
                    ? 'bg-white/10 text-white'
                    : 'text-slate-400 hover:text-slate-200'
                }`}
              >
                <List className="h-3.5 w-3.5" />
                Sections
              </button>
            </div>
          )}
        </div>
      </div>

      {/* Hero Header (dark gradient when no custom hero set) */}
      <div className="relative overflow-hidden border-b border-white/[0.06]">
        {currentSeries.hero_path ? (
          <>
            <img
              src={toAssetUrl(currentSeries.hero_path)}
              alt=""
              className="absolute inset-0 h-full w-full object-cover opacity-55"
            />
            <div className="absolute inset-0 bg-gradient-to-r from-[#0E1015] via-[#0E1015]/80 to-[#0E1015]/30" />
            <div className="absolute inset-0 bg-gradient-to-t from-[#0E1015] via-transparent to-transparent" />
          </>
        ) : (
          <div className="absolute inset-0 bg-gradient-to-br from-[#161E2E] via-[#10141E] to-[#0E1015]" />
        )}

        <div className="relative z-10 flex flex-wrap items-end justify-between gap-6 px-7 py-8">
          <div className="max-w-2xl">
            {currentSeries.logo_path ? (
              <img
                src={toAssetUrl(currentSeries.logo_path)}
                alt={currentSeries.name}
                className="mb-3 max-h-16 w-auto object-contain"
              />
            ) : (
              <h1 className="mb-2 text-3xl font-extrabold tracking-tight text-white">
                {currentSeries.name}
              </h1>
            )}

            <div className="flex flex-wrap items-center gap-x-2.5 gap-y-1 text-xs text-slate-300">
              <span>
                <strong className="text-white">{allMembers.length}</strong> Games
              </span>
              <span className="text-slate-600">•</span>
              <span>
                <strong className="text-white">
                  {completedCount} / {allMembers.length}
                </strong>{' '}
                Completed
              </span>
            </div>

            <div className="mt-3 h-1.5 w-72 overflow-hidden rounded-full bg-white/10">
              <div
                className="h-full rounded-full bg-[#06C8C8] shadow-[0_0_10px_rgba(6,200,200,0.6)] transition-all duration-300"
                style={{ width: `${progressPct}%` }}
              />
            </div>

            {currentSeries.overview && (
              <p className="mt-3 max-w-xl text-xs leading-relaxed text-slate-400">
                {currentSeries.overview}
              </p>
            )}
          </div>

          <label className="flex items-center gap-2 rounded-lg border border-white/10 bg-[#161B26]/90 px-3 py-1.5 text-xs text-slate-200 backdrop-blur">
            <span className="text-slate-400">Sort:</span>
            <select
              value={currentSeries.sort_mode}
              onChange={(e) => handleSortChange(e.target.value as SeriesSortMode)}
              className="bg-transparent text-xs font-medium text-slate-100 outline-none"
            >
              <option value="chronological" className="bg-[#161B26]">Numbered / Release Date</option>
              <option value="release_date" className="bg-[#161B26]">Release Date</option>
              <option value="custom" className="bg-[#161B26]">Custom Order</option>
            </select>
          </label>
        </div>
      </div>

      {/* Content Sections */}
      <div className="space-y-8 px-7 py-6">
        {/* Main Collection / Current Group Games */}
        <section
          onDragOver={(e) => e.preventDefault()}
          onDrop={() => {
            if (draggedGameId && !mainGames.some((g) => g.id === draggedGameId)) {
              void moveGamesToSeries([draggedGameId], currentSeries.id);
              setDraggedGameId(null);
            }
          }}
        >
          <div className="mb-3 flex items-center justify-between">
            <h2 className="text-[11px] font-semibold tracking-[0.14em] text-slate-400 uppercase">
              {parentSeries ? currentSeries.name : 'Main Collection'} — {mainGames.length} game
              {mainGames.length === 1 ? '' : 's'}
            </h2>
            <span className="text-[11px] text-slate-500">
              Drag cards to reorder or drop onto a Sub-Collection
            </span>
          </div>

          {mainGames.length === 0 ? (
            <div className="rounded-xl border border-dashed border-white/10 p-10 text-center text-xs text-slate-500">
              No games directly in this group yet. Drag games here or use Edit Game → Collection & Categories.
            </div>
          ) : (
            <div className="grid grid-cols-2 gap-5 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6">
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
                      if (draggedGameId && draggedGameId !== game.id) {
                        void reorderGameInSeries(currentSeries.id, draggedGameId, game.id);
                      }
                      setDraggedGameId(null);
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
                    onEdit={() => setActiveModal({ type: 'edit_game', gameId: game.id })}
                  />
                );
              })}
            </div>
          )}
        </section>

        {/* Sub-Collections */}
        {visibleSubSeriesEntries.length > 0 && currentSeries.display_mode === 'cards' && (
          <section>
            <div className="mb-3 flex items-center justify-between">
              <h2 className="text-[11px] font-semibold tracking-[0.14em] text-slate-400 uppercase">
                Sub-Collections
              </h2>
              {visibleSubSeriesEntries.length > 1 && (
                <span className="text-[11px] text-slate-500">
                  Drag sub-collections to set custom order
                </span>
              )}
            </div>
            <div className="grid grid-cols-2 gap-5 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6">
              {visibleSubSeriesEntries.map(({ sub, visibleSubGames, allHidden }) => (
                <SeriesPosterCard
                  key={sub.id}
                  seriesItem={sub}
                  posters={visibleSubGames.map((g) => g.poster_path).filter(Boolean) as string[]}
                  badgeText={String(visibleSubGames.length)}
                  subtitle={`${visibleSubGames.length} game${visibleSubGames.length === 1 ? '' : 's'} • Sub-collection`}
                  installed={visibleSubGames.some((g) => isGameInstalled(g))}
                  isHidden={allHidden}
                  memberGames={visibleSubGames}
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
                  onClick={() => navigateSeriesHub(sub.id, categoryId)}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    e.stopPropagation();
                    openSeriesContextMenu(e.clientX, e.clientY, sub.id);
                  }}
                  onUnmerge={() => void unmergeSubSeries(sub.id)}
                  onDragOver={(e) => e.preventDefault()}
                  onDrop={() => {
                    if (draggedSubId) {
                      if (draggedSubId !== sub.id) {
                        moveSubSeriesOrder(draggedSubId, sub.id);
                      }
                      setDraggedSubId(null);
                    } else if (draggedGameId) {
                      void moveGamesToSeries([draggedGameId], sub.id);
                      setDraggedGameId(null);
                    }
                  }}
                />
              ))}
            </div>
          </section>
        )}

        {/* Inline Sections Mode for Sub-Collections */}
        {visibleSubSeriesEntries.length > 0 &&
          currentSeries.display_mode === 'sections' &&
          visibleSubSeriesEntries.map(({ sub, visibleSubGames }, subIdx) => {
            const subGames = sortGames(visibleSubGames);
            const collapsed = collapsedSubs[sub.id] ?? false;
            return (
              <section key={sub.id}>
                <div
                  className="mb-3 flex items-center justify-between rounded-lg"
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
                  onDrop={() => {
                    if (draggedSubId && draggedSubId !== sub.id) {
                      moveSubSeriesOrder(draggedSubId, sub.id);
                    }
                    setDraggedSubId(null);
                  }}
                >
                  <button
                    type="button"
                    onClick={() =>
                      setCollapsedSubs((prev) => ({ ...prev, [sub.id]: !collapsed }))
                    }
                    className="flex items-center gap-2 text-[11px] font-semibold tracking-[0.14em] text-slate-300 uppercase hover:text-white"
                  >
                    {collapsed ? (
                      <ChevronRight className="h-4 w-4 text-[#06C8C8]" />
                    ) : (
                      <ChevronDown className="h-4 w-4 text-[#06C8C8]" />
                    )}
                    {sub.name} — {subGames.length} games
                  </button>
                  <div className="flex items-center gap-1">
                    {visibleSubSeriesEntries.length > 1 && (
                      <>
                        <button
                          type="button"
                          disabled={subIdx === 0}
                          onClick={() => shiftSubSeries(sub.id, -1)}
                          title="Move sub-collection up"
                          className="rounded-md border border-white/10 bg-[#161B26] p-1 text-slate-300 hover:border-[#06C8C8]/50 hover:text-[#2DD4BF] disabled:cursor-not-allowed disabled:opacity-35"
                        >
                          <ArrowUp className="h-3 w-3" />
                        </button>
                        <button
                          type="button"
                          disabled={subIdx === visibleSubSeriesEntries.length - 1}
                          onClick={() => shiftSubSeries(sub.id, 1)}
                          title="Move sub-collection down"
                          className="rounded-md border border-white/10 bg-[#161B26] p-1 text-slate-300 hover:border-[#06C8C8]/50 hover:text-[#2DD4BF] disabled:cursor-not-allowed disabled:opacity-35"
                        >
                          <ArrowDown className="h-3 w-3" />
                        </button>
                      </>
                    )}
                    <button
                      type="button"
                      onClick={() => void unmergeSubSeries(sub.id)}
                      className="rounded-lg border border-white/10 bg-[#161B26] px-2.5 py-1 text-[11px] text-slate-300 hover:border-[#06C8C8]/50 hover:text-[#2DD4BF]"
                    >
                      Unmerge
                    </button>
                  </div>
                </div>
                {!collapsed && (
                  <div className="grid grid-cols-2 gap-5 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6">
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
                          onDrop={() => {
                            if (draggedGameId) {
                              if (draggedGameId !== game.id) {
                                void reorderGameInSeries(sub.id, draggedGameId, game.id);
                              }
                              setDraggedGameId(null);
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
    </div>
  );
}
