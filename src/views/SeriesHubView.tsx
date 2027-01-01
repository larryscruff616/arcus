import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import type { CSSProperties, DragEvent, RefObject } from 'react';
import { ArrowDown, ArrowLeft, ArrowUp, ChevronDown, ChevronRight, Eye, EyeOff, Pencil, Plus } from 'lucide-react';
import { useArcusCore, useArcusContextMenu, useCollectionDropHover } from '../store/ArcusStore';
import { toAssetUrl } from '../lib/artwork';
import type { Game, LibraryFilterState, Series, SeriesSortMode } from '../types/arcus';
import {
  DEFAULT_GENERATIONS, compareNamesAZ, describeActiveLibraryFilters, doesGameMatchLibraryFilters,
  extractYear, hasActiveLibraryFilters, parseDDMMYYYYToIso, toSmartTitleCase,
} from '../lib/format';
import { GamePosterCard, SeriesPosterCard } from '../components/PosterCard';

type HubSortOption = SeriesSortMode | 'recently_played';
const EMPTY_SERIES: Series[] = [];
const HERO_BTN = 'flex h-8 items-center gap-1.5 rounded-none border border-white/12 bg-[#0E1015]/60 px-2.5 text-xs font-medium text-slate-100 backdrop-blur-sm transition-colors hover:border-[#06C8C8]/50 hover:bg-[#161B26]/80';
const ICON_BTN = 'rounded-none border border-white/10 bg-[#161B26] p-1 text-slate-300 hover:border-[#06C8C8]/50 hover:text-[#2DD4BF] disabled:cursor-not-allowed disabled:opacity-35';
const FILTER_PILL_BTN = 'rounded-none border border-[#06C8C8]/45 bg-[#06C8C8]/15 text-[11px] font-medium text-[#2DD4BF] transition-colors hover:bg-[#06C8C8]/25';

export function groupBy<T>(items: T[], keyOf: (item: T) => string | null | undefined): Map<string, T[]> {
  const map = new Map<string, T[]>();
  for (const item of items) {
    const key = keyOf(item);
    if (!key) continue;
    const list = map.get(key);
    if (list) list.push(item); else map.set(key, [item]);
  }
  return map;
}

export function collectSeriesGames(
  rootId: string,
  includeSub: boolean,
  gamesBySeriesId: Map<string, Game[]>,
  childrenByParentId: Map<string, Series[]>
): Game[] {
  if (!includeSub) return gamesBySeriesId.get(rootId) ?? [];
  const visited = new Set<string>(), queue = [rootId], out: Game[] = [];
  while (queue.length > 0) {
    const cur = queue.shift()!;
    if (visited.has(cur)) continue;
    visited.add(cur);
    const direct = gamesBySeriesId.get(cur);
    if (direct) out.push(...direct);
    for (const c of childrenByParentId.get(cur) ?? []) if (!visited.has(c.id)) queue.push(c.id);
  }
  return out;
}

export function parseReleaseTs(raw?: string | null): number | null {
  const iso = raw ? parseDDMMYYYYToIso(raw) : null;
  const n = iso ? new Date(`${iso}T00:00:00Z`).getTime() : Number.NaN;
  return Number.isFinite(n) ? n : null;
}

export function attachShiftWheel(el: HTMLDivElement): () => void {
  const onWheel = (e: WheelEvent) => {
    if (!e.shiftKey) return;
    e.preventDefault();
    el.scrollTop += (e.deltaY !== 0 ? e.deltaY : e.deltaX) * (e.deltaMode === 1 ? 32 : e.deltaMode === 2 ? el.clientHeight : 1);
  };
  el.addEventListener('wheel', onWheel, { passive: false });
  return () => el.removeEventListener('wheel', onWheel);
}

export function useOutsideClickClearSelection(active: boolean, clearSelection: () => void) {
  useEffect(() => {
    if (!active) return;
    const onMouseDown = (e: MouseEvent) => {
      if (e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey) return;
      if (!(e.target instanceof Element) || !e.target.closest('[data-bulk-action-bar], [data-context-menu], [data-selectable-card], [data-collection-play-menu], [data-game-play-menu]')) clearSelection();
    };
    window.addEventListener('mousedown', onMouseDown);
    return () => window.removeEventListener('mousedown', onMouseDown);
  }, [active, clearSelection]);
}

const sortSubSeriesList = (list: Series[], customOrder: boolean) =>
  [...list].sort((a, b) => (customOrder ? a.sort_position - b.sort_position : 0) || compareNamesAZ(a.name, b.name));

const gameCountLabel = (n: number) => `${n} game${n === 1 ? '' : 's'}`;

function useResponsiveGrid(ref: RefObject<HTMLDivElement | null>, posterZoom: number, depKey?: unknown) {
  const [width, setWidth] = useState(() => ref.current?.clientWidth || 1100);
  useLayoutEffect(() => {
    const el = ref.current;
    if (el && el.clientWidth >= 100) setWidth(Math.max(320, el.clientWidth));
  }, [depKey]);
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(() => { if (el.clientWidth >= 100 && !document.hidden) setWidth(Math.max(320, el.clientWidth)); });
    ro.observe(el);
    return () => ro.disconnect();
  }, [depKey]);
  const gap = posterZoom < 110 ? 10 : posterZoom < 150 ? 14 : 18;
  const cols = Math.max(2, Math.floor((Math.max(240, width - 48) + gap) / (posterZoom + gap)));
  return { gridStyle: { gridTemplateColumns: `repeat(${cols}, minmax(0, 1fr))`, gap: `${gap}px` } as CSSProperties };
}

interface ScrollRestoreArgs {
  scrollContainerRef: RefObject<HTMLDivElement | null>; view: 'series' | 'series_hub'; seriesId?: string;
  viewScrollTopRef: RefObject<number>; pendingViewScrollRestore: { view: string; seriesId?: string | null; scrollTop: number } | null;
  clearPendingViewScrollRestore: () => void; shiftWheelDep?: unknown;
}

function useScrollRestoreAndShiftWheel({
  scrollContainerRef, view, seriesId, viewScrollTopRef, pendingViewScrollRestore, clearPendingViewScrollRestore, shiftWheelDep,
}: ScrollRestoreArgs) {
  const [showBackToTop, setShowBackToTop] = useState(false);
  const prevSeriesIdRef = useRef<string | null>(null);
  const syncTop = useCallback((top: number) => { viewScrollTopRef.current = top; setShowBackToTop(top > 360); }, [viewScrollTopRef]);

  useLayoutEffect(() => {
    const el = scrollContainerRef.current;
    if (!el) return;
    const matchesPending = pendingViewScrollRestore?.view === view && (view === 'series' || pendingViewScrollRestore.seriesId === seriesId);
    if (matchesPending && pendingViewScrollRestore) {
      if (seriesId !== undefined) prevSeriesIdRef.current = seriesId;
      const target = Math.max(0, pendingViewScrollRestore.scrollTop);
      el.scrollTop = target;
      syncTop(target);
      const raf = requestAnimationFrame(() => {
        if (scrollContainerRef.current) { scrollContainerRef.current.scrollTop = target; syncTop(target); }
        clearPendingViewScrollRestore();
      });
      return () => cancelAnimationFrame(raf);
    }
    if (view === 'series_hub' && seriesId !== undefined && prevSeriesIdRef.current !== seriesId) {
      prevSeriesIdRef.current = seriesId; el.scrollTop = 0; syncTop(0);
    } else if (view === 'series') syncTop(el.scrollTop);
  }, [view, seriesId, pendingViewScrollRestore, clearPendingViewScrollRestore, syncTop]);

  useEffect(() => {
    const el = scrollContainerRef.current;
    return el ? attachShiftWheel(el) : undefined;
  }, [shiftWheelDep]);

  return { showBackToTop, onScroll: syncTop };
}

interface SelectionArgs {
  enabled: boolean; selectedKeys: string[]; visibleKeys: string[]; removableGameIds: string[];
  modalOpen: boolean; contextMenuOpen: boolean; selectAllKeys: (keys: string[]) => void;
  clearSelection: () => void; requestRemoveGames: (gameIds: string[]) => void;
}

function useSelectionInteractions({
  enabled, selectedKeys, visibleKeys, removableGameIds, modalOpen, contextMenuOpen, selectAllKeys, clearSelection, requestRemoveGames,
}: SelectionArgs) {
  useEffect(() => {
    if (!enabled) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (modalOpen) return;
      const t = e.target as HTMLElement | null;
      if (t && (t.tagName === 'INPUT' || t.tagName === 'TEXTAREA' || t.tagName === 'SELECT' || t.isContentEditable)) return;
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'a') { e.preventDefault(); selectAllKeys(visibleKeys); }
      else if (e.key === 'Delete' && removableGameIds.length > 0) { e.preventDefault(); requestRemoveGames(removableGameIds); }
      else if (e.key === 'Escape' && !e.defaultPrevented && selectedKeys.length > 0 && !contextMenuOpen) clearSelection();
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [enabled, modalOpen, contextMenuOpen, selectedKeys.length, removableGameIds, visibleKeys, selectAllKeys, clearSelection, requestRemoveGames]);

  useOutsideClickClearSelection(enabled && selectedKeys.length > 0 && !modalOpen, clearSelection);
}

export function BackToTopButton({ visible, onClick, className = 'right-6 bottom-6' }: { visible: boolean; onClick: () => void; className?: string }) {
  if (!visible) return null;
  return (
    <button
      type="button" onClick={(e) => { e.stopPropagation(); onClick(); }} title="Back to top" aria-label="Back to top"
      className={`fixed z-30 flex h-9 w-9 items-center justify-center rounded-none border border-white/15 bg-[#161B26]/90 text-slate-200 shadow-xl backdrop-blur-sm transition-colors hover:border-[#06C8C8]/60 hover:bg-[#1E2534] hover:text-[#2DD4BF] ${className}`}
    >
      <ArrowUp className="h-4 w-4" />
    </button>
  );
}

function ShowHiddenToggle({ showHidden, onToggle, title, translucent = false }: {
  showHidden: boolean; onToggle: () => void; title: string; translucent?: boolean;
}) {
  const cls = translucent
    ? showHidden ? 'border-[#06C8C8]/60 bg-[#06C8C8]/18 text-[#2DD4BF] backdrop-blur-sm'
      : 'border-white/12 bg-[#0E1015]/60 text-slate-200 backdrop-blur-sm hover:border-white/25 hover:bg-[#161B26]/80'
    : showHidden ? 'border-[#06C8C8]/60 bg-[#06C8C8]/14 text-[#2DD4BF]'
      : 'border-white/10 bg-[#161B26] text-slate-300 hover:border-white/25 hover:text-white';
  return (
    <button type="button" onClick={onToggle} title={title} className={`flex h-8 items-center gap-1.5 rounded-none border px-2.5 text-xs font-medium transition-colors ${cls}`}>
      {showHidden ? <Eye className="h-3.5 w-3.5" /> : <EyeOff className="h-3.5 w-3.5" />}
      <span>Show Hidden</span>
    </button>
  );
}

function CollectionDropPoster({ seriesId, name, posterPath, fallbackPosters }: {
  seriesId: string; name: string; posterPath: string | null | undefined; fallbackPosters: string[];
}) {
  const { hoveredCollectionDropId } = useCollectionDropHover();
  const [failedUrls, setFailedUrls] = useState<Set<string>>(() => new Set());
  const markFailed = (url: string) => setFailedUrls((prev) => (prev.has(url) ? prev : new Set(prev).add(url)));
  const coverUrl = posterPath ? toAssetUrl(posterPath) : undefined;
  const validCoverUrl = coverUrl && !failedUrls.has(coverUrl) ? coverUrl : undefined;
  const collageUrls = useMemo(
    () => fallbackPosters.map((p) => toAssetUrl(p)).filter((u): u is string => Boolean(u) && !failedUrls.has(u!)).slice(0, 4),
    [fallbackPosters, failedUrls]
  );

  return (
    <div data-collection-drop-id={seriesId} className="relative w-40 shrink-0 pb-1.5 pr-1.5 sm:w-44">
      <div className="pointer-events-none absolute top-1.5 right-0 bottom-0 left-1.5 rounded-none border border-white/10 bg-[#1A202E]" />
      <div className="pointer-events-none absolute top-0.5 right-0.5 bottom-0.5 left-0.5 rounded-none border border-white/12 bg-[#161B26]" />
      <div className="relative aspect-[264/374] w-full overflow-hidden rounded-none border border-white/15 bg-[#161B26] shadow-2xl">
        {validCoverUrl ? (
          <img src={validCoverUrl} alt={name} onError={() => markFailed(validCoverUrl)} className="h-full w-full object-cover" />
        ) : collageUrls.length >= 2 ? (
          <div className="grid h-full w-full grid-cols-2 grid-rows-2 gap-[2px] bg-[#0E1015]">
            {[0, 1, 2, 3].map((idx) => {
              const src = collageUrls[idx % collageUrls.length];
              return <img key={`${src}-${idx}`} src={src} alt="" onError={() => markFailed(src)} className="h-full w-full object-cover" />;
            })}
          </div>
        ) : collageUrls.length > 0 ? (
          <img src={collageUrls[0]} alt={name} onError={() => markFailed(collageUrls[0])} className="h-full w-full object-cover" />
        ) : (
          <div className="flex h-full w-full items-center justify-center p-4 text-center text-sm font-semibold text-slate-300">{name}</div>
        )}
        {hoveredCollectionDropId === seriesId && (
          <div className="pointer-events-none absolute inset-0 flex items-center justify-center rounded-none border-2 border-white bg-white/28 backdrop-blur-[1px]">
            <Plus className="h-10 w-10 stroke-[2.75] text-white drop-shadow-md" />
          </div>
        )}
      </div>
    </div>
  );
}

interface HubGameGridProps {
  games: Game[]; gridStyle: CSSProperties; selectedKeys: string[]; visibleGameKeys: string[];
  isGameInstalled: (g: Game) => boolean; onDragStartGame: (gameId: string) => void; onDropGame: (targetGameId: string) => void;
  onToggleSelect: (key: string, ctrl: boolean, shift: boolean, visibleKeys: string[]) => void;
  onClearSelection: () => void; onOpenGame: (gameId: string) => void; onContextMenu: (x: number, y: number, gameId: string) => void;
  onPlayGame: (gameId: string, sourceId?: string) => void; onInstallGame: (gameId: string, sourceId?: string) => void; onEditGame: (gameId: string) => void;
}

function HubGameGrid({
  games, gridStyle, selectedKeys, visibleGameKeys, isGameInstalled, onDragStartGame, onDropGame,
  onToggleSelect, onClearSelection, onOpenGame, onContextMenu, onPlayGame, onInstallGame, onEditGame,
}: HubGameGridProps) {
  return (
    <div className="grid" style={gridStyle}>
      {games.map((game) => {
        const key = `game:${game.id}`;
        const installed = isGameInstalled(game);
        return (
          <GamePosterCard
            key={game.id} game={game} installed={installed} selected={selectedKeys.includes(key)} subtitle={extractYear(game.release_date)} draggable
            onDragStart={(e) => { if (e.button !== 0 && e.buttons !== 1) { e.preventDefault(); return; } onDragStartGame(game.id); }}
            onDragOver={(e) => e.preventDefault()} onDrop={(e) => { e.stopPropagation(); onDropGame(game.id); }}
            onClick={(e) => {
              e.stopPropagation();
              if (e.ctrlKey || e.metaKey || e.shiftKey) onToggleSelect(key, e.ctrlKey || e.metaKey, e.shiftKey, visibleGameKeys);
              else if (selectedKeys.length > 0) onClearSelection();
              else onOpenGame(game.id);
            }}
            onContextMenu={(e) => { e.preventDefault(); e.stopPropagation(); onContextMenu(e.clientX, e.clientY, game.id); }}
            onPlay={() => (installed ? onPlayGame(game.id) : onInstallGame(game.id))}
            onPlaySource={(sourceId) => onPlayGame(game.id, sourceId)} onInstallSource={(sourceId) => onInstallGame(game.id, sourceId)}
            onEdit={() => onEditGame(game.id)}
          />
        );
      })}
    </div>
  );
}

export function SeriesListView() {
  const {
    games, series, settings, selectedKeys, activeModal, settingsModalOpen, removeConfirm,
    viewScrollTopRef, pendingViewScrollRestore, clearPendingViewScrollRestore, isGameInstalled,
    seriesListShowHidden, setSeriesListShowHidden, expandSelectedGameIds, requestRemoveGames,
    navigateSeriesHub, toggleSelectKey, selectAllKeys, clearSelection, launchGame, installGame, setActiveModal,
  } = useArcusCore();
  const { contextMenu, openSeriesContextMenu } = useArcusContextMenu();
  const showHidden = seriesListShowHidden;
  const scrollContainerRef = useRef<HTMLDivElement>(null);
  const { gridStyle } = useResponsiveGrid(scrollContainerRef, settings.poster_zoom);
  const { showBackToTop, onScroll } = useScrollRestoreAndShiftWheel({ scrollContainerRef, view: 'series', viewScrollTopRef, pendingViewScrollRestore, clearPendingViewScrollRestore });

  const childrenByParentId = useMemo(() => {
    const map = groupBy(series, (s) => s.parent_series_id);
    for (const [parentId, list] of map.entries()) map.set(parentId, sortSubSeriesList(list, true));
    return map;
  }, [series]);
  const gamesBySeriesId = useMemo(() => groupBy(games, (g) => g.series_id), [games]);
  const topSeriesCount = useMemo(() => series.filter((s) => s.parent_series_id === null).length, [series]);

  const visibleSeriesEntries = useMemo(() => {
    const postersOf = (list: Game[]) => list.map((g) => g.poster_path).filter(Boolean) as string[];
    return series
      .filter((s) => s.parent_series_id === null)
      .sort((a, b) => compareNamesAZ(a.name, b.name))
      .map((s) => {
        const raw = collectSeriesGames(s.id, true, gamesBySeriesId, childrenByParentId);
        const visibleMembers = showHidden ? raw : raw.filter((g) => !g.is_hidden);
        const directPosters = postersOf(collectSeriesGames(s.id, false, gamesBySeriesId, childrenByParentId).filter((g) => showHidden || !g.is_hidden));
        return { s, visibleMembers, posters: directPosters.length > 0 ? directPosters : postersOf(visibleMembers), allHidden: raw.length > 0 && raw.every((g) => g.is_hidden) };
      })
      .filter((entry) => showHidden || !entry.allHidden);
  }, [series, gamesBySeriesId, childrenByParentId, showHidden]);

  const visibleSeriesKeys = useMemo(() => visibleSeriesEntries.map(({ s }) => `series:${s.id}`), [visibleSeriesEntries]);
  const scopedVisibleGameIds = useMemo(() => Array.from(new Set(visibleSeriesEntries.flatMap((e) => e.visibleMembers.map((g) => g.id)))), [visibleSeriesEntries]);
  const selectedSeriesGameIds = useMemo(() => expandSelectedGameIds(selectedKeys, scopedVisibleGameIds), [selectedKeys, scopedVisibleGameIds, expandSelectedGameIds]);

  useSelectionInteractions({
    enabled: true, selectedKeys, visibleKeys: visibleSeriesKeys, removableGameIds: selectedSeriesGameIds,
    modalOpen: activeModal.type !== 'none' || settingsModalOpen || removeConfirm !== null,
    contextMenuOpen: Boolean(contextMenu), selectAllKeys, clearSelection, requestRemoveGames,
  });

  return (
    <div
      ref={scrollContainerRef} onScroll={(e) => onScroll(e.currentTarget.scrollTop)} onClick={() => selectedKeys.length > 0 && clearSelection()}
      className="relative flex-1 overflow-y-auto bg-[#0E1015] px-6 py-6 select-none"
    >
      <div className="mb-6 flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-xl font-bold tracking-tight text-slate-100">Collections</h1>
          <p className="mt-1 text-xs text-slate-400">{visibleSeriesEntries.length} collection hub{visibleSeriesEntries.length === 1 ? '' : 's'}</p>
        </div>
        <div className="flex items-center gap-2">
          <ShowHiddenToggle showHidden={showHidden} onToggle={() => setSeriesListShowHidden(!showHidden)} title="Show hidden games and collections" />
          <button
            type="button" onClick={() => setActiveModal({ type: 'create_sub_series', parentSeriesId: '' })}
            className="flex h-8 items-center gap-1.5 rounded-none bg-[#06C8C8] px-3.5 text-xs font-semibold text-[#081214] transition-colors hover:bg-[#1ADADA]"
          >
            <Plus className="h-3.5 w-3.5" /> New Collection
          </button>
        </div>
      </div>

      {visibleSeriesEntries.length === 0 ? (
        <div className="flex h-64 items-center justify-center rounded-none border border-dashed border-white/10 p-8 text-center">
          <div>
            {!showHidden && topSeriesCount > 0 ? (
              <>
                <p className="text-sm font-semibold text-slate-200">All Collections Are Hidden</p>
                <p className="mt-1 text-xs text-slate-500">Enable Show Hidden to view hidden collections and their games.</p>
                <button type="button" onClick={() => setSeriesListShowHidden(true)} className="mt-4 inline-flex items-center gap-1.5 rounded-none bg-[#06C8C8] px-3.5 py-1.5 text-xs font-semibold text-[#081214] hover:bg-[#1ADADA]">
                  <Eye className="h-3.5 w-3.5" /> Show Hidden
                </button>
              </>
            ) : (
              <>
                <p className="text-sm font-semibold text-slate-200">No Collections Yet</p>
                <p className="mt-1 text-xs text-slate-500">Sync a store to auto-group franchises, or create a collection manually.</p>
              </>
            )}
          </div>
        </div>
      ) : (
        <div className="grid" style={gridStyle}>
          {visibleSeriesEntries.map(({ s, visibleMembers, posters, allHidden }) => {
            const key = `series:${s.id}`;
            return (
              <SeriesPosterCard
                key={s.id} seriesItem={s} subSeries={childrenByParentId.get(s.id) ?? EMPTY_SERIES} posters={posters}
                badgeText={String(visibleMembers.length)} subtitle={gameCountLabel(visibleMembers.length)}
                installed={visibleMembers.some((m) => isGameInstalled(m))} isHidden={allHidden} selected={selectedKeys.includes(key)}
                memberGames={visibleMembers} playMenuGames={visibleMembers} isGameInstalledFn={isGameInstalled}
                onPlayGame={(id) => void launchGame(id)} onInstallGame={(id) => void installGame(id)}
                onEdit={() => setActiveModal({ type: 'edit_series', seriesId: s.id })}
                onClick={(e) => {
                  e.stopPropagation();
                  if (e.ctrlKey || e.metaKey || e.shiftKey) toggleSelectKey(key, { ctrl: e.ctrlKey || e.metaKey, shift: e.shiftKey, visibleKeys: visibleSeriesKeys });
                  else if (selectedKeys.length > 0) clearSelection();
                  else navigateSeriesHub(s.id, undefined, showHidden);
                }}
                onContextMenu={(e) => { e.preventDefault(); e.stopPropagation(); openSeriesContextMenu(e.clientX, e.clientY, s.id); }}
              />
            );
          })}
        </div>
      )}

      <BackToTopButton visible={showBackToTop} onClick={() => scrollContainerRef.current?.scrollTo({ top: 0, behavior: 'smooth' })} />
    </div>
  );
}

export function SeriesHubView({ seriesId, libraryFilters }: { seriesId: string; libraryFilters?: LibraryFilterState | null }) {
  const {
    games, series, settings, selectedKeys, activeModal, settingsModalOpen, removeConfirm,
    viewScrollTopRef, pendingViewScrollRestore, clearPendingViewScrollRestore,
    getSeriesMembers, getSubSeries, isGameInstalled, requestRemoveGames, canGoBack, goBack,
    seriesHubShowHidden, setSeriesHubShowHidden, navigateLibrary, navigateSeriesList,
    navigateSeriesHub, clearSeriesHubFilters, navigateGameDetail, toggleSelectKey,
    selectAllKeys, clearSelection, launchGame, installGame, updateSeries, unmergeSubSeries,
    moveGamesToSeries, reorderGameInSeries, reorderSubSeries, setActiveModal,
  } = useArcusCore();
  const { contextMenu, openContextMenu } = useArcusContextMenu();
  const showHidden = seriesHubShowHidden;
  const scrollContainerRef = useRef<HTMLDivElement>(null);
  const [logoFailed, setLogoFailed] = useState(false);
  const [failedHeroSrc, setFailedHeroSrc] = useState<string | null>(null);
  const [unmergingSubId, setUnmergingSubId] = useState<string | null>(null);
  const [localSortOverride, setLocalSortOverride] = useState<'recently_played' | null>(null);
  const [draggedGameId, setDraggedGameId] = useState<string | null>(null);
  const [draggedSubId, setDraggedSubId] = useState<string | null>(null);
  const [collapsedSubs, setCollapsedSubs] = useState<Record<string, boolean>>({});

  const currentSeries = series.find((s) => s.id === seriesId);
  const gamesBySeriesId = useMemo(() => groupBy(games, (g) => g.series_id), [games]);
  const { gridStyle } = useResponsiveGrid(scrollContainerRef, settings.poster_zoom, currentSeries);
  const { showBackToTop, onScroll } = useScrollRestoreAndShiftWheel({
    scrollContainerRef, view: 'series_hub', seriesId, viewScrollTopRef, pendingViewScrollRestore, clearPendingViewScrollRestore, shiftWheelDep: currentSeries,
  });

  useEffect(() => { setLocalSortOverride(null); setLogoFailed(false); }, [seriesId]);
  useEffect(() => { setLogoFailed(false); }, [currentSeries?.logo_path]);
  useEffect(() => {
    if (!draggedGameId && !draggedSubId) return;
    const onDragEnd = () => { setDraggedGameId(null); setDraggedSubId(null); };
    window.addEventListener('dragend', onDragEnd);
    return () => window.removeEventListener('dragend', onDragEnd);
  }, [draggedGameId, draggedSubId]);

  const parentSeries = currentSeries?.parent_series_id ? series.find((s) => s.id === currentSeries.parent_series_id) : null;
  const availableGenerations = useMemo(() => (settings.generations?.length ? settings.generations : DEFAULT_GENERATIONS), [settings.generations]);
  const seriesById = useMemo(() => new Map(series.map((s) => [s.id, s])), [series]);
  const hasActiveFilterScope = Boolean(libraryFilters && hasActiveLibraryFilters(libraryFilters));
  const activeFilterLabels = useMemo(() => (libraryFilters ? describeActiveLibraryFilters(libraryFilters, availableGenerations) : []), [libraryFilters, availableGenerations]);
  const filterMatchCtx = useMemo(() => ({ isGameInstalled, availableGenerations, seriesById, ignoreHidden: true }), [isGameInstalled, availableGenerations, seriesById]);

  const scopeGames = useCallback(
    (list: Game[], requireVisibility = true): Game[] => {
      const pool = libraryFilters ? list.filter((g) => doesGameMatchLibraryFilters(g, libraryFilters, filterMatchCtx)) : list;
      if (!requireVisibility) return pool;
      if (libraryFilters?.visibility_mode === 'hidden') return showHidden ? pool.filter((g) => g.is_hidden) : [];
      return showHidden ? pool : pool.filter((g) => !g.is_hidden);
    },
    [libraryFilters, filterMatchCtx, showHidden]
  );

  const subSeriesList = useMemo(() => (currentSeries ? getSubSeries(currentSeries.id) : EMPTY_SERIES), [currentSeries, getSubSeries]);
  const rawAllMembers = useMemo(() => (currentSeries ? getSeriesMembers(currentSeries.id, true) : []), [currentSeries, getSeriesMembers]);
  const rawDirectMembers = useMemo(() => (currentSeries ? getSeriesMembers(currentSeries.id, false) : []), [currentSeries, getSeriesMembers]);
  const allMembers = useMemo(() => scopeGames(rawAllMembers), [rawAllMembers, scopeGames]);
  const directMembers = useMemo(() => scopeGames(rawDirectMembers), [rawDirectMembers, scopeGames]);

  const resolvedHeroPath = useMemo(() => {
    if (currentSeries?.hero_path) return currentSeries.hero_path;
    const vis = (list: Game[]) => (showHidden ? list : list.filter((g) => !g.is_hidden));
    return [...directMembers, ...allMembers, ...vis(rawDirectMembers), ...vis(rawAllMembers)].find((g) => g.hero_path)?.hero_path ?? null;
  }, [currentSeries?.hero_path, directMembers, allMembers, rawDirectMembers, rawAllMembers, showHidden]);

  const fallbackPosters = useMemo(() => allMembers.map((g) => g.poster_path).filter(Boolean) as string[], [allMembers]);
  const visibleSubSeriesEntries = useMemo(
    () => sortSubSeriesList(subSeriesList, Boolean(currentSeries?.custom_sub_order))
      .map((sub) => {
        const rawSubGames = scopeGames(getSeriesMembers(sub.id, true), false);
        return { sub, rawSubGames, visibleSubGames: scopeGames(rawSubGames, true) };
      })
      .filter((e) => !(hasActiveFilterScope && e.visibleSubGames.length === 0) && !(e.rawSubGames.length > 0 && e.visibleSubGames.length === 0 && !showHidden)),
    [subSeriesList, getSeriesMembers, currentSeries?.custom_sub_order, scopeGames, hasActiveFilterScope, showHidden]
  );

  const moveSubSeriesOrder = (draggedId: string, targetId: string) => {
    if (!currentSeries || draggedId === targetId) return;
    const ids = sortSubSeriesList(subSeriesList, Boolean(currentSeries.custom_sub_order)).map((s) => s.id);
    const fromIdx = ids.indexOf(draggedId), toIdx = ids.indexOf(targetId);
    if (fromIdx === -1 || toIdx === -1 || fromIdx === toIdx) return;
    const [moved] = ids.splice(fromIdx, 1);
    ids.splice(toIdx, 0, moved);
    void reorderSubSeries(currentSeries.id, ids);
  };

  const shiftSubSeries = (subId: string, delta: -1 | 1) => {
    const ids = visibleSubSeriesEntries.map((e) => e.sub.id);
    const nextIdx = ids.indexOf(subId) + delta;
    if (nextIdx >= 0 && nextIdx < ids.length && ids.indexOf(subId) !== -1) moveSubSeriesOrder(subId, ids[nextIdx]);
  };

  const activeSort: HubSortOption = localSortOverride ?? currentSeries?.sort_mode ?? 'release_date';
  const sortGames = useCallback(
    (list: Game[]): Game[] => {
      const copy = [...list];
      if (!currentSeries) return copy;
      const byTitle = (a: Game, b: Game) => compareNamesAZ(a.sort_title || a.title, b.sort_title || b.title);
      if (activeSort === 'custom') return copy.sort((a, b) => a.series_position - b.series_position);
      if (activeSort === 'recently_played' || activeSort === 'release_date') {
        const isRecent = activeSort === 'recently_played';
        const parseTs = (g: Game) => (isRecent ? (g.last_played_at ? new Date(g.last_played_at).getTime() : Number.NaN) : (parseReleaseTs(g.release_date) ?? Number.NaN));
        return copy.sort((a, b) => {
          const ta = parseTs(a), tb = parseTs(b);
          if (Number.isFinite(ta) && Number.isFinite(tb) && ta !== tb) return isRecent ? tb - ta : ta - tb;
          return Number.isFinite(ta) !== Number.isFinite(tb) ? (Number.isFinite(ta) ? -1 : 1) : byTitle(a, b);
        });
      }
      return copy.sort(byTitle);
    },
    [currentSeries, activeSort]
  );

  const mainGames = useMemo(() => (currentSeries ? sortGames(directMembers) : []), [currentSeries, sortGames, directMembers]);
  const visibleGameKeys = useMemo(() => {
    if (!currentSeries) return [];
    const keys = mainGames.map((g) => `game:${g.id}`);
    for (const { sub, visibleSubGames } of visibleSubSeriesEntries) {
      if (!collapsedSubs[sub.id]) for (const g of sortGames(visibleSubGames)) keys.push(`game:${g.id}`);
    }
    return keys;
  }, [currentSeries, visibleSubSeriesEntries, collapsedSubs, mainGames, sortGames]);
  const selectedGameIds = useMemo(() => selectedKeys.filter((k) => k.startsWith('game:')).map((k) => k.slice(5)), [selectedKeys]);

  useSelectionInteractions({
    enabled: Boolean(currentSeries), selectedKeys, visibleKeys: visibleGameKeys, removableGameIds: selectedGameIds,
    modalOpen: activeModal.type !== 'none' || settingsModalOpen || removeConfirm !== null,
    contextMenuOpen: Boolean(contextMenu), selectAllKeys, clearSelection, requestRemoveGames,
  });

  if (!currentSeries) {
    return (
      <div className="flex flex-1 flex-col items-center justify-center gap-4 bg-[#0E1015] p-8 text-center">
        <p className="text-sm text-slate-400">Collection not found.</p>
        <button
          type="button" onClick={() => (canGoBack ? goBack() : navigateSeriesList())}
          className="inline-flex items-center gap-1.5 rounded-none border border-white/15 bg-[#161B26] px-3.5 py-1.5 text-xs font-medium text-slate-100 transition-colors hover:border-[#06C8C8]/60 hover:text-white"
        >
          <ArrowLeft className="h-3.5 w-3.5 text-[#2DD4BF]" /><span>{canGoBack ? 'Back' : 'Collections'}</span>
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
    if (mode === 'recently_played') { setLocalSortOverride('recently_played'); return; }
    setLocalSortOverride(null);
    void updateSeries({ ...currentSeries, sort_mode: mode });
  };

  const handleDropIntoMain = () => {
    if (draggedGameId && !rawDirectMembers.some((g) => g.id === draggedGameId)) void moveGamesToSeries([draggedGameId], currentSeries.id);
    setDraggedGameId(null);
  };

  const handleGameDropOnTarget = (targetSeriesId: string, targetGameId?: string) => {
    if (!draggedGameId) return;
    if (draggedGameId !== targetGameId) {
      const targetMembers = targetSeriesId === currentSeries.id ? rawDirectMembers : getSeriesMembers(targetSeriesId, false);
      if (!targetMembers.some((g) => g.id === draggedGameId)) {
        void moveGamesToSeries([draggedGameId], targetSeriesId);
      } else if (targetGameId) {
        if (localSortOverride !== null) setLocalSortOverride(null);
        const entry = targetSeriesId === currentSeries.id ? null : visibleSubSeriesEntries.find((e) => e.sub.id === targetSeriesId);
        const displayedOrderIds = targetSeriesId === currentSeries.id ? mainGames.map((g) => g.id) : entry ? sortGames(entry.visibleSubGames).map((g) => g.id) : undefined;
        void reorderGameInSeries(targetSeriesId, draggedGameId, targetGameId, displayedOrderIds);
      }
    }
    setDraggedGameId(null);
  };

  const handleSubContainerDrop = (subId: string, stopProp: boolean, e: DragEvent) => {
    if (draggedSubId && draggedSubId !== subId) {
      if (stopProp) e.stopPropagation();
      moveSubSeriesOrder(draggedSubId, subId);
      setDraggedSubId(null);
    } else if (draggedGameId) {
      if (stopProp) e.stopPropagation();
      if (!(gamesBySeriesId.get(subId) ?? []).some((g) => g.id === draggedGameId)) void moveGamesToSeries([draggedGameId], subId);
      setDraggedGameId(null);
    }
    if (stopProp) setDraggedSubId(null);
  };

  const sharedGridProps = {
    gridStyle, selectedKeys, visibleGameKeys, isGameInstalled, onDragStartGame: setDraggedGameId,
    onToggleSelect: (key: string, ctrl: boolean, shift: boolean, visibleKeys: string[]) => toggleSelectKey(key, { ctrl, shift, visibleKeys }),
    onClearSelection: clearSelection, onOpenGame: navigateGameDetail, onContextMenu: openContextMenu,
    onPlayGame: (id: string, sourceId?: string) => void launchGame(id, sourceId),
    onInstallGame: (id: string, sourceId?: string) => void installGame(id, sourceId),
    onEditGame: (gameId: string) => setActiveModal({ type: 'edit_game', gameId }),
  };

  return (
    <div
      ref={scrollContainerRef} onScroll={(e) => onScroll(e.currentTarget.scrollTop)}
      className="relative flex-1 overflow-y-auto bg-[#0E1015] select-none" onClick={() => selectedKeys.length > 0 && clearSelection()}
    >
      {/* Hero Header */}
      <div className="relative overflow-hidden border-b border-white/[0.06]">
        {heroSrc && failedHeroSrc !== heroSrc ? (
          <>
            <img src={heroSrc} alt="" onError={() => setFailedHeroSrc(heroSrc)} className="pointer-events-none absolute inset-0 h-full w-full object-cover object-center opacity-50" />
            <div className="pointer-events-none absolute inset-0 bg-gradient-to-t from-[#0E1015] via-[#0E1015]/60 to-[#0E1015]/35" />
            <div className="pointer-events-none absolute inset-0 bg-gradient-to-r from-[#0E1015] via-[#0E1015]/65 to-[#0E1015]/20" />
          </>
        ) : (
          <div className="pointer-events-none absolute inset-0 bg-gradient-to-br from-[#161E2E] via-[#10141E] to-[#0E1015]" />
        )}

        <div className="relative z-10 flex flex-wrap items-center justify-between gap-3 px-7 pt-4">
          <div className="flex flex-wrap items-center gap-2 text-xs">
            <button
              type="button" onClick={() => (hasActiveFilterScope ? navigateLibrary() : navigateSeriesList())}
              className="inline-flex items-center gap-1.5 rounded-none border border-white/12 bg-[#0E1015]/60 px-2.5 py-1 font-medium text-slate-100 backdrop-blur-sm transition-colors hover:border-white/25 hover:bg-[#161B26]/80"
            >
              <ArrowLeft className="h-3.5 w-3.5 text-[#2DD4BF]" /><span>{hasActiveFilterScope ? 'Library' : 'Collections'}</span>
            </button>
            <span className="text-slate-500">/</span>
            {parentSeries && (
              <>
                <button
                  type="button" onClick={() => navigateSeriesHub(parentSeries.id, libraryFilters, showHidden)}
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
                  <span key={`${idx}-${label}`} className="rounded-none border border-white/12 bg-[#0E1015]/60 px-2 py-0.5 text-[11px] font-medium text-slate-300 backdrop-blur-sm">{label}</span>
                ))}
                <button type="button" onClick={() => clearSeriesHubFilters()} className={`${FILTER_PILL_BTN} px-2 py-0.5 backdrop-blur-sm`}>Show all games</button>
              </>
            )}
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <ShowHiddenToggle showHidden={showHidden} onToggle={() => setSeriesHubShowHidden(!showHidden)} title="Show hidden games and sub-collections" translucent />
            {!parentSeries && (
              <button type="button" onClick={() => setActiveModal({ type: 'create_sub_series', parentSeriesId: currentSeries.id })} className={HERO_BTN}>
                <Plus className="h-3.5 w-3.5" /> <span>Sub-Collection</span>
              </button>
            )}
            <button type="button" onClick={() => setActiveModal({ type: 'edit_series', seriesId: currentSeries.id })} className={HERO_BTN}>
              <Pencil className="h-3.5 w-3.5" /> <span>Edit</span>
            </button>
            <label className="relative flex h-8 items-center rounded-none border border-white/12 bg-[#0E1015]/60 px-2.5 text-xs text-slate-100 backdrop-blur-sm transition-colors hover:border-white/25">
              <span className="mr-1.5 text-slate-400">Sort:</span>
              <select value={activeSort} onChange={(e) => handleSortChange(e.target.value as HubSortOption)} className="cursor-pointer appearance-none bg-transparent pr-5 text-xs font-medium text-slate-100 outline-none">
                <option value="chronological" className="bg-[#161B26]">Numbered / Chronological</option>
                <option value="release_date" className="bg-[#161B26]">Release Date</option>
                <option value="recently_played" className="bg-[#161B26]">Recently Played</option>
                <option value="custom" className="bg-[#161B26]">Custom Order</option>
              </select>
              <ChevronDown className="pointer-events-none absolute right-2 h-3.5 w-3.5 text-slate-400" />
            </label>
          </div>
        </div>

        <div className="relative z-10 flex flex-col gap-6 px-7 pt-6 pb-8 sm:flex-row sm:items-end">
          <CollectionDropPoster seriesId={currentSeries.id} name={displaySeriesName} posterPath={currentSeries.poster_path} fallbackPosters={fallbackPosters} />
          <div className="min-w-0 flex-1 pb-1">
            {logoSrc && !logoFailed ? (
              <img src={logoSrc} alt={displaySeriesName} onError={() => setLogoFailed(true)} className="mb-2.5 max-h-11 w-auto max-w-full object-contain object-left" />
            ) : (
              <h1 className="mb-2 text-3xl font-extrabold tracking-tight text-white">{displaySeriesName}</h1>
            )}
            {currentSeries.overview && <p className="mb-4 max-w-2xl text-xs leading-relaxed text-slate-300">{currentSeries.overview}</p>}
            <div className="flex flex-wrap items-center gap-x-2.5 gap-y-1 text-xs text-slate-300">
              <span><strong className="text-white">{completedCount} / {allMembers.length}</strong> Completed</span>
              <span className="text-slate-600">·</span>
              <span className="font-medium text-[#2DD4BF]">{progressPct}%</span>
            </div>
            <div className="mt-2 h-1.5 w-72 max-w-full overflow-hidden rounded-none bg-white/12">
              <div className="h-full rounded-none bg-[#06C8C8] transition-all duration-300" style={{ width: `${progressPct}%` }} />
            </div>
          </div>
        </div>
      </div>

      {/* Content Sections */}
      <div className="space-y-8 px-6 py-6">
        {mainGames.length === 0 && visibleSubSeriesEntries.length > 0 ? (
          draggedGameId !== null && (
            <section onDragOver={(e) => e.preventDefault()} onDrop={handleDropIntoMain} className="rounded-none border border-dashed border-[#06C8C8]/50 bg-[#06C8C8]/6 px-4 py-3 text-center text-xs font-medium text-[#2DD4BF]">
              Drop game here to move into {displaySeriesName}
            </section>
          )
        ) : (
          <section onDragOver={(e) => e.preventDefault()} onDrop={handleDropIntoMain}>
            <div className="mb-3 flex items-center justify-between gap-2">
              <h2 className="text-[13px] font-semibold text-slate-200">{displaySeriesName} — {gameCountLabel(mainGames.length)}</h2>
              <span className="text-[11px] text-slate-500">Drag cards to reorder or drop onto a Sub-Collection</span>
            </div>
            {mainGames.length === 0 ? (
              <div className="rounded-none border border-dashed border-white/10 p-10 text-center text-xs text-slate-500">
                {hasActiveFilterScope && rawDirectMembers.length > 0 ? (
                  <>
                    <p className="text-slate-300">No games in this collection match the active filters.</p>
                    <button type="button" onClick={() => clearSeriesHubFilters()} className={`mt-3 ${FILTER_PILL_BTN} px-3 py-1`}>Show all games</button>
                  </>
                ) : !showHidden && rawDirectMembers.some((g) => g.is_hidden) ? (
                  <>
                    <p className="text-slate-300">All games directly in this collection are hidden.</p>
                    <button type="button" onClick={() => setSeriesHubShowHidden(true)} className={`mt-3 inline-flex items-center gap-1.5 ${FILTER_PILL_BTN} px-3 py-1`}>
                      <Eye className="h-3 w-3" /> Show Hidden
                    </button>
                  </>
                ) : (
                  'No games directly in this collection yet. Drag games here or use Edit Game → Collection.'
                )}
              </div>
            ) : (
              <HubGameGrid {...sharedGridProps} games={mainGames} onDropGame={(targetGameId) => handleGameDropOnTarget(currentSeries.id, targetGameId)} />
            )}
          </section>
        )}

        {visibleSubSeriesEntries.map(({ sub, visibleSubGames }, subIdx) => {
          const subGames = sortGames(visibleSubGames);
          const collapsed = collapsedSubs[sub.id] ?? false;
          const subDisplayName = toSmartTitleCase(sub.name) || sub.name;
          return (
            <section key={sub.id} onDragOver={(e) => e.preventDefault()} onDrop={(e) => handleSubContainerDrop(sub.id, false, e)}>
              <div
                className="mb-3 flex items-center justify-between" draggable
                onDragStart={(e) => { if (e.button !== 0 && e.buttons !== 1) { e.preventDefault(); return; } setDraggedSubId(sub.id); setDraggedGameId(null); }}
                onDragEnd={() => setDraggedSubId(null)} onDragOver={(e) => e.preventDefault()} onDrop={(e) => handleSubContainerDrop(sub.id, true, e)}
              >
                <button type="button" onClick={() => setCollapsedSubs((prev) => ({ ...prev, [sub.id]: !collapsed }))} className="flex items-center gap-2 text-[13px] font-semibold text-slate-200 hover:text-white">
                  {collapsed ? <ChevronRight className="h-4 w-4 text-[#06C8C8]" /> : <ChevronDown className="h-4 w-4 text-[#06C8C8]" />}
                  <span>{subDisplayName} — {gameCountLabel(subGames.length)}</span>
                </button>
                <div className="flex items-center gap-1">
                  {visibleSubSeriesEntries.length > 1 && (
                    <>
                      <button type="button" disabled={subIdx === 0} onClick={() => shiftSubSeries(sub.id, -1)} title="Move sub-collection up" className={ICON_BTN}><ArrowUp className="h-3 w-3" /></button>
                      <button type="button" disabled={subIdx === visibleSubSeriesEntries.length - 1} onClick={() => shiftSubSeries(sub.id, 1)} title="Move sub-collection down" className={ICON_BTN}><ArrowDown className="h-3 w-3" /></button>
                    </>
                  )}
                  <button
                    type="button" disabled={unmergingSubId !== null}
                    onClick={() => {
                      if (unmergingSubId !== null) return;
                      setUnmergingSubId(sub.id);
                      void unmergeSubSeries(sub.id).finally(() => setUnmergingSubId((curr) => (curr === sub.id ? null : curr)));
                    }}
                    className="rounded-none border border-white/10 bg-[#161B26] px-2.5 py-1 text-[11px] text-slate-300 hover:border-[#06C8C8]/50 hover:text-[#2DD4BF] disabled:cursor-not-allowed disabled:opacity-45"
                  >
                    {unmergingSubId === sub.id ? 'Unmerging...' : 'Unmerge'}
                  </button>
                </div>
              </div>
              {!collapsed && <HubGameGrid {...sharedGridProps} games={subGames} onDropGame={(targetGameId) => { if (draggedGameId !== null) handleGameDropOnTarget(sub.id, targetGameId); }} />}
            </section>
          );
        })}
      </div>

      <BackToTopButton visible={showBackToTop} onClick={() => scrollContainerRef.current?.scrollTo({ top: 0, behavior: 'smooth' })} />
    </div>
  );
}
