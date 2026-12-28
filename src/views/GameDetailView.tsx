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
  Trash2,
} from 'lucide-react';
import { useArcus, useArcusBannerSettings } from '../store/ArcusStore';
import { toAssetUrl } from '../lib/artwork';
import type { CompletionStatus } from '../types/arcus';
import {
  CONTROLLER_LABELS,
  EDITION_TAG_LABELS,
  extractYear,
  formatBytes,
  getCoverAspectClass,
  getGameGenerations,
  LAUNCHER_LABELS,
  resolveSmartCoverFitClass,
  STATUS_LABELS,
} from '../lib/format';
import { GamePosterCard } from '../components/PosterCard';
import { StoreIcon } from '../components/StoreIcons';

export function GameDetailView({ gameId }: { gameId: string }) {
  const {
    games,
    series,
    categories,
    settings,
    getGameCategoryIds,
    getSeriesMembers,
    isGameInstalled,
    canGoBack,
    goBack,
    isPreviousViewSeriesHub,
    navigateLibrary,
    navigateSeriesHub,
    navigateGameDetail,
    launchGame,
    installGame,
    uninstallGame,
    toggleFavorite,
    setGameStatus,
    openContextMenu,
    setActiveModal,
  } = useArcus();
  const { coverAspectRatio, coverFitMode } = useArcusBannerSettings();

  const game = games.find((g) => g.id === gameId);
  const sources = game?.sources ?? [];
  const defaultSource = sources.find((s) => s.is_default) ?? sources[0];

  const [selectedSourceId, setSelectedSourceId] = useState<string>(defaultSource?.id ?? '');
  const [sourceOpen, setSourceOpen] = useState(false);
  const [playMenuOpen, setPlayMenuOpen] = useState(false);
  const [coverNaturalSize, setCoverNaturalSize] = useState<{ w: number; h: number }>({ w: 0, h: 0 });
  const sourceRef = useRef<HTMLDivElement>(null);
  const playMenuRef = useRef<HTMLDivElement>(null);
  const coverImgRef = useRef<HTMLImageElement | null>(null);
  const coverSrc = game?.poster_path ? toAssetUrl(game.poster_path) : undefined;

  useEffect(() => {
    const img = coverImgRef.current;
    if (img && img.complete && img.naturalWidth > 0) {
      setCoverNaturalSize({ w: img.naturalWidth, h: img.naturalHeight });
    } else {
      setCoverNaturalSize({ w: 0, h: 0 });
    }
  }, [coverSrc]);

  useEffect(() => {
    setSelectedSourceId(defaultSource?.id ?? '');
    setPlayMenuOpen(false);
  }, [gameId, defaultSource?.id]);

  useEffect(() => {
    const onOutside = (e: MouseEvent) => {
      if (sourceRef.current && !sourceRef.current.contains(e.target as Node)) {
        setSourceOpen(false);
      }
      if (playMenuRef.current && !playMenuRef.current.contains(e.target as Node)) {
        setPlayMenuOpen(false);
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        setSourceOpen(false);
        setPlayMenuOpen(false);
      }
    };
    window.addEventListener('mousedown', onOutside);
    window.addEventListener('keydown', onKeyDown);
    return () => {
      window.removeEventListener('mousedown', onOutside);
      window.removeEventListener('keydown', onKeyDown);
    };
  }, []);

  const parentSeries = game?.series_id ? series.find((s) => s.id === game.series_id) : null;
  const moreInSeries = useMemo(() => {
    if (!parentSeries) return [];
    const rootId = parentSeries.parent_series_id ?? parentSeries.id;
    return getSeriesMembers(rootId, true)
      .filter((g) => g.id !== gameId && !g.is_hidden)
      .slice(0, 8);
  }, [parentSeries, getSeriesMembers, gameId]);

  if (!game) {
    return (
      <div className="flex flex-1 items-center justify-center bg-[#0E1015] text-sm text-slate-400">
        Game not found.
      </div>
    );
  }

  const coverAspectClass = getCoverAspectClass(coverAspectRatio);
  const coverFitClass = resolveSmartCoverFitClass(
    coverFitMode,
    coverAspectRatio,
    coverNaturalSize.w,
    coverNaturalSize.h
  );

  const activeSource = sources.find((s) => s.id === selectedSourceId) ?? defaultSource;
  const isActiveInstalled = activeSource ? activeSource.is_installed : isGameInstalled(game);
  const canUninstall =
    isActiveInstalled &&
    Boolean(activeSource) &&
    activeSource!.launcher_type !== 'emulator' &&
    activeSource!.launcher_type !== 'custom';
  const gameCategoryNames = getGameCategoryIds(game.id)
    .map((cid) => categories.find((c) => c.id === cid)?.name)
    .filter(Boolean) as string[];

  const generationNames = getGameGenerations(game, settings.generations)
    .map((genId) => settings.generations.find((g) => g.id === genId)?.name)
    .filter((name): name is string => Boolean(name));
  const franchiseName = game.franchise?.trim() ?? '';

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
              src={toAssetUrl(game.hero_path)}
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
              onClick={() => {
                if (
                  parentSeries &&
                  canGoBack &&
                  isPreviousViewSeriesHub(parentSeries.id, parentSeries.parent_series_id)
                ) {
                  goBack();
                } else if (parentSeries) {
                  navigateSeriesHub(parentSeries.id);
                } else {
                  navigateLibrary();
                }
              }}
              className="flex items-center gap-1.5 text-[#2DD4BF] hover:text-[#5EEAD4]"
            >
              <ArrowLeft className="h-4 w-4" />
              {parentSeries ? parentSeries.name : 'Library'}
            </button>
          </div>

          <div className="flex flex-col gap-8 md:flex-row md:items-end">
            {/* Poster */}
            <div className="w-52 shrink-0 overflow-hidden border border-white/15 bg-[#161B26] shadow-2xl">
              {coverSrc ? (
                <img
                  ref={coverImgRef}
                  src={coverSrc}
                  alt={game.title}
                  onLoad={(e) => {
                    const img = e.currentTarget;
                    if (img.naturalWidth > 0 && img.naturalHeight > 0) {
                      setCoverNaturalSize({ w: img.naturalWidth, h: img.naturalHeight });
                    }
                  }}
                  className={`${coverAspectClass} w-full ${coverFitClass}`}
                />
              ) : (
                <div
                  className={`flex ${coverAspectClass} w-full items-center justify-center p-4 text-center text-sm font-semibold text-slate-300`}
                >
                  {game.title}
                </div>
              )}
            </div>

            {/* Metadata & Actions */}
            <div className="min-w-0 flex-1 pb-1">
              {game.logo_path ? (
                <img
                  src={toAssetUrl(game.logo_path)}
                  alt={game.title}
                  className="mb-2 max-h-20 w-auto object-contain"
                />
              ) : (
                <h1 className="mb-2 text-4xl font-extrabold tracking-tight text-white">
                  {game.title}
                </h1>
              )}

              <p className="mb-2 text-xs font-medium tracking-wide text-slate-300">
                {creditParts.join('  •  ')}
              </p>

              {(franchiseName || generationNames.length > 0) ? (
                <div className="mb-5 flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-slate-400">
                  {franchiseName && (
                    <span>
                      <span className="text-slate-500">Franchise:</span>{' '}
                      <span className="font-medium text-slate-200">{franchiseName}</span>
                    </span>
                  )}
                  {generationNames.length > 0 && (
                    <span>
                      <span className="text-slate-500">
                        {generationNames.length > 1 ? 'Generations:' : 'Generation:'}
                      </span>{' '}
                      <span className="font-medium text-slate-200">
                        {generationNames.join(' · ')}
                      </span>
                    </span>
                  )}
                </div>
              ) : (
                <div className="mb-5" />
              )}

              {/* Primary CTA row */}
              <div className="mb-5 flex flex-wrap items-center gap-2.5">
                <div ref={playMenuRef} className="relative">
                  <button
                    type="button"
                    onClick={() => {
                      if (sources.length > 1) {
                        setPlayMenuOpen((o) => !o);
                      } else {
                        void (isActiveInstalled
                          ? launchGame(game.id, activeSource?.id)
                          : installGame(game.id, activeSource?.id));
                      }
                    }}
                    aria-haspopup={sources.length > 1 ? 'menu' : undefined}
                    aria-expanded={sources.length > 1 ? playMenuOpen : undefined}
                    className="flex items-center gap-2 rounded-lg bg-[#06C8C8] px-6 py-2.5 text-sm font-bold text-[#081214] shadow-[0_0_22px_rgba(6,200,200,0.4)] transition-colors hover:bg-[#1ADADA]"
                  >
                    {isActiveInstalled ? (
                      <Play className="h-4 w-4 fill-current" />
                    ) : (
                      <CloudDownload className="h-4 w-4" />
                    )}
                    {isActiveInstalled ? 'Play' : 'Install'}
                    {sources.length > 1 && <ChevronDown className="h-4 w-4 opacity-80" />}
                  </button>
                  {playMenuOpen && sources.length > 1 && (
                    <div
                      role="menu"
                      className="arcus-animate-in absolute top-full left-0 z-30 mt-1.5 max-h-72 w-64 overflow-y-auto rounded-xl border border-white/12 bg-[#161B26] p-1.5 shadow-2xl"
                    >
                      {sources.map((s) => {
                        const label =
                          s.edition_label?.trim() ||
                          `${LAUNCHER_LABELS[s.launcher_type]} (${s.platform_label})`;
                        return (
                          <button
                            key={s.id}
                            type="button"
                            role="menuitem"
                            onClick={() => {
                              setPlayMenuOpen(false);
                              void (s.is_installed
                                ? launchGame(game.id, s.id)
                                : installGame(game.id, s.id));
                            }}
                            className="flex w-full items-center gap-2 rounded-lg px-2.5 py-2 text-left text-xs transition-colors hover:bg-white/8"
                          >
                            {s.is_installed ? (
                              <Play className="h-3.5 w-3.5 shrink-0 fill-current text-[#2DD4BF]" />
                            ) : (
                              <CloudDownload className="h-3.5 w-3.5 shrink-0 text-slate-400" />
                            )}
                            <span
                              className={`min-w-0 flex-1 truncate ${
                                s.is_installed ? 'text-slate-100' : 'text-slate-400'
                              }`}
                            >
                              {label}
                            </span>
                          </button>
                        );
                      })}
                    </div>
                  )}
                </div>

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
                        {activeSource.edition_label?.trim() || LAUNCHER_LABELS[activeSource.launcher_type]} •{' '}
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
                            className={`flex w-full items-center justify-between gap-2 rounded-lg px-2.5 py-2 text-left text-xs ${
                              s.id === activeSource.id
                                ? 'bg-[#06C8C8]/15 text-[#2DD4BF]'
                                : 'text-slate-200 hover:bg-white/6'
                            }`}
                          >
                            <span className="flex min-w-0 items-center gap-2">
                              <StoreIcon store={s.launcher_type} className="h-3.5 w-3.5 shrink-0" />
                              <span className="truncate">
                                {s.edition_label?.trim() || LAUNCHER_LABELS[s.launcher_type]}
                              </span>
                            </span>
                            <span className="shrink-0 text-[10px] opacity-75">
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

                {canUninstall && (
                  <button
                    type="button"
                    onClick={() => void uninstallGame(game.id, activeSource?.id)}
                    className="flex items-center gap-1.5 rounded-lg border border-white/12 bg-[#161B26]/90 px-3.5 py-2.5 text-xs font-medium text-slate-200 backdrop-blur transition-colors hover:border-rose-500/45 hover:bg-rose-500/12 hover:text-rose-200"
                  >
                    <Trash2 className="h-3.5 w-3.5" />
                    Uninstall
                  </button>
                )}

                <button
                  type="button"
                  onClick={() => void toggleFavorite(game.id)}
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

              {/* Controller & Status Pills (NO playtime) */}
              <div className="mb-4 flex flex-wrap items-center gap-2 text-xs">
                {game.edition_tag && (
                  <span className="inline-flex items-center rounded-full border border-[#06C8C8]/35 bg-[#06C8C8]/14 px-3 py-1 font-medium text-[#5EEAD4]">
                    {EDITION_TAG_LABELS[game.edition_tag]}
                  </span>
                )}

                <span className="inline-flex items-center gap-1.5 rounded-full border border-[#06C8C8]/25 bg-[#06C8C8]/10 px-3 py-1 font-medium text-[#2DD4BF]">
                  <Gamepad2 className="h-3.5 w-3.5" />
                  {CONTROLLER_LABELS[game.controller_support]}
                </span>

                <label className="inline-flex items-center gap-1.5 rounded-full border border-[#06C8C8]/30 bg-[#161B26]/90 px-3 py-1 text-slate-200">
                  <span className="text-slate-400">Status:</span>
                  <select
                    value={game.completion_status}
                    onChange={(e) => void setGameStatus(game.id, e.target.value as CompletionStatus)}
                    className="bg-transparent font-medium text-[#2DD4BF] outline-none"
                  >
                    {(['unplayed', 'playing', 'completed', 'dropped'] as CompletionStatus[]).map((st) => (
                      <option key={st} value={st} className="bg-[#161B26] text-slate-100">
                        {STATUS_LABELS[st]}
                      </option>
                    ))}
                  </select>
                </label>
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

      {/* Linked Sources & Categories */}
      <div className="border-t border-white/[0.06] px-8 py-6">
        <div className="mb-4 flex flex-wrap items-center gap-3">
          <h2 className="text-[11px] font-semibold tracking-[0.14em] text-slate-400 uppercase">
            Linked Sources & Categories
          </h2>
          {gameCategoryNames.length > 0 && (
            <div className="flex flex-wrap gap-1.5">
              {gameCategoryNames.map((name) => (
                <span
                  key={name}
                  className="rounded-full border border-white/10 bg-[#161B26] px-2.5 py-0.5 text-[10px] font-medium tracking-wider text-slate-300 uppercase"
                >
                  {name}
                </span>
              ))}
            </div>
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
        </div>
      </div>

      {/* More in [Collection] rail */}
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
              View Collection Hub →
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
                    void (isGameInstalled(item) ? launchGame(item.id) : installGame(item.id))
                  }
                  onPlaySource={(sourceId) => void launchGame(item.id, sourceId)}
                  onInstallSource={(sourceId) => void installGame(item.id, sourceId)}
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
