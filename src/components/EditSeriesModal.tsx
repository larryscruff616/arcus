import { type ReactNode, useEffect, useRef, useState } from 'react';
import {
  Grid2x2,
  Link2,
  Link2Off,
  Plus,
  Search,
  Trash2,
  Upload,
} from 'lucide-react';
import { useArcus, useCollectionDropHover } from '../store/ArcusStore';
import { arcusApi } from '../lib/api';
import { toAssetUrl } from '../lib/artwork';
import { toSmartTitleCase } from '../lib/format';
import type { SeriesSortMode } from '../types/arcus';
import { MediaSearchModal } from './MetadataSearchModal';
import { ModalShell } from './ui/ModalShell';
import { InlineConfirmActions } from './ui/SettingsPrimitives';

type SeriesArtworkKind = 'poster' | 'hero' | 'logo';

const ARTWORK_LABELS: Record<SeriesArtworkKind, string> = {
  poster: 'cover',
  hero: 'hero backdrop',
  logo: 'clear logo',
};

const INPUT_CLASS =
  'w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1.5 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/70';
const ACTION_BTN_CLASS =
  'flex items-center gap-1 rounded-none border border-white/10 bg-[#161B26] px-2 py-1 text-[11px] text-slate-300 hover:border-white/25 disabled:opacity-50';
const PRIMARY_ACTION_CLASS =
  'flex items-center gap-1 rounded-none border border-[#06C8C8]/45 bg-[#06C8C8]/12 px-2 py-1 text-[11px] font-medium text-[#2DD4BF] transition-colors hover:bg-[#06C8C8]/20 disabled:opacity-50';

function ArtworkActionButtons({
  kind,
  hasValue,
  busy,
  onSearch,
  onUrl,
  onUpload,
  onRemove,
  extra,
}: {
  kind: SeriesArtworkKind;
  hasValue: boolean;
  busy: boolean;
  onSearch: (k: SeriesArtworkKind) => void;
  onUrl: (k: SeriesArtworkKind) => void;
  onUpload: (k: SeriesArtworkKind) => void;
  onRemove: (k: SeriesArtworkKind) => void;
  extra?: ReactNode;
}) {
  return (
    <div className="flex flex-wrap gap-1.5">
      <button type="button" disabled={busy} onClick={() => onSearch(kind)} className={PRIMARY_ACTION_CLASS}>
        <Search className="h-3 w-3" />
        Search Artwork
      </button>
      {extra}
      <button type="button" disabled={busy} onClick={() => onUrl(kind)} className={ACTION_BTN_CLASS}>
        <Link2 className="h-3 w-3" />
        URL
      </button>
      <button type="button" disabled={busy} onClick={() => onUpload(kind)} className={ACTION_BTN_CLASS}>
        <Upload className="h-3 w-3" />
        Upload
      </button>
      {hasValue && (
        <button
          type="button"
          disabled={busy}
          onClick={() => onRemove(kind)}
          className="rounded-none border border-white/10 bg-[#161B26] px-2 py-1 text-[11px] text-slate-400 hover:border-rose-500/40 hover:text-rose-300 disabled:opacity-50"
        >
          Remove
        </button>
      )}
    </div>
  );
}

/**
 * Editor modal for Collections and Sub-Collections.
 * Supports Cover (poster), Hero Backdrop, and Clear Logo artwork via
 * SteamGridDB search, local file upload, image URL, 2x2 collage, and cover drag-and-drop.
 */
export function EditSeriesModal({
  seriesId,
  onClose,
}: {
  seriesId: string;
  onClose: () => void;
}) {
  const { series, updateSeries, deleteSeries, unmergeSubSeries, pushToast } = useArcus();
  const { hoveredCollectionDropId } = useCollectionDropHover();
  const target = series.find((s) => s.id === seriesId);

  const [name, setName] = useState(target?.name ?? '');
  const [overview, setOverview] = useState(target?.overview ?? '');
  const [sortMode, setSortMode] = useState<SeriesSortMode>(target?.sort_mode ?? 'release_date');
  const [artwork, setArtwork] = useState<Record<SeriesArtworkKind, string | null>>({
    poster: target?.poster_path ?? null,
    hero: target?.hero_path ?? null,
    logo: target?.logo_path ?? null,
  });
  const [failed, setFailed] = useState<Partial<Record<SeriesArtworkKind, boolean>>>({});
  const [urlInput, setUrlInput] = useState('');
  const [urlTarget, setUrlTarget] = useState<SeriesArtworkKind | null>(null);
  const [mediaSearchKind, setMediaSearchKind] = useState<SeriesArtworkKind | null>(null);
  const [busy, setBusy] = useState(false);

  const saveRef = useRef<() => void>(() => {});
  const busyRef = useRef(busy);
  busyRef.current = busy;
  const prevTargetPosterRef = useRef<string | null | undefined>(target?.poster_path);

  const setArtworkPath = (kind: SeriesArtworkKind, path: string | null) => {
    setArtwork((prev) => ({ ...prev, [kind]: path }));
    setFailed((prev) => ({ ...prev, [kind]: false }));
  };

  useEffect(() => {
    if (!target) onClose();
  }, [target, onClose]);

  useEffect(() => {
    const onSeriesDrop = (e: Event) => {
      const detail = (e as CustomEvent<{ seriesId?: string; paths?: string[] }>).detail;
      if (!detail || detail.seriesId !== seriesId || busyRef.current) return;
      const firstPath = detail.paths?.[0];
      if (!firstPath) return;
      setBusy(true);
      void arcusApi
        .importArtworkLocal(seriesId, 'poster', firstPath)
        .then((paths) => {
          setArtworkPath('poster', paths.full_path);
          pushToast('Imported cover — save changes to apply', 'info');
        })
        .catch((err) => pushToast(`Artwork import failed: ${String(err)}`, 'error'))
        .finally(() => setBusy(false));
    };
    window.addEventListener('arcus-edit-series-drop', onSeriesDrop);
    return () => window.removeEventListener('arcus-edit-series-drop', onSeriesDrop);
  }, [seriesId, pushToast]);

  useEffect(() => {
    const nextExternal = target?.poster_path ?? null;
    if (nextExternal !== prevTargetPosterRef.current) {
      prevTargetPosterRef.current = nextExternal;
      if (nextExternal && nextExternal !== artwork.poster) {
        setArtworkPath('poster', nextExternal);
      }
    }
  }, [target?.poster_path, artwork.poster]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (
        e.key !== 'Enter' ||
        e.defaultPrevented ||
        e.shiftKey ||
        mediaSearchKind !== null ||
        busy ||
        urlTarget ||
        !name.trim()
      ) {
        return;
      }
      const tag = document.activeElement?.tagName;
      if (tag === 'TEXTAREA' || tag === 'BUTTON' || tag === 'SELECT') return;
      e.preventDefault();
      saveRef.current();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [busy, mediaSearchKind, name, urlTarget]);

  if (!target) return null;

  const isSubCollection = Boolean(target.parent_series_id);
  const isDropHovered = hoveredCollectionDropId === target.id;
  const coverUrl = artwork.poster ? toAssetUrl(artwork.poster) : undefined;
  const heroUrl = artwork.hero ? toAssetUrl(artwork.hero) : undefined;
  const logoUrl = artwork.logo ? toAssetUrl(artwork.logo) : undefined;

  const handleLocalFile = async (kind: SeriesArtworkKind) => {
    try {
      const label = ARTWORK_LABELS[kind];
      const file = await arcusApi.pickFile(`Select collection ${label} image`, ['png', 'jpg', 'jpeg', 'webp']);
      if (!file) return;
      setBusy(true);
      const paths = await arcusApi.importArtworkLocal(target.id, kind, file);
      setArtworkPath(kind, paths.full_path);
      pushToast(`Imported ${label} — save changes to apply`, 'info');
    } catch (err) {
      pushToast(`Artwork import failed: ${String(err)}`, 'error');
    } finally {
      setBusy(false);
    }
  };

  const handleApplyUrl = async () => {
    if (!urlTarget || !urlInput.trim()) return;
    setBusy(true);
    try {
      const label = ARTWORK_LABELS[urlTarget];
      const paths = await arcusApi.importArtworkUrl(target.id, urlTarget, urlInput.trim());
      setArtworkPath(urlTarget, paths.full_path);
      pushToast(`Imported ${label} — save changes to apply`, 'info');
      setUrlTarget(null);
      setUrlInput('');
    } catch (err) {
      pushToast(`URL import failed: ${String(err)}`, 'error');
    } finally {
      setBusy(false);
    }
  };

  const handleCollage = async () => {
    setBusy(true);
    try {
      const collagePath = await arcusApi.generateSeriesCollage(target.id, true);
      setArtworkPath('poster', collagePath || null);
      pushToast('2×2 collage generated — save changes to apply', 'info');
    } catch (err) {
      pushToast(`Collage generation failed: ${String(err)}`, 'error');
    } finally {
      setBusy(false);
    }
  };

  const handleSave = async () => {
    if (busy) return;
    const formattedName = toSmartTitleCase(name) || target.name;
    setBusy(true);
    try {
      await updateSeries({
        ...target,
        name: formattedName,
        sort_title: formattedName,
        overview: overview.trim() || null,
        display_mode: 'sections',
        sort_mode: sortMode,
        poster_path: artwork.poster,
        hero_path: artwork.hero,
        logo_path: artwork.logo,
        is_manual_override: true,
      });
      onClose();
    } finally {
      setBusy(false);
    }
  };
  saveRef.current = () => void handleSave();

  const openUrlFor = (kind: SeriesArtworkKind) => {
    setUrlTarget(kind);
    setUrlInput('');
  };

  const secondarySlots: {
    kind: 'hero' | 'logo';
    title: string;
    defaultLabel: string;
    emptyText: string;
    url?: string;
    imgClass: string;
    boxClass: string;
  }[] = [
    {
      kind: 'hero',
      title: 'Hero Backdrop',
      defaultLabel: 'Auto Fallback (First Game)',
      emptyText: 'Auto',
      url: heroUrl,
      imgClass: 'h-full w-full object-cover',
      boxClass: 'h-12 w-24 shrink-0 overflow-hidden rounded-none border border-white/12 bg-[#161B26]',
    },
    {
      kind: 'logo',
      title: 'Clear Logo',
      defaultLabel: 'Title Text (Default)',
      emptyText: 'None',
      url: logoUrl,
      imgClass: 'max-h-full max-w-full object-contain',
      boxClass: 'flex h-12 w-24 shrink-0 items-center justify-center overflow-hidden rounded-none border border-white/12 bg-[#161B26] p-1',
    },
  ];

  return (
    <>
      <ModalShell
        onClose={onClose}
        onEscape={urlTarget ? () => setUrlTarget(null) : undefined}
        canClose={!busy}
        title={`Edit ${isSubCollection ? 'Sub-Collection' : 'Collection'}: ${target.name}`}
        maxWidthClass="max-w-3xl"
        maxHeightClass="max-h-[92vh]"
        overlayClassName="bg-black/75"
        headerClassName="border-white/[0.08] bg-[#131722]"
        bodyClassName="space-y-4 overflow-y-auto p-4"
        footerClassName="justify-between border-white/[0.08] bg-[#131722]"
        footer={
          <>
            <div className="flex items-center gap-2">
              {isSubCollection && (
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => {
                    void unmergeSubSeries(target.id);
                    onClose();
                  }}
                  className="flex items-center gap-1.5 rounded-none border border-amber-400/35 bg-amber-500/10 px-2.5 py-1.5 text-[12px] font-medium text-amber-300 hover:bg-amber-500/20 disabled:opacity-50"
                >
                  <Link2Off className="h-3.5 w-3.5" />
                  Unmerge to Top-Level
                </button>
              )}
              <InlineConfirmActions
                label="Delete"
                confirmLabel="Confirm Delete"
                cancelLabel="Keep"
                icon={<Trash2 className="h-3.5 w-3.5" />}
                disabled={busy}
                onConfirm={() => {
                  void deleteSeries(target.id);
                  onClose();
                }}
                buttonClassName="py-1.5 border-rose-500/30 bg-rose-500/10 text-rose-300 hover:bg-rose-500/20"
                confirmClassName="py-1.5 border-rose-500/50 bg-rose-600/25 text-rose-200 hover:bg-rose-600/35"
              />
            </div>

            <div className="flex gap-2">
              <button
                type="button"
                disabled={busy}
                onClick={onClose}
                className="rounded-none border border-white/10 bg-[#1A202E] px-3 py-1.5 text-[12px] font-medium text-slate-200 hover:bg-[#232B3D] disabled:opacity-50"
              >
                Cancel
              </button>
              <button
                type="button"
                disabled={busy}
                onClick={() => void handleSave()}
                className="rounded-none bg-[#06C8C8] px-3.5 py-1.5 text-[12px] font-semibold text-[#081214] transition-colors hover:bg-[#1ADADA] disabled:opacity-50"
              >
                Save Changes
              </button>
            </div>
          </>
        }
      >
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <label className="block">
            <span className="mb-1 block text-[11px] font-medium text-slate-400">Name</span>
            <input
              value={name}
              onChange={(e) => setName(e.target.value)}
              onBlur={() => setName((prev) => toSmartTitleCase(prev))}
              className={INPUT_CLASS}
            />
          </label>
          <label className="block">
            <span className="mb-1 block text-[11px] font-medium text-slate-400">Default Sort Mode</span>
            <select
              value={sortMode}
              onChange={(e) => setSortMode(e.target.value as SeriesSortMode)}
              className={INPUT_CLASS}
            >
              <option value="release_date">Release Date</option>
              <option value="chronological">Numbered / Chronological</option>
              <option value="custom">Custom (Drag &amp; Drop)</option>
            </select>
          </label>
        </div>

        <label className="block">
          <span className="mb-1 block text-[11px] font-medium text-slate-400">Overview</span>
          <textarea
            rows={2}
            value={overview}
            onChange={(e) => setOverview(e.target.value)}
            className={`${INPUT_CLASS} resize-none text-slate-200`}
          />
        </label>

        <div className="space-y-3 rounded-none border border-white/[0.08] bg-[#0E1015]/70 p-3.5">
          <div className="flex items-center justify-between">
            <span className="text-[11px] font-medium text-slate-300">Collection Artwork</span>
            <span className="text-[10px] text-slate-500">
              Tip: Drop an image file directly onto the Cover preview
            </span>
          </div>

          <div className="grid grid-cols-1 gap-4 md:grid-cols-[120px_minmax(0,1fr)]">
            <div>
              <span className="mb-1.5 block text-[11px] text-slate-400">Cover</span>
              <div
                data-collection-drop-id={target.id}
                className="relative aspect-[264/374] w-[120px] overflow-hidden rounded-none border border-white/15 bg-[#161B26]"
              >
                {coverUrl && !failed.poster ? (
                  <img
                    src={coverUrl}
                    alt={target.name}
                    onError={() => setFailed((prev) => ({ ...prev, poster: true }))}
                    className="h-full w-full object-cover"
                  />
                ) : (
                  <div className="flex h-full w-full items-center justify-center p-2 text-center text-[10px] font-medium text-slate-500">
                    2×2 Collage (Default)
                  </div>
                )}
                {isDropHovered && (
                  <div className="pointer-events-none absolute inset-0 flex items-center justify-center rounded-none border-2 border-white bg-white/28 backdrop-blur-[1px]">
                    <Plus className="h-7 w-7 stroke-[2.75] text-white drop-shadow" />
                  </div>
                )}
              </div>
            </div>

            <div className="min-w-0 space-y-3.5">
              <div>
                <p className="mb-1.5 text-[11px] text-slate-300">
                  Cover:{' '}
                  <span className="text-slate-400">
                    {artwork.poster ? 'Custom Image' : '2×2 Collage (Default)'}
                  </span>
                </p>
                <ArtworkActionButtons
                  kind="poster"
                  hasValue={Boolean(artwork.poster)}
                  busy={busy}
                  onSearch={setMediaSearchKind}
                  onUrl={openUrlFor}
                  onUpload={(k) => void handleLocalFile(k)}
                  onRemove={(k) => setArtworkPath(k, null)}
                  extra={
                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => void handleCollage()}
                      className={ACTION_BTN_CLASS}
                    >
                      <Grid2x2 className="h-3 w-3" />
                      2×2 Collage
                    </button>
                  }
                />
              </div>

              {secondarySlots.map((slot) => (
                <div key={slot.kind} className="border-t border-white/[0.06] pt-3">
                  <p className="mb-1.5 text-[11px] text-slate-300">
                    {slot.title}:{' '}
                    <span className="text-slate-400">
                      {artwork[slot.kind] ? 'Custom Image' : slot.defaultLabel}
                    </span>
                  </p>
                  <div className="flex flex-wrap items-center gap-3">
                    <div className={slot.boxClass}>
                      {slot.url && !failed[slot.kind] ? (
                        <img
                          src={slot.url}
                          alt=""
                          onError={() => setFailed((prev) => ({ ...prev, [slot.kind]: true }))}
                          className={slot.imgClass}
                        />
                      ) : (
                        <div className="flex h-full w-full items-center justify-center text-[10px] text-slate-500">
                          {slot.emptyText}
                        </div>
                      )}
                    </div>
                    <ArtworkActionButtons
                      kind={slot.kind}
                      hasValue={Boolean(artwork[slot.kind])}
                      busy={busy}
                      onSearch={setMediaSearchKind}
                      onUrl={openUrlFor}
                      onUpload={(k) => void handleLocalFile(k)}
                      onRemove={(k) => setArtworkPath(k, null)}
                    />
                  </div>
                </div>
              ))}
            </div>
          </div>

          {urlTarget && (
            <div className="flex gap-2 border-t border-white/[0.06] pt-3">
              <input
                value={urlInput}
                onChange={(e) => setUrlInput(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter' && !e.shiftKey) {
                    e.preventDefault();
                    e.stopPropagation();
                    if (!busy && urlInput.trim()) void handleApplyUrl();
                  }
                }}
                placeholder={`Paste ${ARTWORK_LABELS[urlTarget]} image URL...`}
                className="flex-1 rounded-none border border-white/10 bg-[#161B26] px-2.5 py-1.5 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]"
              />
              <button
                type="button"
                disabled={busy}
                onClick={() => setUrlTarget(null)}
                className="rounded-none border border-white/10 bg-[#1A202E] px-2.5 py-1 text-[12px] text-slate-300 hover:bg-[#232B3D]"
              >
                Cancel
              </button>
              <button
                type="button"
                disabled={busy || !urlInput.trim()}
                onClick={() => void handleApplyUrl()}
                className="rounded-none bg-[#06C8C8] px-3 py-1 text-[12px] font-semibold text-[#081214] disabled:opacity-50"
              >
                Apply
              </button>
            </div>
          )}
        </div>
      </ModalShell>

      {mediaSearchKind && (
        <MediaSearchModal
          gameId={target.id}
          gameTitle={name.trim() || target.name}
          steamAppId={null}
          kind={mediaSearchKind}
          entityKind="series"
          initialSource="steamgriddb"
          onSelected={(paths) => setArtworkPath(mediaSearchKind, paths.full_path)}
          onClose={() => setMediaSearchKind(null)}
        />
      )}
    </>
  );
}

export function SimpleNameModal({
  title,
  placeholder,
  confirmLabel,
  onConfirm,
  onClose,
}: {
  title: string;
  placeholder: string;
  confirmLabel: string;
  onConfirm: (value: string) => void;
  onClose: () => void;
}) {
  const [value, setValue] = useState('');

  const submit = () => {
    const trimmed = value.trim();
    if (!trimmed) return;
    onConfirm(trimmed);
    onClose();
  };

  return (
    <ModalShell
      onClose={onClose}
      title={title}
      maxWidthClass="max-w-sm"
      overlayClassName="bg-black/75"
      headerClassName="border-b-0 px-4 pt-4 pb-0"
      bodyClassName="px-4 py-3"
      footerClassName="border-t-0 bg-transparent px-4 pt-0 pb-4"
      footer={
        <>
          <button
            type="button"
            onClick={onClose}
            className="rounded-none border border-white/10 bg-[#1A202E] px-3 py-1.5 text-[12px] text-slate-200 hover:bg-[#232B3D]"
          >
            Cancel
          </button>
          <button
            type="button"
            disabled={!value.trim()}
            onClick={submit}
            className="rounded-none bg-[#06C8C8] px-3 py-1.5 text-[12px] font-semibold text-[#081214] hover:bg-[#1ADADA] disabled:cursor-not-allowed disabled:opacity-50"
          >
            {confirmLabel}
          </button>
        </>
      }
    >
      <input
        autoFocus
        value={value}
        onChange={(e) => setValue(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === 'Enter' && !e.shiftKey && value.trim()) {
            e.preventDefault();
            submit();
          }
        }}
        placeholder={placeholder}
        className="w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1.5 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]"
      />
    </ModalShell>
  );
}
