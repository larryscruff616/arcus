import { useState } from 'react';
import { Grid2x2, Link2, Link2Off, Trash2, Upload, X } from 'lucide-react';
import { useArcus } from '../store/ArcusStore';
import { arcusApi } from '../lib/api';
import type { SeriesDisplayMode, SeriesSortMode } from '../types/arcus';

/**
 * Shared editor modal for Collections, Sub-Collections, and Categories.
 * Collection artwork uses 2x2 Collage / Image URL / Local File (cached locally as WebP).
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
    refreshLibrary,
    pushToast,
  } = useArcus();
  const target = series.find((s) => s.id === seriesId);

  const [name, setName] = useState(target?.name ?? '');
  const [overview, setOverview] = useState(target?.overview ?? '');
  const [displayMode, setDisplayMode] = useState<SeriesDisplayMode>(target?.display_mode ?? 'cards');
  const [sortMode, setSortMode] = useState<SeriesSortMode>(target?.sort_mode ?? 'release_date');
  const [posterPath, setPosterPath] = useState<string | null>(target?.poster_path ?? null);
  const [heroPath, setHeroPath] = useState<string | null>(target?.hero_path ?? null);
  const [urlInput, setUrlInput] = useState('');
  const [urlTarget, setUrlTarget] = useState<'poster' | 'hero' | null>(null);
  const [busy, setBusy] = useState(false);

  if (!target) return null;

  const isSubCollection = Boolean(target.parent_series_id);

  const handleLocalFile = async (kind: 'poster' | 'hero') => {
    try {
      const file = await arcusApi.pickFile(`Select collection ${kind} image`, [
        'png',
        'jpg',
        'jpeg',
        'webp',
      ]);
      if (!file) return;
      setBusy(true);
      const paths = await arcusApi.importArtworkLocal(target.id, kind, file);
      if (kind === 'poster') setPosterPath(paths.full_path);
      else setHeroPath(paths.full_path);
      await refreshLibrary();
      pushToast(`Imported local ${kind} image`, 'success');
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
      const paths = await arcusApi.importArtworkUrl(
        target.id,
        urlTarget,
        urlInput.trim()
      );
      if (urlTarget === 'poster') setPosterPath(paths.full_path);
      else setHeroPath(paths.full_path);
      await refreshLibrary();
      pushToast(`Downloaded ${urlTarget} from URL`, 'success');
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
      const paths = await arcusApi.generateSeriesCollage(target.id);
      setPosterPath(paths.full_path || null);
      await refreshLibrary();
      pushToast('Generated 2×2 collection collage', 'success');
    } catch (err) {
      pushToast(`Collage generation failed: ${String(err)}`, 'error');
    } finally {
      setBusy(false);
    }
  };

  const handleSave = async () => {
    await updateSeries({
      ...target,
      name: name.trim() || target.name,
      sort_title: name.trim() || target.sort_title,
      overview: overview.trim() || null,
      display_mode: displayMode,
      sort_mode: sortMode,
      poster_path: posterPath,
      hero_path: heroPath,
      is_manual_override: true,
    });
    onClose();
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm"
      onClick={onClose}
    >
      <div
        className="arcus-animate-in flex max-h-[90vh] w-full max-w-2xl flex-col overflow-hidden rounded-2xl border border-white/12 bg-[#161B26] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex shrink-0 items-center justify-between border-b border-white/[0.07] px-6 py-4">
          <h2 className="text-base font-semibold text-slate-100">
            Edit {isSubCollection ? 'Sub-Collection' : 'Collection'}: {target.name}
          </h2>
          <button
            type="button"
            onClick={onClose}
            className="rounded-lg p-1.5 text-slate-400 hover:bg-white/6 hover:text-white"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="space-y-5 overflow-y-auto p-6">
          <div className="grid grid-cols-2 gap-4">
            <label className="col-span-2 block">
              <span className="mb-1.5 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                Name
              </span>
              <input
                value={name}
                onChange={(e) => setName(e.target.value)}
                className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-sm text-slate-100 outline-none focus:border-[#06C8C8]/60"
              />
            </label>

            <label className="block">
              <span className="mb-1.5 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                Sub-Collection Display Mode
              </span>
              <select
                value={displayMode}
                onChange={(e) => setDisplayMode(e.target.value as SeriesDisplayMode)}
                className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-sm text-slate-100 outline-none focus:border-[#06C8C8]/60"
              >
                <option value="cards">Cards (Nested Posters)</option>
                <option value="sections">Sections (Inline Collapsible)</option>
              </select>
            </label>

            <label className="block">
              <span className="mb-1.5 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                Default Sort Mode
              </span>
              <select
                value={sortMode}
                onChange={(e) => setSortMode(e.target.value as SeriesSortMode)}
                className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-sm text-slate-100 outline-none focus:border-[#06C8C8]/60"
              >
                <option value="release_date">Release Date</option>
                <option value="chronological">Numbered / Chronological</option>
                <option value="custom">Custom (Drag & Drop)</option>
              </select>
            </label>
          </div>

          <label className="block">
            <span className="mb-1.5 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
              Overview
            </span>
            <textarea
              rows={2}
              value={overview}
              onChange={(e) => setOverview(e.target.value)}
              className="w-full resize-none rounded-lg border border-white/10 bg-[#0E1015] p-2.5 text-sm text-slate-200 outline-none focus:border-[#06C8C8]/60"
            />
          </label>

          {/* Artwork — strictly 2x2 Collage / Image URL / Local File (NO SteamGridDB) */}
          <div className="rounded-xl border border-white/[0.08] bg-[#0E1015]/70 p-4">
            <span className="mb-3 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
              Collection Artwork
            </span>
            <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div>
                <p className="mb-2 text-xs text-slate-300">
                  Poster: {posterPath ? 'Custom Image' : '2×2 Collage (Default)'}
                </p>
                <div className="flex flex-wrap gap-1.5">
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => void handleCollage()}
                    className={`flex items-center gap-1 rounded-lg px-2.5 py-1.5 text-xs ${
                      !posterPath
                        ? 'bg-[#06C8C8]/18 text-[#2DD4BF]'
                        : 'border border-white/10 bg-[#161B26] text-slate-300'
                    }`}
                  >
                    <Grid2x2 className="h-3.5 w-3.5" /> 2×2 Collage
                  </button>
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => {
                      setUrlTarget('poster');
                      setUrlInput('');
                    }}
                    className="flex items-center gap-1 rounded-lg border border-white/10 bg-[#161B26] px-2.5 py-1.5 text-xs text-slate-300 hover:border-white/25"
                  >
                    <Link2 className="h-3.5 w-3.5" /> Image URL
                  </button>
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => void handleLocalFile('poster')}
                    className="flex items-center gap-1 rounded-lg border border-white/10 bg-[#161B26] px-2.5 py-1.5 text-xs text-slate-300 hover:border-white/25"
                  >
                    <Upload className="h-3.5 w-3.5" /> Local File
                  </button>
                </div>
              </div>

              <div>
                <p className="mb-2 text-xs text-slate-300">
                  Hero Backdrop: {heroPath ? 'Custom Image' : 'Dark Gradient (Default)'}
                </p>
                <div className="flex flex-wrap gap-1.5">
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => setHeroPath(null)}
                    className="rounded-lg border border-white/10 bg-[#161B26] px-2.5 py-1.5 text-xs text-slate-300 hover:border-white/25"
                  >
                    Reset
                  </button>
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => {
                      setUrlTarget('hero');
                      setUrlInput('');
                    }}
                    className="flex items-center gap-1 rounded-lg border border-white/10 bg-[#161B26] px-2.5 py-1.5 text-xs text-slate-300 hover:border-white/25"
                  >
                    <Link2 className="h-3.5 w-3.5" /> Image URL
                  </button>
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => void handleLocalFile('hero')}
                    className="flex items-center gap-1 rounded-lg border border-white/10 bg-[#161B26] px-2.5 py-1.5 text-xs text-slate-300 hover:border-white/25"
                  >
                    <Upload className="h-3.5 w-3.5" /> Local File
                  </button>
                </div>
              </div>
            </div>

            {urlTarget && (
              <div className="mt-3 flex gap-2">
                <input
                  value={urlInput}
                  onChange={(e) => setUrlInput(e.target.value)}
                  placeholder={`Paste ${urlTarget} image URL...`}
                  className="flex-1 rounded-lg border border-white/10 bg-[#161B26] px-3 py-1.5 text-xs text-slate-100 outline-none focus:border-[#06C8C8]"
                />
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => void handleApplyUrl()}
                  className="rounded-lg bg-[#06C8C8] px-3 py-1.5 text-xs font-semibold text-[#081214] disabled:opacity-50"
                >
                  Apply
                </button>
              </div>
            )}
          </div>
        </div>

        <div className="flex shrink-0 items-center justify-between border-t border-white/[0.07] bg-[#131722]/70 px-6 py-3.5">
          <div className="flex items-center gap-2">
            {isSubCollection && (
              <button
                type="button"
                onClick={() => {
                  void unmergeSubSeries(target.id);
                  onClose();
                }}
                className="flex items-center gap-1.5 rounded-lg border border-amber-400/35 bg-amber-500/10 px-3 py-2 text-xs font-medium text-amber-300 hover:bg-amber-500/20"
              >
                <Link2Off className="h-3.5 w-3.5" />
                Unmerge to Top-Level
              </button>
            )}
            <button
              type="button"
              onClick={() => {
                void deleteSeries(target.id);
                onClose();
              }}
              className="flex items-center gap-1.5 rounded-lg border border-rose-500/30 bg-rose-500/10 px-3 py-2 text-xs font-medium text-rose-300 hover:bg-rose-500/20"
            >
              <Trash2 className="h-3.5 w-3.5" />
              Delete
            </button>
          </div>

          <div className="flex gap-2">
            <button
              type="button"
              onClick={onClose}
              className="rounded-lg border border-white/10 bg-[#1A202E] px-4 py-2 text-xs font-medium text-slate-200"
            >
              Cancel
            </button>
            <button
              type="button"
              disabled={busy}
              onClick={() => void handleSave()}
              className="rounded-lg bg-[#06C8C8] px-5 py-2 text-xs font-semibold text-[#081214] hover:bg-[#1ADADA] disabled:opacity-50"
            >
              Save Changes
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}

export function EditCategoryModal({
  categoryId,
  onClose,
}: {
  categoryId: string;
  onClose: () => void;
}) {
  const { categories, updateCategory, deleteCategory } = useArcus();
  const target = categories.find((c) => c.id === categoryId);
  const [name, setName] = useState(target?.name ?? '');
  const [pinToHome, setPinToHome] = useState(target?.pin_to_home ?? false);

  if (!target) return null;

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm"
      onClick={onClose}
    >
      <div
        className="arcus-animate-in w-full max-w-md overflow-hidden rounded-2xl border border-white/12 bg-[#161B26] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between border-b border-white/[0.07] px-5 py-4">
          <h2 className="text-sm font-semibold text-slate-100">Edit Category</h2>
          <button type="button" onClick={onClose} className="text-slate-400 hover:text-white">
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="space-y-4 p-5">
          <label className="block">
            <span className="mb-1.5 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
              Category Name
            </span>
            <input
              value={name}
              onChange={(e) => setName(e.target.value)}
              className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-sm text-slate-100 outline-none focus:border-[#06C8C8]"
            />
          </label>
          <label className="flex cursor-pointer items-center gap-2.5 text-xs text-slate-300">
            <input
              type="checkbox"
              checked={pinToHome}
              onChange={(e) => setPinToHome(e.target.checked)}
              className="h-4 w-4 accent-[#06C8C8]"
            />
            Pin this category as a shelf on Home view
          </label>
        </div>

        <div className="flex items-center justify-between border-t border-white/[0.07] bg-[#131722]/70 px-5 py-3">
          <button
            type="button"
            onClick={() => {
              void deleteCategory(target.id);
              onClose();
            }}
            className="flex items-center gap-1 rounded-lg px-2.5 py-1.5 text-xs text-rose-400 hover:bg-rose-500/12"
          >
            <Trash2 className="h-3.5 w-3.5" />
            Delete
          </button>
          <div className="flex gap-2">
            <button
              type="button"
              onClick={onClose}
              className="rounded-lg border border-white/10 bg-[#1A202E] px-3.5 py-1.5 text-xs text-slate-200"
            >
              Cancel
            </button>
            <button
              type="button"
              onClick={() => {
                void updateCategory({
                  ...target,
                  name: name.trim() || target.name,
                  pin_to_home: pinToHome,
                });
                onClose();
              }}
              className="rounded-lg bg-[#06C8C8] px-4 py-1.5 text-xs font-semibold text-[#081214]"
            >
              Save
            </button>
          </div>
        </div>
      </div>
    </div>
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

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm"
      onClick={onClose}
    >
      <div
        className="arcus-animate-in w-full max-w-sm overflow-hidden rounded-2xl border border-white/12 bg-[#161B26] p-5 shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="mb-3 flex items-center justify-between">
          <h3 className="text-sm font-semibold text-slate-100">{title}</h3>
          <button type="button" onClick={onClose} className="text-slate-400 hover:text-white">
            <X className="h-4 w-4" />
          </button>
        </div>
        <input
          autoFocus
          value={value}
          onChange={(e) => setValue(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter') submit();
          }}
          placeholder={placeholder}
          className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-sm text-slate-100 outline-none focus:border-[#06C8C8]"
        />
        <div className="mt-4 flex justify-end gap-2">
          <button
            type="button"
            onClick={onClose}
            className="rounded-lg border border-white/10 bg-[#1A202E] px-3.5 py-1.5 text-xs text-slate-200"
          >
            Cancel
          </button>
          <button
            type="button"
            onClick={submit}
            className="rounded-lg bg-[#06C8C8] px-4 py-1.5 text-xs font-semibold text-[#081214]"
          >
            {confirmLabel}
          </button>
        </div>
      </div>
    </div>
  );
}
