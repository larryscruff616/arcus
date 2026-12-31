import { useMemo, useState } from 'react';
import { CheckCircle2, EyeOff, Gamepad2, GitMerge, Trash2 } from 'lucide-react';
import { toAssetUrl, toThumbAssetUrl } from '../lib/artwork';
import { compareNamesAZ, EDITION_TAG_LABELS, extractYear, LAUNCHER_LABELS } from '../lib/format';
import { useArcusCore } from '../store/ArcusStore';
import type { Game } from '../types/arcus';
import { ModalShell } from './ui/ModalShell';

const PC_LAUNCHERS = new Set(['steam', 'epic', 'gog', 'ea', 'xbox', 'ubisoft']);

const isCustomPcPlatform = (label: string | null | undefined) => {
  const n = (label ?? '').trim().toLowerCase();
  return !n || n === 'pc' || n.includes('windows');
};

const normalizeTitle = (raw: string) =>
  raw
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .replace(/[™®©℠]/g, '')
    .replace(/\((?:tm|r|c)\)/gi, '')
    .toLowerCase()
    .replace(/[^\p{L}\p{N}]+/gu, ' ')
    .trim();

const getGamePlatformKey = (game: Game) => {
  const sources = game.sources ?? [];
  if (sources.length === 0) return 'pc';
  if (
    sources.some(
      (s) => PC_LAUNCHERS.has(s.launcher_type) || (s.launcher_type === 'custom' && isCustomPcPlatform(s.platform_label))
    )
  ) {
    return 'pc';
  }
  const primary = sources.find((s) => s.is_default) ?? sources[0];
  return (primary?.platform_label ?? 'unknown').trim().toLowerCase() || 'unknown';
};

const isGameInstalled = (game: Game) => (game.sources ?? []).some((s) => s.is_installed);

const parseYearNumber = (game: Game) => {
  const parsed = Number.parseInt(extractYear(game.release_date) ?? '', 10);
  return Number.isFinite(parsed) ? parsed : null;
};

function sortGroupMembers(a: Game, b: Game): number {
  const instDiff = (isGameInstalled(a) ? 0 : 1) - (isGameInstalled(b) ? 0 : 1);
  if (instDiff !== 0) return instDiff;
  const [ya, yb] = [parseYearNumber(a), parseYearNumber(b)];
  if (ya !== null && yb !== null && ya !== yb) return ya - yb;
  if (ya !== yb) return ya !== null ? -1 : 1;
  return compareNamesAZ(a.title, b.title);
}

interface DuplicateGroup {
  key: string;
  platformBucket: string;
  games: Game[];
}

function Badge({ label, className }: { label: string; className: string }) {
  return <span className={`rounded-none px-1.5 py-0.5 text-[10px] ${className}`}>{label}</span>;
}

function DuplicateRow({
  game,
  stage,
  hideBusy,
  onFallback,
  onToggleHide,
  onRemove,
}: {
  game: Game;
  stage?: 'full' | 'none';
  hideBusy: boolean;
  onFallback: (next: 'full' | 'none') => void;
  onToggleHide: () => void;
  onRemove: () => void;
}) {
  const thumbUrl = toThumbAssetUrl(game.poster_path);
  const fullUrl = toAssetUrl(game.poster_path);
  const posterUrl = stage === 'none' ? undefined : stage === 'full' ? fullUrl : thumbUrl ?? fullUrl;
  const year = extractYear(game.release_date);
  const sources = game.sources ?? [];
  const editionTagLabel = game.edition_tag ? EDITION_TAG_LABELS[game.edition_tag] ?? game.edition_tag : null;
  const editionLabels = Array.from(new Set(sources.map((s) => s.edition_label?.trim()).filter((v): v is string => Boolean(v))));
  const platforms = Array.from(new Set(sources.map((s) => s.platform_label).filter(Boolean)));
  const sourceNames = Array.from(new Set(sources.map((s) => LAUNCHER_LABELS[s.launcher_type] ?? s.launcher_type)));

  return (
    <div className="flex items-center justify-between gap-3 px-3 py-2">
      <div className="flex min-w-0 items-center gap-3">
        <div className="aspect-[264/374] w-9 shrink-0 overflow-hidden rounded-none border border-white/10 bg-[#0E1015]">
          {posterUrl ? (
            <img
              src={posterUrl}
              alt={game.title}
              onError={() => onFallback(!stage && fullUrl && thumbUrl && thumbUrl !== fullUrl ? 'full' : 'none')}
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
            <span className="truncate text-[12px] font-medium text-slate-100">{game.title}</span>
            {year && <Badge label={year} className="border border-white/10 bg-[#0E1015] text-slate-400" />}
            {isGameInstalled(game) && (
              <Badge label="Installed" className="border border-emerald-500/30 bg-emerald-500/10 text-emerald-300" />
            )}
            {editionTagLabel && (
              <Badge label={editionTagLabel} className="border border-sky-500/30 bg-sky-500/10 text-sky-300" />
            )}
            {game.is_hidden && (
              <Badge label="Hidden" className="border border-amber-500/30 bg-amber-500/10 text-amber-300" />
            )}
          </div>
          <div className="mt-1 flex flex-wrap items-center gap-1.5">
            {sourceNames.map((n) => (
              <Badge key={n} label={n} className="border border-[#06C8C8]/25 bg-[#06C8C8]/10 text-[#2DD4BF]" />
            ))}
            {platforms.map((p) => (
              <Badge key={p} label={p} className="bg-white/5 text-slate-300" />
            ))}
            {editionLabels.map((l) => (
              <Badge key={l} label={l} className="border border-white/10 bg-[#0E1015] text-slate-300" />
            ))}
          </div>
        </div>
      </div>

      <div className="flex shrink-0 items-center gap-1.5">
        <button
          type="button"
          disabled={hideBusy}
          onClick={onToggleHide}
          className="inline-flex items-center gap-1 rounded-none border border-white/10 bg-[#161B26] px-2 py-1 text-[11px] font-medium text-slate-300 transition-colors hover:border-white/25 hover:text-white disabled:opacity-50"
        >
          <EyeOff className="h-3 w-3" />
          {game.is_hidden ? 'Unhide' : 'Hide'}
        </button>
        <button
          type="button"
          onClick={onRemove}
          className="inline-flex items-center gap-1 rounded-none border border-rose-500/35 bg-rose-500/10 px-2 py-1 text-[11px] font-medium text-rose-300 transition-colors hover:bg-rose-500/20"
        >
          <Trash2 className="h-3 w-3" />
          Remove
        </button>
      </div>
    </div>
  );
}

export function DuplicateFinderModal({ onClose }: { onClose: () => void }) {
  const { games, setActiveModal, toggleHideGame, requestRemoveGames, removeConfirm } = useArcusCore();
  const [posterFallbackStage, setPosterFallbackStage] = useState<Record<string, 'full' | 'none'>>({});
  const [busyHideIds, setBusyHideIds] = useState<Set<string>>(() => new Set());

  const duplicateGroups = useMemo<DuplicateGroup[]>(() => {
    const baseBuckets = new Map<string, { platformBucket: string; games: Game[] }>();
    for (const game of games) {
      const norm = normalizeTitle(game.title);
      if (!norm) continue;
      const platformBucket = getGamePlatformKey(game);
      const baseKey = `${norm}::${platformBucket}::${(game.edition_tag ?? '').trim().toLowerCase()}`;
      const existing = baseBuckets.get(baseKey);
      if (existing) existing.games.push(game);
      else baseBuckets.set(baseKey, { platformBucket, games: [game] });
    }

    const groups: DuplicateGroup[] = [];
    for (const [baseKey, bucket] of baseBuckets.entries()) {
      if (bucket.games.length < 2) continue;
      const withYear: { game: Game; year: number }[] = [];
      const withoutYear: Game[] = [];
      for (const game of bucket.games) {
        const year = parseYearNumber(game);
        if (year !== null) withYear.push({ game, year });
        else withoutYear.push(game);
      }

      // Split entries whose release years differ by more than 1 year (e.g. DOOM 1993 vs 2016)
      withYear.sort((a, b) => a.year - b.year);
      const clusters: { anchorYear: number; games: Game[] }[] = [];
      for (const entry of withYear) {
        const last = clusters[clusters.length - 1];
        if (last && entry.year - last.anchorYear <= 1) last.games.push(entry.game);
        else clusters.push({ anchorYear: entry.year, games: [entry.game] });
      }
      if (withoutYear.length > 0) {
        if (clusters.length === 1) clusters[0].games.push(...withoutYear);
        else clusters.push({ anchorYear: -1, games: withoutYear });
      }

      clusters.forEach((cluster, idx) => {
        if (cluster.games.length < 2) return;
        groups.push({
          key: `${baseKey}::${idx}`,
          platformBucket: bucket.platformBucket,
          games: [...cluster.games].sort(sortGroupMembers),
        });
      });
    }
    return groups.sort((a, b) => compareNamesAZ(a.games[0].title, b.games[0].title));
  }, [games]);

  const handleToggleHide = async (game: Game) => {
    if (busyHideIds.has(game.id)) return;
    setBusyHideIds((prev) => new Set(prev).add(game.id));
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
    <ModalShell
      onClose={onClose}
      maxWidthClass="max-w-4xl"
      maxHeightClass="max-h-[85vh]"
      panelClassName="bg-[#0E1015]"
      headerClassName="border-white/8 bg-[#131722]"
      footerClassName="justify-between border-white/8 bg-[#131722]"
      bodyClassName="min-h-[220px] overflow-y-auto p-4"
      disableEscape={removeConfirm !== null}
      icon={<GitMerge className="h-3.5 w-3.5 text-[#06C8C8]" />}
      title={
        <span className="flex items-center gap-2">
          Duplicate Finder
          <Badge
            label={`${duplicateGroups.length} ${duplicateGroups.length === 1 ? 'group' : 'groups'}`}
            className="border border-white/10 bg-[#0E1015] px-2 font-medium text-slate-300"
          />
        </span>
      }
      footer={
        <>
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
        </>
      }
    >
      {duplicateGroups.length === 0 ? (
        <div className="flex h-48 flex-col items-center justify-center gap-2 text-center">
          <CheckCircle2 className="h-6 w-6 text-[#06C8C8]" />
          <p className="text-[13px] font-semibold text-slate-100">No duplicate games found.</p>
          <p className="text-[11px] text-slate-400">
            Games with already-merged sources are excluded automatically.
          </p>
        </div>
      ) : (
        <div className="space-y-3">
          {duplicateGroups.map((group) => (
            <div key={group.key} className="rounded-none border border-white/10 bg-[#131722]">
              <div className="flex items-center justify-between gap-2 border-b border-white/[0.07] bg-[#161B26] px-3 py-2">
                <div className="flex min-w-0 items-center gap-2">
                  <span className="truncate text-[12px] font-semibold text-slate-100">
                    {group.games[0].title}
                  </span>
                  <Badge
                    label={group.platformBucket === 'pc' ? 'PC (Cross-Source)' : group.platformBucket}
                    className="shrink-0 border border-white/10 bg-[#0E1015] font-medium text-slate-400 uppercase"
                  />
                  <span className="shrink-0 text-[11px] text-slate-400">
                    {group.games.length} entries
                  </span>
                </div>
                <button
                  type="button"
                  onClick={() => setActiveModal({ type: 'merge_games', gameIds: group.games.map((g) => g.id) })}
                  className="inline-flex shrink-0 items-center gap-1.5 rounded-none bg-[#06C8C8] px-2.5 py-1 text-[11px] font-semibold text-[#081214] transition-colors hover:bg-[#1ADADA]"
                >
                  <GitMerge className="h-3 w-3" />
                  Merge
                </button>
              </div>
              <div className="divide-y divide-white/[0.06]">
                {group.games.map((game) => (
                  <DuplicateRow
                    key={game.id}
                    game={game}
                    stage={posterFallbackStage[game.id]}
                    hideBusy={busyHideIds.has(game.id)}
                    onFallback={(next) => setPosterFallbackStage((prev) => ({ ...prev, [game.id]: next }))}
                    onToggleHide={() => void handleToggleHide(game)}
                    onRemove={() => requestRemoveGames([game.id])}
                  />
                ))}
              </div>
            </div>
          ))}
        </div>
      )}
    </ModalShell>
  );
}
