import { useMemo } from 'react';
import { ChevronRight, Play } from 'lucide-react';
import { useArcus } from '../store/ArcusStore';
import { extractYear, formatPlaytime } from '../lib/format';
import { GamePosterCard, SeriesPosterCard } from '../components/PosterCard';

export function HomeView() {
  const {
    games,
    series,
    categories,
    getCategoryGameCount,
    getGameCategoryIds,
    getSeriesMembers,
    isGameInstalled,
    navigateGameDetail,
    navigateSeriesHub,
    navigateSeriesList,
    navigateLibrary,
    updateFilters,
    launchGame,
    installGame,
    openContextMenu,
    setActiveModal,
  } = useArcus();

  const spotlight = useMemo(
    () =>
      [...games]
        .filter((g) => !g.is_hidden && g.hero_path)
        .sort((a, b) => (b.last_played_at ?? '').localeCompare(a.last_played_at ?? ''))[0] ?? games[0],
    [games]
  );

  const continuePlaying = useMemo(
    () =>
      [...games]
        .filter((g) => !g.is_hidden && g.last_played_at)
        .sort((a, b) => (b.last_played_at ?? '').localeCompare(a.last_played_at ?? ''))
        .slice(0, 8),
    [games]
  );

  const recentlyAdded = useMemo(
    () =>
      [...games]
        .filter((g) => !g.is_hidden)
        .sort((a, b) => b.added_at.localeCompare(a.added_at))
        .slice(0, 8),
    [games]
  );

  const topSeries = useMemo(
    () => series.filter((s) => s.parent_series_id === null).slice(0, 6),
    [series]
  );

  const pinnedCategories = useMemo(
    () => categories.filter((c) => c.pin_to_home),
    [categories]
  );

  return (
    <div className="flex-1 overflow-y-auto bg-[#0E1015] pb-10">
      {/* Hero Spotlight */}
      {spotlight && (
        <div className="relative mb-8 h-80 overflow-hidden border-b border-white/[0.06]">
          {spotlight.hero_path && (
            <img
              src={spotlight.hero_path}
              alt=""
              className="h-full w-full object-cover opacity-60"
            />
          )}
          <div className="absolute inset-0 bg-gradient-to-r from-[#0E1015] via-[#0E1015]/75 to-transparent" />
          <div className="absolute inset-0 bg-gradient-to-t from-[#0E1015] via-transparent to-transparent" />

          <div className="absolute inset-0 flex flex-col justify-end px-8 pb-8">
            <span className="mb-2 w-fit rounded-full border border-[#06C8C8]/30 bg-[#06C8C8]/14 px-2.5 py-0.5 text-[10px] font-semibold tracking-wider text-[#2DD4BF] uppercase">
              Continue Playing
            </span>
            {spotlight.logo_path ? (
              <img
                src={spotlight.logo_path}
                alt={spotlight.title}
                className="mb-2 max-h-14 w-auto self-start object-contain"
              />
            ) : (
              <h1 className="mb-2 text-3xl font-extrabold text-white">{spotlight.title}</h1>
            )}
            <p className="mb-4 max-w-lg line-clamp-2 text-xs text-slate-300">
              {spotlight.description}
            </p>
            <div className="flex items-center gap-3">
              <button
                type="button"
                onClick={() => launchGame(spotlight.id)}
                className="flex items-center gap-2 rounded-lg bg-[#06C8C8] px-5 py-2 text-xs font-bold text-[#081214] shadow-[0_0_20px_rgba(6,200,200,0.35)] hover:bg-[#1ADADA]"
              >
                <Play className="h-3.5 w-3.5 fill-current" />
                Play
              </button>
              <button
                type="button"
                onClick={() => navigateGameDetail(spotlight.id)}
                className="rounded-lg border border-white/15 bg-[#161B26]/85 px-4 py-2 text-xs font-medium text-slate-100 backdrop-blur hover:border-white/30"
              >
                Details
              </button>
              <span className="text-xs text-slate-400">
                {formatPlaytime(spotlight.total_playtime_sec)} played
              </span>
            </div>
          </div>
        </div>
      )}

      <div className="space-y-8 px-8">
        {/* Continue Playing shelf */}
        <section>
          <div className="mb-3 flex items-center justify-between">
            <h2 className="text-sm font-semibold text-slate-100">Continue Playing</h2>
            <button
              type="button"
              onClick={() => {
                navigateLibrary();
                updateFilters({ sort_by: 'recently_played' });
              }}
              className="flex items-center gap-0.5 text-xs text-[#2DD4BF] hover:text-[#5EEAD4]"
            >
              See all <ChevronRight className="h-3.5 w-3.5" />
            </button>
          </div>
          <div className="arcus-no-scrollbar flex gap-4 overflow-x-auto pb-2">
            {continuePlaying.map((g) => (
              <div key={g.id} className="w-40 shrink-0">
                <GamePosterCard
                  game={g}
                  installed={isGameInstalled(g)}
                  subtitle={formatPlaytime(g.total_playtime_sec)}
                  onClick={() => navigateGameDetail(g.id)}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    openContextMenu(e.clientX, e.clientY, g.id);
                  }}
                  onPlay={() => (isGameInstalled(g) ? launchGame(g.id) : installGame(g.id))}
                  onEdit={() => setActiveModal({ type: 'edit_game', gameId: g.id })}
                />
              </div>
            ))}
          </div>
        </section>

        {/* Your Series shelf */}
        <section>
          <div className="mb-3 flex items-center justify-between">
            <h2 className="text-sm font-semibold text-slate-100">Your Series</h2>
            <button
              type="button"
              onClick={navigateSeriesList}
              className="flex items-center gap-0.5 text-xs text-[#2DD4BF] hover:text-[#5EEAD4]"
            >
              Browse all <ChevronRight className="h-3.5 w-3.5" />
            </button>
          </div>
          <div className="arcus-no-scrollbar flex gap-4 overflow-x-auto pb-2">
            {topSeries.map((s) => {
              const members = getSeriesMembers(s.id, true);
              return (
                <div key={s.id} className="w-40 shrink-0">
                  <SeriesPosterCard
                    seriesItem={s}
                    posters={members.map((m) => m.poster_path).filter(Boolean) as string[]}
                    badgeText={String(members.length)}
                    onClick={() => navigateSeriesHub(s.id)}
                  />
                </div>
              );
            })}
          </div>
        </section>

        {/* Recently Added shelf */}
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
                  onPlay={() => (isGameInstalled(g) ? launchGame(g.id) : installGame(g.id))}
                  onEdit={() => setActiveModal({ type: 'edit_game', gameId: g.id })}
                />
              </div>
            ))}
          </div>
        </section>

        {/* Pinned Categories */}
        {pinnedCategories.map((cat) => {
          const catGames = games.filter((g) => getGameCategoryIds(g.id).includes(cat.id));
          if (catGames.length === 0) return null;
          return (
            <section key={cat.id}>
              <div className="mb-3 flex items-center justify-between">
                <h2 className="text-sm font-semibold text-slate-100">
                  {cat.name}{' '}
                  <span className="ml-1 text-xs font-normal text-slate-500">
                    ({getCategoryGameCount(cat.id)})
                  </span>
                </h2>
                <button
                  type="button"
                  onClick={() => {
                    navigateLibrary({ resetSource: true, favoritesOnly: false });
                    updateFilters({ category_id: cat.id });
                  }}
                  className="flex items-center gap-0.5 text-xs text-[#2DD4BF] hover:text-[#5EEAD4]"
                >
                  Open <ChevronRight className="h-3.5 w-3.5" />
                </button>
              </div>
              <div className="arcus-no-scrollbar flex gap-4 overflow-x-auto pb-2">
                {catGames.map((g) => (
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
                      onPlay={() => (isGameInstalled(g) ? launchGame(g.id) : installGame(g.id))}
                      onEdit={() => setActiveModal({ type: 'edit_game', gameId: g.id })}
                    />
                  </div>
                ))}
              </div>
            </section>
          );
        })}
      </div>
    </div>
  );
}
