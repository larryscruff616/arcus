import { useEffect, useMemo, useRef, useState } from 'react';
import {
  ArrowLeft,
  ChevronDown,
  CloudDownload,
  ExternalLink,
  Eye,
  EyeOff,
  FolderOpen,
  Loader2,
  MoreHorizontal,
  Pencil,
  Play,
  RefreshCw,
  Trash2,
} from 'lucide-react';
import { useArcus } from '../store/ArcusStore';
import { arcusApi } from '../lib/api';
import { toAssetUrl } from '../lib/artwork';
import type { CompletionStatus } from '../types/arcus';
import {
  CONTROLLER_LABELS,
  DEFAULT_GENERATIONS,
  EDITION_TAG_LABELS,
  extractYear,
  formatBytes,
  formatIsoToDDMMYYYY,
  getGameGenerations,
  LAUNCHER_LABELS,
  STATUS_LABELS,
} from '../lib/format';
import { GamePosterCard } from '../components/PosterCard';
import { StoreIcon } from '../components/StoreIcons';

const STATUS_OPTIONS: CompletionStatus[] = ['unplayed', 'playing', 'completed'];

function extractGenres(metadataJson: string | null | undefined): string[] {
  if (!metadataJson) return [];
  try {
    const parsed = JSON.parse(metadataJson) as Record<string, unknown>;
    const raw = parsed?.genres;
    if (!Array.isArray(raw)) return [];
    const seen = new Set<string>();
    const out: string[] = [];
    for (const entry of raw) {
      const name =
        typeof entry === 'string'
          ? entry.trim()
          : entry && typeof entry === 'object' && 'name' in entry
            ? String((entry as { name?: unknown }).name ?? '').trim()
            : '';
      if (!name) continue;
      const key = name.toLowerCase();
      if (seen.has(key)) continue;
      seen.add(key);
      out.push(name);
    }
    return out;
  } catch {
    return [];
  }
}

export function GameDetailView({ gameId }: { gameId: string }) {
  const {
    games,
    series,
    settings,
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
    setGameStatus,
    toggleHideGame,
    openInstallFolder,
    requestRemoveGames,
    refreshLibrary,
    openContextMenu,
    setActiveModal,
    pushToast,
  } = useArcus();

  const game = games.find((g) => g.id === gameId);
  const sources = game?.sources ?? [];
  const defaultSource = sources.find((s) => s.is_default) ?? sources[0];

  const [selectedSourceId, setSelectedSourceId] = useState<string>(defaultSource?.id ?? '');
  const [playMenuOpen, setPlayMenuOpen] = useState(false);
  const [moreMenuOpen, setMoreMenuOpen] = useState(false);
  const [logoFailed, setLogoFailed] = useState(false);
  const [failedHeroSrc, setFailedHeroSrc] = useState<string | null>(null);
  const [failedCoverSrc, setFailedCoverSrc] = useState<string | null>(null);
  const [wikiBusy, setWikiBusy] = useState(false);
  const [refreshingMeta, setRefreshingMeta] = useState(false);

  const playMenuRef = useRef<HTMLDivElement>(null);
  const moreMenuRef = useRef<HTMLDivElement>(null);

  const coverSrc = game?.poster_path ? toAssetUrl(game.poster_path) : undefined;
  const heroSrc = game?.hero_path ? toAssetUrl(game.hero_path) : undefined;
  const logoSrc = game?.logo_path ? toAssetUrl(game.logo_path) : undefined;

  useEffect(() => {
    setSelectedSourceId(defaultSource?.id ?? '');
    setPlayMenuOpen(false);
    setMoreMenuOpen(false);
  }, [gameId, defaultSource?.id]);

  useEffect(() => {
    setLogoFailed(false);
  }, [logoSrc]);

  useEffect(() => {
    const onOutside = (e: MouseEvent) => {
      if (playMenuRef.current && !playMenuRef.current.contains(e.target as Node)) {
        setPlayMenuOpen(false);
      }
      if (moreMenuRef.current && !moreMenuRef.current.contains(e.target as Node)) {
        setMoreMenuOpen(false);
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && (playMenuOpen || moreMenuOpen)) {
        e.preventDefault();
        e.stopPropagation();
        setPlayMenuOpen(false);
        setMoreMenuOpen(false);
      }
    };
    window.addEventListener('mousedown', onOutside);
    window.addEventListener('keydown', onKeyDown, true);
    return () => {
      window.removeEventListener('mousedown', onOutside);
      window.removeEventListener('keydown', onKeyDown, true);
    };
  }, [playMenuOpen, moreMenuOpen]);

  const parentSeries = game?.series_id ? series.find((s) => s.id === game.series_id) : null;
  const rootSeries = parentSeries?.parent_series_id
    ? series.find((s) => s.id === parentSeries.parent_series_id) ?? parentSeries
    : parentSeries;
  const moreInSeries = useMemo(() => {
    if (!rootSeries) return [];
    return getSeriesMembers(rootSeries.id, true)
      .filter((g) => g.id !== gameId && !g.is_hidden)
      .slice(0, 12);
  }, [rootSeries, getSeriesMembers, gameId]);

  const genres = useMemo(() => extractGenres(game?.metadata_json), [game?.metadata_json]);

  if (!game) {
    return (
      <div className="flex flex-1 items-center justify-center bg-[#0E1015] text-sm text-slate-400">
        Game not found.
      </div>
    );
  }

  const activeSource = sources.find((s) => s.id === selectedSourceId) ?? defaultSource;
  const isActiveInstalled = activeSource ? activeSource.is_installed : isGameInstalled(game);
  const canUninstall =
    isActiveInstalled &&
    Boolean(activeSource) &&
    activeSource!.launcher_type !== 'emulator' &&
    activeSource!.launcher_type !== 'custom';
  const hasOpenableFolder = sources.some(
    (s) => Boolean(s.install_dir?.trim() || s.executable_path?.trim() || s.rom_path?.trim())
  );
  const isPcGame = sources.some((s) => {
    if (s.launcher_type === 'emulator') return false;
    if (s.launcher_type === 'custom') {
      const label = (s.platform_label ?? '').toLowerCase();
      return label.includes('pc') || label.includes('windows') || label.includes('win');
    }
    return true;
  });

  const releaseYearStr = extractYear(game.release_date);
  const releaseYearNum = releaseYearStr ? Number(releaseYearStr) : null;
  const releaseDateFormatted = formatIsoToDDMMYYYY(game.release_date) || game.release_date || null;

  const availableGenerations =
    settings.generations && settings.generations.length > 0
      ? settings.generations
      : DEFAULT_GENERATIONS;
  const generationNames = getGameGenerations(game, availableGenerations)
    .map((genId) => availableGenerations.find((g) => g.id === genId)?.name)
    .filter((name): name is string => Boolean(name));

  const platformNames = Array.from(
    new Set(sources.map((s) => s.platform_label?.trim()).filter((p): p is string => Boolean(p)))
  );
  const sourceLabels = Array.from(
    new Set(sources.map((s) => LAUNCHER_LABELS[s.launcher_type]))
  );

  const subtitleParts = [
    releaseYearStr || null,
    game.developer?.trim() || null,
    activeSource?.platform_label?.trim() || platformNames[0] || null,
  ].filter((part): part is string => Boolean(part));

  const safeStatus: CompletionStatus = STATUS_OPTIONS.includes(game.completion_status)
    ? game.completion_status
    : 'unplayed';

  const handleOpenWiki = async () => {
    if (wikiBusy) return;
    setWikiBusy(true);
    try {
      const steamAppId =
        sources.find((s) => s.launcher_type === 'steam' && s.external_app_id)?.external_app_id ??
        null;
      const gogProductId =
        sources.find((s) => s.launcher_type === 'gog' && s.external_app_id)?.external_app_id ??
        null;
      const url = await arcusApi.openPcgamingwiki({
        title: game.title,
        releaseYear: releaseYearNum,
        steamAppId,
        gogProductId,
      });
      if (!url) {
        pushToast(`No PCGamingWiki page found for "${game.title}".`, 'warning');
      }
    } catch (err) {
      pushToast(`PCGamingWiki lookup failed: ${String(err)}`, 'error');
    } finally {
      setWikiBusy(false);
    }
  };

  const handleRefreshMetadata = async () => {
    if (refreshingMeta) return;
    setMoreMenuOpen(false);
    setRefreshingMeta(true);
    try {
      await arcusApi.refetchGameMetadata(game.id);
      await refreshLibrary();
    } catch (err) {
      pushToast(`Metadata refresh failed: ${String(err)}`, 'error');
    } finally {
      setRefreshingMeta(false);
    }
  };

  const handleBack = () => {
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
  };

  const detailRows: { label: string; value: string }[] = [];
  if (releaseDateFormatted) detailRows.push({ label: 'Release Date', value: releaseDateFormatted });
  if (game.developer?.trim()) detailRows.push({ label: 'Developer', value: game.developer.trim() });
  if (game.publisher?.trim()) detailRows.push({ label: 'Publisher', value: game.publisher.trim() });
  if (platformNames.length > 0) {
    detailRows.push({ label: 'Platform', value: platformNames.join(', ') });
  }
  if (generationNames.length > 0) {
    detailRows.push({ label: 'Generation', value: generationNames.join(', ') });
  }
  detailRows.push({
    label: 'Controller Support',
    value: CONTROLLER_LABELS[game.controller_support],
  });
  if (genres.length > 0) {
    detailRows.push({ label: 'Genres', value: genres.join(', ') });
  }
  if (sourceLabels.length > 0) {
    detailRows.push({
      label: sourceLabels.length > 1 ? 'Sources' : 'Source',
      value: sourceLabels.join(', '),
    });
  }
  if (game.edition_tag) {
    detailRows.push({ label: 'Release Type', value: EDITION_TAG_LABELS[game.edition_tag] });
  } else if (activeSource?.edition_label?.trim()) {
    detailRows.push({ label: 'Edition', value: activeSource.edition_label.trim() });
  }

  return (
    <div className="relative flex-1 overflow-y-auto bg-[#0E1015]">
      {/* Hero Section */}
      <div className="relative">
        {/* Full-bleed atmospheric backdrop */}
        <div className="pointer-events-none absolute inset-0 overflow-hidden">
          {heroSrc && failedHeroSrc !== heroSrc ? (
            <img
              src={heroSrc}
              alt=""
              onError={() => setFailedHeroSrc(heroSrc)}
              className="h-full w-full object-cover object-center opacity-55"
            />
          ) : (
            <div className="h-full w-full bg-gradient-to-br from-[#1A2232] via-[#11151F] to-[#0E1015]" />
          )}
          <div className="absolute inset-0 bg-gradient-to-t from-[#0E1015] via-[#0E1015]/55 to-[#0E1015]/20" />
          <div className="absolute inset-0 bg-gradient-to-r from-[#0E1015] via-[#0E1015]/45 to-transparent" />
        </div>

        {/* Hero foreground */}
        <div className="relative z-10 px-8 pt-4 pb-8">
          {/* Floating Back Link */}
          <div className="mb-8 flex items-center">
            <button
              type="button"
              onClick={handleBack}
              className="inline-flex items-center gap-1.5 rounded-none border border-white/12 bg-[#0E1015]/65 px-3 py-1.5 text-xs font-medium text-slate-100 backdrop-blur-sm transition-colors hover:border-white/25 hover:bg-[#161B26]/85 hover:text-white"
            >
              <ArrowLeft className="h-3.5 w-3.5 text-[#2DD4BF]" />
              <span>{parentSeries ? parentSeries.name : 'Library'}</span>
            </button>
          </div>

          <div className="flex flex-col gap-7 md:flex-row md:items-end">
            {/* Sharp 0px cover poster (NOT a collection drop target) */}
            <div className="aspect-[264/374] w-48 shrink-0 overflow-hidden rounded-none border border-white/15 bg-[#161B26] shadow-2xl">
              {coverSrc && failedCoverSrc !== coverSrc ? (
                <img
                  src={coverSrc}
                  alt={game.title}
                  onError={() => setFailedCoverSrc(coverSrc)}
                  className="h-full w-full object-cover"
                />
              ) : (
                <div className="flex h-full w-full items-center justify-center p-4 text-center text-sm font-semibold text-slate-300">
                  {game.title}
                </div>
              )}
            </div>

            {/* Title / Clear Logo + Meta + Unified CTA Row */}
            <div className="min-w-0 flex-1 pb-0.5">
              {logoSrc && !logoFailed ? (
                <img
                  src={logoSrc}
                  alt={game.title}
                  onError={() => setLogoFailed(true)}
                  className="mb-2.5 max-h-11 w-auto max-w-full object-contain object-left"
                />
              ) : (
                <h1 className="mb-2 text-3xl font-extrabold tracking-tight text-white md:text-4xl">
                  {game.title}
                </h1>
              )}

              {subtitleParts.length > 0 && (
                <p className="mb-5 text-xs font-medium tracking-wide text-slate-300">
                  {subtitleParts.join(' · ')}
                </p>
              )}

              {/* Unified Single CTA Row */}
              <div className="flex flex-wrap items-center gap-2">
                {/* Primary Play / Install button */}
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
                    className="flex h-9 items-center gap-2 rounded-none bg-[#06C8C8] px-5 text-xs font-bold tracking-wide text-[#081214] transition-colors hover:bg-[#1ADADA]"
                  >
                    {isActiveInstalled ? (
                      <Play className="h-3.5 w-3.5 fill-current" />
                    ) : (
                      <CloudDownload className="h-3.5 w-3.5" />
                    )}
                    <span>{isActiveInstalled ? 'Play' : 'Install'}</span>
                    {sources.length > 1 && <ChevronDown className="h-3.5 w-3.5 opacity-80" />}
                  </button>

                  {playMenuOpen && sources.length > 1 && (
                    <div
                      role="menu"
                      data-game-play-menu
                      className="arcus-animate-in absolute top-full left-0 z-30 mt-1 max-h-80 w-max min-w-[240px] max-w-[440px] overflow-y-auto rounded-none border border-white/12 bg-[#161B26] p-1 shadow-2xl"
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
                              setSelectedSourceId(s.id);
                              setPlayMenuOpen(false);
                              void (s.is_installed
                                ? launchGame(game.id, s.id)
                                : installGame(game.id, s.id));
                            }}
                            className="flex w-full items-start gap-2.5 rounded-none px-2.5 py-2 text-left text-xs transition-colors hover:bg-white/8"
                          >
                            {s.is_installed ? (
                              <Play className="mt-0.5 h-3.5 w-3.5 shrink-0 fill-current text-[#2DD4BF]" />
                            ) : (
                              <CloudDownload className="mt-0.5 h-3.5 w-3.5 shrink-0 text-slate-400" />
                            )}
                            <span className="min-w-0 flex-1 whitespace-normal break-words leading-snug">
                              <span
                                className={`block font-medium ${
                                  s.is_installed ? 'text-slate-100' : 'text-slate-400'
                                }`}
                              >
                                {label}
                              </span>
                              <span className="mt-0.5 flex items-center gap-1.5 text-[10px] text-slate-400">
                                <StoreIcon store={s.launcher_type} className="h-3 w-3 shrink-0" />
                                <span>
                                  {LAUNCHER_LABELS[s.launcher_type]} ·{' '}
                                  {s.is_installed ? 'Installed' : 'Not Installed'}
                                </span>
                              </span>
                            </span>
                          </button>
                        );
                      })}
                    </div>
                  )}
                </div>

                {/* Completion Status select (Unplayed / Playing / Completed) */}
                <label className="relative flex h-9 items-center rounded-none border border-white/12 bg-[#161B26]/90 px-2.5 text-xs backdrop-blur-sm transition-colors hover:border-white/25">
                  <span className="sr-only">Completion Status</span>
                  <select
                    value={safeStatus}
                    onChange={(e) =>
                      void setGameStatus(game.id, e.target.value as CompletionStatus)
                    }
                    className="h-full cursor-pointer appearance-none bg-transparent pr-5 text-xs font-medium text-[#2DD4BF] outline-none"
                  >
                    {STATUS_OPTIONS.map((st) => (
                      <option key={st} value={st} className="bg-[#161B26] text-slate-100">
                        {STATUS_LABELS[st]}
                      </option>
                    ))}
                  </select>
                  <ChevronDown className="pointer-events-none absolute right-2 h-3.5 w-3.5 text-slate-400" />
                </label>

                {/* Edit button */}
                <button
                  type="button"
                  onClick={() => setActiveModal({ type: 'edit_game', gameId: game.id })}
                  className="flex h-9 items-center gap-1.5 rounded-none border border-white/12 bg-[#161B26]/90 px-3.5 text-xs font-medium text-slate-100 backdrop-blur-sm transition-colors hover:border-white/25 hover:bg-[#1E2534]"
                >
                  <Pencil className="h-3.5 w-3.5" />
                  <span>Edit</span>
                </button>

                {/* PCGamingWiki button (PC games only) */}
                {isPcGame && (
                  <button
                    type="button"
                    disabled={wikiBusy}
                    onClick={() => void handleOpenWiki()}
                    className="flex h-9 items-center gap-1.5 rounded-none border border-white/12 bg-[#161B26]/90 px-3.5 text-xs font-medium text-slate-100 backdrop-blur-sm transition-colors hover:border-[#06C8C8]/50 hover:text-[#2DD4BF] disabled:opacity-60"
                  >
                    {wikiBusy ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <ExternalLink className="h-3.5 w-3.5" />
                    )}
                    <span>PCGamingWiki</span>
                  </button>
                )}

                {/* More Menu */}
                <div ref={moreMenuRef} className="relative">
                  <button
                    type="button"
                    onClick={() => setMoreMenuOpen((o) => !o)}
                    aria-haspopup="menu"
                    aria-expanded={moreMenuOpen}
                    title="More actions"
                    className="flex h-9 w-9 items-center justify-center rounded-none border border-white/12 bg-[#161B26]/90 text-slate-200 backdrop-blur-sm transition-colors hover:border-white/25 hover:bg-[#1E2534] hover:text-white"
                  >
                    <MoreHorizontal className="h-4 w-4" />
                  </button>

                  {moreMenuOpen && (
                    <div
                      role="menu"
                      data-context-menu
                      className="arcus-animate-in absolute top-full left-0 md:left-auto md:right-0 z-30 mt-1 w-48 rounded-none border border-white/12 bg-[#161B26] py-1 shadow-2xl"
                    >
                      <button
                        type="button"
                        role="menuitem"
                        onClick={() => {
                          setMoreMenuOpen(false);
                          void toggleHideGame([game.id], !game.is_hidden);
                        }}
                        className="flex w-full items-center gap-2.5 rounded-none px-3 py-2 text-left text-xs text-slate-200 transition-colors hover:bg-white/8"
                      >
                        {game.is_hidden ? (
                          <Eye className="h-3.5 w-3.5 text-slate-400" />
                        ) : (
                          <EyeOff className="h-3.5 w-3.5 text-slate-400" />
                        )}
                        <span>{game.is_hidden ? 'Unhide' : 'Hide'}</span>
                      </button>

                      {hasOpenableFolder && (
                        <button
                          type="button"
                          role="menuitem"
                          onClick={() => {
                            setMoreMenuOpen(false);
                            void openInstallFolder(game.id, activeSource?.id);
                          }}
                          className="flex w-full items-center gap-2.5 rounded-none px-3 py-2 text-left text-xs text-slate-200 transition-colors hover:bg-white/8"
                        >
                          <FolderOpen className="h-3.5 w-3.5 text-slate-400" />
                          <span>Open Folder</span>
                        </button>
                      )}

                      <button
                        type="button"
                        role="menuitem"
                        disabled={refreshingMeta}
                        onClick={() => void handleRefreshMetadata()}
                        className="flex w-full items-center gap-2.5 rounded-none px-3 py-2 text-left text-xs text-slate-200 transition-colors hover:bg-white/8 disabled:opacity-50"
                      >
                        <RefreshCw
                          className={`h-3.5 w-3.5 text-slate-400 ${
                            refreshingMeta ? 'animate-spin' : ''
                          }`}
                        />
                        <span>Refresh Metadata</span>
                      </button>

                      {canUninstall && (
                        <button
                          type="button"
                          role="menuitem"
                          onClick={() => {
                            setMoreMenuOpen(false);
                            void uninstallGame(game.id, activeSource?.id);
                          }}
                          className="flex w-full items-center gap-2.5 rounded-none px-3 py-2 text-left text-xs text-slate-200 transition-colors hover:bg-white/8"
                        >
                          <Trash2 className="h-3.5 w-3.5 text-slate-400" />
                          <span>Uninstall</span>
                        </button>
                      )}

                      <div className="my-1 border-t border-white/8" />

                      <button
                        type="button"
                        role="menuitem"
                        onClick={() => {
                          setMoreMenuOpen(false);
                          requestRemoveGames([game.id]);
                        }}
                        className="flex w-full items-center gap-2.5 rounded-none px-3 py-2 text-left text-xs text-rose-300 transition-colors hover:bg-rose-500/12"
                      >
                        <Trash2 className="h-3.5 w-3.5" />
                        <span>Remove</span>
                      </button>
                    </div>
                  )}
                </div>
              </div>
            </div>
          </div>
        </div>
      </div>

      {/* Balanced 2-Column Body */}
      <div className="relative z-0 grid grid-cols-1 gap-8 border-t border-white/[0.06] px-8 py-7 lg:grid-cols-[minmax(0,1fr)_320px]">
        {/* Left column: About + More in Collection */}
        <div className="min-w-0 space-y-8">
          <section>
            <h2 className="mb-3 text-sm font-semibold text-slate-100">About</h2>
            {game.description?.trim() ? (
              <p className="max-w-3xl whitespace-pre-line text-sm leading-relaxed text-slate-300">
                {game.description.trim()}
              </p>
            ) : (
              <p className="text-xs text-slate-500">No description available.</p>
            )}
          </section>

          {moreInSeries.length > 0 && rootSeries && (
            <section className="border-t border-white/[0.06] pt-6">
              <div className="mb-4 flex items-center justify-between gap-2">
                <h2 className="text-sm font-semibold text-slate-100">
                  More in {rootSeries.name}
                </h2>
                <button
                  type="button"
                  onClick={() => navigateSeriesHub(rootSeries.id)}
                  className="text-xs font-medium text-[#2DD4BF] transition-colors hover:text-[#5EEAD4]"
                >
                  View Collection →
                </button>
              </div>

              <div className="arcus-no-scrollbar flex gap-4 overflow-x-auto pb-2">
                {moreInSeries.map((item) => (
                  <div key={item.id} className="w-36 shrink-0">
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
            </section>
          )}
        </div>

        {/* Right column: Static Details Panel */}
        <aside className="min-w-0">
          <div className="rounded-none border border-white/10 bg-[#161B26] p-5">
            <h2 className="mb-4 text-sm font-semibold text-slate-100">Details</h2>

            <dl className="space-y-3 text-xs">
              {detailRows.map((row) => (
                <div
                  key={row.label}
                  className="flex flex-col gap-0.5 border-b border-white/[0.06] pb-2.5 last:border-b-0 last:pb-0"
                >
                  <dt className="text-[11px] font-medium text-slate-400">{row.label}</dt>
                  <dd className="break-words text-slate-100">{row.value}</dd>
                </div>
              ))}
            </dl>

            {sources.length > 0 && (
              <div className="mt-5 border-t border-white/[0.08] pt-4">
                <h3 className="mb-2.5 text-[11px] font-medium text-slate-400">
                  {sources.length > 1 ? 'Linked Sources' : 'Install Info'}
                </h3>
                <div className="space-y-2">
                  {sources.map((s) => (
                    <div
                      key={s.id}
                      className="rounded-none border border-white/[0.07] bg-[#0E1015]/70 px-3 py-2 text-xs"
                    >
                      <div className="flex items-center justify-between gap-2">
                        <span className="flex min-w-0 items-center gap-2 font-medium text-slate-200">
                          <StoreIcon store={s.launcher_type} className="h-3.5 w-3.5 shrink-0" />
                          <span className="truncate">
                            {s.edition_label?.trim() || LAUNCHER_LABELS[s.launcher_type]}
                          </span>
                        </span>
                        <span
                          className={`shrink-0 text-[10px] font-medium ${
                            s.is_installed ? 'text-[#2DD4BF]' : 'text-slate-500'
                          }`}
                        >
                          {s.is_installed ? 'Installed' : 'Not Installed'}
                        </span>
                      </div>
                      <p className="mt-1 text-[11px] text-slate-400">
                        {s.platform_label}
                        {s.install_size_bytes ? ` · ${formatBytes(s.install_size_bytes)}` : ''}
                      </p>
                    </div>
                  ))}
                </div>
              </div>
            )}
          </div>
        </aside>
      </div>
    </div>
  );
}
