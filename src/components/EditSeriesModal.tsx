import { useRef, useState } from 'react';
import { Grid2x2, Link2, Link2Off, Trash2, Upload, X } from 'lucide-react';
import { useArcus } from '../store/ArcusStore';
import type { SeriesDisplayMode, SeriesSortMode } from '../types/arcus';

/**
 * Shared editor modal for Series, Sub-Series, and Categories.
 * Per DESIGN.md: Series/Sub-Series/Category artwork uses 2x2 Collage / Image URL / Local File ONLY (NO SteamGridDB).
 */
export function EditSeriesModal({
  seriesId,
  onClose,
}: {
  seriesId: string;
  onClose: () => void;
}) {
  const { series, updateSeries, unmergeSubSeries, pushToast } = useArcus();
  const target = series.find((s) => s.id === seriesId);

  const [name, setName] = useState(target?.name ?? '');
  const [overview, setOverview] = useState(target?.overview ?? '');
  const [displayMode, setDisplayMode] = useState<SeriesDisplayMode>(target?.display_mode ?? 'cards');
  const [sortMode, setSortMode] = useState<SeriesSortMode>(target?.sort_mode ?? 'release_date');
  const [posterPath, setPosterPath] = useState<string | null>(target?.poster_path ?? null);
  const [heroPath, setHeroPath] = useState<string | null>(target?.hero_path ?? null);
  const [urlInput, setUrlInput] = useState('');
  const [urlTarget, setUrlTarget] = useState<'poster' | 'hero' | null>(null);

  const fileRef = useRef<HTMLInputElement>(null);
  const fileTargetRef = useRef<'poster' | 'hero'>('poster');

  if (!target) return null;

  const isSubSeries = Boolean(target.parent_series_id);

  const handleFile = (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    const reader = new FileReader();
    reader.onload = () => {
      if (fileTargetRef.current === 'poster') setPosterPath(String(reader.result));
      else setHeroPath(String(reader.result));
      pushToast('Artwork loaded', file.name, 'success');
    };
    reader.readAsDataURL(file);
    e.target.value = '';
  };

  const handleSave = () => {
    updateSeries({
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
        className="arcus-animate-in flex w-full max-w-2xl flex-col overflow-hidden rounded-2xl border border-white/12 bg-[#161B26] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <input ref={fileRef} type="file" accept="image/*" className="hidden" onChange={handleFile} />

        <div className="flex items-center justify-between border-b border-white/[0.07] px-6 py-4">
          <h2 className="text-base font-semibold text-slate-100">
            Edit {isSubSeries ? 'Sub-Series' : 'Series'}: {target.name}
          </h2>
          <button
            type="button"
            onClick={onClose}
            className="rounded-lg p-1.5 text-slate-400 hover:bg-white/6 hover:text-white"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="space-y-5 p-6">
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
                Sub-Series Display Mode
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
              Series Artwork
            </span>
            <div className="grid grid-cols-2 gap-4">
              <div>
                <p className="mb-2 text-xs text-slate-300">
                  Poster: {posterPath ? 'Custom Image' : '2×2 Collage (Default)'}
                </p>
                <div className="flex flex-wrap gap-1.5">
                  <button
                    type="button"
                    onClick={() => setPosterPath(null)}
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
                    onClick={() => {
                      fileTargetRef.current = 'poster';
                      fileRef.current?.click();
                    }}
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
                    onClick={() => setHeroPath(null)}
                    className="rounded-lg border border-white/10 bg-[#161B26] px-2.5 py-1.5 text-xs text-slate-300 hover:border-white/25"
                  >
                    Reset
                  </button>
                  <button
                    type="button"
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
                    onClick={() => {
                      fileTargetRef.current = 'hero';
                      fileRef.current?.click();
                    }}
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
                  onClick={() => {
                    if (urlInput.trim()) {
                      if (urlTarget === 'poster') setPosterPath(urlInput.trim());
                      else setHeroPath(urlInput.trim());
                    }
                    setUrlTarget(null);
                  }}
                  className="rounded-lg bg-[#06C8C8] px-3 py-1.5 text-xs font-semibold text-[#081214]"
                >
                  Apply
                </button>
              </div>
            )}
          </div>
        </div>

        <div className="flex items-center justify-between border-t border-white/[0.07] bg-[#131722]/70 px-6 py-3.5">
          {isSubSeries ? (
            <button
              type="button"
              onClick={() => {
                unmergeSubSeries(target.id);
                onClose();
              }}
              className="flex items-center gap-1.5 rounded-lg border border-amber-400/35 bg-amber-500/10 px-3.5 py-2 text-xs font-medium text-amber-300 hover:bg-amber-500/20"
            >
              <Link2Off className="h-3.5 w-3.5" />
              Unmerge to Top-Level Series
            </button>
          ) : (
            <span />
          )}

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
              onClick={handleSave}
              className="rounded-lg bg-[#06C8C8] px-5 py-2 text-xs font-semibold text-[#081214] hover:bg-[#1ADADA]"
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
              deleteCategory(target.id);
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
                updateCategory({ ...target, name: name.trim() || target.name, pin_to_home: pinToHome });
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
