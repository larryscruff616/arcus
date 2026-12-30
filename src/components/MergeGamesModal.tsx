import { useCallback, useEffect, useMemo, useState } from 'react';
import { Gamepad2, GitMerge, Loader2, X } from 'lucide-react';
import { toAssetUrl } from '../lib/artwork';
import { LAUNCHER_LABELS } from '../lib/format';
import { useArcusCore } from '../store/ArcusStore';
import { StoreIcon } from './StoreIcons';

export function MergeGamesModal({
  gameIds,
  onClose,
}: {
  gameIds: string[];
  onClose: () => void;
}) {
  const { games, mergeGames } = useArcusCore();

  const targetGames = useMemo(() => {
    const seen = new Set<string>();
    const byId = new Map(games.map((g) => [g.id, g]));
    const resolved = [];
    for (const id of gameIds) {
      if (seen.has(id)) continue;
      seen.add(id);
      const found = byId.get(id);
      if (found) resolved.push(found);
    }
    return resolved;
  }, [gameIds, games]);

  const [primaryId, setPrimaryId] = useState<string>(() => {
    const withPoster = targetGames.find((g) => Boolean(g.poster_path));
    return withPoster?.id ?? targetGames[0]?.id ?? '';
  });

  const [sourceLabels, setSourceLabels] = useState<Record<string, string>>(() => {
    const init: Record<string, string> = {};
    for (const game of targetGames) {
      for (const src of game.sources ?? []) {
        init[src.id] = src.edition_label?.trim() || game.title;
      }
    }
    return init;
  });

  const [submitting, setSubmitting] = useState(false);
  const [failedPosters, setFailedPosters] = useState<Set<string>>(() => new Set());

  // Backfill labels if new sources arrive while the modal is open
  useEffect(() => {
    setSourceLabels((prev) => {
      let changed = false;
      const next = { ...prev };
      for (const game of targetGames) {
        for (const src of game.sources ?? []) {
          if (!(src.id in next)) {
            next[src.id] = src.edition_label?.trim() || game.title;
            changed = true;
          }
        }
      }
      return changed ? next : prev;
    });
  }, [targetGames]);

  useEffect(() => {
    if (targetGames.length === 0) return;
    if (!targetGames.some((g) => g.id === primaryId)) {
      const withPoster = targetGames.find((g) => Boolean(g.poster_path));
      setPrimaryId(withPoster?.id ?? targetGames[0].id);
    }
  }, [primaryId, targetGames]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        if (!submitting) {
          onClose();
        }
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [onClose, submitting]);

  const handleMerge = useCallback(async () => {
    if (submitting || !primaryId || targetGames.length < 2) return;
    const secondaryIds = targetGames.filter((g) => g.id !== primaryId).map((g) => g.id);
    if (secondaryIds.length === 0) return;

    setSubmitting(true);
    try {
      const ok = await mergeGames(primaryId, secondaryIds, sourceLabels);
      if (ok === true) {
        onClose();
      }
    } finally {
      setSubmitting(false);
    }
  }, [mergeGames, onClose, primaryId, sourceLabels, submitting, targetGames]);

  const primaryGame = targetGames.find((g) => g.id === primaryId) ?? targetGames[0];

  return (
    <div
      className="fixed inset-0 z-[60] flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm"
      onContextMenu={(e) => e.preventDefault()}
      onWheel={(e) => e.stopPropagation()}
    >
      <div
        className="arcus-animate-in flex w-full max-w-xl flex-col overflow-hidden rounded-none border border-white/12 bg-[#0E1015] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header */}
        <div className="flex shrink-0 items-center justify-between border-b border-white/8 bg-[#131722] px-4 py-2.5">
          <div className="flex items-center gap-2">
            <GitMerge className="h-3.5 w-3.5 text-[#06C8C8]" />
            <h2 className="text-[13px] font-semibold text-slate-100">
              Merge Games ({targetGames.length})
            </h2>
          </div>
          <button
            type="button"
            disabled={submitting}
            onClick={onClose}
            className="rounded-none p-1 text-slate-400 transition-colors hover:bg-white/6 hover:text-slate-100 disabled:opacity-40"
            aria-label="Close"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* Body */}
        <div className="space-y-2.5 px-4 py-3">
          <p className="text-[12px] text-slate-400">
            Select the primary game to keep its title, cover art, metadata, and collection. All
            sources from the other selected games will be combined under it.
          </p>

          <div className="max-h-[55vh] space-y-2 overflow-y-auto pr-1">
            {targetGames.map((game) => {
              const isPrimary = game.id === primaryId;
              const posterUrl = toAssetUrl(game.poster_path);
              const platforms = Array.from(
                new Set((game.sources ?? []).map((s) => s.platform_label).filter(Boolean))
              );
              const sources = game.sources ?? [];

              return (
                <div
                  key={game.id}
                  className={`rounded-none border transition-colors ${
                    isPrimary
                      ? 'border-[#06C8C8]/60 bg-[#06C8C8]/[0.06]'
                      : 'border-white/[0.08] bg-[#131722]'
                  }`}
                >
                  <button
                    type="button"
                    disabled={submitting}
                    onClick={() => setPrimaryId(game.id)}
                    className="flex w-full items-center gap-3 px-3 py-2 text-left disabled:cursor-not-allowed disabled:opacity-60"
                  >
                    <span
                      className={`flex h-4 w-4 shrink-0 items-center justify-center rounded-none border ${
                        isPrimary ? 'border-[#06C8C8]' : 'border-white/25'
                      }`}
                    >
                      {isPrimary && <span className="h-2 w-2 rounded-none bg-[#06C8C8]" />}
                    </span>

                    <div className="aspect-[264/374] w-8 shrink-0 overflow-hidden rounded-none border border-white/10 bg-[#0E1015]">
                      {posterUrl && !failedPosters.has(game.id) ? (
                        <img
                          src={posterUrl}
                          alt={game.title}
                          onError={() =>
                            setFailedPosters((prev) => {
                              const next = new Set(prev);
                              next.add(game.id);
                              return next;
                            })
                          }
                          className="h-full w-full object-contain"
                        />
                      ) : (
                        <div className="flex h-full w-full items-center justify-center text-slate-600">
                          <Gamepad2 className="h-3.5 w-3.5" />
                        </div>
                      )}
                    </div>

                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-2">
                        <span className="truncate text-[13px] font-semibold text-slate-100">
                          {game.title}
                        </span>
                        {isPrimary && (
                          <span className="shrink-0 rounded-none border border-[#06C8C8]/40 bg-[#06C8C8]/14 px-2 py-0.5 text-[10px] font-semibold text-[#2DD4BF]">
                            Primary Game
                          </span>
                        )}
                      </div>
                      {platforms.length > 0 && (
                        <div className="mt-1 flex flex-wrap gap-1">
                          {platforms.map((platform) => (
                            <span
                              key={platform}
                              className="rounded-none bg-white/6 px-1.5 py-0.5 text-[10px] text-slate-300"
                            >
                              {platform}
                            </span>
                          ))}
                        </div>
                      )}
                    </div>
                  </button>

                  <div className="border-t border-white/[0.06] px-3 py-2">
                    {sources.length === 0 ? (
                      <p className="text-[11px] text-slate-500 italic">
                        No linked sources for this game.
                      </p>
                    ) : (
                      <div className="space-y-1.5">
                        {sources.map((src) => (
                          <div
                            key={src.id}
                            className="flex flex-wrap items-center gap-2 rounded-none bg-[#0E1015]/70 px-2 py-1.5"
                          >
                            <div className="flex shrink-0 items-center gap-1.5 text-[11px] text-slate-300">
                              <StoreIcon
                                store={src.launcher_type}
                                className="h-3.5 w-3.5 text-[#06C8C8]"
                              />
                              <span>{LAUNCHER_LABELS[src.launcher_type]}</span>
                              <span className="rounded-none bg-white/5 px-1.5 py-0.5 text-[10px] text-slate-400">
                                {src.platform_label}
                              </span>
                            </div>
                            <label className="flex min-w-[180px] flex-1 items-center gap-1.5">
                              <span className="shrink-0 text-[10px] text-slate-500">
                                Play Menu Label
                              </span>
                              <input
                                type="text"
                                disabled={submitting}
                                value={sourceLabels[src.id] ?? ''}
                                onChange={(e) =>
                                  setSourceLabels((prev) => ({
                                    ...prev,
                                    [src.id]: e.target.value,
                                  }))
                                }
                                placeholder={game.title}
                                className="min-w-0 flex-1 rounded-none border border-white/10 bg-[#161B26] px-2 py-0.5 text-[11px] text-slate-100 placeholder-slate-500 outline-none focus:border-[#06C8C8] disabled:opacity-50"
                              />
                            </label>
                          </div>
                        ))}
                      </div>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        </div>

        {/* Footer */}
        <div className="flex shrink-0 items-center justify-between gap-3 border-t border-white/8 bg-[#131722] px-4 py-2.5">
          <span className="truncate text-[11px] text-slate-400">
            {primaryGame ? `Keeping metadata from "${primaryGame.title}"` : 'Select a primary game'}
          </span>
          <div className="flex shrink-0 items-center gap-2">
            <button
              type="button"
              disabled={submitting}
              onClick={onClose}
              className="rounded-none border border-white/10 bg-[#161B26] px-2.5 py-1 text-[12px] font-medium text-slate-300 transition-colors hover:bg-white/6 hover:text-slate-100 disabled:opacity-40"
            >
              Cancel
            </button>
            <button
              type="button"
              disabled={submitting || !primaryId || targetGames.length < 2}
              onClick={() => void handleMerge()}
              className="inline-flex items-center gap-1.5 rounded-none bg-[#06C8C8] px-3 py-1 text-[12px] font-semibold text-[#081214] transition-colors hover:bg-[#1ADADA] disabled:opacity-50"
            >
              {submitting ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <GitMerge className="h-3.5 w-3.5" />
              )}
              Merge Games
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
