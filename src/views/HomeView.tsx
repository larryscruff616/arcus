import { useLayoutEffect, useMemo, useRef } from 'react';
import { ChevronRight } from 'lucide-react';
import { useArcus } from '../store/ArcusStore';
import { extractYear, formatRelativeDate } from '../lib/format';
import { GamePosterCard } from '../components/PosterCard';

export function HomeView() {
  const {
    games,
    isGameInstalled,
    viewScrollTopRef,
    pendingViewScrollRestore,
    clearPendingViewScrollRestore,
    navigateGameDetail,
    navigateLibrary,
    updateFilters,
    launchGame,
    installGame,
    openContextMenu,
    setActiveModal,
  } = useArcus();
  const scrollContainerRef = useRef<HTMLDivElement>(null);

  useLayoutEffect(() => {
    const el = scrollContainerRef.current;
    if (!el) return;
    if (pendingViewScrollRestore?.view === 'home') {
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

  const continuePlaying = useMemo(
    () =>
      [...games]
        .filter((g) => !g.is_hidden && g.completion_status === 'playing')
        .sort((a, b) => {
          const aTime = a.last_played_at ?? a.added_at;
          const bTime = b.last_played_at ?? b.added_at;
          return bTime.localeCompare(aTime);
        }),
    [games]
  );

  const recentlyPlayed = useMemo(
    () =>
      [...games]
        .filter((g) => !g.is_hidden && Boolean(g.last_played_at))
        .sort((a, b) => (b.last_played_at ?? '').localeCompare(a.last_played_at ?? ''))
        .slice(0, 12),
    [games]
  );

  const recentlyAdded = useMemo(
    () =>
      [...games]
        .filter((g) => !g.is_hidden)
        .sort((a, b) => b.added_at.localeCompare(a.added_at))
        .slice(0, 12),
    [games]
  );

  const hasAnyShelf =
    continuePlaying.length > 0 || recentlyPlayed.length > 0 || recentlyAdded.length > 0;

  if (!hasAnyShelf) {
    return (
      <div className="flex flex-1 items-center justify-center bg-[#0E1015] p-8 text-center">
        <div className="arcus-card max-w-md p-8">
          <h2 className="text-base font-semibold text-slate-100">Nothing on Home Yet</h2>
          <p className="mt-2 text-xs text-slate-400">
            Sync a store, add a manual game, or mark a game as Playing to populate your Home shelves.
          </p>
          <button
            type="button"
            onClick={() => navigateLibrary()}
            className="mt-4 rounded-lg bg-[#06C8C8] px-4 py-1.5 text-xs font-semibold text-[#081214] hover:bg-[#1ADADA]"
          >
            Go to Library
          </button>
        </div>
      </div>
    );
  }

  return (
    <div
      ref={scrollContainerRef}
      onScroll={(e) => {
        viewScrollTopRef.current = e.currentTarget.scrollTop;
      }}
      className="flex-1 overflow-y-auto bg-[#0E1015] px-8 py-7 pb-10"
    >
      <div className="space-y-8">
        {/* Continue Playing */}
        {continuePlaying.length > 0 && (
          <section>
            <div className="mb-3 flex items-center justify-between">
              <h2 className="text-sm font-semibold text-slate-100">Continue Playing</h2>
              <span className="text-xs text-slate-500">{continuePlaying.length}</span>
            </div>
            <div className="arcus-no-scrollbar flex gap-4 overflow-x-auto pb-2">
              {continuePlaying.map((g) => (
                <div key={g.id} className="w-40 shrink-0">
                  <GamePosterCard
                    game={g}
                    installed={isGameInstalled(g)}
                    subtitle={
                      g.last_played_at
                        ? formatRelativeDate(g.last_played_at)
                        : extractYear(g.release_date)
                    }
                    onClick={() => navigateGameDetail(g.id)}
                    onContextMenu={(e) => {
                      e.preventDefault();
                      openContextMenu(e.clientX, e.clientY, g.id);
                    }}
                    onPlay={() => void (isGameInstalled(g) ? launchGame(g.id) : installGame(g.id))}
                    onEdit={() => setActiveModal({ type: 'edit_game', gameId: g.id })}
                  />
                </div>
              ))}
            </div>
          </section>
        )}

        {/* Recently Played */}
        {recentlyPlayed.length > 0 && (
          <section>
            <div className="mb-3 flex items-center justify-between">
              <h2 className="text-sm font-semibold text-slate-100">Recently Played</h2>
            </div>
            <div className="arcus-no-scrollbar flex gap-4 overflow-x-auto pb-2">
              {recentlyPlayed.map((g) => (
                <div key={g.id} className="w-40 shrink-0">
                  <GamePosterCard
                    game={g}
                    installed={isGameInstalled(g)}
                    subtitle={formatRelativeDate(g.last_played_at)}
                    onClick={() => navigateGameDetail(g.id)}
                    onContextMenu={(e) => {
                      e.preventDefault();
                      openContextMenu(e.clientX, e.clientY, g.id);
                    }}
                    onPlay={() => void (isGameInstalled(g) ? launchGame(g.id) : installGame(g.id))}
                    onEdit={() => setActiveModal({ type: 'edit_game', gameId: g.id })}
                  />
                </div>
              ))}
            </div>
          </section>
        )}

        {/* Recently Added */}
        {recentlyAdded.length > 0 && (
          <section>
            <div className="mb-3 flex items-center justify-between">
              <h2 className="text-sm font-semibold text-slate-100">Recently Added</h2>
              <button
                type="button"
                onClick={() => {
                  navigateLibrary();
                  updateFilters({ sort_by: 'recently_added' });
                }}
                className="flex items-center gap-0.5 text-xs text-[#2DD4BF] hover:text-[#5EEAD4]"
              >
                See all <ChevronRight className="h-3.5 w-3.5" />
              </button>
            </div>
            <div className="arcus-no-scrollbar flex gap-4 overflow-x-auto pb-2">
              {recentlyAdded.map((g) => (
                <div key={g.id} className="w-40 shrink-0">
                  <GamePosterCard
                    game={g}
                    installed={isGameInstalled(g)}
                    subtitle={extractYear(g.release_date)}
                    onClick={() => navigateGameDetail(g.id)}
                    onContextMenu={(e) => {
                      e.preventDefault();
                      openContextMenu(e.clientX, e.clientY, g.id);
                    }}
                    onPlay={() => void (isGameInstalled(g) ? launchGame(g.id) : installGame(g.id))}
                    onEdit={() => setActiveModal({ type: 'edit_game', gameId: g.id })}
                  />
                </div>
              ))}
            </div>
          </section>
        )}
      </div>
    </div>
  );
}
