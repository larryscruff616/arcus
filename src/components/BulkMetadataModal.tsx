import { useCallback, useEffect, useMemo, useState } from 'react';
import { Loader2, Search, X } from 'lucide-react';
import type { BulkSelectedMetadataField, MetadataSourceId } from '../types/arcus';
import { useArcusCore, useArcusSync } from '../store/ArcusStore';

type BulkSourceOption = {
  id: 'default' | MetadataSourceId;
  label: string;
};

const BULK_SOURCE_OPTIONS: BulkSourceOption[] = [
  { id: 'igdb', label: 'IGDB' },
  { id: 'gog', label: 'GOG' },
  { id: 'steam', label: 'Steam' },
  { id: 'launchbox', label: 'LaunchBox' },
  { id: 'steamgriddb', label: 'SteamGridDB — Artwork Only' },
  { id: 'default', label: 'Store / Platform Default' },
];

type FieldDef = {
  key: BulkSelectedMetadataField;
  label: string;
  isArtwork: boolean;
};

const DATA_FIELDS: FieldDef[] = [
  { key: 'release_date', label: 'Release Date', isArtwork: false },
  { key: 'developer', label: 'Developer', isArtwork: false },
  { key: 'publisher', label: 'Publisher', isArtwork: false },
  { key: 'franchise', label: 'Franchise', isArtwork: false },
  { key: 'controller_support', label: 'Controller Support', isArtwork: false },
  { key: 'description', label: 'Synopsis', isArtwork: false },
];

const ARTWORK_FIELDS: FieldDef[] = [
  { key: 'poster', label: 'Cover Art', isArtwork: true },
  { key: 'hero', label: 'Background Image', isArtwork: true },
  { key: 'logo', label: 'Clear Logo', isArtwork: true },
];

const ALL_FIELDS: FieldDef[] = [...DATA_FIELDS, ...ARTWORK_FIELDS];

export function BulkMetadataModal({
  gameIds,
  fromSeries = false,
  onClose,
}: {
  gameIds: string[];
  fromSeries?: boolean;
  onClose: () => void;
}) {
  const { bulkUpdateSelectedMetadata } = useArcusCore();
  const { syncStatus, cancelSync } = useArcusSync();
  const hasSeriesSelected = Boolean(fromSeries);

  const [source, setSource] = useState<'default' | MetadataSourceId>('igdb');
  const [selectedFields, setSelectedFields] = useState<BulkSelectedMetadataField[]>([]);
  const [overwriteExisting, setOverwriteExisting] = useState(true);
  const [submitting, setSubmitting] = useState(false);
  const [awaitingStart, setAwaitingStart] = useState(false);

  const bulkStatus = syncStatus.stores['bulk_selected'];
  const running = Boolean(submitting || bulkStatus?.is_running);
  const anotherJobRunning = syncStatus.is_syncing && !bulkStatus?.is_running;
  const isArtworkOnlySource = source === 'steamgriddb';

  useEffect(() => {
    if (bulkStatus?.is_running) {
      setAwaitingStart(false);
    }
  }, [bulkStatus?.is_running]);

  const progressCurrent = awaitingStart ? 0 : (bulkStatus?.progress_current ?? 0);
  const progressTotal = awaitingStart ? gameIds.length : (bulkStatus?.progress_total ?? gameIds.length);
  const progressMessage = awaitingStart
    ? 'Updating metadata...'
    : (bulkStatus?.detail_message || 'Updating metadata...');
  const progressPercent =
    progressTotal > 0 ? Math.min(100, Math.round((progressCurrent / progressTotal) * 100)) : 0;

  const selectableFields = useMemo(
    () => (isArtworkOnlySource ? ARTWORK_FIELDS : ALL_FIELDS),
    [isArtworkOnlySource]
  );

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        if (!running) {
          onClose();
        }
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [onClose, running]);

  const handleSourceChange = (next: 'default' | MetadataSourceId) => {
    setSource(next);
    if (next === 'steamgriddb') {
      const artworkKeys = new Set<BulkSelectedMetadataField>(ARTWORK_FIELDS.map((f) => f.key));
      setSelectedFields((prev) => prev.filter((k) => artworkKeys.has(k)));
    }
  };

  const toggleField = (key: BulkSelectedMetadataField) => {
    setSelectedFields((prev) =>
      prev.includes(key) ? prev.filter((k) => k !== key) : [...prev, key]
    );
  };

  const handleSelectAll = () => {
    setSelectedFields(selectableFields.map((f) => f.key));
  };

  const handleSelectNone = () => {
    setSelectedFields([]);
  };

  const handleSubmit = useCallback(async () => {
    if (running || anotherJobRunning || selectedFields.length === 0) return;
    setSubmitting(true);
    setAwaitingStart(true);
    try {
      const res = await bulkUpdateSelectedMetadata({
        game_ids: gameIds,
        source,
        fields: selectedFields,
        overwrite_existing: overwriteExisting,
      }).catch(() => null);
      if (res && res.phase === 'complete') {
        onClose();
      }
    } finally {
      setAwaitingStart(false);
      setSubmitting(false);
    }
  }, [
    anotherJobRunning,
    bulkUpdateSelectedMetadata,
    gameIds,
    onClose,
    overwriteExisting,
    running,
    selectedFields,
    source,
  ]);

  return (
    <div
      className="fixed inset-0 z-[60] flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm"
      onContextMenu={(e) => e.preventDefault()}
      onWheel={(e) => e.stopPropagation()}
    >
      <div
        className="arcus-animate-in flex w-[min(540px,92vw)] flex-col overflow-hidden rounded-none border border-white/12 bg-[#161B26] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header */}
        <div className="flex shrink-0 items-center justify-between border-b border-white/8 bg-[#131722] px-4 py-2.5">
          <div className="flex items-center gap-2">
            <Search className="h-3.5 w-3.5 text-[#06C8C8]" />
            <h2 className="text-[13px] font-semibold text-slate-100">
              Search Metadata ({gameIds.length} {gameIds.length === 1 ? 'Game' : 'Games'})
            </h2>
          </div>
          <button
            type="button"
            disabled={running}
            onClick={onClose}
            className="rounded-none p-1 text-slate-400 transition-colors hover:bg-white/6 hover:text-slate-100 disabled:opacity-40"
            aria-label="Close"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* Body */}
        <div className="space-y-4 p-4">
          {hasSeriesSelected && (
            <p className="rounded-none border border-white/8 bg-[#0E1015]/60 px-3 py-2 text-[11px] leading-relaxed text-slate-400">
              {`Collections themselves are not updated — metadata will be fetched for the ${gameIds.length} ${gameIds.length === 1 ? 'game' : 'games'} inside.`}
            </p>
          )}

          {/* Metadata Source */}
          <div className="space-y-1.5">
            <label
              htmlFor="bulk-metadata-source"
              className="block text-[11px] font-medium text-slate-300"
            >
              Metadata Source
            </label>
            <select
              id="bulk-metadata-source"
              value={source}
              disabled={running}
              onChange={(e) => handleSourceChange(e.target.value as 'default' | MetadataSourceId)}
              className="w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8] disabled:opacity-50"
            >
              {BULK_SOURCE_OPTIONS.map((opt) => (
                <option key={opt.id} value={opt.id} className="bg-[#161B26]">
                  {opt.label}
                </option>
              ))}
            </select>
          </div>

          {/* Fields to Search & Update */}
          <div className="space-y-2">
            <div className="flex items-center justify-between gap-2">
              <span className="text-[11px] font-medium text-slate-300">
                Fields to Search &amp; Update
              </span>
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  disabled={running}
                  onClick={handleSelectAll}
                  className="rounded-none border border-white/12 bg-[#0E1015] px-2 py-0.5 text-[11px] font-medium text-slate-300 transition-colors hover:border-[#06C8C8]/40 hover:text-white disabled:opacity-40"
                >
                  Select All
                </button>
                <button
                  type="button"
                  disabled={running}
                  onClick={handleSelectNone}
                  className="rounded-none border border-white/12 bg-[#0E1015] px-2 py-0.5 text-[11px] font-medium text-slate-300 transition-colors hover:border-white/25 hover:text-white disabled:opacity-40"
                >
                  Select None
                </button>
              </div>
            </div>

            {isArtworkOnlySource && (
              <p className="text-[11px] text-amber-300/90">
                SteamGridDB only provides artwork fields; text fields are disabled.
              </p>
            )}

            <div className="grid grid-cols-2 gap-x-4 gap-y-2 rounded-none border border-white/8 bg-[#0E1015]/60 p-3">
              <div className="space-y-1.5">
                <div className="text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                  Data
                </div>
                {DATA_FIELDS.map((field) => {
                  const disabled = running || isArtworkOnlySource;
                  const checked = selectedFields.includes(field.key);
                  return (
                    <label
                      key={field.key}
                      className={`flex items-center gap-2 text-[12px] ${
                        disabled ? 'cursor-not-allowed text-slate-600' : 'cursor-pointer text-slate-200'
                      }`}
                    >
                      <input
                        type="checkbox"
                        checked={checked}
                        disabled={disabled}
                        onChange={() => toggleField(field.key)}
                        className="h-3.5 w-3.5 rounded-none border-white/20 bg-[#161B26] text-[#06C8C8] accent-[#06C8C8] disabled:opacity-40"
                      />
                      <span>{field.label}</span>
                    </label>
                  );
                })}
              </div>

              <div className="space-y-1.5">
                <div className="text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                  Artwork
                </div>
                {ARTWORK_FIELDS.map((field) => {
                  const disabled = running;
                  const checked = selectedFields.includes(field.key);
                  return (
                    <label
                      key={field.key}
                      className={`flex items-center gap-2 text-[12px] ${
                        disabled ? 'cursor-not-allowed text-slate-600' : 'cursor-pointer text-slate-200'
                      }`}
                    >
                      <input
                        type="checkbox"
                        checked={checked}
                        disabled={disabled}
                        onChange={() => toggleField(field.key)}
                        className="h-3.5 w-3.5 rounded-none border-white/20 bg-[#161B26] text-[#06C8C8] accent-[#06C8C8] disabled:opacity-40"
                      />
                      <span>{field.label}</span>
                    </label>
                  );
                })}
              </div>
            </div>

            <p className="text-[11px] text-slate-400">
              Select one or more fields to fetch for {gameIds.length}{' '}
              {gameIds.length === 1 ? 'game' : 'games'}.
            </p>
          </div>

          {/* Overwrite toggle */}
          <div className="space-y-1 rounded-none border border-white/8 bg-[#0E1015]/40 px-3 py-2">
            <label
              className={`flex items-center gap-2 text-[12px] ${
                running ? 'cursor-not-allowed text-slate-500' : 'cursor-pointer text-slate-200'
              }`}
            >
              <input
                type="checkbox"
                checked={overwriteExisting}
                disabled={running}
                onChange={(e) => setOverwriteExisting(e.target.checked)}
                className="h-3.5 w-3.5 rounded-none border-white/20 bg-[#161B26] text-[#06C8C8] accent-[#06C8C8] disabled:opacity-40"
              />
              <span className="font-medium">Overwrite existing values</span>
            </label>
            <p className="pl-5 text-[11px] text-slate-400">
              When unchecked, only empty fields are filled (locked franchises are always protected).
            </p>
          </div>

          {/* Progress */}
          {anotherJobRunning && !running && (
            <div className="rounded-none border border-amber-500/35 bg-amber-500/10 px-3 py-2 text-[11px] text-amber-300">
              Another sync or metadata job is currently running. Wait for it to finish before
              starting a new search.
            </div>
          )}
          {running && (
            <div className="space-y-1.5 rounded-none border border-[#06C8C8]/25 bg-[#06C8C8]/8 p-3">
              <div className="flex items-center justify-between gap-2 text-[11px]">
                <span className="flex min-w-0 items-center gap-1.5 truncate font-medium text-[#2DD4BF]">
                  <Loader2 className="h-3 w-3 shrink-0 animate-spin" />
                  <span className="truncate">
                    {progressMessage}
                  </span>
                </span>
                <span className="shrink-0 font-mono text-slate-300">
                  {progressCurrent}/{progressTotal}
                </span>
              </div>
              <div className="h-1.5 w-full overflow-hidden rounded-none bg-[#0E1015]">
                <div
                  className="h-full rounded-none bg-[#06C8C8] transition-all duration-200"
                  style={{ width: `${progressPercent}%` }}
                />
              </div>
            </div>
          )}
        </div>

        {/* Footer */}
        <div className="flex shrink-0 items-center justify-end gap-2 border-t border-white/8 bg-[#131722] px-4 py-2.5">
          {running ? (
            <button
              type="button"
              onClick={() => void cancelSync()}
              className="rounded-none border border-rose-500/35 bg-rose-500/12 px-2.5 py-1 text-[12px] font-medium text-rose-300 transition-colors hover:bg-rose-500/20"
            >
              Cancel
            </button>
          ) : (
            <button
              type="button"
              onClick={onClose}
              className="rounded-none border border-white/10 bg-[#161B26] px-2.5 py-1 text-[12px] font-medium text-slate-300 transition-colors hover:bg-white/6 hover:text-slate-100"
            >
              Cancel
            </button>
          )}
          <button
            type="button"
            disabled={selectedFields.length === 0 || running || anotherJobRunning}
            onClick={() => void handleSubmit()}
            className="inline-flex items-center gap-1.5 rounded-none bg-[#06C8C8] px-2.5 py-1 text-[12px] font-semibold text-[#081214] transition-colors hover:bg-[#1ADADA] disabled:cursor-not-allowed disabled:opacity-50"
          >
            {running && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
            Start Search
          </button>
        </div>
      </div>
    </div>
  );
}
