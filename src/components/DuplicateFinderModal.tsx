import { useEffect, useMemo, useState } from 'react';
import { CheckCircle2, EyeOff, Gamepad2, GitMerge, Trash2, X } from 'lucide-react';
import { toAssetUrl, toThumbAssetUrl } from '../lib/artwork';
import {
  compareNamesAZ,
  EDITION_TAG_LABELS,
  extractYear,
  LAUNCHER_LABELS,
} from '../lib/format';
import { useArcusCore } from '../store/ArcusStore';
import type { Game } from '../types/arcus';

const PC_LAUNCHERS = new Set(['steam', 'epic', 'gog', 'ea', 'xbox', 'ubisoft']);

function isCustomPcPlatform(label: string | null | undefined): boolean {
  const normalized = (label ?? '').trim().toLowerCase();
  return !normalized || normalized === 'pc' || normalized.includes('windows');
}

function normalizeTitle(raw: string): string {
  return raw
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .replace(/[™®©℠]/g, '')
    .replace(/\((?:tm|r|c)\)/gi, '')
    .toLowerCase()
    .replace(/[^\p{L}\p{N}]+/gu, ' ')
    .trim();
}

function getGamePlatformKey(game: Game): string {
  const sources = game.sources ?? [];
  if (sources.length === 0) return 'pc';
  const hasPc = sources.some(
    (s) =>
      PC_LAUNCHERS.has(s.launcher_type) ||
      (s.launcher_type === 'custom' && isCustomPcPlatform(s.platform_label))
  );
  if (hasPc) return 'pc';
  const primary = sources.find((s) => s.is_default) ?? sources[0];
  return (primary?.platform_label ?? 'unknown').trim().toLowerCase() || 'unknown';
}

function isGameInstalled(game: Game): boolean {
  return (game.sources ?? []).some((s) => s.is_installed);
}

function parseYearNumber(game: Game): number | null {
  const raw = extractYear(game.release_date);
  if (!raw) return null;
  const parsed = Number.parseInt(raw, 10);
  return Number.isFinite(parsed) ? parsed : null;
}

function sortGroupMembers(a: Game, b: Game): number {
  const aInstalled = isGameInstalled(a) ? 0 : 1;
  const bInstalled = isGameInstalled(b) ? 0 : 1;
  if (aInstalled !== bInstalled) return aInstalled - bInstalled;

  const aYear = parseYearNumber(a);
  const bYear = parseYearNumber(b);
  if (aYear !== null && bYear !== null && aYear !== bYear) {
    return aYear - bYear;
  }
  if (aYear !== null && bYear === null) return -1;
  if (aYear === null && bYear !== null) return 1;

  return compareNamesAZ(a.title, b.title);
}

interface DuplicateGroup {
  key: string;
  normalizedTitle: string;
  platformBucket: string;
  games: Game[];
}

export function DuplicateFinderModal({ onClose }: { onClose: () => void }) {
  const { games, setActiveModal, toggleHideGame, requestRemoveGames, removeConfirm } = useArcusCore();
  const [posterFallbackStage, setPosterFallbackStage] = useState<Record<string, 'full' | 'none'>>(
    {}
  );
  const [busyHideIds, setBusyHideIds] = useState<Set<string>>(() => new Set());

  const duplicateGroups = useMemo<DuplicateGroup[]>(() => {
    const baseBuckets = new Map<
      string,
      { normalizedTitle: string; platformBucket: string; games: Game[] }
    >();

    for (const game of games) {
      const norm = normalizeTitle(game.title);
      if (!norm) continue;
      const platformBucket = getGamePlatformKey(game);
      const editionKey = (game.edition_tag ?? '').trim().toLowerCase();
      const baseKey = `${norm}::${platformBucket}::${editionKey}`;
      const existing = baseBuckets.get(baseKey);
      if (existing) {
        existing.games.push(game);
      } else {
        baseBuckets.set(baseKey, {
          normalizedTitle: norm,
          platformBucket,
          games: [game],
        });
      }
    }

    const groups: DuplicateGroup[] = [];

    for (const [baseKey, bucket] of baseBuckets.entries()) {
      if (bucket.games.length < 2) continue;

      const withYear: { game: Game; year: number }[] = [];
      const withoutYear: Game[] = [];

      for (const game of bucket.games) {
        const year = parseYearNumber(game);
        if (year !== null) {
          withYear.push({ game, year });
        } else {
          withoutYear.push(game);
        }
      }

      // Split entries whose release years differ by more than 1 year (e.g. DOOM 1993 vs 2016)
      withYear.sort((a, b) => a.year - b.year);
      const clusters: { anchorYear: number; games: Game[] }[] = [];
      for (const entry of withYear) {
        const last = clusters[clusters.length - 1];
        if (last && entry.year - last.anchorYear <= 1) {
          last.games.push(entry.game);
        } else {
          clusters.push({ anchorYear: entry.year, games: [entry.game] });
        }
      }

      if (withoutYear.length > 0) {
        if (clusters.length === 1) {
          clusters[0].games.push(...withoutYear);
        } else {
          clusters.push({ anchorYear: -1, games: withoutYear });
        }
      }

      clusters.forEach((cluster, idx) => {
        if (cluster.games.length < 2) return;
        const sortedMembers = [...cluster.games].sort(sortGroupMembers);
        groups.push({
          key: `${baseKey}::${idx}`,
          normalizedTitle: bucket.normalizedTitle,
          platformBucket: bucket.platformBucket,
          games: sortedMembers,
        });
      });
    }

    return groups.sort((a, b) => compareNamesAZ(a.games[0].title, b.games[0].title));
  }, [games]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (removeConfirm !== null) return;
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [onClose, removeConfirm]);

  const handleMergeGroup = (group: DuplicateGroup) => {
    setActiveModal({
      type: 'merge_games',
      gameIds: group.games.map((g) => g.id),
    });
  };

  const handleToggleHide = async (game: Game) => {
    if (busyHideIds.has(game.id)) return;
    setBusyHideIds((prev) => {
      const next = new Set(prev);
      next.add(game.id);
      return next;
    });
    try {
      await toggleHideGame([game.id], !game.is_hidden);
    } finally {
      setBusyHideIds((prev) => {
        const next = new Set(prev);
        next.delete(game.id);
        return next;
      });
    }
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm"
      onContextMenu={(e) => e.preventDefault()}
      onWheel={(e) => e.stopPropagation()}
    >
      <div
        className="arcus-animate-in flex max-h-[85vh] w-full max-w-4xl flex-col overflow-hidden rounded-none border border-white/12 bg-[#0E1015] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header */}
        <div className="flex shrink-0 items-center justify-between border-b border-white/8 bg-[#131722] px-4 py-2.5">
          <div className="flex items-center gap-2">
            <GitMerge className="h-3.5 w-3.5 text-[#06C8C8]" />
            <h2 className="text-[13px] font-semibold text-slate-100">
              Duplicate Finder
            </h2>
            <span className="rounded-none border border-white/10 bg-[#0E1015] px-2 py-0.5 text-[10px] font-medium text-slate-300">
              {duplicateGroups.length} {duplicateGroups.length === 1 ? 'group' : 'groups'}
            </span>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="rounded-none p-1 text-slate-400 transition-colors hover:bg-white/6 hover:text-slate-100"
            aria-label="Close"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* Body */}
        <div className="min-h-[220px] flex-1 overflow-y-auto p-4">
          {duplicateGroups.length === 0 ? (
            <div className="flex h-48 flex-col items-center justify-center gap-2 text-center">
              <CheckCircle2 className="h-6 w-6 text-[#06C8C8]" />
              <p className="text-[13px] font-semibold text-slate-100">
                No duplicate games found.
              </p>
              <p className="text-[11px] text-slate-400">
                Games with already-merged sources are excluded automatically.
              </p>
            </div>
          ) : (
            <div className="space-y-3">
              {duplicateGroups.map((group) => (
                <div
                  key={group.key}
                  className="rounded-none border border-white/10 bg-[#131722]"
                >
                  <div className="flex items-center justify-between gap-2 border-b border-white/[0.07] bg-[#161B26] px-3 py-2">
                    <div className="flex min-w-0 items-center gap-2">
                      <span className="truncate text-[12px] font-semibold text-slate-100">
                        {group.games[0].title}
                      </span>
                      <span className="shrink-0 rounded-none border border-white/10 bg-[#0E1015] px-1.5 py-0.5 text-[10px] font-medium text-slate-400 uppercase">
                        {group.platformBucket === 'pc' ? 'PC (Cross-Source)' : group.platformBucket}
                      </span>
                      <span className="shrink-0 text-[11px] text-slate-400">
                        {group.games.length} entries
                      </span>
                    </div>
                    <button
                      type="button"
                      onClick={() => handleMergeGroup(group)}
                      className="inline-flex shrink-0 items-center gap-1.5 rounded-none bg-[#06C8C8] px-2.5 py-1 text-[11px] font-semibold text-[#081214] transition-colors hover:bg-[#1ADADA]"
                    >
                      <GitMerge className="h-3 w-3" />
                      Merge
                    </button>
                  </div>

                  <div className="divide-y divide-white/[0.06]">
                    {group.games.map((game) => {
                      const stage = posterFallbackStage[game.id];
                      const thumbUrl = toThumbAssetUrl(game.poster_path);
                      const fullUrl = toAssetUrl(game.poster_path);
                      const posterUrl =
                        stage === 'none'
                          ? undefined
                          : stage === 'full'
                            ? fullUrl
                            : thumbUrl ?? fullUrl;
                      const year = extractYear(game.release_date);
                      const installed = isGameInstalled(game);
                      const editionTagLabel = game.edition_tag
                        ? EDITION_TAG_LABELS[game.edition_tag] ?? game.edition_tag
                        : null;
                      const editionLabels = Array.from(
                        new Set(
                          (game.sources ?? [])
                            .map((s) => s.edition_label?.trim())
                            .filter((v): v is string => Boolean(v))
                        )
                      );
                      const platforms = Array.from(
                        new Set((game.sources ?? []).map((s) => s.platform_label).filter(Boolean))
                      );
                      const sourceNames = Array.from(
                        new Set(
                          (game.sources ?? []).map(
                            (s) => LAUNCHER_LABELS[s.launcher_type] ?? s.launcher_type
                          )
                        )
                      );
                      const hideBusy = busyHideIds.has(game.id);

                      return (
                        <div
                          key={game.id}
                          className="flex items-center justify-between gap-3 px-3 py-2"
                        >
                          <div className="flex min-w-0 items-center gap-3">
                            <div className="aspect-[264/374] w-9 shrink-0 overflow-hidden rounded-none border border-white/10 bg-[#0E1015]">
                              {posterUrl ? (
                                <img
                                  src={posterUrl}
                                  alt={game.title}
                                  onError={() => {
                                    setPosterFallbackStage((prev) => {
                                      const cur = prev[game.id];
                                      if (!cur && fullUrl && thumbUrl && thumbUrl !== fullUrl) {
                                        return { ...prev, [game.id]: 'full' };
                                      }
                                      return { ...prev, [game.id]: 'none' };
                                    });
                                  }}
                                  className="h-full w-full object-contain"
                                />
                              ) : (
                                <div className="flex h-full w-full items-center justify-center text-slate-600">
                                  <Gamepad2 className="h-3.5 w-3.5" />
                                </div>
                              )}
                            </div>

                            <div className="min-w-0">
                              <div className="flex flex-wrap items-center gap-2">
                                <span className="truncate text-[12px] font-medium text-slate-100">
                                  {game.title}
                                </span>
                                {year && (
                                  <span className="rounded-none border border-white/10 bg-[#0E1015] px-1.5 py-0.5 text-[10px] text-slate-400">
                                    {year}
                                  </span>
                                )}
                                {installed && (
                                  <span className="rounded-none border border-emerald-500/30 bg-emerald-500/10 px-1.5 py-0.5 text-[10px] text-emerald-300">
                                    Installed
                                  </span>
                                )}
                                {editionTagLabel && (
                                  <span className="rounded-none border border-sky-500/30 bg-sky-500/10 px-1.5 py-0.5 text-[10px] text-sky-300">
                                    {editionTagLabel}
                                  </span>
                                )}
                                {game.is_hidden && (
                                  <span className="rounded-none border border-amber-500/30 bg-amber-500/10 px-1.5 py-0.5 text-[10px] text-amber-300">
                                    Hidden
                                  </span>
                                )}
                              </div>
                              <div className="mt-1 flex flex-wrap items-center gap-1.5 text-[10px] text-slate-400">
                                {sourceNames.map((name) => (
                                  <span
                                    key={name}
                                    className="rounded-none border border-[#06C8C8]/25 bg-[#06C8C8]/10 px-1.5 py-0.5 text-[#2DD4BF]"
                                  >
                                    {name}
                                  </span>
                                ))}
                                {platforms.map((platform) => (
                                  <span
                                    key={platform}
                                    className="rounded-none bg-white/5 px-1.5 py-0.5 text-slate-300"
                                  >
                                    {platform}
                                  </span>
                                ))}
                                {editionLabels.map((label) => (
                                  <span
                                    key={label}
                                    className="rounded-none border border-white/10 bg-[#0E1015] px-1.5 py-0.5 text-slate-300"
                                  >
                                    {label}
                                  </span>
                                ))}
                              </div>
                            </div>
                          </div>

                          <div className="flex shrink-0 items-center gap-1.5">
                            <button
                              type="button"
                              disabled={hideBusy}
                              onClick={() => void handleToggleHide(game)}
                              className="inline-flex items-center gap-1 rounded-none border border-white/10 bg-[#161B26] px-2 py-1 text-[11px] font-medium text-slate-300 transition-colors hover:border-white/25 hover:text-white disabled:opacity-50"
                            >
                              <EyeOff className="h-3 w-3" />
                              {game.is_hidden ? 'Unhide' : 'Hide'}
                            </button>
                            <button
                              type="button"
                              onClick={() => requestRemoveGames([game.id])}
                              className="inline-flex items-center gap-1 rounded-none border border-rose-500/35 bg-rose-500/10 px-2 py-1 text-[11px] font-medium text-rose-300 transition-colors hover:bg-rose-500/20"
                            >
                              <Trash2 className="h-3 w-3" />
                              Remove
                            </button>
                          </div>
                        </div>
                      );
                    })}
                  </div>
                </div>
              ))}
            </div>
          )}
        </div>

        {/* Footer */}
        <div className="flex shrink-0 items-center justify-between border-t border-white/8 bg-[#131722] px-4 py-2.5">
          <span className="text-[11px] text-slate-400">
            Matches normalized titles ignoring case, diacritics, punctuation, and ™/® symbols.
          </span>
          <button
            type="button"
            onClick={onClose}
            className="rounded-none border border-white/10 bg-[#161B26] px-3 py-1 text-[12px] font-medium text-slate-200 transition-colors hover:bg-white/6 hover:text-white"
          >
            Close
          </button>
        </div>
      </div>
    </div>
  );
}
