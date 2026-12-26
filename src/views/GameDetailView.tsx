import { useEffect, useMemo, useRef, useState } from 'react';
import {
  ArrowLeft,
  ChevronDown,
  CloudDownload,
  Gamepad2,
  MoreHorizontal,
  Pencil,
  Play,
  Star,
} from 'lucide-react';
import { useArcus } from '../store/ArcusStore';
import type { CompletionStatus } from '../types/arcus';
import {
  CONTROLLER_LABELS,
  extractYear,
  formatBytes,
  formatPlaytime,
  formatRelativeDate,
  formatSessionDate,
  LAUNCHER_LABELS,
  STATUS_LABELS,
} from '../lib/format';
import { GamePosterCard } from '../components/PosterCard';
import { StoreIcon } from '../components/StoreIcons';

export function GameDetailView({ gameId }: { gameId: string }) {
  const {
    games,
    series,
    categories,
    playSessions,
    getGameCategoryIds,
    getSeriesMembers,
    isGameInstalled,
    navigateLibrary,
    navigateSeriesHub,
    navigateGameDetail,
    launchGame,
    installGame,
    toggleFavorite,
    setGameStatus,
    openContextMenu,
    setActiveModal,
  } = useArcus();

  const game = games.find((g) => g.id === gameId);
  const sources = game?.sources ?? [];
  const defaultSource = sources.find((s) => s.is_default) ?? sources[0];

  const [selectedSourceId, setSelectedSourceId] = useState<string>(defaultSource?.id ?? '');
  const [sourceOpen, setSourceOpen] = useState(false);
  const sourceRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    setSelectedSourceId(defaultSource?.id ?? '');
  }, [gameId, defaultSource?.id]);

  useEffect(() => {
    const onOutside = (e: MouseEvent) => {
      if (sourceRef.current && !sourceRef.current.contains(e.target as Node)) {
        setSourceOpen(false);
      }
    };
    window.addEventListener('mousedown', onOutside);
    return () => window.removeEventListener('mousedown', onOutside);
  }, []);

  const gameSessions = useMemo(
    () => playSessions.filter((ps) => ps.game_id === gameId).slice(0, 6),
    [playSessions, gameId]
  );

  const parentSeries = game?.series_id ? series.find((s) => s.id === game.series_id) : null;
  const moreInSeries = useMemo(() => {
    if (!parentSeries) return [];
    const rootId = parentSeries.parent_series_id ?? parentSeries.id;
    return getSeriesMembers(rootId, true)
      .filter((g) => g.id !== gameId)
      .slice(0, 8);
  }, [parentSeries, getSeriesMembers, gameId]);

  if (!game) {
    return (
      <div className="flex flex-1 items-center justify-center bg-[#0E1015] text-sm text-slate-400">
        Game not found.
      </div>
    );
  }

  const activeSource = sources.find((s) => s.id === selectedSourceId) ?? defaultSource;
  const isActiveInstalled = activeSource ? activeSource.is_installed : isGameInstalled(game);
  const gameCategoryNames = getGameCategoryIds(game.id)
    .map((cid) => categories.find((c) => c.id === cid)?.name)
    .filter(Boolean) as string[];

  const creditParts = [
    extractYear(game.release_date),
    game.developer,
    game.publisher && game.publisher !== game.developer ? game.publisher : null,
    activeSource?.platform_label ?? 'PC',
  ].filter(Boolean);

  return (
    <div className="relative flex-1 overflow-y-auto bg-[#0E1015]">
      {/* Full-bleed 16:9 hero backdrop fading into #0E1015 */}
      <div className="relative">
        <div className="pointer-events-none absolute inset-x-0 top-0 h-[440px] overflow-hidden">
          {game.hero_path && (
            <img
              src={game.hero_path}
              alt=""
              className="h-full w-full object-cover opacity-55"
            />
          )}
          <div className="absolute inset-0 bg-gradient-to-t from-[#0E1015] via-[#0E1015]/60 to-[#0E1015]/25" />
          <div className="absolute inset-0 bg-gradient-to-r from-[#0E1015] via-[#0E1015]/55 to-transparent" />
        </div>

        {/* Content over hero */}
        <div className="relative z-10 px-8 pt-5 pb-8">
          <div className="mb-6 flex items-center gap-2 text-xs">
            <button
              type="button"
              onClick={() =>
                parentSeries ? navigateSeriesHub(parentSeries.id) : navigateLibrary()
              }
              className="flex items-center gap-1.5 text-[#2DD4BF] hover:text-[#5EEAD4]"
            >
              <ArrowLeft className="h-4 w-4" />
              {parentSeries ? parentSeries.name : 'Library'}
            </button>
          </div>

          <div className="flex flex-col gap-8 md:flex-row md:items-end">
            {/* 2:3 Poster */}
            <div className="w-52 shrink-0 overflow-hidden rounded-xl border border-white/15 bg-[#161B26] shadow-2xl">
              {game.poster_path ? (
                <img
                  src={game.poster_path}
                  alt={game.title}
                  className="aspect-[2/3] w-full object-cover"
                />
              ) : (
                <div className="flex aspect-[2/3] items-center justify-center p-4 text-center text-sm font-semibold text-slate-300">
                  {game.title}
                </div>
              )}
            </div>

            {/* Metadata & Actions (Strictly NO genres, ratings, or HLTB) */}
            <div className="min-w-0 flex-1 pb-1">
              {game.logo_path ? (
                <img
                  src={game.logo_path}
                  alt={game.title}
                  className="mb-2 max-h-20 w-auto object-contain"
                />
              ) : (
                <h1 className="mb-2 text-4xl font-extrabold tracking-tight text-white">
                  {game.title}
                </h1>
              )}

              <p className="mb-5 text-xs font-medium tracking-wide text-slate-300">
                {creditParts.join('  •  ')}
              </p>

              {/* Primary CTA row */}
              <div className="mb-5 flex flex-wrap items-center gap-2.5">
                <button
                  type="button"
                  onClick={() =>
                    isActiveInstalled
                      ? launchGame(game.id, activeSource?.id)
                      : installGame(game.id, activeSource?.id)
                  }
                  className="flex items-center gap-2 rounded-lg bg-[#06C8C8] px-6 py-2.5 text-sm font-bold text-[#081214] shadow-[0_0_22px_rgba(6,200,200,0.4)] transition-colors hover:bg-[#1ADADA]"
                >
                  {isActiveInstalled ? (
                    <Play className="h-4 w-4 fill-current" />
                  ) : (
                    <CloudDownload className="h-4 w-4" />
                  )}
                  {isActiveInstalled ? 'Play' : 'Install'}
                </button>

                {/* Source / Edition dropdown */}
                {activeSource && (
                  <div ref={sourceRef} className="relative">
                    <button
                      type="button"
                      onClick={() => setSourceOpen((o) => !o)}
                      className="flex items-center gap-2 rounded-lg border border-white/12 bg-[#161B26]/90 px-3.5 py-2.5 text-xs font-medium text-slate-100 backdrop-blur hover:border-white/25"
                    >
                      <StoreIcon store={activeSource.launcher_type} className="h-3.5 w-3.5 text-slate-300" />
                      <span>
                        {LAUNCHER_LABELS[activeSource.launcher_type]} •{' '}
                        {activeSource.is_installed ? 'Installed' : 'Uninstalled'}
                      </span>
                      <ChevronDown className="h-3.5 w-3.5 text-slate-400" />
                    </button>
                    {sourceOpen && (
                      <div className="arcus-animate-in absolute top-full left-0 z-30 mt-1.5 w-60 rounded-xl border border-white/12 bg-[#161B26] p-1.5 shadow-2xl">
                        {sources.map((s) => (
                          <button
                            key={s.id}
                            type="button"
                            onClick={() => {
                              setSelectedSourceId(s.id);
                              setSourceOpen(false);
                            }}
                            className={`flex w-full items-center justify-between rounded-lg px-2.5 py-2 text-left text-xs ${
                              s.id === activeSource.id
                                ? 'bg-[#06C8C8]/15 text-[#2DD4BF]'
                                : 'text-slate-200 hover:bg-white/6'
                            }`}
                          >
                            <span className="flex items-center gap-2">
                              <StoreIcon store={s.launcher_type} className="h-3.5 w-3.5" />
                              {LAUNCHER_LABELS[s.launcher_type]}
                            </span>
                            <span className="text-[10px] opacity-75">
                              {s.is_installed ? 'Installed' : 'Uninstalled'}
                            </span>
                          </button>
                        ))}
                      </div>
                    )}
                  </div>
                )}

                <button
                  type="button"
                  onClick={() => setActiveModal({ type: 'edit_game', gameId: game.id })}
                  className="flex items-center gap-1.5 rounded-lg border border-white/12 bg-[#161B26]/90 px-3.5 py-2.5 text-xs font-medium text-slate-100 backdrop-blur hover:border-white/25"
                >
                  <Pencil className="h-3.5 w-3.5" />
                  Edit
                </button>

                <button
                  type="button"
                  onClick={() => toggleFavorite(game.id)}
                  title={game.is_favorite ? 'Remove from Favorites' : 'Add to Favorites'}
                  className={`flex h-9.5 w-9.5 items-center justify-center rounded-lg border backdrop-blur transition-colors ${
                    game.is_favorite
                      ? 'border-amber-400/50 bg-amber-400/15 text-amber-300'
                      : 'border-white/12 bg-[#161B26]/90 text-slate-300 hover:border-white/25 hover:text-white'
                  }`}
                >
                  <Star className={`h-4 w-4 ${game.is_favorite ? 'fill-current' : ''}`} />
                </button>

                <button
                  type="button"
                  onClick={(e) => openContextMenu(e.clientX, e.clientY, game.id)}
                  className="flex h-9.5 w-9.5 items-center justify-center rounded-lg border border-white/12 bg-[#161B26]/90 text-slate-300 backdrop-blur hover:border-white/25 hover:text-white"
                  title="More actions"
                >
                  <MoreHorizontal className="h-4 w-4" />
                </button>
              </div>

              {/* Status & Playtime Pills */}
              <div className="mb-4 flex flex-wrap items-center gap-2 text-xs">
                <span className="inline-flex items-center gap-1.5 rounded-full border border-[#06C8C8]/25 bg-[#06C8C8]/10 px-3 py-1 font-medium text-[#2DD4BF]">
                  <Gamepad2 className="h-3.5 w-3.5" />
                  {CONTROLLER_LABELS[game.controller_support]}
                </span>

                <label className="inline-flex items-center gap-1.5 rounded-full border border-[#06C8C8]/30 bg-[#161B26]/90 px-3 py-1 text-slate-200">
                  <span className="text-slate-400">Status:</span>
                  <select
                    value={game.completion_status}
                    onChange={(e) => setGameStatus(game.id, e.target.value as CompletionStatus)}
                    className="bg-transparent font-medium text-[#2DD4BF] outline-none"
                  >
                    {(['unplayed', 'playing', 'completed', 'dropped'] as CompletionStatus[]).map((st) => (
                      <option key={st} value={st} className="bg-[#161B26] text-slate-100">
                        {STATUS_LABELS[st]}
                      </option>
                    ))}
                  </select>
                </label>

                <span className="rounded-full border border-white/10 bg-[#161B26]/90 px-3 py-1 text-slate-300">
                  Playtime: <strong className="text-white">{formatPlaytime(game.total_playtime_sec)}</strong>
                </span>

                <span className="rounded-full border border-white/10 bg-[#161B26]/90 px-3 py-1 text-slate-300">
                  Last Played: <strong className="text-white">{formatRelativeDate(game.last_played_at)}</strong>
                </span>
              </div>

              {/* Short Synopsis */}
              {game.description && (
                <p className="max-w-2xl text-sm leading-relaxed text-slate-300">
                  {game.description}
                </p>
              )}
            </div>
          </div>
        </div>
      </div>

      {/* Linked Sources & Sessions */}
      <div className="border-t border-white/[0.06] px-8 py-6">
        <div className="mb-4 flex flex-wrap items-center gap-3">
          <h2 className="text-[11px] font-semibold tracking-[0.14em] text-slate-400 uppercase">
            Linked Sources & Sessions
          </h2>
          {gameCategoryNames.length > 0 && (
            <span className="rounded-full border border-white/10 bg-[#161B26] px-2.5 py-0.5 text-[10px] font-medium tracking-wider text-slate-300 uppercase">
              Categories: {gameCategoryNames.join(' • ')}
            </span>
          )}
        </div>

        <div className="grid grid-cols-1 gap-4 md:grid-cols-3">
          {sources.map((s) => (
            <div
              key={s.id}
              className="rounded-xl border border-white/[0.08] bg-[#161B26] p-4"
            >
              <div className="flex items-center justify-between gap-2">
                <div className="flex items-center gap-2.5">
                  <StoreIcon store={s.launcher_type} className="h-4 w-4 text-slate-200" />
                  <span className="text-sm font-semibold text-slate-100">
                    {LAUNCHER_LABELS[s.launcher_type]}
                  </span>
                </div>
                <span
                  className={`rounded-full px-2 py-0.5 text-[10px] font-semibold ${
                    s.is_installed
                      ? 'border border-[#06C8C8]/40 bg-[#06C8C8]/14 text-[#2DD4BF]'
                      : 'border border-white/10 bg-white/5 text-slate-400'
                  }`}
                >
                  {s.is_installed
                    ? s.is_default
                      ? 'Installed • Default'
                      : 'Installed'
                    : 'Uninstalled'}
                </span>
              </div>
              <p className="mt-2.5 text-xs text-slate-400">
                {s.is_installed
                  ? `Platform: ${s.platform_label} • ${formatBytes(s.install_size_bytes)}`
                  : `Available to install (${formatBytes(s.install_size_bytes)})`}
              </p>
              {s.edition_label && (
                <p className="mt-1 text-[11px] text-slate-500">{s.edition_label}</p>
              )}
            </div>
          ))}

          {/* Recent Play Sessions */}
          <div className="rounded-xl border border-white/[0.08] bg-[#161B26] p-4">
            <h3 className="mb-2 text-xs font-semibold text-slate-200">Recent Sessions</h3>
            {gameSessions.length === 0 ? (
              <p className="text-xs text-slate-500">No recorded sessions yet.</p>
            ) : (
              <div className="space-y-1.5">
                {gameSessions.map((ps) => (
                  <div key={ps.id} className="flex items-center justify-between text-xs text-slate-400">
                    <span>Session: {formatSessionDate(ps.started_at)}</span>
                    <span className="font-medium text-slate-200">{formatPlaytime(ps.duration_sec)}</span>
                  </div>
                ))}
              </div>
            )}
          </div>
        </div>
      </div>

      {/* More in [Series] rail */}
      {moreInSeries.length > 0 && parentSeries && (
        <div className="border-t border-white/[0.06] px-8 py-6">
          <div className="mb-4 flex items-center justify-between">
            <h2 className="text-sm font-semibold text-slate-100">
              More in {parentSeries.name}
            </h2>
            <button
              type="button"
              onClick={() => navigateSeriesHub(parentSeries.id)}
              className="text-xs font-medium text-[#2DD4BF] hover:text-[#5EEAD4]"
            >
              View Series Hub →
            </button>
          </div>

          <div className="arcus-no-scrollbar flex gap-4 overflow-x-auto pb-2">
            {moreInSeries.map((item) => (
              <div key={item.id} className="w-40 shrink-0">
                <GamePosterCard
                  game={item}
                  installed={isGameInstalled(item)}
                  subtitle={extractYear(item.release_date)}
                  onClick={() => navigateGameDetail(item.id)}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    openContextMenu(e.clientX, e.clientY, item.id);
                  }}
                  onPlay={() =>
                    isGameInstalled(item) ? launchGame(item.id) : installGame(item.id)
                  }
                  onEdit={() => setActiveModal({ type: 'edit_game', gameId: item.id })}
                />
              </div>
            ))}
          </div>
        </div>
      )}
    </div>
  );
}
