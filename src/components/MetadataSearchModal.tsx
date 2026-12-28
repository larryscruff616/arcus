import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  ArrowLeft,
  ArrowRight,
  Check,
  Image as ImageIcon,
  Loader2,
  Lock,
  Search,
  X,
} from 'lucide-react';
import type {
  ArtworkCandidate,
  ArtworkKind,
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
  formatIsoToDDMMYYYY,
  normalizeControllerSupport,
  stripTrademarkSymbols,
  toSmartTitleCase,
} from '../lib/format';
import { useArcusCore, useArcusToasts } from '../store/ArcusStore';

export const METADATA_SOURCE_OPTIONS: { id: MetadataSourceId; label: string }[] = [
  { id: 'igdb', label: 'IGDB' },
  { id: 'gog', label: 'GOG' },
  { id: 'steam', label: 'Steam' },
  { id: 'launchbox', label: 'LaunchBox' },
  { id: 'steamgriddb', label: 'SteamGridDB' },
];

const ARTWORK_KIND_LABELS: Record<ArtworkKind, string> = {
  poster: 'Cover',
  icon: 'Icon',
  hero: 'Hero',
  logo: 'Logo',
};

type CompareFieldKey =
  | 'release_date'
  | 'developer'
  | 'publisher'
  | 'franchise'
  | 'controller_support'
  | 'description'
  | 'poster'
  | 'hero'
  | 'logo'
  | 'icon';

const ALL_COMPARE_FIELDS: CompareFieldKey[] = [
  'release_date',
  'developer',
  'publisher',
  'franchise',
  'controller_support',
  'description',
  'poster',
  'hero',
  'logo',
  'icon',
];

function formatSourceLabel(sourceId: string): string {
  return (
    METADATA_SOURCE_OPTIONS.find((o) => o.id === sourceId)?.label ??
    sourceId.toUpperCase()
  );
}

function formatCompareDate(raw: string | null | undefined): string {
  const trimmed = raw?.trim();
  if (!trimmed) return '';
  return formatIsoToDDMMYYYY(trimmed) || trimmed;
}

function formatCompareController(raw: string | null | undefined): string {
  const trimmed = raw?.trim();
  if (!trimmed) return '';
  return CONTROLLER_LABELS[normalizeControllerSupport(trimmed)];
}

function getFieldPair(
  field: CompareFieldKey,
  game: Game | undefined,
  candidate: MetadataSearchResult
): { oldRaw: string; newRaw: string } {
  switch (field) {
    case 'release_date':
      return {
        oldRaw: formatCompareDate(game?.release_date),
        newRaw: formatCompareDate(
          candidate.release_date ?? (candidate.release_year ? String(candidate.release_year) : '')
        ),
      };
    case 'developer':
      return {
        oldRaw: game?.developer?.trim() ?? '',
        newRaw: candidate.developer?.trim() ?? '',
      };
    case 'publisher':
      return {
        oldRaw: game?.publisher?.trim() ?? '',
        newRaw: candidate.publisher?.trim() ?? '',
      };
    case 'franchise':
      return {
        oldRaw: game?.franchise?.trim() ?? '',
        newRaw: candidate.franchise_name?.trim() ?? '',
      };
    case 'controller_support':
      return {
        oldRaw: game?.controller_support ? formatCompareController(game.controller_support) : '',
        newRaw: candidate.controller_support
          ? formatCompareController(candidate.controller_support)
          : '',
      };
    case 'description':
      return {
        oldRaw: game?.description?.trim() ?? '',
        newRaw: candidate.description?.trim() ?? '',
      };
    case 'poster':
      return {
        oldRaw: toAssetUrl(game?.poster_path) ?? '',
        newRaw: candidate.cover_url?.trim() ?? '',
      };
    case 'hero':
      return {
        oldRaw: toAssetUrl(game?.hero_path) ?? '',
        newRaw: candidate.hero_url?.trim() ?? '',
      };
    case 'logo':
      return {
        oldRaw: toAssetUrl(game?.logo_path) ?? '',
        newRaw: candidate.logo_url?.trim() ?? '',
      };
    case 'icon':
      return {
        oldRaw: toAssetUrl(game?.icon_path) ?? '',
        newRaw: candidate.icon_url?.trim() ?? '',
      };
  }
}

function computeDefaultChoices(
  game: Game | undefined,
  candidate: MetadataSearchResult
): Record<CompareFieldKey, 'old' | 'new'> {
  const result = {} as Record<CompareFieldKey, 'old' | 'new'>;
  for (const field of ALL_COMPARE_FIELDS) {
    const { oldRaw, newRaw } = getFieldPair(field, game, candidate);
    if (!newRaw) {
      result[field] = 'old';
    } else if (field === 'franchise' && game?.is_franchise_locked) {
      result[field] = 'old';
    } else if (
      field !== 'poster' &&
      field !== 'hero' &&
      field !== 'logo' &&
      field !== 'icon' &&
      newRaw.trim() === oldRaw.trim()
    ) {
      result[field] = 'old';
    } else {
      result[field] = 'new';
    }
  }
  return result;
}

function errMessage(err: unknown): string {
  if (typeof err === 'string') return err;
  if (err && typeof err === 'object' && 'message' in err) {
    return String((err as { message: unknown }).message);
  }
  return String(err);
}

export interface MetadataSearchModalProps {
  gameId: string;
  initialTitle: string;
  initialSource: MetadataSourceId;
  onApplied?: (updated: Game) => void;
  onClose: () => void;
}

const TEXT_FIELDS: { key: CompareFieldKey; label: string; multiline?: boolean }[] = [
  { key: 'release_date', label: 'Release Date' },
  { key: 'developer', label: 'Developer' },
  { key: 'publisher', label: 'Publisher' },
  { key: 'franchise', label: 'Franchise' },
  { key: 'controller_support', label: 'Controller Support' },
  { key: 'description', label: 'Synopsis', multiline: true },
];

const IMAGE_FIELDS: {
  key: 'poster' | 'hero' | 'logo' | 'icon';
  label: string;
  frameClass: string;
  fitClass: string;
}[] = [
  {
    key: 'poster',
    label: 'Cover Art',
    frameClass: 'aspect-[2/3] w-24',
    fitClass: 'object-cover',
  },
  {
    key: 'hero',
    label: 'Background Image',
    frameClass: 'aspect-video w-full max-w-[260px]',
    fitClass: 'object-cover',
  },
  {
    key: 'logo',
    label: 'Clear Logo',
    frameClass: 'aspect-[3/1] w-full max-w-[240px] p-2',
    fitClass: 'object-contain',
  },
  {
    key: 'icon',
    label: 'Icon',
    frameClass: 'aspect-square w-16 p-1.5',
    fitClass: 'object-contain',
  },
];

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
      if (!cleaned) return;
      const key = cleaned.toLowerCase();
      if (seen.has(key)) return;
      seen.add(key);
      items.push(cleaned);
    };
    for (const g of games) {
      add(g.franchise);
    }
    for (const s of series) {
      if (s.parent_series_id === null) {
        add(s.name);
      }
    }
    return items.sort(compareNamesAZ);
  }, [games, series]);

  const [step, setStep] = useState<'search' | 'compare'>('search');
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
  const [choices, setChoices] = useState<Record<CompareFieldKey, 'old' | 'new'>>(() => {
    const init = {} as Record<CompareFieldKey, 'old' | 'new'>;
    for (const f of ALL_COMPARE_FIELDS) init[f] = 'old';
    return init;
  });

  const sourceFranchiseOptions = useMemo(() => {
    if (!enrichedCandidate) return [];
    const seen = new Set<string>();
    const items: string[] = [];
    const add = (raw: string | null | undefined) => {
      const cleaned = raw?.trim() ?? '';
      if (!cleaned) return;
      const key = cleaned.toLowerCase();
      if (seen.has(key)) return;
      seen.add(key);
      items.push(cleaned);
    };
    for (const opt of enrichedCandidate.franchise_options ?? []) {
      add(opt);
    }
    add(enrichedCandidate.franchise_name);
    return items;
  }, [enrichedCandidate]);

  const libraryFranchiseOptions = useMemo(() => {
    const sourceKeys = new Set(sourceFranchiseOptions.map((s) => s.toLowerCase()));
    return libraryFranchises.filter((f) => !sourceKeys.has(f.toLowerCase()));
  }, [libraryFranchises, sourceFranchiseOptions]);

  const getEffectiveNewRaw = useCallback(
    (key: CompareFieldKey, candidate: MetadataSearchResult): string => {
      if (key === 'controller_support') {
        return newControllerValue ? formatCompareController(newControllerValue) : '';
      }
      if (key === 'franchise') {
        return newFranchiseValue.trim();
      }
      return getFieldPair(key, game, candidate).newRaw;
    },
    [game, newControllerValue, newFranchiseValue]
  );

  const reqIdRef = useRef(0);
  const queryRef = useRef(query);
  queryRef.current = query;

  const runSearch = useCallback(async (searchQuery: string, searchSource: MetadataSourceId) => {
    const trimmed = searchQuery.trim();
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
      if (reqId !== reqIdRef.current) return;
      setResults(items);
      setSelectedIdx(items.length > 0 ? 0 : null);
    } catch (err) {
      if (reqId !== reqIdRef.current) return;
      setResults([]);
      setError(errMessage(err));
    } finally {
      if (reqId === reqIdRef.current) {
        setLoading(false);
      }
    }
  }, []);

  useEffect(() => {
    void runSearch(queryRef.current, source);
  }, [source, runSearch]);

  const handleProceedToCompare = useCallback(
    async (item: MetadataSearchResult | undefined) => {
      if (!item || enriching) return;
      setEnriching(true);
      try {
        const enriched = await arcusApi.enrichMetadataSearchResult(item);
        const initController = enriched.controller_support
          ? normalizeControllerSupport(enriched.controller_support)
          : '';
        const initFranchise = enriched.franchise_name?.trim() ?? '';
        setEnrichedCandidate(enriched);
        setNewControllerValue(initController);
        setNewFranchiseValue(initFranchise);
        setCustomFranchiseMode(false);
        setChoices(computeDefaultChoices(game, enriched));
        setStep('compare');
      } catch (err) {
        pushToast(`Failed to load details: ${errMessage(err)}`, 'error');
      } finally {
        setEnriching(false);
      }
    },
    [enriching, game, pushToast]
  );

  const handleApplySelected = useCallback(async () => {
    if (!enrichedCandidate || applying) return;
    const selectedFields = ALL_COMPARE_FIELDS.filter((key) => {
      if (choices[key] !== 'new') return false;
      return Boolean(getEffectiveNewRaw(key, enrichedCandidate));
    });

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
      const updatedGame = await arcusApi.applyMetadataSearchResult(
        gameId,
        finalCandidate,
        false,
        false,
        selectedFields
      );
      await refreshLibrary();
      onApplied?.(updatedGame);
      pushToast(
        `Applied ${selectedFields.length} field${selectedFields.length === 1 ? '' : 's'} from ${formatSourceLabel(enrichedCandidate.source)}`,
        'success'
      );
      onClose();
    } catch (err) {
      pushToast(`Failed to apply metadata: ${errMessage(err)}`, 'error');
    } finally {
      setApplying(false);
    }
  }, [
    applying,
    choices,
    enrichedCandidate,
    gameId,
    getEffectiveNewRaw,
    newControllerValue,
    newFranchiseValue,
    onApplied,
    onClose,
    pushToast,
    refreshLibrary,
  ]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.stopPropagation();
        onClose();
        return;
      }
      if (e.key === 'Enter' && step === 'compare' && !e.shiftKey) {
        const active = document.activeElement;
        if (
          active &&
          (active.tagName === 'BUTTON' ||
            active.tagName === 'TEXTAREA' ||
            active.tagName === 'SELECT' ||
            active.tagName === 'INPUT')
        ) {
          return;
        }
        e.preventDefault();
        void handleApplySelected();
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [handleApplySelected, onClose, step]);

  const handleSelectAllOld = () => {
    const next = {} as Record<CompareFieldKey, 'old' | 'new'>;
    for (const f of ALL_COMPARE_FIELDS) next[f] = 'old';
    setChoices(next);
  };

  const handleSelectAllNew = () => {
    if (!enrichedCandidate) return;
    const next = {} as Record<CompareFieldKey, 'old' | 'new'>;
    for (const f of ALL_COMPARE_FIELDS) {
      const newRaw = getEffectiveNewRaw(f, enrichedCandidate);
      next[f] = newRaw ? 'new' : 'old';
    }
    setChoices(next);
  };

  const selectedItem = selectedIdx !== null ? results[selectedIdx] : undefined;
  const selectedNewCount = enrichedCandidate
    ? ALL_COMPARE_FIELDS.filter(
        (key) => choices[key] === 'new' && Boolean(getEffectiveNewRaw(key, enrichedCandidate))
      ).length
    : 0;

  return (
    <div
      className="fixed inset-0 z-[60] flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm"
      onContextMenu={(e) => e.preventDefault()}
      onWheel={(e) => e.stopPropagation()}
    >
      <div
        className={`arcus-animate-in flex w-full flex-col overflow-hidden rounded-xl border border-white/12 bg-[#0E1015] shadow-2xl ${
          step === 'compare' ? 'max-h-[88vh] max-w-4xl' : 'max-h-[88vh] max-w-3xl'
        }`}
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header */}
        <div className="flex shrink-0 items-center justify-between border-b border-white/8 bg-[#131722] px-4 py-2.5">
          <div className="flex items-center gap-2">
            <Search className="h-3.5 w-3.5 text-[#06C8C8]" />
            <h2 className="text-[13px] font-semibold text-slate-100">
              {step === 'search' ? 'Search Metadata' : 'Compare & Apply Metadata'}
            </h2>
            {step === 'compare' && enrichedCandidate && (
              <span className="rounded-full border border-[#06C8C8]/30 bg-[#06C8C8]/10 px-2 py-0.5 text-[10px] font-medium text-[#2DD4BF]">
                {formatSourceLabel(enrichedCandidate.source)}
              </span>
            )}
          </div>
          <button
            type="button"
            onClick={onClose}
            className="rounded-lg p-1 text-slate-400 transition-colors hover:bg-white/6 hover:text-slate-100"
            aria-label="Close"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {step === 'search' ? (
          <>
            {/* Search bar */}
            <form
              className="flex shrink-0 items-center gap-2 border-b border-white/8 bg-[#131722]/60 px-4 py-2.5"
              onSubmit={(e) => {
                e.preventDefault();
                void runSearch(query, source);
              }}
            >
              <input
                type="text"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder="Game title..."
                className="min-w-0 flex-1 rounded-lg border border-white/10 bg-[#161B26] px-2.5 py-1 text-[12px] text-slate-100 placeholder-slate-500 outline-none focus:border-[#06C8C8]"
                autoFocus
              />
              <select
                value={source}
                onChange={(e) => setSource(e.target.value as MetadataSourceId)}
                className="rounded-lg border border-white/10 bg-[#161B26] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]"
              >
                {METADATA_SOURCE_OPTIONS.map((opt) => (
                  <option key={opt.id} value={opt.id} className="bg-[#161B26]">
                    {opt.label}
                  </option>
                ))}
              </select>
              <button
                type="submit"
                disabled={loading}
                className="inline-flex items-center gap-1.5 rounded-lg bg-[#06C8C8] px-2.5 py-1 text-[12px] font-semibold text-[#081214] transition-colors hover:bg-[#1ADADA] disabled:opacity-50"
              >
                {loading ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Search className="h-3.5 w-3.5" />}
                Search
              </button>
            </form>

            {/* Results */}
            <div className="max-h-[65vh] min-h-[220px] overflow-y-auto p-4">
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
                <div className="flex h-44 flex-col items-center justify-center gap-1 text-[12px] text-slate-400">
                  No results found. Try a different title or source.
                </div>
              ) : (
                <div className="space-y-2">
                  {results.map((item, idx) => {
                    const isSelected = selectedIdx === idx;
                    const thumbSrc = item.cover_thumb_url || item.cover_url;
                    const metaLine = [item.developer, item.publisher].filter(Boolean).join(' · ');
                    const mediaPills = [
                      item.cover_url ? 'Cover' : null,
                      item.hero_url ? 'Hero' : null,
                      item.logo_url ? 'Logo' : null,
                      item.icon_url ? 'Icon' : null,
                    ].filter((p): p is string => Boolean(p));

                    return (
                      <button
                        key={`${item.source}-${item.external_id}-${idx}`}
                        type="button"
                        onClick={() => setSelectedIdx(idx)}
                        onDoubleClick={() => void handleProceedToCompare(item)}
                        className={`flex w-full gap-3 rounded-xl border p-2.5 text-left transition-colors ${
                          isSelected
                            ? 'border-[#06C8C8] bg-[#06C8C8]/10'
                            : 'border-white/8 bg-[#161B26] hover:border-white/18 hover:bg-[#1A202E]'
                        }`}
                      >
                        <div className="aspect-[2/3] w-14 shrink-0 overflow-hidden rounded-lg bg-[#0E1015]">
                          {thumbSrc ? (
                            <img
                              src={thumbSrc}
                              alt={item.title}
                              loading="lazy"
                              decoding="async"
                              className="h-full w-full object-cover"
                            />
                          ) : (
                            <div className="flex h-full w-full items-center justify-center text-slate-600">
                              <ImageIcon className="h-5 w-5" />
                            </div>
                          )}
                        </div>

                        <div className="min-w-0 flex-1">
                          <div className="flex flex-wrap items-center gap-2">
                            <span className="truncate text-[13px] font-semibold text-slate-100">
                              {item.title}
                            </span>
                            {item.release_year && (
                              <span className="rounded-full border border-white/10 bg-[#0E1015] px-2 py-0.5 text-[10px] font-medium text-slate-300">
                                {item.release_year}
                              </span>
                            )}
                          </div>

                          {metaLine && (
                            <p className="mt-0.5 truncate text-[11px] text-slate-400">{metaLine}</p>
                          )}

                          {item.description && (
                            <p className="mt-1 line-clamp-2 text-[11px] leading-relaxed text-slate-400">
                              {item.description}
                            </p>
                          )}

                          {mediaPills.length > 0 && (
                            <div className="mt-1.5 flex flex-wrap gap-1.5">
                              {mediaPills.map((pill) => (
                                <span
                                  key={pill}
                                  className="rounded border border-[#06C8C8]/30 bg-[#06C8C8]/10 px-1.5 py-0.5 text-[10px] font-medium text-[#2DD4BF]"
                                >
                                  {pill}
                                </span>
                              ))}
                            </div>
                          )}
                        </div>
                      </button>
                    );
                  })}
                </div>
              )}
            </div>

            {/* Step 1 Footer */}
            <div className="flex shrink-0 items-center justify-between gap-2 border-t border-white/8 bg-[#131722] px-4 py-2.5">
              <span className="text-[11px] text-slate-400">
                {!loading && !error && results.length > 0
                  ? `${results.length} result${results.length === 1 ? '' : 's'}`
                  : ''}
              </span>
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  onClick={onClose}
                  className="rounded-lg border border-white/10 bg-[#161B26] px-2.5 py-1 text-[12px] font-medium text-slate-300 transition-colors hover:bg-white/6 hover:text-slate-100"
                >
                  Cancel
                </button>
                <button
                  type="button"
                  disabled={!selectedItem || enriching}
                  onClick={() => void handleProceedToCompare(selectedItem)}
                  className="inline-flex items-center gap-1.5 rounded-lg bg-[#06C8C8] px-2.5 py-1 text-[12px] font-semibold text-[#081214] transition-colors hover:bg-[#1ADADA] disabled:opacity-50"
                >
                  {enriching ? (
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  ) : (
                    <>
                      Next
                      <ArrowRight className="h-3.5 w-3.5" />
                    </>
                  )}
                </button>
              </div>
            </div>
          </>
        ) : (
          enrichedCandidate && (
            <>
              {/* Step 2 Sticky 2-Column Header + Scrollable Comparison Rows */}
              <div className="min-h-0 flex-1 overflow-y-auto">
                <div className="sticky top-0 z-10 grid grid-cols-[132px_minmax(0,1fr)_minmax(0,1fr)] items-center gap-3 border-b border-white/10 bg-[#131722] px-4 py-2">
                  <span className="text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                    Field
                  </span>

                  <div className="flex items-center justify-between gap-2">
                    <span className="text-[12px] font-semibold text-slate-200">Current (Old)</span>
                    <button
                      type="button"
                      onClick={handleSelectAllOld}
                      className="rounded border border-white/12 bg-[#161B26] px-2 py-0.5 text-[10px] font-medium text-slate-300 transition-colors hover:border-white/25 hover:text-white"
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
                      onClick={handleSelectAllNew}
                      className="rounded border border-[#06C8C8]/40 bg-[#06C8C8]/12 px-2 py-0.5 text-[10px] font-medium text-[#2DD4BF] transition-colors hover:bg-[#06C8C8]/22"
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
                    const isLockedFranchise = key === 'franchise' && Boolean(game?.is_franchise_locked);

                    const selectValueForFranchise = customFranchiseMode
                      ? '__custom__'
                      : sourceFranchiseOptions.find(
                          (opt) => opt.toLowerCase() === newFranchiseValue.trim().toLowerCase()
                        ) ??
                        libraryFranchiseOptions.find(
                          (opt) => opt.toLowerCase() === newFranchiseValue.trim().toLowerCase()
                        ) ??
                        (newFranchiseValue.trim() ? '__custom__' : '');

                    return (
                      <div
                        key={key}
                        className="grid grid-cols-[132px_minmax(0,1fr)_minmax(0,1fr)] items-start gap-3 py-1.5"
                      >
                        <div className="flex flex-col gap-1 pt-1.5">
                          <span className="text-[11px] font-medium text-slate-300">{label}</span>
                          {isLockedFranchise && (
                            <span className="inline-flex w-fit items-center gap-1 rounded border border-amber-400/30 bg-amber-500/10 px-1.5 py-0.5 text-[10px] font-medium text-amber-300">
                              <Lock className="h-2.5 w-2.5" />
                              Locked
                            </span>
                          )}
                        </div>

                        <button
                          type="button"
                          onClick={() => setChoices((prev) => ({ ...prev, [key]: 'old' }))}
                          className={`group relative rounded-lg border px-2.5 py-1.5 text-left transition-colors ${
                            choice === 'old'
                              ? 'border-[#06C8C8] bg-[#06C8C8]/10 text-slate-100'
                              : 'border-white/8 bg-[#161B26]/60 text-slate-400 hover:border-white/18'
                          }`}
                        >
                          {choice === 'old' && (
                            <Check className="absolute top-1.5 right-1.5 h-3.5 w-3.5 text-[#06C8C8]" />
                          )}
                          <div
                            className={`pr-5 text-[12px] ${
                              multiline
                                ? 'max-h-24 overflow-y-auto whitespace-pre-wrap leading-relaxed'
                                : 'break-words'
                            }`}
                          >
                            {oldRaw || <span className="text-slate-500 italic">None</span>}
                          </div>
                        </button>

                        {key === 'controller_support' ? (
                          <div
                            role="button"
                            tabIndex={0}
                            onClick={() => {
                              if (!newControllerValue) return;
                              setChoices((prev) => ({ ...prev, controller_support: 'new' }));
                            }}
                            onKeyDown={(e) => {
                              if ((e.key === 'Enter' || e.key === ' ') && newControllerValue) {
                                e.preventDefault();
                                setChoices((prev) => ({ ...prev, controller_support: 'new' }));
                              }
                            }}
                            className={`group relative rounded-lg border px-2.5 py-1.5 text-left transition-colors ${
                              choice === 'new' && newControllerValue
                                ? 'border-[#06C8C8] bg-[#06C8C8]/10 text-slate-100'
                                : 'border-white/8 bg-[#161B26]/60 text-slate-300 hover:border-white/18'
                            }`}
                          >
                            {choice === 'new' && newControllerValue && (
                              <Check className="pointer-events-none absolute top-1.5 right-1.5 h-3.5 w-3.5 text-[#06C8C8]" />
                            )}
                            <div className="pr-5">
                              <select
                                aria-label="New Controller Support"
                                value={newControllerValue}
                                onClick={(e) => e.stopPropagation()}
                                onChange={(e) => {
                                  const nextVal = e.target.value as '' | 'controller' | 'km_only';
                                  setNewControllerValue(nextVal);
                                  setChoices((prev) => ({
                                    ...prev,
                                    controller_support: nextVal ? 'new' : 'old',
                                  }));
                                }}
                                className="w-full rounded border border-white/12 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]"
                              >
                                <option value="" className="bg-[#161B26]">
                                  None
                                </option>
                                <option value="controller" className="bg-[#161B26]">
                                  Controller Support
                                </option>
                                <option value="km_only" className="bg-[#161B26]">
                                  Keyboard &amp; Mouse
                                </option>
                              </select>
                            </div>
                          </div>
                        ) : key === 'franchise' ? (
                          <div
                            role="button"
                            tabIndex={0}
                            onClick={() => {
                              if (!newFranchiseValue.trim()) return;
                              setChoices((prev) => ({ ...prev, franchise: 'new' }));
                            }}
                            onKeyDown={(e) => {
                              if ((e.key === 'Enter' || e.key === ' ') && newFranchiseValue.trim()) {
                                e.preventDefault();
                                setChoices((prev) => ({ ...prev, franchise: 'new' }));
                              }
                            }}
                            className={`group relative rounded-lg border px-2.5 py-1.5 text-left transition-colors ${
                              choice === 'new' && newFranchiseValue.trim()
                                ? 'border-[#06C8C8] bg-[#06C8C8]/10 text-slate-100'
                                : 'border-white/8 bg-[#161B26]/60 text-slate-300 hover:border-white/18'
                            }`}
                          >
                            {choice === 'new' && newFranchiseValue.trim() && (
                              <Check className="pointer-events-none absolute top-1.5 right-1.5 h-3.5 w-3.5 text-[#06C8C8]" />
                            )}
                            <div className="space-y-1.5 pr-5">
                              <select
                                aria-label="New Franchise"
                                value={selectValueForFranchise}
                                onClick={(e) => e.stopPropagation()}
                                onChange={(e) => {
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
                                  setChoices((prev) => ({
                                    ...prev,
                                    franchise: nextVal ? 'new' : 'old',
                                  }));
                                }}
                                className="w-full rounded border border-white/12 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]"
                              >
                                <option value="" className="bg-[#161B26]">
                                  None
                                </option>
                                {sourceFranchiseOptions.length > 0 && (
                                  <optgroup label="From Source" className="bg-[#161B26]">
                                    {sourceFranchiseOptions.map((opt) => (
                                      <option key={`src-${opt}`} value={opt} className="bg-[#161B26]">
                                        {opt}
                                      </option>
                                    ))}
                                  </optgroup>
                                )}
                                {libraryFranchiseOptions.length > 0 && (
                                  <optgroup label="In Your Library" className="bg-[#161B26]">
                                    {libraryFranchiseOptions.map((opt) => (
                                      <option key={`lib-${opt}`} value={opt} className="bg-[#161B26]">
                                        {opt}
                                      </option>
                                    ))}
                                  </optgroup>
                                )}
                                <option value="__custom__" className="bg-[#161B26]">
                                  Custom...
                                </option>
                              </select>
                              {customFranchiseMode && (
                                <input
                                  type="text"
                                  value={newFranchiseValue}
                                  placeholder="Enter franchise name..."
                                  onClick={(e) => e.stopPropagation()}
                                  onChange={(e) => {
                                    const nextVal = e.target.value;
                                    setNewFranchiseValue(nextVal);
                                    setChoices((prev) => ({
                                      ...prev,
                                      franchise: nextVal.trim() ? 'new' : 'old',
                                    }));
                                  }}
                                  className="w-full rounded border border-white/12 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 placeholder-slate-500 outline-none focus:border-[#06C8C8]"
                                />
                              )}
                            </div>
                          </div>
                        ) : (
                          <button
                            type="button"
                            disabled={!hasNew}
                            onClick={() => {
                              if (!hasNew) return;
                              setChoices((prev) => ({ ...prev, [key]: 'new' }));
                            }}
                            className={`group relative rounded-lg border px-2.5 py-1.5 text-left transition-colors ${
                              !hasNew
                                ? 'cursor-not-allowed border-white/6 bg-[#131722]/40 text-slate-600'
                                : choice === 'new'
                                ? 'border-[#06C8C8] bg-[#06C8C8]/10 text-slate-100'
                                : 'border-white/8 bg-[#161B26]/60 text-slate-400 hover:border-white/18'
                            }`}
                          >
                            {choice === 'new' && hasNew && (
                              <Check className="absolute top-1.5 right-1.5 h-3.5 w-3.5 text-[#06C8C8]" />
                            )}
                            <div
                              className={`pr-5 text-[12px] ${
                                multiline
                                  ? 'max-h-24 overflow-y-auto whitespace-pre-wrap leading-relaxed'
                                  : 'break-words'
                              }`}
                            >
                              {newRaw || <span className="text-slate-500 italic">None</span>}
                            </div>
                          </button>
                        )}
                      </div>
                    );
                  })}

                  {IMAGE_FIELDS.map(({ key, label, frameClass, fitClass }) => {
                    const { oldRaw, newRaw } = getFieldPair(key, game, enrichedCandidate);
                    const choice = choices[key];
                    const hasNew = Boolean(newRaw);

                    return (
                      <div
                        key={key}
                        className="grid grid-cols-[132px_minmax(0,1fr)_minmax(0,1fr)] items-center gap-3 py-1.5"
                      >
                        <span className="text-[11px] font-medium text-slate-300">{label}</span>

                        <button
                          type="button"
                          onClick={() => setChoices((prev) => ({ ...prev, [key]: 'old' }))}
                          className={`relative flex items-center justify-center rounded-lg border p-2.5 transition-colors ${
                            choice === 'old'
                              ? 'border-[#06C8C8] bg-[#06C8C8]/10'
                              : 'border-white/8 bg-[#161B26]/60 hover:border-white/18'
                          }`}
                        >
                          {choice === 'old' && (
                            <Check className="absolute top-1.5 right-1.5 h-3.5 w-3.5 text-[#06C8C8]" />
                          )}
                          {oldRaw ? (
                            <div
                              className={`flex items-center justify-center overflow-hidden rounded-lg bg-[#0E1015] ${frameClass}`}
                            >
                              <img
                                src={oldRaw}
                                alt={`Current ${label}`}
                                className={`h-full w-full ${fitClass}`}
                              />
                            </div>
                          ) : (
                            <div className="flex h-14 items-center justify-center text-[12px] text-slate-500 italic">
                              None
                            </div>
                          )}
                        </button>

                        <button
                          type="button"
                          disabled={!hasNew}
                          onClick={() => {
                            if (!hasNew) return;
                            setChoices((prev) => ({ ...prev, [key]: 'new' }));
                          }}
                          className={`relative flex items-center justify-center rounded-lg border p-2.5 transition-colors ${
                            !hasNew
                              ? 'cursor-not-allowed border-white/6 bg-[#131722]/40'
                              : choice === 'new'
                              ? 'border-[#06C8C8] bg-[#06C8C8]/10'
                              : 'border-white/8 bg-[#161B26]/60 hover:border-white/18'
                          }`}
                        >
                          {choice === 'new' && hasNew && (
                            <Check className="absolute top-1.5 right-1.5 h-3.5 w-3.5 text-[#06C8C8]" />
                          )}
                          {newRaw ? (
                            <div
                              className={`flex items-center justify-center overflow-hidden rounded-lg bg-[#0E1015] ${frameClass}`}
                            >
                              <img
                                src={newRaw}
                                alt={`New ${label}`}
                                className={`h-full w-full ${fitClass}`}
                              />
                            </div>
                          ) : (
                            <div className="flex h-14 items-center justify-center text-[12px] text-slate-500 italic">
                              None
                            </div>
                          )}
                        </button>
                      </div>
                    );
                  })}
                </div>
              </div>

              {/* Step 2 Footer */}
              <div className="flex shrink-0 items-center justify-between gap-3 border-t border-white/8 bg-[#131722] px-4 py-2.5">
                <button
                  type="button"
                  onClick={() => setStep('search')}
                  className="inline-flex items-center gap-1.5 rounded-lg border border-white/10 bg-[#161B26] px-2.5 py-1 text-[12px] font-medium text-slate-300 transition-colors hover:bg-white/6 hover:text-slate-100"
                >
                  <ArrowLeft className="h-3.5 w-3.5" />
                  Back
                </button>

                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    onClick={onClose}
                    className="rounded-lg border border-white/10 bg-[#161B26] px-2.5 py-1 text-[12px] font-medium text-slate-300 transition-colors hover:bg-white/6 hover:text-slate-100"
                  >
                    Cancel
                  </button>
                  <button
                    type="button"
                    disabled={applying}
                    onClick={() => void handleApplySelected()}
                    className="inline-flex items-center gap-1.5 rounded-lg bg-[#06C8C8] px-2.5 py-1 text-[12px] font-semibold text-[#081214] transition-colors hover:bg-[#1ADADA] disabled:opacity-50"
                  >
                    {applying && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                    Apply Selected{selectedNewCount > 0 ? ` (${selectedNewCount})` : ''}
                  </button>
                </div>
              </div>
            </>
          )
        )}
      </div>
    </div>
  );
}

export interface MediaSearchModalProps {
  gameId: string;
  gameTitle: string;
  steamAppId: string | null;
  kind: ArtworkKind;
  initialSource?: MetadataSourceId;
  onSelected: (paths: ArtworkPaths) => void;
  onClose: () => void;
}

export function MediaSearchModal({
  gameId,
  gameTitle,
  steamAppId,
  kind,
  initialSource = 'steamgriddb',
  onSelected,
  onClose,
}: MediaSearchModalProps) {
  const { refreshLibrary } = useArcusCore();
  const { pushToast } = useArcusToasts();

  const [query, setQuery] = useState(() => stripTrademarkSymbols(gameTitle));
  const [source, setSource] = useState<MetadataSourceId>(initialSource);
  const [candidates, setCandidates] = useState<ArtworkCandidate[]>([]);
  const [loading, setLoading] = useState(false);
  const [downloadingUrl, setDownloadingUrl] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const reqIdRef = useRef(0);
  const queryRef = useRef(query);
  queryRef.current = query;

  const runSearch = useCallback(
    async (searchQuery: string, searchSource: MetadataSourceId) => {
      const trimmed = searchQuery.trim();
      if (!trimmed) {
        setCandidates([]);
        setError(null);
        setLoading(false);
        return;
      }

      const reqId = ++reqIdRef.current;
      setLoading(true);
      setError(null);

      try {
        const queryMatchesOriginal =
          trimmed.toLowerCase() === gameTitle.trim().toLowerCase();
        const res = await arcusApi.fetchArtworkBySource(
          trimmed,
          searchSource,
          queryMatchesOriginal ? steamAppId : null
        );
        if (reqId !== reqIdRef.current) return;

        const list =
          kind === 'poster'
            ? res.posters
            : kind === 'icon'
            ? res.icons ?? []
            : kind === 'hero'
            ? res.heroes
            : res.logos;
        setCandidates(list ?? []);
      } catch (err) {
        if (reqId !== reqIdRef.current) return;
        setCandidates([]);
        setError(errMessage(err));
      } finally {
        if (reqId === reqIdRef.current) {
          setLoading(false);
        }
      }
    },
    [gameTitle, kind, steamAppId]
  );

  useEffect(() => {
    void runSearch(queryRef.current, source);
  }, [source, runSearch]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [onClose]);

  const handleSelectCandidate = useCallback(
    async (cand: ArtworkCandidate) => {
      if (downloadingUrl) return;
      setDownloadingUrl(cand.url);
      try {
        const paths = await arcusApi.importArtworkUrl(gameId, kind, cand.url);
        await refreshLibrary();
        onSelected(paths);
        pushToast(`Updated ${ARTWORK_KIND_LABELS[kind].toLowerCase()} artwork`, 'success');
        onClose();
      } catch (err) {
        pushToast(`Failed to download artwork: ${errMessage(err)}`, 'error');
      } finally {
        setDownloadingUrl(null);
      }
    },
    [downloadingUrl, gameId, kind, onClose, onSelected, pushToast, refreshLibrary]
  );

  const gridClass =
    kind === 'poster'
      ? 'grid-cols-2 sm:grid-cols-3 md:grid-cols-4'
      : kind === 'icon'
      ? 'grid-cols-3 sm:grid-cols-4 md:grid-cols-6'
      : 'grid-cols-1 sm:grid-cols-2';

  const frameClass =
    kind === 'poster'
      ? 'aspect-[2/3]'
      : kind === 'icon'
      ? 'aspect-square p-3'
      : kind === 'hero'
      ? 'aspect-video'
      : 'aspect-[3/1] p-3';

  return (
    <div
      className="fixed inset-0 z-[60] flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm"
      onContextMenu={(e) => e.preventDefault()}
      onWheel={(e) => e.stopPropagation()}
    >
      <div
        className="arcus-animate-in flex w-full max-w-4xl flex-col overflow-hidden rounded-xl border border-white/12 bg-[#0E1015] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header */}
        <div className="flex items-center justify-between border-b border-white/8 bg-[#131722] px-4 py-2.5">
          <div className="flex items-center gap-2">
            <ImageIcon className="h-3.5 w-3.5 text-[#06C8C8]" />
            <h2 className="text-[13px] font-semibold text-slate-100">
              Search {ARTWORK_KIND_LABELS[kind]}
            </h2>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="rounded-lg p-1 text-slate-400 transition-colors hover:bg-white/6 hover:text-slate-100"
            aria-label="Close"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* Search bar */}
        <form
          className="flex items-center gap-2 border-b border-white/8 bg-[#131722]/60 px-4 py-2.5"
          onSubmit={(e) => {
            e.preventDefault();
            void runSearch(query, source);
          }}
        >
          <input
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Search title (does not rename game)..."
            className="min-w-0 flex-1 rounded-lg border border-white/10 bg-[#161B26] px-2.5 py-1 text-[12px] text-slate-100 placeholder-slate-500 outline-none focus:border-[#06C8C8]"
            autoFocus
          />
          <select
            value={source}
            onChange={(e) => setSource(e.target.value as MetadataSourceId)}
            className="rounded-lg border border-white/10 bg-[#161B26] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]"
          >
            {METADATA_SOURCE_OPTIONS.map((opt) => (
              <option key={opt.id} value={opt.id} className="bg-[#161B26]">
                {opt.label}
              </option>
            ))}
          </select>
          <button
            type="submit"
            disabled={loading}
            className="inline-flex items-center gap-1.5 rounded-lg bg-[#06C8C8] px-2.5 py-1 text-[12px] font-semibold text-[#081214] transition-colors hover:bg-[#1ADADA] disabled:opacity-50"
          >
            {loading ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Search className="h-3.5 w-3.5" />}
            Search
          </button>
        </form>

        {/* Results grid */}
        <div className="max-h-[60vh] min-h-[240px] overflow-y-auto p-4">
          {loading ? (
            <div className="flex h-48 flex-col items-center justify-center gap-2 text-[12px] text-slate-400">
              <Loader2 className="h-6 w-6 animate-spin text-[#06C8C8]" />
              Searching {METADATA_SOURCE_OPTIONS.find((o) => o.id === source)?.label ?? source}...
            </div>
          ) : error ? (
            <div className="flex h-48 flex-col items-center justify-center gap-2 px-4 text-center">
              <p className="text-[12px] font-medium text-rose-400">Artwork search failed</p>
              <p className="text-[11px] text-slate-400">{error}</p>
            </div>
          ) : candidates.length === 0 ? (
            <div className="flex h-48 flex-col items-center justify-center gap-1 text-[12px] text-slate-400">
              No {ARTWORK_KIND_LABELS[kind].toLowerCase()} images found. Try another title or source.
            </div>
          ) : (
            <div className={`grid gap-3 ${gridClass}`}>
              {candidates.map((cand, idx) => {
                const isBusy = downloadingUrl === cand.url;
                const resolution =
                  cand.width && cand.height ? `${cand.width}×${cand.height}` : null;
                return (
                  <button
                    key={`${cand.source}-${cand.url}-${idx}`}
                    type="button"
                    disabled={Boolean(downloadingUrl)}
                    onClick={() => void handleSelectCandidate(cand)}
                    className="group relative flex flex-col overflow-hidden rounded-xl border border-white/10 bg-[#161B26] text-left transition-colors hover:border-[#06C8C8] disabled:opacity-60"
                  >
                    <div
                      className={`relative flex w-full items-center justify-center overflow-hidden bg-[#0E1015] ${frameClass}`}
                    >
                      <img
                        src={cand.thumb_url || cand.url}
                        alt={`${gameTitle} ${kind}`}
                        loading="eager"
                        decoding="async"
                        className={
                          kind === 'icon' || kind === 'logo'
                            ? 'h-full w-full object-contain transition-transform duration-200 group-hover:scale-[1.03]'
                            : 'h-full w-full object-cover transition-transform duration-200 group-hover:scale-[1.03]'
                        }
                      />
                      {isBusy && (
                        <div className="absolute inset-0 flex items-center justify-center bg-black/60">
                          <Loader2 className="h-5 w-5 animate-spin text-[#06C8C8]" />
                        </div>
                      )}
                    </div>
                    <div className="flex items-center justify-between gap-2 px-2.5 py-1.5 text-[10px] text-slate-400">
                      <span className="truncate font-medium text-slate-300">
                        {cand.source}
                      </span>
                      {resolution && <span className="shrink-0">{resolution}</span>}
                    </div>
                  </button>
                );
              })}
            </div>
          )}
        </div>

        {/* Footer */}
        <div className="flex items-center justify-end border-t border-white/8 bg-[#131722] px-4 py-2.5">
          <button
            type="button"
            onClick={onClose}
            className="rounded-lg border border-white/10 bg-[#161B26] px-2.5 py-1 text-[12px] font-medium text-slate-300 transition-colors hover:bg-white/6 hover:text-slate-100"
          >
            Close
          </button>
        </div>
      </div>
    </div>
  );
}
