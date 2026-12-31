import { type ReactNode, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  ArrowLeft,
  ArrowRight,
  Check,
  Image as ImageIcon,
  Loader2,
  Lock,
  Search,
} from 'lucide-react';
import type {
  ArtworkCandidate,
  ArtworkCandidates,
  ArtworkPaths,
  Game,
  MetadataSearchResult,
  MetadataSourceId,
} from '../types/arcus';
import { arcusApi } from '../lib/api';
import { toAssetUrl } from '../lib/artwork';
import {
  compareNamesAZ,
  CONTROLLER_LABELS,
  extractYear,
  formatIsoToDDMMYYYY,
  normalizeControllerSupport,
  stripTrademarkSymbols,
  toSmartTitleCase,
} from '../lib/format';
import { useArcusCore, useArcusToasts } from '../store/ArcusStore';
import { ModalShell } from './ui/ModalShell';

export const METADATA_SOURCE_OPTIONS: { id: MetadataSourceId; label: string }[] = [
  { id: 'igdb', label: 'IGDB' },
  { id: 'gog', label: 'GOG' },
  { id: 'steam', label: 'Steam' },
  { id: 'launchbox', label: 'LaunchBox' },
  { id: 'steamgriddb', label: 'SteamGridDB' },
];

type SupportedArtworkKind = 'poster' | 'hero' | 'logo';
type CompareFieldKey =
  | 'release_date'
  | 'developer'
  | 'publisher'
  | 'franchise'
  | 'controller_support'
  | 'description'
  | SupportedArtworkKind;

const ARTWORK_KIND_LABELS: Record<SupportedArtworkKind, string> = {
  poster: 'Cover',
  hero: 'Hero',
  logo: 'Logo',
};

const SGDB_TABS: { key: SupportedArtworkKind; label: string; emptyLabel: string }[] = [
  { key: 'poster', label: 'Covers', emptyLabel: 'covers' },
  { key: 'hero', label: 'Heroes', emptyLabel: 'heroes' },
  { key: 'logo', label: 'Logos', emptyLabel: 'logos' },
];

const TEXT_FIELDS: { key: CompareFieldKey; label: string; multiline?: boolean }[] = [
  { key: 'release_date', label: 'Release Date' },
  { key: 'developer', label: 'Developer' },
  { key: 'publisher', label: 'Publisher' },
  { key: 'franchise', label: 'Franchise' },
  { key: 'controller_support', label: 'Controller Support' },
  { key: 'description', label: 'Synopsis', multiline: true },
];

const IMAGE_FIELDS: {
  key: SupportedArtworkKind;
  label: string;
  frameClass: string;
  fitClass: string;
}[] = [
  { key: 'poster', label: 'Cover Art', frameClass: 'aspect-[264/374] w-28', fitClass: 'object-contain' },
  { key: 'hero', label: 'Background Image', frameClass: 'aspect-video w-full max-w-[260px]', fitClass: 'object-cover' },
  { key: 'logo', label: 'Clear Logo', frameClass: 'aspect-[3/1] w-full max-w-[240px] p-2', fitClass: 'object-contain' },
];

const ALL_COMPARE_FIELDS: CompareFieldKey[] = [
  ...TEXT_FIELDS.map((f) => f.key),
  ...IMAGE_FIELDS.map((f) => f.key),
];

const BTN_SECONDARY =
  'inline-flex items-center gap-1.5 rounded-none border border-white/10 bg-[#161B26] px-2.5 py-1 text-[12px] font-medium text-slate-300 transition-colors hover:bg-white/6 hover:text-slate-100 disabled:cursor-not-allowed disabled:opacity-50';
const BTN_PRIMARY =
  'inline-flex items-center gap-1.5 rounded-none bg-[#06C8C8] px-2.5 py-1 text-[12px] font-semibold text-[#081214] transition-colors hover:bg-[#1ADADA] disabled:opacity-50';
const SELECT_CLASS =
  'min-w-0 flex-1 rounded-none border border-white/12 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8] disabled:cursor-not-allowed disabled:opacity-50';

function getArtworkListByKind(art: ArtworkCandidates, kind: SupportedArtworkKind): ArtworkCandidate[] {
  return kind === 'poster' ? art.posters ?? [] : kind === 'hero' ? art.heroes ?? [] : art.logos ?? [];
}

function formatSourceLabel(sourceId: string): string {
  return METADATA_SOURCE_OPTIONS.find((o) => o.id === sourceId)?.label ?? sourceId.toUpperCase();
}

function formatCompareDate(raw: string | null | undefined): string {
  const trimmed = raw?.trim();
  return trimmed ? formatIsoToDDMMYYYY(trimmed) || trimmed : '';
}

function formatCompareController(raw: string | null | undefined): string {
  const trimmed = raw?.trim();
  return trimmed ? CONTROLLER_LABELS[normalizeControllerSupport(trimmed)] : '';
}

function errMessage(err: unknown): string {
  if (typeof err === 'string') return err;
  if (err && typeof err === 'object' && 'message' in err) {
    return String((err as { message: unknown }).message);
  }
  return String(err);
}

function getFieldPair(
  field: CompareFieldKey,
  game: Game | undefined,
  candidate: MetadataSearchResult
): { oldRaw: string; newRaw: string } {
  switch (field) {
    case 'release_date':
      return { oldRaw: formatCompareDate(game?.release_date), newRaw: formatCompareDate(candidate.release_date) };
    case 'developer':
      return { oldRaw: game?.developer?.trim() ?? '', newRaw: candidate.developer?.trim() ?? '' };
    case 'publisher':
      return { oldRaw: game?.publisher?.trim() ?? '', newRaw: candidate.publisher?.trim() ?? '' };
    case 'franchise':
      return { oldRaw: game?.franchise?.trim() ?? '', newRaw: candidate.franchise_name?.trim() ?? '' };
    case 'controller_support':
      return {
        oldRaw: game?.controller_support ? formatCompareController(game.controller_support) : '',
        newRaw: candidate.controller_support ? formatCompareController(candidate.controller_support) : '',
      };
    case 'description':
      return { oldRaw: game?.description?.trim() ?? '', newRaw: candidate.description?.trim() ?? '' };
    case 'poster':
      return { oldRaw: toAssetUrl(game?.poster_path) ?? '', newRaw: candidate.cover_url?.trim() ?? '' };
    case 'hero':
      return { oldRaw: toAssetUrl(game?.hero_path) ?? '', newRaw: candidate.hero_url?.trim() ?? '' };
    case 'logo':
      return { oldRaw: toAssetUrl(game?.logo_path) ?? '', newRaw: candidate.logo_url?.trim() ?? '' };
  }
}

function computeDefaultChoices(
  game: Game | undefined,
  candidate: MetadataSearchResult
): Record<CompareFieldKey, 'old' | 'new'> {
  const result = {} as Record<CompareFieldKey, 'old' | 'new'>;
  for (const field of ALL_COMPARE_FIELDS) {
    const { oldRaw, newRaw } = getFieldPair(field, game, candidate);
    const isImage = field === 'poster' || field === 'hero' || field === 'logo';
    if (!newRaw || (field === 'franchise' && game?.is_franchise_locked) || (!isImage && newRaw.trim() === oldRaw.trim())) {
      result[field] = 'old';
    } else {
      result[field] = 'new';
    }
  }
  return result;
}

function FallbackImg({
  src,
  fallbackSrc,
  alt,
  className,
  loading,
  decoding,
  iconClassName = 'h-5 w-5',
}: {
  src?: string | null;
  fallbackSrc?: string | null;
  alt: string;
  className?: string;
  loading?: 'lazy' | 'eager';
  decoding?: 'async' | 'sync' | 'auto';
  iconClassName?: string;
}) {
  const [failedSrcs, setFailedSrcs] = useState<Record<string, boolean>>({});
  const activeSrc =
    src && !failedSrcs[src]
      ? src
      : fallbackSrc && fallbackSrc !== src && !failedSrcs[fallbackSrc]
      ? fallbackSrc
      : null;

  if (!activeSrc) {
    return (
      <div className="flex h-full w-full items-center justify-center text-slate-600">
        <ImageIcon className={iconClassName} />
      </div>
    );
  }
  return (
    <img
      src={activeSrc}
      alt={alt}
      loading={loading}
      decoding={decoding}
      className={className}
      onError={() => setFailedSrcs((prev) => (prev[activeSrc] ? prev : { ...prev, [activeSrc]: true }))}
    />
  );
}

function SearchBarForm({
  query,
  source,
  placeholder,
  disabled,
  loading,
  onQueryChange,
  onSourceChange,
  onSubmit,
}: {
  query: string;
  source: MetadataSourceId;
  placeholder: string;
  disabled?: boolean;
  loading: boolean;
  onQueryChange: (value: string) => void;
  onSourceChange: (value: MetadataSourceId) => void;
  onSubmit: () => void;
}) {
  return (
    <form
      className="flex shrink-0 items-center gap-2 border-b border-white/8 bg-[#131722]/60 px-4 py-2.5"
      onSubmit={(e) => {
        e.preventDefault();
        onSubmit();
      }}
    >
      <input
        type="text"
        disabled={disabled}
        value={query}
        onChange={(e) => onQueryChange(e.target.value)}
        placeholder={placeholder}
        autoFocus
        className="min-w-0 flex-1 rounded-none border border-white/10 bg-[#161B26] px-2.5 py-1 text-[12px] text-slate-100 placeholder-slate-500 outline-none focus:border-[#06C8C8] disabled:cursor-not-allowed disabled:opacity-50"
      />
      <select
        disabled={disabled}
        value={source}
        onChange={(e) => onSourceChange(e.target.value as MetadataSourceId)}
        className="rounded-none border border-white/10 bg-[#161B26] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8] disabled:cursor-not-allowed disabled:opacity-50"
      >
        {METADATA_SOURCE_OPTIONS.map((opt) => (
          <option key={opt.id} value={opt.id} className="bg-[#161B26]">
            {opt.label}
          </option>
        ))}
      </select>
      <button type="submit" disabled={loading || disabled} className={BTN_PRIMARY}>
        {loading ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Search className="h-3.5 w-3.5" />}
        Search
      </button>
    </form>
  );
}

function GameSearchResultRow({
  item,
  selected,
  disabled,
  subtitle,
  showDetails,
  trailing,
  onClick,
  onDoubleClick,
}: {
  item: MetadataSearchResult;
  selected?: boolean;
  disabled?: boolean;
  subtitle?: string;
  showDetails?: boolean;
  trailing?: ReactNode;
  onClick: () => void;
  onDoubleClick?: () => void;
}) {
  const metaLine = [item.developer, item.publisher].filter(Boolean).join(' · ');
  const mediaPills = showDetails
    ? [item.cover_url && 'Cover', item.hero_url && 'Hero', item.logo_url && 'Logo'].filter((p): p is string => Boolean(p))
    : [];

  return (
    <button
      type="button"
      disabled={disabled}
      onClick={onClick}
      onDoubleClick={onDoubleClick}
      className={`flex w-full gap-3 rounded-none border p-2.5 text-left transition-colors disabled:cursor-not-allowed disabled:opacity-60 ${
        selected
          ? 'border-[#06C8C8] bg-[#06C8C8]/10'
          : 'border-white/8 bg-[#161B26] hover:border-[#06C8C8]/70 hover:bg-[#1A202E]'
      } ${showDetails ? '' : 'items-center'}`}
    >
      <div className="aspect-[264/374] w-16 shrink-0 overflow-hidden bg-[#0E1015]">
        <FallbackImg
          src={item.cover_thumb_url || item.cover_url}
          fallbackSrc={item.cover_url}
          alt={item.title}
          loading="lazy"
          decoding="async"
          className="h-full w-full object-contain"
          iconClassName={showDetails ? 'h-5 w-5' : 'h-4 w-4'}
        />
      </div>
      <div className="min-w-0 flex-1">
        <div className="flex items-start gap-2">
          <span title={item.title} className="line-clamp-2 break-words text-[13px] font-semibold text-slate-100">
            {item.title}
          </span>
          {item.release_year && (
            <span className="shrink-0 rounded-none border border-white/10 bg-[#0E1015] px-2 py-0.5 text-[10px] font-medium text-slate-300">
              {item.release_year}
            </span>
          )}
        </div>
        {subtitle && <p className="mt-0.5 text-[11px] text-slate-400">{subtitle}</p>}
        {showDetails && metaLine && <p className="mt-0.5 truncate text-[11px] text-slate-400">{metaLine}</p>}
        {showDetails && item.description && (
          <p className="mt-1 line-clamp-2 text-[11px] leading-relaxed text-slate-400">{item.description}</p>
        )}
        {mediaPills.length > 0 && (
          <div className="mt-1.5 flex flex-wrap gap-1.5">
            {mediaPills.map((pill) => (
              <span
                key={pill}
                className="rounded-none border border-[#06C8C8]/30 bg-[#06C8C8]/10 px-1.5 py-0.5 text-[10px] font-medium text-[#2DD4BF]"
              >
                {pill}
              </span>
            ))}
          </div>
        )}
      </div>
      {trailing}
    </button>
  );
}

function ArtworkCandidateGrid({
  candidates,
  kind,
  altTitle,
  selectedUrl,
  busyUrl,
  disabled,
  showSourceLabel,
  onSelect,
  onDoubleClick,
}: {
  candidates: ArtworkCandidate[];
  kind: SupportedArtworkKind;
  altTitle: string;
  selectedUrl?: string;
  busyUrl?: string | null;
  disabled?: boolean;
  showSourceLabel?: boolean;
  onSelect: (cand: ArtworkCandidate) => void;
  onDoubleClick?: (cand: ArtworkCandidate) => void;
}) {
  const gridClass =
    kind === 'poster' ? 'grid-cols-2 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5' : 'grid-cols-1 sm:grid-cols-2';
  const frameClass =
    kind === 'poster'
      ? 'aspect-[264/374] rounded-none'
      : kind === 'hero'
      ? 'aspect-video rounded-none'
      : showSourceLabel
      ? 'aspect-[3/1] p-3 rounded-none'
      : 'aspect-[3/1] p-2 rounded-none';

  return (
    <div className={`grid gap-3 ${gridClass}`}>
      {candidates.map((cand, idx) => {
        const isSelected = selectedUrl === cand.url;
        const isBusy = busyUrl === cand.url;
        const resolution = cand.width && cand.height ? `${cand.width}×${cand.height}` : null;
        return (
          <button
            key={`${cand.source}-${cand.url}-${idx}`}
            type="button"
            disabled={disabled}
            onClick={() => onSelect(cand)}
            onDoubleClick={onDoubleClick ? () => onDoubleClick(cand) : undefined}
            className={`group relative flex flex-col text-left transition-colors disabled:cursor-not-allowed disabled:opacity-60 ${
              kind === 'poster'
                ? 'gap-1'
                : `overflow-hidden rounded-none border ${
                    showSourceLabel ? '' : 'p-1.5'
                  } ${isSelected ? 'border-[#06C8C8] bg-[#06C8C8]/10' : 'border-white/10 bg-[#161B26] hover:border-[#06C8C8]'}`
            }`}
          >
            <div
              className={`relative flex w-full items-center justify-center overflow-hidden ${
                showSourceLabel ? 'bg-[#0E1015]' : 'bg-[#161B26]'
              } ${frameClass} ${
                kind === 'poster'
                  ? isSelected
                    ? 'border-2 border-[#06C8C8]'
                    : 'border border-white/10 group-hover:border-[#06C8C8]'
                  : ''
              }`}
            >
              <FallbackImg
                src={cand.thumb_url || cand.url}
                fallbackSrc={cand.url}
                alt={`${altTitle} ${kind}`}
                loading="lazy"
                decoding="async"
                className={`${kind === 'hero' ? 'h-full w-full object-cover' : 'h-full w-full object-contain'}${
                  showSourceLabel ? ' transition-transform duration-200 group-hover:scale-[1.03]' : ''
                }`}
                iconClassName="h-5 w-5"
              />
              {isSelected && (
                <span className="absolute top-1.5 right-1.5 flex h-5 w-5 items-center justify-center rounded-none bg-[#06C8C8] text-[#081214] shadow">
                  <Check className="h-3 w-3 stroke-[3]" />
                </span>
              )}
              {isBusy && (
                <div className="absolute inset-0 flex items-center justify-center bg-black/60">
                  <Loader2 className="h-5 w-5 animate-spin text-[#06C8C8]" />
                </div>
              )}
            </div>
            <div
              className={`flex items-center justify-between gap-2 text-[10px] text-slate-400 ${
                kind === 'poster' || !showSourceLabel ? 'px-0.5' : 'px-2.5 py-1.5'
              }`}
            >
              <span className={`truncate ${showSourceLabel ? 'font-medium text-slate-300' : ''}`}>
                {showSourceLabel ? cand.source : resolution ?? 'SteamGridDB'}
              </span>
              {showSourceLabel && resolution && <span className="shrink-0">{resolution}</span>}
            </div>
          </button>
        );
      })}
    </div>
  );
}

function CompareFieldCell({
  selected,
  disabled,
  unavailable,
  center,
  onClick,
  children,
}: {
  selected: boolean;
  disabled?: boolean;
  unavailable?: boolean;
  center?: boolean;
  onClick: () => void;
  children: ReactNode;
}) {
  return (
    <button
      type="button"
      disabled={disabled || unavailable}
      onClick={onClick}
      className={`group relative rounded-none border text-left transition-colors ${
        center ? 'flex items-center justify-center p-2.5' : 'px-2.5 py-1.5'
      } ${
        unavailable
          ? 'cursor-not-allowed border-white/6 bg-[#131722]/40 text-slate-600'
          : selected
          ? 'border-[#06C8C8] bg-[#06C8C8]/10 text-slate-100 disabled:opacity-60'
          : 'border-white/8 bg-[#161B26]/60 text-slate-400 hover:border-white/18 disabled:opacity-60'
      }`}
    >
      {selected && !unavailable && (
        <Check className="absolute top-1.5 right-1.5 h-3.5 w-3.5 text-[#06C8C8]" />
      )}
      {children}
    </button>
  );
}

function UseNewCheckButton({
  active,
  disabled,
  title,
  ariaLabel,
  onClick,
}: {
  active: boolean;
  disabled: boolean;
  title: string;
  ariaLabel: string;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      disabled={disabled}
      onClick={onClick}
      title={title}
      aria-label={ariaLabel}
      className={`flex h-6 w-6 shrink-0 items-center justify-center rounded-none border transition-colors disabled:cursor-not-allowed disabled:opacity-40 ${
        active
          ? 'border-[#06C8C8] bg-[#06C8C8]/20 text-[#06C8C8]'
          : 'border-white/12 bg-[#0E1015] text-slate-400 hover:border-white/25 hover:text-slate-100'
      }`}
    >
      <Check className="h-3.5 w-3.5" />
    </button>
  );
}

export interface MetadataSearchModalProps {
  gameId: string;
  initialTitle: string;
  initialSource: MetadataSourceId;
  onApplied?: (updated: Game, appliedFields: string[]) => void;
  onClose: () => void;
}

export function MetadataSearchModal({
  gameId,
  initialTitle,
  initialSource,
  onApplied,
  onClose,
}: MetadataSearchModalProps) {
  const { games, series, refreshLibrary } = useArcusCore();
  const { pushToast } = useArcusToasts();
  const game = useMemo(() => games.find((g) => g.id === gameId), [games, gameId]);

  const libraryFranchises = useMemo(() => {
    const seen = new Set<string>();
    const items: string[] = [];
    const add = (raw: string | null | undefined) => {
      const cleaned = raw?.trim().replace(/\s+collection$/i, '').trim() ?? '';
      if (!cleaned || seen.has(cleaned.toLowerCase())) return;
      seen.add(cleaned.toLowerCase());
      items.push(cleaned);
    };
    for (const g of games) add(g.franchise);
    for (const s of series) if (s.parent_series_id === null) add(s.name);
    return items.sort(compareNamesAZ);
  }, [games, series]);

  const [step, setStep] = useState<'search' | 'compare' | 'sgdb_artwork'>('search');
  const [query, setQuery] = useState(() => stripTrademarkSymbols(initialTitle));
  const [source, setSource] = useState<MetadataSourceId>(initialSource);
  const [results, setResults] = useState<MetadataSearchResult[]>([]);
  const [selectedIdx, setSelectedIdx] = useState<number | null>(null);
  const [loading, setLoading] = useState(false);
  const [enriching, setEnriching] = useState(false);
  const [applying, setApplying] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [enrichedCandidate, setEnrichedCandidate] = useState<MetadataSearchResult | null>(null);
  const [newControllerValue, setNewControllerValue] = useState<'' | 'controller' | 'km_only'>('');
  const [newFranchiseValue, setNewFranchiseValue] = useState('');
  const [customFranchiseMode, setCustomFranchiseMode] = useState(false);
  const [sgdbGame, setSgdbGame] = useState<MetadataSearchResult | null>(null);
  const [sgdbArtwork, setSgdbArtwork] = useState<ArtworkCandidates | null>(null);
  const [sgdbTab, setSgdbTab] = useState<SupportedArtworkKind>('poster');
  const [sgdbSelected, setSgdbSelected] = useState<Partial<Record<SupportedArtworkKind, string>>>({});
  const [sgdbError, setSgdbError] = useState<string | null>(null);
  const [choices, setChoices] = useState<Record<CompareFieldKey, 'old' | 'new'>>(() =>
    Object.fromEntries(ALL_COMPARE_FIELDS.map((f) => [f, 'old'])) as Record<CompareFieldKey, 'old' | 'new'>
  );

  const sourceFranchiseOptions = useMemo(() => {
    if (!enrichedCandidate) return [];
    const seen = new Set<string>();
    const items: string[] = [];
    for (const raw of [...(enrichedCandidate.franchise_options ?? []), enrichedCandidate.franchise_name]) {
      const cleaned = raw?.trim() ?? '';
      if (!cleaned || seen.has(cleaned.toLowerCase())) continue;
      seen.add(cleaned.toLowerCase());
      items.push(cleaned);
    }
    return items;
  }, [enrichedCandidate]);

  const libraryFranchiseOptions = useMemo(() => {
    const sourceKeys = new Set(sourceFranchiseOptions.map((s) => s.toLowerCase()));
    return libraryFranchises.filter((f) => !sourceKeys.has(f.toLowerCase()));
  }, [libraryFranchises, sourceFranchiseOptions]);

  const getEffectiveNewRaw = useCallback(
    (key: CompareFieldKey, candidate: MetadataSearchResult): string => {
      if (key === 'controller_support') return newControllerValue ? formatCompareController(newControllerValue) : '';
      if (key === 'franchise') return newFranchiseValue.trim();
      return getFieldPair(key, game, candidate).newRaw;
    },
    [game, newControllerValue, newFranchiseValue]
  );

  const mountedRef = useRef(true);
  const reqIdRef = useRef(0);
  const sgdbReqIdRef = useRef(0);
  const enrichReqIdRef = useRef(0);
  const queryRef = useRef(query);
  queryRef.current = query;

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      reqIdRef.current += 1;
      sgdbReqIdRef.current += 1;
      enrichReqIdRef.current += 1;
    };
  }, []);

  const runSearch = useCallback(async (searchQuery: string, searchSource: MetadataSourceId) => {
    const trimmed = searchQuery.trim();
    sgdbReqIdRef.current += 1;
    enrichReqIdRef.current += 1;
    setEnriching(false);
    setSgdbGame(null);
    setSgdbArtwork(null);
    setSgdbSelected({});
    setSgdbError(null);
    if (!trimmed) {
      setResults([]);
      setSelectedIdx(null);
      setError(null);
      setLoading(false);
      return;
    }
    const reqId = ++reqIdRef.current;
    setLoading(true);
    setError(null);
    setSelectedIdx(null);
    try {
      const items = await arcusApi.searchMetadataBySource(trimmed, searchSource);
      if (!mountedRef.current || reqId !== reqIdRef.current) return;
      setResults(items);
      setSelectedIdx(items.length > 0 ? 0 : null);
    } catch (err) {
      if (!mountedRef.current || reqId !== reqIdRef.current) return;
      setResults([]);
      setError(errMessage(err));
    } finally {
      if (mountedRef.current && reqId === reqIdRef.current) setLoading(false);
    }
  }, []);

  useEffect(() => {
    void runSearch(queryRef.current, source);
  }, [source, runSearch]);

  const handleProceedToCompare = useCallback(
    async (item: MetadataSearchResult | undefined) => {
      if (!item || applying) return;
      setSgdbError(null);
      if (item.source === 'steamgriddb') {
        enrichReqIdRef.current += 1;
        const sgdbReqId = ++sgdbReqIdRef.current;
        setEnriching(true);
        try {
          const art = await arcusApi.fetchSteamGridDbGameArtwork(item.external_id);
          if (!mountedRef.current || sgdbReqId !== sgdbReqIdRef.current) return;
          setSgdbGame(item);
          setSgdbArtwork(art);
          setSgdbTab('poster');
          setSgdbSelected({});
          setStep('sgdb_artwork');
        } catch (err) {
          if (!mountedRef.current || sgdbReqId !== sgdbReqIdRef.current) return;
          const msg = errMessage(err);
          setSgdbError(msg);
          pushToast(`Failed to load SteamGridDB artwork: ${msg}`, 'error');
        } finally {
          if (mountedRef.current && sgdbReqId === sgdbReqIdRef.current) setEnriching(false);
        }
        return;
      }

      sgdbReqIdRef.current += 1;
      const enrichReqId = ++enrichReqIdRef.current;
      setEnriching(true);
      try {
        const enriched = await arcusApi.enrichMetadataSearchResult(item);
        if (!mountedRef.current || enrichReqId !== enrichReqIdRef.current) return;
        setEnrichedCandidate(enriched);
        setNewControllerValue(enriched.controller_support ? normalizeControllerSupport(enriched.controller_support) : '');
        setNewFranchiseValue(enriched.franchise_name?.trim() ?? '');
        setCustomFranchiseMode(false);
        setChoices(computeDefaultChoices(game, enriched));
        setStep('compare');
      } catch (err) {
        if (!mountedRef.current || enrichReqId !== enrichReqIdRef.current) return;
        pushToast(`Failed to load details: ${errMessage(err)}`, 'error');
      } finally {
        if (mountedRef.current && enrichReqId === enrichReqIdRef.current) setEnriching(false);
      }
    },
    [applying, game, pushToast]
  );

  const finishApplyResult = useCallback(
    async (
      res: { game: Game; applied_fields: string[]; failed_fields: string[] },
      noun: string,
      sourceName: string
    ) => {
      await refreshLibrary();
      if (!mountedRef.current) return;
      if (res.applied_fields.length > 0) onApplied?.(res.game, res.applied_fields);
      const count = res.applied_fields.length;
      const label = `${count} ${noun}${count === 1 ? '' : 's'}`;
      if (res.failed_fields.length > 0 && count === 0) {
        pushToast(`Failed to apply ${noun} (${res.failed_fields.join(', ')})`, 'error');
        return;
      }
      if (res.failed_fields.length > 0) {
        pushToast(`Applied ${label}, failed: ${res.failed_fields.join(', ')}`, 'warning');
      } else {
        pushToast(`Applied ${label} from ${sourceName}`, 'success');
      }
      onClose();
    },
    [onApplied, onClose, pushToast, refreshLibrary]
  );

  const handleApplySgdbArtwork = useCallback(
    async (overrideSelection?: Partial<Record<SupportedArtworkKind, string>>) => {
      if (!sgdbGame || applying) return;
      const chosen = overrideSelection ?? sgdbSelected;
      const chosenKinds = (Object.keys(chosen) as SupportedArtworkKind[]).filter((k) => Boolean(chosen[k]?.trim()));
      if (chosenKinds.length === 0) return;
      setApplying(true);
      try {
        const res = await arcusApi.applyMetadataSearchResult(
          gameId,
          {
            ...sgdbGame,
            cover_url: chosen.poster ?? null,
            hero_url: chosen.hero ?? null,
            logo_url: chosen.logo ?? null,
            icon_url: null,
          },
          chosenKinds,
          true
        );
        if (mountedRef.current) await finishApplyResult(res, 'artwork item', 'SteamGridDB');
      } catch (err) {
        if (mountedRef.current) pushToast(`Failed to apply artwork: ${errMessage(err)}`, 'error');
      } finally {
        if (mountedRef.current) setApplying(false);
      }
    },
    [applying, finishApplyResult, gameId, pushToast, sgdbGame, sgdbSelected]
  );

  const handleApplySelected = useCallback(async () => {
    if (!enrichedCandidate || applying) return;
    const selectedFields = ALL_COMPARE_FIELDS.filter(
      (key) => choices[key] === 'new' && Boolean(getEffectiveNewRaw(key, enrichedCandidate))
    );
    if (selectedFields.length === 0) {
      pushToast('Kept existing metadata', 'info');
      onClose();
      return;
    }
    const finalCandidate: MetadataSearchResult = {
      ...enrichedCandidate,
      controller_support: newControllerValue || enrichedCandidate.controller_support,
      franchise_name: newFranchiseValue.trim()
        ? toSmartTitleCase(newFranchiseValue.trim())
        : enrichedCandidate.franchise_name,
    };
    setApplying(true);
    try {
      const res = await arcusApi.applyMetadataSearchResult(gameId, finalCandidate, selectedFields, true);
      if (mountedRef.current) {
        await finishApplyResult(res, 'field', formatSourceLabel(enrichedCandidate.source));
      }
    } catch (err) {
      if (mountedRef.current) pushToast(`Failed to apply metadata: ${errMessage(err)}`, 'error');
    } finally {
      if (mountedRef.current) setApplying(false);
    }
  }, [
    applying,
    choices,
    enrichedCandidate,
    finishApplyResult,
    gameId,
    getEffectiveNewRaw,
    newControllerValue,
    newFranchiseValue,
    onClose,
    pushToast,
  ]);

  useEffect(() => {
    if (step !== 'compare') return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== 'Enter' || e.shiftKey || applying) return;
      const tag = document.activeElement?.tagName;
      if (tag === 'BUTTON' || tag === 'TEXTAREA' || tag === 'SELECT' || tag === 'INPUT') return;
      e.preventDefault();
      void handleApplySelected();
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [applying, handleApplySelected, step]);

  const setAllChoices = (mode: 'old' | 'new') => {
    const next = {} as Record<CompareFieldKey, 'old' | 'new'>;
    for (const f of ALL_COMPARE_FIELDS) {
      if (mode === 'old' || !enrichedCandidate || (f === 'franchise' && game?.is_franchise_locked)) {
        next[f] = 'old';
      } else {
        next[f] = getEffectiveNewRaw(f, enrichedCandidate) ? 'new' : 'old';
      }
    }
    setChoices(next);
  };

  const selectedItem = selectedIdx !== null ? results[selectedIdx] : undefined;
  const selectedNewCount = enrichedCandidate
    ? ALL_COMPARE_FIELDS.filter((k) => choices[k] === 'new' && Boolean(getEffectiveNewRaw(k, enrichedCandidate))).length
    : 0;
  const sgdbSelectedKinds = (Object.keys(sgdbSelected) as SupportedArtworkKind[]).filter((k) =>
    Boolean(sgdbSelected[k]?.trim())
  );
  const sgdbActiveTabMeta = SGDB_TABS.find((t) => t.key === sgdbTab) ?? SGDB_TABS[0];
  const sgdbActiveCandidates = sgdbArtwork ? getArtworkListByKind(sgdbArtwork, sgdbTab) : [];

  const headerTitle =
    step === 'search'
      ? 'Search Metadata'
      : step === 'sgdb_artwork'
      ? `Choose Artwork — ${sgdbGame?.title ?? ''}`
      : 'Compare & Apply Metadata';
  const badgeLabel =
    step === 'compare' && enrichedCandidate
      ? formatSourceLabel(enrichedCandidate.source)
      : step === 'sgdb_artwork'
      ? 'SteamGridDB'
      : null;

  const footer =
    step === 'search' ? (
      <>
        <span className="min-w-0 flex-1 truncate text-[11px] text-slate-400">
          {sgdbError ? (
            <span className="text-rose-400">{sgdbError}</span>
          ) : !loading && !error && results.length > 0 ? (
            `${results.length} result${results.length === 1 ? '' : 's'}`
          ) : null}
        </span>
        <button type="button" disabled={applying} onClick={onClose} className={BTN_SECONDARY}>
          Cancel
        </button>
        <button
          type="button"
          disabled={!selectedItem || enriching || applying}
          onClick={() => void handleProceedToCompare(selectedItem)}
          className={BTN_PRIMARY}
        >
          {enriching ? (
            <Loader2 className="h-3.5 w-3.5 animate-spin" />
          ) : (
            <>
              {selectedItem?.source === 'steamgriddb' ? 'Browse Artwork' : 'Next'}
              <ArrowRight className="h-3.5 w-3.5" />
            </>
          )}
        </button>
      </>
    ) : step === 'sgdb_artwork' ? (
      <>
        <button
          type="button"
          disabled={applying}
          onClick={() => {
            sgdbReqIdRef.current += 1;
            enrichReqIdRef.current += 1;
            setStep('search');
          }}
          className={BTN_SECONDARY}
        >
          <ArrowLeft className="h-3.5 w-3.5" />
          Back
        </button>
        <span className="min-w-0 flex-1 truncate text-center text-[11px] text-slate-400">
          {sgdbSelectedKinds.length > 0
            ? `${sgdbActiveCandidates.length} ${sgdbActiveTabMeta.emptyLabel} · Selected: ${sgdbSelectedKinds
                .map((k) => ARTWORK_KIND_LABELS[k])
                .join(', ')}`
            : `Click a ${ARTWORK_KIND_LABELS[sgdbTab].toLowerCase()} to select (double-click to apply)`}
        </span>
        <button type="button" disabled={applying} onClick={onClose} className={BTN_SECONDARY}>
          Cancel
        </button>
        <button
          type="button"
          disabled={sgdbSelectedKinds.length === 0 || applying}
          onClick={() => void handleApplySgdbArtwork()}
          className={BTN_PRIMARY}
        >
          {applying && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
          Apply Artwork
        </button>
      </>
    ) : (
      <>
        <button
          type="button"
          disabled={applying}
          onClick={() => {
            enrichReqIdRef.current += 1;
            setStep('search');
          }}
          className={`${BTN_SECONDARY} mr-auto`}
        >
          <ArrowLeft className="h-3.5 w-3.5" />
          Back
        </button>
        <button type="button" disabled={applying} onClick={onClose} className={BTN_SECONDARY}>
          Cancel
        </button>
        <button
          type="button"
          disabled={applying}
          onClick={() => void handleApplySelected()}
          className={BTN_PRIMARY}
        >
          {applying && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
          Apply Selected{selectedNewCount > 0 ? ` (${selectedNewCount})` : ''}
        </button>
      </>
    );

  return (
    <ModalShell
      onClose={onClose}
      canClose={!applying}
      zIndexClass="z-[60]"
      maxWidthClass={step === 'search' ? 'max-w-3xl' : 'max-w-4xl'}
      maxHeightClass="max-h-[88vh]"
      panelClassName="bg-[#0E1015]"
      headerClassName="border-white/8 bg-[#131722]"
      bodyClassName="flex min-h-0 flex-1 flex-col overflow-hidden"
      footerClassName="border-white/8 bg-[#131722]"
      icon={<Search className="h-3.5 w-3.5 text-[#06C8C8]" />}
      title={
        <span className="inline-flex min-w-0 items-center gap-2">
          <span className="truncate" title={headerTitle}>{headerTitle}</span>
          {badgeLabel && (
            <span className="shrink-0 rounded-none border border-[#06C8C8]/30 bg-[#06C8C8]/10 px-2 py-0.5 text-[10px] font-medium text-[#2DD4BF]">
              {badgeLabel}
            </span>
          )}
        </span>
      }
      footer={footer}
    >
      {step === 'search' ? (
        <>
          <SearchBarForm
            query={query}
            source={source}
            placeholder="Game title..."
            loading={loading}
            onQueryChange={setQuery}
            onSourceChange={setSource}
            onSubmit={() => void runSearch(query, source)}
          />
          <div className="max-h-[65vh] min-h-[220px] flex-1 overflow-y-auto p-4">
            {loading ? (
              <div className="flex h-44 flex-col items-center justify-center gap-2 text-[12px] text-slate-400">
                <Loader2 className="h-6 w-6 animate-spin text-[#06C8C8]" />
                Searching {formatSourceLabel(source)}...
              </div>
            ) : error ? (
              <div className="flex h-44 flex-col items-center justify-center gap-2 px-4 text-center">
                <p className="text-[12px] font-medium text-rose-400">Search failed</p>
                <p className="text-[11px] text-slate-400">{error}</p>
              </div>
            ) : results.length === 0 ? (
              <div className="flex h-44 items-center justify-center text-[12px] text-slate-400">
                No results found. Try a different title or source.
              </div>
            ) : (
              <div className="space-y-2">
                {results.map((item, idx) => (
                  <GameSearchResultRow
                    key={`${item.source}-${item.external_id}-${idx}`}
                    item={item}
                    selected={selectedIdx === idx}
                    showDetails
                    onClick={() => setSelectedIdx(idx)}
                    onDoubleClick={() => void handleProceedToCompare(item)}
                  />
                ))}
              </div>
            )}
          </div>
        </>
      ) : step === 'sgdb_artwork' && sgdbGame && sgdbArtwork ? (
        <>
          <div className="flex shrink-0 items-center gap-1 border-b border-white/8 bg-[#131722]/70 px-4 py-2">
            {SGDB_TABS.map((tab) => {
              const count = getArtworkListByKind(sgdbArtwork, tab.key).length;
              const isActive = sgdbTab === tab.key;
              return (
                <button
                  key={tab.key}
                  type="button"
                  disabled={applying}
                  onClick={() => setSgdbTab(tab.key)}
                  className={`inline-flex items-center gap-1.5 rounded-none px-2.5 py-1 text-[12px] font-medium transition-colors disabled:cursor-not-allowed disabled:opacity-50 ${
                    isActive
                      ? 'bg-[#06C8C8]/15 text-[#2DD4BF] ring-1 ring-[#06C8C8]/40'
                      : 'text-slate-400 hover:bg-white/6 hover:text-slate-200'
                  }`}
                >
                  <span>{tab.label} ({count})</span>
                  {Boolean(sgdbSelected[tab.key]?.trim()) && (
                    <span className="h-1.5 w-1.5 rounded-none bg-[#06C8C8]" aria-hidden="true" />
                  )}
                </button>
              );
            })}
          </div>
          <div className="max-h-[60vh] min-h-[240px] flex-1 overflow-y-auto p-4">
            {sgdbActiveCandidates.length === 0 ? (
              <div className="flex h-48 items-center justify-center text-[12px] text-slate-400">
                No {sgdbActiveTabMeta.emptyLabel} found for this game on SteamGridDB.
              </div>
            ) : (
              <ArtworkCandidateGrid
                candidates={sgdbActiveCandidates}
                kind={sgdbTab}
                altTitle={sgdbGame.title}
                selectedUrl={sgdbSelected[sgdbTab]}
                disabled={applying}
                onSelect={(cand) =>
                  setSgdbSelected((prev) => ({
                    ...prev,
                    [sgdbTab]: prev[sgdbTab] === cand.url ? undefined : cand.url,
                  }))
                }
                onDoubleClick={(cand) => {
                  if (applying) return;
                  const next = { ...sgdbSelected, [sgdbTab]: cand.url };
                  setSgdbSelected(next);
                  void handleApplySgdbArtwork(next);
                }}
              />
            )}
          </div>
        </>
      ) : (
        enrichedCandidate && (
          <div className="min-h-0 flex-1 overflow-y-auto">
            <div className="sticky top-0 z-10 grid grid-cols-[132px_minmax(0,1fr)_minmax(0,1fr)] items-center gap-3 border-b border-white/10 bg-[#131722] px-4 py-2">
              <span className="text-[11px] font-semibold tracking-wider text-slate-400 uppercase">Field</span>
              <div className="flex items-center justify-between gap-2">
                <span className="text-[12px] font-semibold text-slate-200">Current (Old)</span>
                <button
                  type="button"
                  disabled={applying}
                  onClick={() => setAllChoices('old')}
                  className="rounded-none border border-white/12 bg-[#161B26] px-2 py-0.5 text-[10px] font-medium text-slate-300 transition-colors hover:border-white/25 hover:text-white disabled:cursor-not-allowed disabled:opacity-50"
                >
                  Select All
                </button>
              </div>
              <div className="flex items-center justify-between gap-2">
                <span className="text-[12px] font-semibold text-[#2DD4BF]">
                  New ({formatSourceLabel(enrichedCandidate.source)})
                </span>
                <button
                  type="button"
                  disabled={applying}
                  onClick={() => setAllChoices('new')}
                  className="rounded-none border border-[#06C8C8]/40 bg-[#06C8C8]/12 px-2 py-0.5 text-[10px] font-medium text-[#2DD4BF] transition-colors hover:bg-[#06C8C8]/22 disabled:cursor-not-allowed disabled:opacity-50"
                >
                  Select All
                </button>
              </div>
            </div>

            <div className="divide-y divide-white/6 px-4">
              {TEXT_FIELDS.map(({ key, label, multiline }) => {
                const { oldRaw } = getFieldPair(key, game, enrichedCandidate);
                const newRaw = getEffectiveNewRaw(key, enrichedCandidate);
                const choice = choices[key];
                const hasNew = Boolean(newRaw);
                const isYearOnlyRelease =
                  key === 'release_date' &&
                  !enrichedCandidate.release_date?.trim() &&
                  Boolean(enrichedCandidate.release_year);
                const isLockedFranchise = key === 'franchise' && Boolean(game?.is_franchise_locked);
                const selectValueForFranchise = customFranchiseMode
                  ? '__custom__'
                  : sourceFranchiseOptions.find((o) => o.toLowerCase() === newFranchiseValue.trim().toLowerCase()) ??
                    libraryFranchiseOptions.find((o) => o.toLowerCase() === newFranchiseValue.trim().toLowerCase()) ??
                    (newFranchiseValue.trim() ? '__custom__' : '');
                const textClass = `pr-5 text-[12px] ${
                  multiline ? 'max-h-24 overflow-y-auto whitespace-pre-wrap leading-relaxed' : 'break-words'
                }`;

                return (
                  <div key={key} className="grid grid-cols-[132px_minmax(0,1fr)_minmax(0,1fr)] items-start gap-3 py-1.5">
                    <div className="flex flex-col gap-1 pt-1.5">
                      <span className="text-[11px] font-medium text-slate-300">{label}</span>
                      {isLockedFranchise && (
                        <span className="inline-flex w-fit items-center gap-1 rounded-none border border-amber-400/30 bg-amber-500/10 px-1.5 py-0.5 text-[10px] font-medium text-amber-300">
                          <Lock className="h-2.5 w-2.5" />
                          Locked
                        </span>
                      )}
                    </div>

                    <CompareFieldCell
                      selected={choice === 'old'}
                      disabled={applying}
                      onClick={() => setChoices((prev) => ({ ...prev, [key]: 'old' }))}
                    >
                      <div className={textClass}>
                        {oldRaw || <span className="text-slate-500 italic">None</span>}
                      </div>
                    </CompareFieldCell>

                    {key === 'controller_support' ? (
                      <div
                        className={`rounded-none border px-2.5 py-1.5 ${
                          choice === 'new' && newControllerValue
                            ? 'border-[#06C8C8] bg-[#06C8C8]/10 text-slate-100'
                            : 'border-white/8 bg-[#161B26]/60 text-slate-300'
                        }`}
                      >
                        <div className="flex items-center gap-2">
                          <select
                            aria-label="New Controller Support"
                            disabled={applying}
                            value={newControllerValue}
                            onKeyDown={(e) => e.stopPropagation()}
                            onChange={(e) => {
                              const nextVal = e.target.value as '' | 'controller' | 'km_only';
                              setNewControllerValue(nextVal);
                              setChoices((prev) => ({ ...prev, controller_support: nextVal ? 'new' : 'old' }));
                            }}
                            className={SELECT_CLASS}
                          >
                            <option value="" className="bg-[#161B26]">None</option>
                            <option value="controller" className="bg-[#161B26]">Controller Support</option>
                            <option value="km_only" className="bg-[#161B26]">Keyboard &amp; Mouse</option>
                          </select>
                          <UseNewCheckButton
                            active={choice === 'new' && Boolean(newControllerValue)}
                            disabled={!newControllerValue || applying}
                            title={
                              choice === 'new' && newControllerValue
                                ? 'Selected new controller support'
                                : 'Use new controller support'
                            }
                            ariaLabel="Use new controller support"
                            onClick={() => setChoices((prev) => ({ ...prev, controller_support: 'new' }))}
                          />
                        </div>
                      </div>
                    ) : key === 'franchise' ? (
                      <div
                        className={`space-y-1.5 rounded-none border px-2.5 py-1.5 ${
                          choice === 'new' && newFranchiseValue.trim()
                            ? 'border-[#06C8C8] bg-[#06C8C8]/10 text-slate-100'
                            : 'border-white/8 bg-[#161B26]/60 text-slate-300'
                        }`}
                      >
                        <div className="flex items-center gap-2">
                          <select
                            aria-label="New Franchise"
                            disabled={applying || isLockedFranchise}
                            value={selectValueForFranchise}
                            onKeyDown={(e) => e.stopPropagation()}
                            onChange={(e) => {
                              if (isLockedFranchise) return;
                              const nextVal = e.target.value;
                              if (nextVal === '__custom__') {
                                setCustomFranchiseMode(true);
                                if (newFranchiseValue.trim()) {
                                  setChoices((prev) => ({ ...prev, franchise: 'new' }));
                                }
                                return;
                              }
                              setCustomFranchiseMode(false);
                              setNewFranchiseValue(nextVal);
                              setChoices((prev) => ({ ...prev, franchise: nextVal ? 'new' : 'old' }));
                            }}
                            className={SELECT_CLASS}
                          >
                            <option value="" className="bg-[#161B26]">None</option>
                            {sourceFranchiseOptions.length > 0 && (
                              <optgroup label="From Source" className="bg-[#161B26]">
                                {sourceFranchiseOptions.map((opt) => (
                                  <option key={`src-${opt}`} value={opt} className="bg-[#161B26]">{opt}</option>
                                ))}
                              </optgroup>
                            )}
                            {libraryFranchiseOptions.length > 0 && (
                              <optgroup label="In Your Library" className="bg-[#161B26]">
                                {libraryFranchiseOptions.map((opt) => (
                                  <option key={`lib-${opt}`} value={opt} className="bg-[#161B26]">{opt}</option>
                                ))}
                              </optgroup>
                            )}
                            <option value="__custom__" className="bg-[#161B26]">Custom...</option>
                          </select>
                          <UseNewCheckButton
                            active={choice === 'new' && Boolean(newFranchiseValue.trim())}
                            disabled={!newFranchiseValue.trim() || applying || isLockedFranchise}
                            title={
                              isLockedFranchise
                                ? 'Franchise is locked'
                                : choice === 'new' && newFranchiseValue.trim()
                                ? 'Selected new franchise'
                                : 'Use new franchise'
                            }
                            ariaLabel="Use new franchise"
                            onClick={() => {
                              if (!isLockedFranchise) setChoices((prev) => ({ ...prev, franchise: 'new' }));
                            }}
                          />
                        </div>
                        {customFranchiseMode && (
                          <input
                            type="text"
                            disabled={applying || isLockedFranchise}
                            value={newFranchiseValue}
                            placeholder="Enter franchise name..."
                            onKeyDown={(e) => e.stopPropagation()}
                            onChange={(e) => {
                              if (isLockedFranchise) return;
                              const nextVal = e.target.value;
                              setNewFranchiseValue(nextVal);
                              setChoices((prev) => ({ ...prev, franchise: nextVal.trim() ? 'new' : 'old' }));
                            }}
                            className="w-full rounded-none border border-white/12 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 placeholder-slate-500 outline-none focus:border-[#06C8C8] disabled:cursor-not-allowed disabled:opacity-50"
                          />
                        )}
                      </div>
                    ) : (
                      <CompareFieldCell
                        selected={choice === 'new'}
                        disabled={applying}
                        unavailable={!hasNew}
                        onClick={() => hasNew && setChoices((prev) => ({ ...prev, [key]: 'new' }))}
                      >
                        <div className={textClass}>
                          {newRaw || (
                            <span className="text-slate-500 italic">
                              {isYearOnlyRelease
                                ? `Year only (${enrichedCandidate.release_year}) — full date unavailable`
                                : 'None'}
                            </span>
                          )}
                        </div>
                      </CompareFieldCell>
                    )}
                  </div>
                );
              })}

              {IMAGE_FIELDS.map(({ key, label, frameClass, fitClass }) => {
                const { oldRaw, newRaw } = getFieldPair(key, game, enrichedCandidate);
                const choice = choices[key];
                const renderPreview = (src: string, alt: string) =>
                  src ? (
                    <div className={`flex items-center justify-center overflow-hidden rounded-none bg-[#0E1015] ${frameClass}`}>
                      <FallbackImg src={src} alt={alt} className={`h-full w-full ${fitClass}`} iconClassName="h-5 w-5" />
                    </div>
                  ) : (
                    <div className="flex h-14 items-center justify-center text-[12px] text-slate-500 italic">None</div>
                  );

                return (
                  <div key={key} className="grid grid-cols-[132px_minmax(0,1fr)_minmax(0,1fr)] items-center gap-3 py-1.5">
                    <span className="text-[11px] font-medium text-slate-300">{label}</span>
                    <CompareFieldCell
                      center
                      selected={choice === 'old'}
                      disabled={applying}
                      onClick={() => setChoices((prev) => ({ ...prev, [key]: 'old' }))}
                    >
                      {renderPreview(oldRaw, `Current ${label}`)}
                    </CompareFieldCell>
                    <CompareFieldCell
                      center
                      selected={choice === 'new'}
                      disabled={applying}
                      unavailable={!newRaw}
                      onClick={() => newRaw && setChoices((prev) => ({ ...prev, [key]: 'new' }))}
                    >
                      {renderPreview(newRaw, `New ${label}`)}
                    </CompareFieldCell>
                  </div>
                );
              })}
            </div>
          </div>
        )
      )}
    </ModalShell>
  );
}

export interface MediaSearchModalProps {
  gameId: string;
  gameTitle: string;
  steamAppId: string | null;
  kind: SupportedArtworkKind;
  entityKind?: 'game' | 'series';
  initialSource?: MetadataSourceId;
  releaseYear?: number | null;
  isRom?: boolean;
  onSelected: (paths: ArtworkPaths) => void;
  onClose: () => void;
}

export function MediaSearchModal({
  gameId,
  gameTitle,
  steamAppId,
  kind,
  entityKind = 'game',
  initialSource = 'steamgriddb',
  releaseYear,
  isRom,
  onSelected,
  onClose,
}: MediaSearchModalProps) {
  const { games } = useArcusCore();
  const { pushToast } = useArcusToasts();

  const targetGame = useMemo(
    () => (entityKind === 'game' ? games.find((g) => g.id === gameId) : undefined),
    [entityKind, gameId, games]
  );

  const effectiveReleaseYear = useMemo<number | null>(() => {
    if (releaseYear !== undefined) return releaseYear;
    const yearStr = extractYear(targetGame?.release_date);
    const parsed = yearStr ? Number.parseInt(yearStr, 10) : NaN;
    return Number.isFinite(parsed) ? parsed : null;
  }, [releaseYear, targetGame?.release_date]);

  const effectiveIsRom = useMemo<boolean>(() => {
    if (isRom !== undefined) return isRom;
    const sources = targetGame?.sources ?? [];
    return (sources.find((s) => s.is_default) ?? sources[0])?.launcher_type === 'emulator';
  }, [isRom, targetGame?.sources]);

  const [query, setQuery] = useState(() => stripTrademarkSymbols(gameTitle));
  const [source, setSource] = useState<MetadataSourceId>(initialSource);
  const [candidates, setCandidates] = useState<ArtworkCandidate[]>([]);
  const [loading, setLoading] = useState(false);
  const [downloadingUrl, setDownloadingUrl] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [sgdbPhase, setSgdbPhase] = useState<'games' | 'artwork'>('games');
  const [sgdbGames, setSgdbGames] = useState<MetadataSearchResult[]>([]);
  const [sgdbSelectedGame, setSgdbSelectedGame] = useState<MetadataSearchResult | null>(null);
  const [sgdbLoadingGame, setSgdbLoadingGame] = useState(false);

  const mountedRef = useRef(true);
  const reqIdRef = useRef(0);
  const queryRef = useRef(query);
  queryRef.current = query;

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      reqIdRef.current += 1;
    };
  }, []);

  const runSearch = useCallback(
    async (searchQuery: string, searchSource: MetadataSourceId) => {
      const trimmed = searchQuery.trim();
      if (!trimmed) {
        setCandidates([]);
        setSgdbGames([]);
        setSgdbSelectedGame(null);
        setSgdbPhase('games');
        setSgdbLoadingGame(false);
        setError(null);
        setLoading(false);
        return;
      }

      const reqId = ++reqIdRef.current;
      setLoading(true);
      setError(null);
      setSgdbLoadingGame(false);

      if (searchSource === 'steamgriddb') {
        setSgdbPhase('games');
        setSgdbSelectedGame(null);
        setCandidates([]);
        try {
          const found = await arcusApi.searchMetadataBySource(trimmed, 'steamgriddb');
          if (!mountedRef.current || reqId !== reqIdRef.current) return;
          setSgdbGames(found);
        } catch (err) {
          if (!mountedRef.current || reqId !== reqIdRef.current) return;
          setSgdbGames([]);
          setError(errMessage(err));
        } finally {
          if (mountedRef.current && reqId === reqIdRef.current) setLoading(false);
        }
        return;
      }

      setSgdbGames([]);
      setSgdbSelectedGame(null);
      setSgdbPhase('artwork');
      try {
        const queryMatchesOriginal =
          trimmed.toLowerCase() === stripTrademarkSymbols(gameTitle).trim().toLowerCase();
        const res = await arcusApi.fetchArtworkBySource(
          trimmed,
          searchSource,
          queryMatchesOriginal ? steamAppId : null,
          queryMatchesOriginal ? effectiveReleaseYear : null,
          effectiveIsRom
        );
        if (!mountedRef.current || reqId !== reqIdRef.current) return;
        setCandidates(getArtworkListByKind(res, kind));
      } catch (err) {
        if (!mountedRef.current || reqId !== reqIdRef.current) return;
        setCandidates([]);
        setError(errMessage(err));
      } finally {
        if (mountedRef.current && reqId === reqIdRef.current) setLoading(false);
      }
    },
    [effectiveIsRom, effectiveReleaseYear, gameTitle, kind, steamAppId]
  );

  const handleSelectSgdbGame = useCallback(
    async (selectedGame: MetadataSearchResult) => {
      const reqId = ++reqIdRef.current;
      setSgdbLoadingGame(true);
      setError(null);
      try {
        const res = await arcusApi.fetchSteamGridDbGameArtwork(selectedGame.external_id);
        if (!mountedRef.current || reqId !== reqIdRef.current) return;
        setCandidates(getArtworkListByKind(res, kind));
        setSgdbSelectedGame(selectedGame);
        setSgdbPhase('artwork');
      } catch (err) {
        if (!mountedRef.current || reqId !== reqIdRef.current) return;
        setCandidates([]);
        setError(errMessage(err));
      } finally {
        if (mountedRef.current && reqId === reqIdRef.current) setSgdbLoadingGame(false);
      }
    },
    [kind]
  );

  useEffect(() => {
    void runSearch(queryRef.current, source);
  }, [source, runSearch]);

  const handleSelectCandidate = useCallback(
    async (cand: ArtworkCandidate) => {
      if (downloadingUrl) return;
      setDownloadingUrl(cand.url);
      try {
        const paths = await arcusApi.importArtworkUrl(gameId, kind, cand.url);
        if (!mountedRef.current) return;
        onSelected(paths);
        pushToast(`Selected ${ARTWORK_KIND_LABELS[kind].toLowerCase()} artwork — save changes to apply`, 'info');
        onClose();
      } catch (err) {
        if (mountedRef.current) pushToast(`Failed to download artwork: ${errMessage(err)}`, 'error');
      } finally {
        if (mountedRef.current) setDownloadingUrl(null);
      }
    },
    [downloadingUrl, gameId, kind, onClose, onSelected, pushToast]
  );

  const showingSgdbGames = source === 'steamgriddb' && sgdbPhase === 'games';
  const showingSgdbBack =
    source === 'steamgriddb' && sgdbGames.length > 0 && (sgdbPhase === 'artwork' || Boolean(error));
  const entityLabel = entityKind === 'series' ? 'Collection' : 'Game';
  const modalTitle =
    showingSgdbBack && sgdbSelectedGame
      ? `Search ${entityLabel} ${ARTWORK_KIND_LABELS[kind]} — ${sgdbSelectedGame.title}`
      : `Search ${entityLabel} ${ARTWORK_KIND_LABELS[kind]}`;

  return (
    <ModalShell
      onClose={onClose}
      canClose={!downloadingUrl}
      zIndexClass="z-[60]"
      maxWidthClass="max-w-4xl"
      maxHeightClass="max-h-[88vh]"
      panelClassName="bg-[#0E1015]"
      headerClassName="border-white/8 bg-[#131722]"
      bodyClassName="flex min-h-0 flex-1 flex-col overflow-hidden"
      footerClassName={`border-white/8 bg-[#131722] ${showingSgdbBack ? 'justify-between' : 'justify-end'}`}
      icon={<ImageIcon className="h-3.5 w-3.5 text-[#06C8C8]" />}
      title={<span title={modalTitle}>{modalTitle}</span>}
      footer={
        <>
          {showingSgdbBack && (
            <button
              type="button"
              disabled={Boolean(downloadingUrl)}
              onClick={() => {
                reqIdRef.current += 1;
                setSgdbPhase('games');
                setSgdbSelectedGame(null);
                setCandidates([]);
                setError(null);
              }}
              className={BTN_SECONDARY}
            >
              <ArrowLeft className="h-3.5 w-3.5" />
              Back to Games
            </button>
          )}
          <button type="button" disabled={Boolean(downloadingUrl)} onClick={onClose} className={BTN_SECONDARY}>
            Close
          </button>
        </>
      }
    >
      <SearchBarForm
        query={query}
        source={source}
        placeholder={`Search title (does not rename ${entityKind === 'series' ? 'collection' : 'game'})...`}
        disabled={Boolean(downloadingUrl)}
        loading={loading || sgdbLoadingGame}
        onQueryChange={setQuery}
        onSourceChange={setSource}
        onSubmit={() => !downloadingUrl && void runSearch(query, source)}
      />

      <div className="max-h-[60vh] min-h-[240px] flex-1 overflow-y-auto p-4">
        {loading || sgdbLoadingGame ? (
          <div className="flex h-48 flex-col items-center justify-center gap-2 text-[12px] text-slate-400">
            <Loader2 className="h-6 w-6 animate-spin text-[#06C8C8]" />
            {sgdbLoadingGame ? 'Loading SteamGridDB artwork...' : `Searching ${formatSourceLabel(source)}...`}
          </div>
        ) : error ? (
          <div className="flex h-48 flex-col items-center justify-center gap-2 px-4 text-center">
            <p className="text-[12px] font-medium text-rose-400">Artwork search failed</p>
            <p className="text-[11px] text-slate-400">{error}</p>
          </div>
        ) : showingSgdbGames ? (
          sgdbGames.length === 0 ? (
            <div className="flex h-48 items-center justify-center text-[12px] text-slate-400">
              No games found on SteamGridDB. Try another title or source.
            </div>
          ) : (
            <div className="space-y-2">
              {sgdbGames.map((item, idx) => (
                <GameSearchResultRow
                  key={`${item.source}-${item.external_id}-${idx}`}
                  item={item}
                  disabled={sgdbLoadingGame || Boolean(downloadingUrl)}
                  subtitle={`Click to browse ${ARTWORK_KIND_LABELS[kind].toLowerCase()}s on SteamGridDB`}
                  trailing={<ArrowRight className="h-4 w-4 shrink-0 text-slate-500" />}
                  onClick={() => void handleSelectSgdbGame(item)}
                />
              ))}
            </div>
          )
        ) : candidates.length === 0 ? (
          <div className="flex h-48 items-center justify-center text-[12px] text-slate-400">
            No {ARTWORK_KIND_LABELS[kind].toLowerCase()} images found. Try another title or source.
          </div>
        ) : (
          <ArtworkCandidateGrid
            candidates={candidates}
            kind={kind}
            altTitle={sgdbSelectedGame?.title ?? gameTitle}
            busyUrl={downloadingUrl}
            disabled={Boolean(downloadingUrl)}
            showSourceLabel
            onSelect={(cand) => void handleSelectCandidate(cand)}
          />
        )}
      </div>
    </ModalShell>
  );
}
