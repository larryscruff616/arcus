import { useEffect, useRef, useState } from 'react';
import {
  Grid2x2,
  Link2,
  Link2Off,
  Plus,
  Search,
  Trash2,
  Upload,
  X,
} from 'lucide-react';
import { useArcus, useCollectionDropHover } from '../store/ArcusStore';
import { arcusApi } from '../lib/api';
import { toAssetUrl } from '../lib/artwork';
import { toSmartTitleCase } from '../lib/format';
import type { SeriesSortMode } from '../types/arcus';
import { MediaSearchModal } from './MetadataSearchModal';

type SeriesArtworkKind = 'poster' | 'hero' | 'logo';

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
  const {
    series,
    updateSeries,
    deleteSeries,
    unmergeSubSeries,
    pushToast,
  } = useArcus();
  const { hoveredCollectionDropId } = useCollectionDropHover();
  const target = series.find((s) => s.id === seriesId);

  const [name, setName] = useState(target?.name ?? '');
  const [overview, setOverview] = useState(target?.overview ?? '');
  const [sortMode, setSortMode] = useState<SeriesSortMode>(target?.sort_mode ?? 'release_date');
  const [posterPath, setPosterPath] = useState<string | null>(target?.poster_path ?? null);
  const [heroPath, setHeroPath] = useState<string | null>(target?.hero_path ?? null);
  const [logoPath, setLogoPath] = useState<string | null>(target?.logo_path ?? null);
  const [coverFailed, setCoverFailed] = useState(false);
  const [heroFailed, setHeroFailed] = useState(false);
  const [logoFailed, setLogoFailed] = useState(false);
  const [urlInput, setUrlInput] = useState('');
  const [urlTarget, setUrlTarget] = useState<SeriesArtworkKind | null>(null);
  const [mediaSearchKind, setMediaSearchKind] = useState<SeriesArtworkKind | null>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [busy, setBusy] = useState(false);

  const saveRef = useRef<() => void>(() => {});
  const busyRef = useRef(busy);
  busyRef.current = busy;
  const prevTargetPosterRef = useRef<string | null | undefined>(target?.poster_path);

  // Close modal if target series disappears due to a concurrent delete or reload
  useEffect(() => {
    if (!target) {
      onClose();
    }
  }, [target, onClose]);

  // Apply dropped image file path to collection cover via App.tsx custom event
  useEffect(() => {
    const onSeriesDrop = (e: Event) => {
      const detail = (e as CustomEvent<{ seriesId?: string; paths?: string[] }>).detail;
      if (!detail || detail.seriesId !== seriesId) return;
      if (busyRef.current) return;
      const firstPath = detail.paths?.[0];
      if (!firstPath) return;
      setBusy(true);
      void arcusApi
        .importArtworkLocal(seriesId, 'poster', firstPath)
        .then((paths) => {
          setPosterPath(paths.full_path);
          pushToast('Imported cover — save changes to apply', 'info');
        })
        .catch((err) => {
          pushToast(`Artwork import failed: ${String(err)}`, 'error');
        })
        .finally(() => {
          setBusy(false);
        });
    };
    window.addEventListener('arcus-edit-series-drop', onSeriesDrop);
    return () => window.removeEventListener('arcus-edit-series-drop', onSeriesDrop);
  }, [seriesId, pushToast]);

  // Keep local artwork previews synced if an external drag-and-drop updates target.poster_path
  useEffect(() => {
    const nextExternal = target?.poster_path ?? null;
    if (nextExternal !== prevTargetPosterRef.current) {
      prevTargetPosterRef.current = nextExternal;
      if (nextExternal && nextExternal !== posterPath) {
        setPosterPath(nextExternal);
      }
    }
  }, [target?.poster_path, posterPath]);

  useEffect(() => {
    setCoverFailed(false);
  }, [posterPath]);

  useEffect(() => {
    setHeroFailed(false);
  }, [heroPath]);

  useEffect(() => {
    setLogoFailed(false);
  }, [logoPath]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (mediaSearchKind !== null) {
        return;
      }
      if (e.key === 'Escape') {
        if (e.defaultPrevented) return;
        e.preventDefault();
        e.stopPropagation();
        if (busy) return;
        if (urlTarget) {
          setUrlTarget(null);
          return;
        }
        if (confirmDelete) {
          setConfirmDelete(false);
          return;
        }
        onClose();
        return;
      }
      if (
        e.key === 'Enter' &&
        !e.defaultPrevented &&
        !e.shiftKey &&
        !busy &&
        !urlTarget &&
        !confirmDelete &&
        name.trim()
      ) {
        const active = document.activeElement;
        if (
          active &&
          (active.tagName === 'TEXTAREA' ||
            active.tagName === 'BUTTON' ||
            active.tagName === 'SELECT')
        ) {
          return;
        }
        e.preventDefault();
        saveRef.current();
      }
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [busy, confirmDelete, mediaSearchKind, name, urlTarget, onClose]);

  if (!target) return null;

  const isSubCollection = Boolean(target.parent_series_id);
  const isDropHovered = hoveredCollectionDropId === target.id;
  const coverPreviewUrl = posterPath ? toAssetUrl(posterPath) : undefined;
  const heroPreviewUrl = heroPath ? toAssetUrl(heroPath) : undefined;
  const logoPreviewUrl = logoPath ? toAssetUrl(logoPath) : undefined;

  const setArtworkPath = (kind: SeriesArtworkKind, path: string | null) => {
    if (kind === 'poster') setPosterPath(path);
    else if (kind === 'hero') setHeroPath(path);
    else setLogoPath(path);
  };

  const handleLocalFile = async (kind: SeriesArtworkKind) => {
    try {
      const label = kind === 'poster' ? 'cover' : kind === 'hero' ? 'hero backdrop' : 'clear logo';
      const file = await arcusApi.pickFile(`Select collection ${label} image`, [
        'png',
        'jpg',
        'jpeg',
        'webp',
      ]);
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
      const label =
        urlTarget === 'poster' ? 'cover' : urlTarget === 'hero' ? 'hero backdrop' : 'clear logo';
      const paths = await arcusApi.importArtworkUrl(
        target.id,
        urlTarget,
        urlInput.trim()
      );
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
      setPosterPath(collagePath || null);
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
        poster_path: posterPath,
        hero_path: heroPath,
        logo_path: logoPath,
        is_manual_override: true,
      });
      onClose();
    } finally {
      setBusy(false);
    }
  };
  saveRef.current = () => {
    void handleSave();
  };

  return (
    <>
      <div
        className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4 backdrop-blur-sm"
        onContextMenu={(e) => e.preventDefault()}
        onWheel={(e) => e.stopPropagation()}
      >
        <div
          className="arcus-animate-in flex max-h-[92vh] w-full max-w-3xl flex-col overflow-hidden rounded-none border border-white/12 bg-[#161B26] shadow-2xl"
          onClick={(e) => e.stopPropagation()}
        >
          {/* Header */}
          <div className="flex shrink-0 items-center justify-between border-b border-white/[0.08] bg-[#131722] px-4 py-2.5">
            <h2 className="truncate text-[13px] font-semibold text-slate-100">
              Edit {isSubCollection ? 'Sub-Collection' : 'Collection'}: {target.name}
            </h2>
            <button
              type="button"
              disabled={busy}
              onClick={onClose}
              className="rounded-none p-1 text-slate-400 transition-colors hover:bg-white/8 hover:text-white disabled:cursor-not-allowed disabled:opacity-50"
              aria-label="Close"
            >
              <X className="h-4 w-4" />
            </button>
          </div>

          {/* Body */}
          <div className="space-y-4 overflow-y-auto p-4">
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
              <label className="block">
                <span className="mb-1 block text-[11px] font-medium text-slate-400">
                  Name
                </span>
                <input
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                  onBlur={() => setName((prev) => toSmartTitleCase(prev))}
                  className="w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1.5 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/70"
                />
              </label>

              <label className="block">
                <span className="mb-1 block text-[11px] font-medium text-slate-400">
                  Default Sort Mode
                </span>
                <select
                  value={sortMode}
                  onChange={(e) => setSortMode(e.target.value as SeriesSortMode)}
                  className="w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1.5 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/70"
                >
                  <option value="release_date">Release Date</option>
                  <option value="chronological">Numbered / Chronological</option>
                  <option value="custom">Custom (Drag &amp; Drop)</option>
                </select>
              </label>
            </div>

            <label className="block">
              <span className="mb-1 block text-[11px] font-medium text-slate-400">
                Overview
              </span>
              <textarea
                rows={2}
                value={overview}
                onChange={(e) => setOverview(e.target.value)}
                className="w-full resize-none rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1.5 text-[12px] text-slate-200 outline-none focus:border-[#06C8C8]/70"
              />
            </label>

            {/* Collection Artwork */}
            <div className="space-y-3 rounded-none border border-white/[0.08] bg-[#0E1015]/70 p-3.5">
              <div className="flex items-center justify-between">
                <span className="text-[11px] font-medium text-slate-300">
                  Collection Artwork
                </span>
                <span className="text-[10px] text-slate-500">
                  Tip: Drop an image file directly onto the Cover preview
                </span>
              </div>

              <div className="grid grid-cols-1 gap-4 md:grid-cols-[120px_minmax(0,1fr)]">
                {/* Cover Preview (Drop Target) */}
                <div>
                  <span className="mb-1.5 block text-[11px] text-slate-400">Cover</span>
                  <div
                    data-collection-drop-id={target.id}
                    className="relative aspect-[264/374] w-[120px] overflow-hidden rounded-none border border-white/15 bg-[#161B26]"
                  >
                    {coverPreviewUrl && !coverFailed ? (
                      <img
                        src={coverPreviewUrl}
                        alt={target.name}
                        onError={() => setCoverFailed(true)}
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

                {/* Cover Actions + Hero + Clear Logo */}
                <div className="min-w-0 space-y-3.5">
                  {/* Cover Controls */}
                  <div>
                    <p className="mb-1.5 text-[11px] text-slate-300">
                      Cover: <span className="text-slate-400">{posterPath ? 'Custom Image' : '2×2 Collage (Default)'}</span>
                    </p>
                    <div className="flex flex-wrap gap-1.5">
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => setMediaSearchKind('poster')}
                        className="flex items-center gap-1 rounded-none border border-[#06C8C8]/45 bg-[#06C8C8]/12 px-2 py-1 text-[11px] font-medium text-[#2DD4BF] transition-colors hover:bg-[#06C8C8]/20 disabled:opacity-50"
                      >
                        <Search className="h-3 w-3" />
                        Search Artwork
                      </button>
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => void handleCollage()}
                        className="flex items-center gap-1 rounded-none border border-white/10 bg-[#161B26] px-2 py-1 text-[11px] text-slate-300 hover:border-white/25 disabled:opacity-50"
                      >
                        <Grid2x2 className="h-3 w-3" />
                        2×2 Collage
                      </button>
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => {
                          setUrlTarget('poster');
                          setUrlInput('');
                        }}
                        className="flex items-center gap-1 rounded-none border border-white/10 bg-[#161B26] px-2 py-1 text-[11px] text-slate-300 hover:border-white/25 disabled:opacity-50"
                      >
                        <Link2 className="h-3 w-3" />
                        URL
                      </button>
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => void handleLocalFile('poster')}
                        className="flex items-center gap-1 rounded-none border border-white/10 bg-[#161B26] px-2 py-1 text-[11px] text-slate-300 hover:border-white/25 disabled:opacity-50"
                      >
                        <Upload className="h-3 w-3" />
                        Upload
                      </button>
                      {posterPath && (
                        <button
                          type="button"
                          disabled={busy}
                          onClick={() => setPosterPath(null)}
                          className="rounded-none border border-white/10 bg-[#161B26] px-2 py-1 text-[11px] text-slate-400 hover:border-rose-500/40 hover:text-rose-300 disabled:opacity-50"
                        >
                          Remove
                        </button>
                      )}
                    </div>
                  </div>

                  {/* Hero Backdrop Preview & Controls */}
                  <div className="border-t border-white/[0.06] pt-3">
                    <p className="mb-1.5 text-[11px] text-slate-300">
                      Hero Backdrop:{' '}
                      <span className="text-slate-400">
                        {heroPath ? 'Custom Image' : 'Auto Fallback (First Game)'}
                      </span>
                    </p>
                    <div className="flex flex-wrap items-center gap-3">
                      <div className="h-12 w-24 shrink-0 overflow-hidden rounded-none border border-white/12 bg-[#161B26]">
                        {heroPreviewUrl && !heroFailed ? (
                          <img
                            src={heroPreviewUrl}
                            alt=""
                            onError={() => setHeroFailed(true)}
                            className="h-full w-full object-cover"
                          />
                        ) : (
                          <div className="flex h-full w-full items-center justify-center text-[10px] text-slate-500">
                            Auto
                          </div>
                        )}
                      </div>
                      <div className="flex flex-wrap gap-1.5">
                        <button
                          type="button"
                          disabled={busy}
                          onClick={() => setMediaSearchKind('hero')}
                          className="flex items-center gap-1 rounded-none border border-[#06C8C8]/45 bg-[#06C8C8]/12 px-2 py-1 text-[11px] font-medium text-[#2DD4BF] transition-colors hover:bg-[#06C8C8]/20 disabled:opacity-50"
                        >
                          <Search className="h-3 w-3" />
                          Search Artwork
                        </button>
                        <button
                          type="button"
                          disabled={busy}
                          onClick={() => {
                            setUrlTarget('hero');
                            setUrlInput('');
                          }}
                          className="flex items-center gap-1 rounded-none border border-white/10 bg-[#161B26] px-2 py-1 text-[11px] text-slate-300 hover:border-white/25 disabled:opacity-50"
                        >
                          <Link2 className="h-3 w-3" />
                          URL
                        </button>
                        <button
                          type="button"
                          disabled={busy}
                          onClick={() => void handleLocalFile('hero')}
                          className="flex items-center gap-1 rounded-none border border-white/10 bg-[#161B26] px-2 py-1 text-[11px] text-slate-300 hover:border-white/25 disabled:opacity-50"
                        >
                          <Upload className="h-3 w-3" />
                          Upload
                        </button>
                        {heroPath && (
                          <button
                            type="button"
                            disabled={busy}
                            onClick={() => setHeroPath(null)}
                            className="rounded-none border border-white/10 bg-[#161B26] px-2 py-1 text-[11px] text-slate-400 hover:border-rose-500/40 hover:text-rose-300 disabled:opacity-50"
                          >
                            Remove
                          </button>
                        )}
                      </div>
                    </div>
                  </div>

                  {/* Clear Logo Preview & Controls */}
                  <div className="border-t border-white/[0.06] pt-3">
                    <p className="mb-1.5 text-[11px] text-slate-300">
                      Clear Logo:{' '}
                      <span className="text-slate-400">
                        {logoPath ? 'Custom Image' : 'Title Text (Default)'}
                      </span>
                    </p>
                    <div className="flex flex-wrap items-center gap-3">
                      <div className="flex h-12 w-24 shrink-0 items-center justify-center overflow-hidden rounded-none border border-white/12 bg-[#161B26] p-1">
                        {logoPreviewUrl && !logoFailed ? (
                          <img
                            src={logoPreviewUrl}
                            alt=""
                            onError={() => setLogoFailed(true)}
                            className="max-h-full max-w-full object-contain"
                          />
                        ) : (
                          <span className="text-[10px] text-slate-500">None</span>
                        )}
                      </div>
                      <div className="flex flex-wrap gap-1.5">
                        <button
                          type="button"
                          disabled={busy}
                          onClick={() => setMediaSearchKind('logo')}
                          className="flex items-center gap-1 rounded-none border border-[#06C8C8]/45 bg-[#06C8C8]/12 px-2 py-1 text-[11px] font-medium text-[#2DD4BF] transition-colors hover:bg-[#06C8C8]/20 disabled:opacity-50"
                        >
                          <Search className="h-3 w-3" />
                          Search Artwork
                        </button>
                        <button
                          type="button"
                          disabled={busy}
                          onClick={() => {
                            setUrlTarget('logo');
                            setUrlInput('');
                          }}
                          className="flex items-center gap-1 rounded-none border border-white/10 bg-[#161B26] px-2 py-1 text-[11px] text-slate-300 hover:border-white/25 disabled:opacity-50"
                        >
                          <Link2 className="h-3 w-3" />
                          URL
                        </button>
                        <button
                          type="button"
                          disabled={busy}
                          onClick={() => void handleLocalFile('logo')}
                          className="flex items-center gap-1 rounded-none border border-white/10 bg-[#161B26] px-2 py-1 text-[11px] text-slate-300 hover:border-white/25 disabled:opacity-50"
                        >
                          <Upload className="h-3 w-3" />
                          Upload
                        </button>
                        {logoPath && (
                          <button
                            type="button"
                            disabled={busy}
                            onClick={() => setLogoPath(null)}
                            className="rounded-none border border-white/10 bg-[#161B26] px-2 py-1 text-[11px] text-slate-400 hover:border-rose-500/40 hover:text-rose-300 disabled:opacity-50"
                          >
                            Remove
                          </button>
                        )}
                      </div>
                    </div>
                  </div>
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
                        if (!busy && urlInput.trim()) {
                          void handleApplyUrl();
                        }
                      }
                    }}
                    placeholder={`Paste ${
                      urlTarget === 'poster'
                        ? 'cover'
                        : urlTarget === 'hero'
                          ? 'hero backdrop'
                          : 'clear logo'
                    } image URL...`}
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
          </div>

          {/* Footer */}
          <div className="flex shrink-0 items-center justify-between border-t border-white/[0.08] bg-[#131722] px-4 py-2.5">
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
              {confirmDelete ? (
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => setConfirmDelete(false)}
                    className="rounded-none border border-white/10 bg-[#1A202E] px-2.5 py-1.5 text-[12px] font-medium text-slate-300 hover:bg-[#232B3D] disabled:opacity-50"
                  >
                    Keep
                  </button>
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => {
                      void deleteSeries(target.id);
                      onClose();
                    }}
                    className="flex items-center gap-1.5 rounded-none border border-rose-500/50 bg-rose-600/25 px-2.5 py-1.5 text-[12px] font-semibold text-rose-200 hover:bg-rose-600/35 disabled:opacity-50"
                  >
                    <Trash2 className="h-3.5 w-3.5" />
                    Confirm Delete
                  </button>
                </div>
              ) : (
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => setConfirmDelete(true)}
                  className="flex items-center gap-1.5 rounded-none border border-rose-500/30 bg-rose-500/10 px-2.5 py-1.5 text-[12px] font-medium text-rose-300 hover:bg-rose-500/20 disabled:opacity-50"
                >
                  <Trash2 className="h-3.5 w-3.5" />
                  Delete
                </button>
              )}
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
          </div>
        </div>
      </div>

      {mediaSearchKind && (
        <MediaSearchModal
          gameId={target.id}
          gameTitle={name.trim() || target.name}
          steamAppId={null}
          kind={mediaSearchKind}
          entityKind="series"
          initialSource="steamgriddb"
          onSelected={(paths) => {
            setArtworkPath(mediaSearchKind, paths.full_path);
          }}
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
    if (!value.trim()) return;
    onConfirm(value.trim());
    onClose();
  };

  const submitRef = useRef<() => void>(() => {});
  submitRef.current = submit;

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        onClose();
        return;
      }
      if (e.key === 'Enter' && !e.shiftKey && value.trim()) {
        const active = document.activeElement;
        if (active && (active.tagName === 'TEXTAREA' || active.tagName === 'BUTTON')) {
          return;
        }
        e.preventDefault();
        submitRef.current();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onClose, value]);

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4 backdrop-blur-sm"
      onContextMenu={(e) => e.preventDefault()}
      onWheel={(e) => e.stopPropagation()}
    >
      <div
        className="arcus-animate-in w-full max-w-sm overflow-hidden rounded-none border border-white/12 bg-[#161B26] p-4 shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="mb-2.5 flex items-center justify-between">
          <h3 className="text-[13px] font-semibold text-slate-100">{title}</h3>
          <button
            type="button"
            onClick={onClose}
            className="rounded-none p-1 text-slate-400 hover:bg-white/8 hover:text-white"
            aria-label="Close"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
        <input
          autoFocus
          value={value}
          onChange={(e) => setValue(e.target.value)}
          placeholder={placeholder}
          className="w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1.5 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]"
        />
        <div className="mt-3 flex justify-end gap-2">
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
        </div>
      </div>
    </div>
  );
}
