import { useCallback, useEffect, useRef, useState } from 'react';
import { Image as ImageIcon, Loader2, Search, X } from 'lucide-react';
import type {
  ArtworkCandidate,
  ArtworkKind,
  ArtworkPaths,
  Game,
  MetadataSearchResult,
  MetadataSourceId,
} from '../types/arcus';
import { arcusApi } from '../lib/api';
import { stripTrademarkSymbols } from '../lib/format';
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

export function MetadataSearchModal({
  gameId,
  initialTitle,
  initialSource,
  onApplied,
  onClose,
}: MetadataSearchModalProps) {
  const { refreshLibrary } = useArcusCore();
  const { pushToast } = useArcusToasts();

  const [query, setQuery] = useState(() => stripTrademarkSymbols(initialTitle));
  const [source, setSource] = useState<MetadataSourceId>(initialSource);
  const [results, setResults] = useState<MetadataSearchResult[]>([]);
  const [selectedIdx, setSelectedIdx] = useState<number | null>(null);
  const [loading, setLoading] = useState(false);
  const [applying, setApplying] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [applyFields, setApplyFields] = useState(true);
  const [applyMedia, setApplyMedia] = useState(true);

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

  const handleApply = useCallback(
    async (item: MetadataSearchResult | undefined) => {
      if (!item || applying) return;
      if (!applyFields && !applyMedia) {
        pushToast('Select at least one option (Metadata fields or Artwork / Media)', 'warning');
        return;
      }
      setApplying(true);
      try {
        const updatedGame = await arcusApi.applyMetadataSearchResult(
          gameId,
          item,
          applyFields,
          applyMedia
        );
        await refreshLibrary();
        onApplied?.(updatedGame);
        pushToast(`Applied metadata from ${item.source.toUpperCase()} for "${item.title}"`, 'success');
        onClose();
      } catch (err) {
        pushToast(`Failed to apply metadata: ${errMessage(err)}`, 'error');
      } finally {
        setApplying(false);
      }
    },
    [applying, applyFields, applyMedia, gameId, onApplied, onClose, pushToast, refreshLibrary]
  );

  const selectedItem = selectedIdx !== null ? results[selectedIdx] : undefined;

  return (
    <div
      className="fixed inset-0 z-[60] flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm"
      onClick={onClose}
    >
      <div
        className="arcus-animate-in flex w-full max-w-3xl flex-col overflow-hidden rounded-2xl border border-white/12 bg-[#0E1015] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header */}
        <div className="flex items-center justify-between border-b border-white/8 bg-[#131722] px-5 py-3.5">
          <div className="flex items-center gap-2.5">
            <Search className="h-4 w-4 text-[#06C8C8]" />
            <h2 className="text-sm font-semibold text-slate-100">Search Metadata</h2>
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
          className="flex items-center gap-2 border-b border-white/8 bg-[#131722]/60 px-5 py-3"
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
            className="min-w-0 flex-1 rounded-lg border border-white/10 bg-[#161B26] px-3 py-1.5 text-xs text-slate-100 placeholder-slate-500 outline-none focus:border-[#06C8C8]"
            autoFocus
          />
          <select
            value={source}
            onChange={(e) => setSource(e.target.value as MetadataSourceId)}
            className="rounded-lg border border-white/10 bg-[#161B26] px-3 py-1.5 text-xs text-slate-100 outline-none focus:border-[#06C8C8]"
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
            className="inline-flex items-center gap-1.5 rounded-lg bg-[#06C8C8] px-3.5 py-1.5 text-xs font-semibold text-[#081214] transition-colors hover:bg-[#1ADADA] disabled:opacity-50"
          >
            {loading ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Search className="h-3.5 w-3.5" />}
            Search
          </button>
        </form>

        {/* Results */}
        <div className="max-h-[52vh] min-h-[220px] overflow-y-auto p-4">
          {loading ? (
            <div className="flex h-44 flex-col items-center justify-center gap-2 text-xs text-slate-400">
              <Loader2 className="h-6 w-6 animate-spin text-[#06C8C8]" />
              Searching {METADATA_SOURCE_OPTIONS.find((o) => o.id === source)?.label ?? source}...
            </div>
          ) : error ? (
            <div className="flex h-44 flex-col items-center justify-center gap-2 px-4 text-center">
              <p className="text-xs font-medium text-rose-400">Search failed</p>
              <p className="text-[11px] text-slate-400">{error}</p>
            </div>
          ) : results.length === 0 ? (
            <div className="flex h-44 flex-col items-center justify-center gap-1 text-xs text-slate-400">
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
                    onDoubleClick={() => void handleApply(item)}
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
                          loading="eager"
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
                        <span className="truncate text-sm font-semibold text-slate-100">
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
                        <div className="mt-2 flex flex-wrap gap-1.5">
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

        {/* Footer */}
        <div className="flex flex-wrap items-center justify-between gap-3 border-t border-white/8 bg-[#131722] px-5 py-3">
          <div className="flex items-center gap-4 text-xs text-slate-300">
            <label className="flex cursor-pointer items-center gap-2">
              <input
                type="checkbox"
                checked={applyFields}
                onChange={(e) => setApplyFields(e.target.checked)}
                className="accent-[#06C8C8]"
              />
              Metadata fields
            </label>
            <label className="flex cursor-pointer items-center gap-2">
              <input
                type="checkbox"
                checked={applyMedia}
                onChange={(e) => setApplyMedia(e.target.checked)}
                className="accent-[#06C8C8]"
              />
              Artwork / Media
            </label>
          </div>

          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={onClose}
              className="rounded-lg border border-white/10 bg-[#161B26] px-3.5 py-1.5 text-xs font-medium text-slate-300 transition-colors hover:bg-white/6 hover:text-slate-100"
            >
              Cancel
            </button>
            <button
              type="button"
              disabled={!selectedItem || applying || (!applyFields && !applyMedia)}
              onClick={() => void handleApply(selectedItem)}
              className="inline-flex items-center gap-1.5 rounded-lg bg-[#06C8C8] px-4 py-1.5 text-xs font-semibold text-[#081214] transition-colors hover:bg-[#1ADADA] disabled:opacity-50"
            >
              {applying && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
              Select
            </button>
          </div>
        </div>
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
      onClick={onClose}
    >
      <div
        className="arcus-animate-in flex w-full max-w-4xl flex-col overflow-hidden rounded-2xl border border-white/12 bg-[#0E1015] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header */}
        <div className="flex items-center justify-between border-b border-white/8 bg-[#131722] px-5 py-3.5">
          <div className="flex items-center gap-2.5">
            <ImageIcon className="h-4 w-4 text-[#06C8C8]" />
            <h2 className="text-sm font-semibold text-slate-100">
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
          className="flex items-center gap-2 border-b border-white/8 bg-[#131722]/60 px-5 py-3"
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
            className="min-w-0 flex-1 rounded-lg border border-white/10 bg-[#161B26] px-3 py-1.5 text-xs text-slate-100 placeholder-slate-500 outline-none focus:border-[#06C8C8]"
            autoFocus
          />
          <select
            value={source}
            onChange={(e) => setSource(e.target.value as MetadataSourceId)}
            className="rounded-lg border border-white/10 bg-[#161B26] px-3 py-1.5 text-xs text-slate-100 outline-none focus:border-[#06C8C8]"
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
            className="inline-flex items-center gap-1.5 rounded-lg bg-[#06C8C8] px-3.5 py-1.5 text-xs font-semibold text-[#081214] transition-colors hover:bg-[#1ADADA] disabled:opacity-50"
          >
            {loading ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Search className="h-3.5 w-3.5" />}
            Search
          </button>
        </form>

        {/* Results grid */}
        <div className="max-h-[60vh] min-h-[240px] overflow-y-auto p-4">
          {loading ? (
            <div className="flex h-48 flex-col items-center justify-center gap-2 text-xs text-slate-400">
              <Loader2 className="h-6 w-6 animate-spin text-[#06C8C8]" />
              Searching {METADATA_SOURCE_OPTIONS.find((o) => o.id === source)?.label ?? source}...
            </div>
          ) : error ? (
            <div className="flex h-48 flex-col items-center justify-center gap-2 px-4 text-center">
              <p className="text-xs font-medium text-rose-400">Artwork search failed</p>
              <p className="text-[11px] text-slate-400">{error}</p>
            </div>
          ) : candidates.length === 0 ? (
            <div className="flex h-48 flex-col items-center justify-center gap-1 text-xs text-slate-400">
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
        <div className="flex items-center justify-end border-t border-white/8 bg-[#131722] px-5 py-3">
          <button
            type="button"
            onClick={onClose}
            className="rounded-lg border border-white/10 bg-[#161B26] px-3.5 py-1.5 text-xs font-medium text-slate-300 transition-colors hover:bg-white/6 hover:text-slate-100"
          >
            Close
          </button>
        </div>
      </div>
    </div>
  );
}
