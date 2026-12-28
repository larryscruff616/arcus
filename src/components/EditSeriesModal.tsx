import { useEffect, useMemo, useRef, useState } from 'react';
import { Filter, Grid2x2, Link2, Link2Off, Tag, Trash2, Upload, X } from 'lucide-react';
import { useArcus } from '../store/ArcusStore';
import { arcusApi } from '../lib/api';
import {
  CONTROLLER_LABELS,
  EDITION_TAG_LABELS,
  evaluateSmartCategory,
  STATUS_LABELS,
  toSmartTitleCase,
} from '../lib/format';
import type {
  CompletionStatus,
  ControllerFilterMode,
  EditionTag,
  SeriesDisplayMode,
  SeriesSortMode,
  SmartCategoryRules,
} from '../types/arcus';

/**
 * Shared editor modal for Collections, Sub-Collections, and Categories.
 * Collection artwork uses 2x2 Collage / Image URL / Local File.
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

  const saveRef = useRef<() => void>(() => {});

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        onClose();
        return;
      }
      if (e.key === 'Enter' && !e.shiftKey && !busy && !urlTarget && name.trim()) {
        const active = document.activeElement;
        if (active && (active.tagName === 'TEXTAREA' || active.tagName === 'BUTTON')) {
          return;
        }
        e.preventDefault();
        saveRef.current();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [busy, name, urlTarget, onClose]);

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
    const formattedName = toSmartTitleCase(name) || target.name;
    await updateSeries({
      ...target,
      name: formattedName,
      sort_title: formattedName,
      overview: overview.trim() || null,
      display_mode: displayMode,
      sort_mode: sortMode,
      poster_path: posterPath,
      hero_path: heroPath,
      is_manual_override: true,
    });
    onClose();
  };
  saveRef.current = () => {
    void handleSave();
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm"
      onContextMenu={(e) => e.preventDefault()}
      onWheel={(e) => e.stopPropagation()}
    >
      <div
        className="arcus-animate-in flex max-h-[90vh] w-full max-w-2xl flex-col overflow-hidden rounded-xl border border-white/12 bg-[#161B26] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex shrink-0 items-center justify-between border-b border-white/[0.07] px-4 py-2.5">
          <h2 className="text-[13px] font-semibold text-slate-100">
            Edit {isSubCollection ? 'Sub-Collection' : 'Collection'}: {target.name}
          </h2>
          <button
            type="button"
            onClick={onClose}
            className="rounded-lg p-1 text-slate-400 hover:bg-white/6 hover:text-white"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="space-y-3 overflow-y-auto p-4">
          <div className="grid grid-cols-2 gap-3">
            <label className="col-span-2 block">
              <span className="mb-1 block text-[11px] font-medium text-slate-400">
                Name
              </span>
              <input
                value={name}
                onChange={(e) => setName(e.target.value)}
                onBlur={() => setName((prev) => toSmartTitleCase(prev))}
                className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
              />
            </label>

            <label className="block">
              <span className="mb-1 block text-[11px] font-medium text-slate-400">
                Sub-Collection Display Mode
              </span>
              <select
                value={displayMode}
                onChange={(e) => setDisplayMode(e.target.value as SeriesDisplayMode)}
                className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
              >
                <option value="cards">Cards (Nested Posters)</option>
                <option value="sections">Sections (Inline Collapsible)</option>
              </select>
            </label>

            <label className="block">
              <span className="mb-1 block text-[11px] font-medium text-slate-400">
                Default Sort Mode
              </span>
              <select
                value={sortMode}
                onChange={(e) => setSortMode(e.target.value as SeriesSortMode)}
                className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
              >
                <option value="release_date">Release Date</option>
                <option value="chronological">Numbered / Chronological</option>
                <option value="custom">Custom (Drag & Drop)</option>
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
              className="w-full resize-none rounded-lg border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-200 outline-none focus:border-[#06C8C8]/60"
            />
          </label>

          {/* Artwork — strictly 2x2 Collage / Image URL / Local File (NO SteamGridDB) */}
          <div className="rounded-xl border border-white/[0.08] bg-[#0E1015]/70 p-3">
            <span className="mb-2 block text-[11px] font-medium text-slate-400">
              Collection Artwork
            </span>
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
              <div>
                <p className="mb-1.5 text-[11px] text-slate-300">
                  Poster: {posterPath ? 'Custom Image' : '2×2 Collage (Default)'}
                </p>
                <div className="flex flex-wrap gap-1.5">
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => void handleCollage()}
                    className={`flex items-center gap-1 rounded-lg px-2.5 py-1 text-[12px] ${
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
                    className="flex items-center gap-1 rounded-lg border border-white/10 bg-[#161B26] px-2.5 py-1 text-[12px] text-slate-300 hover:border-white/25"
                  >
                    <Link2 className="h-3.5 w-3.5" /> Image URL
                  </button>
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => void handleLocalFile('poster')}
                    className="flex items-center gap-1 rounded-lg border border-white/10 bg-[#161B26] px-2.5 py-1 text-[12px] text-slate-300 hover:border-white/25"
                  >
                    <Upload className="h-3.5 w-3.5" /> Local File
                  </button>
                </div>
              </div>

              <div>
                <p className="mb-1.5 text-[11px] text-slate-300">
                  Hero Backdrop: {heroPath ? 'Custom Image' : 'Dark Gradient (Default)'}
                </p>
                <div className="flex flex-wrap gap-1.5">
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => setHeroPath(null)}
                    className="rounded-lg border border-white/10 bg-[#161B26] px-2.5 py-1 text-[12px] text-slate-300 hover:border-white/25"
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
                    className="flex items-center gap-1 rounded-lg border border-white/10 bg-[#161B26] px-2.5 py-1 text-[12px] text-slate-300 hover:border-white/25"
                  >
                    <Link2 className="h-3.5 w-3.5" /> Image URL
                  </button>
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => void handleLocalFile('hero')}
                    className="flex items-center gap-1 rounded-lg border border-white/10 bg-[#161B26] px-2.5 py-1 text-[12px] text-slate-300 hover:border-white/25"
                  >
                    <Upload className="h-3.5 w-3.5" /> Local File
                  </button>
                </div>
              </div>
            </div>

            {urlTarget && (
              <div className="mt-2.5 flex gap-2">
                <input
                  value={urlInput}
                  onChange={(e) => setUrlInput(e.target.value)}
                  placeholder={`Paste ${urlTarget} image URL...`}
                  className="flex-1 rounded-lg border border-white/10 bg-[#161B26] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]"
                />
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => void handleApplyUrl()}
                  className="rounded-lg bg-[#06C8C8] px-2.5 py-1 text-[12px] font-semibold text-[#081214] disabled:opacity-50"
                >
                  Apply
                </button>
              </div>
            )}
          </div>
        </div>

        <div className="flex shrink-0 items-center justify-between border-t border-white/[0.07] bg-[#131722]/70 px-4 py-2.5">
          <div className="flex items-center gap-2">
            {isSubCollection && (
              <button
                type="button"
                onClick={() => {
                  void unmergeSubSeries(target.id);
                  onClose();
                }}
                className="flex items-center gap-1.5 rounded-lg border border-amber-400/35 bg-amber-500/10 px-2.5 py-1 text-[12px] font-medium text-amber-300 hover:bg-amber-500/20"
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
              className="flex items-center gap-1.5 rounded-lg border border-rose-500/30 bg-rose-500/10 px-2.5 py-1 text-[12px] font-medium text-rose-300 hover:bg-rose-500/20"
            >
              <Trash2 className="h-3.5 w-3.5" />
              Delete
            </button>
          </div>

          <div className="flex gap-2">
            <button
              type="button"
              onClick={onClose}
              className="rounded-lg border border-white/10 bg-[#1A202E] px-3 py-1 text-[12px] font-medium text-slate-200"
            >
              Cancel
            </button>
            <button
              type="button"
              disabled={busy}
              onClick={() => void handleSave()}
              className="rounded-lg bg-[#06C8C8] px-3 py-1 text-[12px] font-semibold text-[#081214] hover:bg-[#1ADADA] disabled:opacity-50"
            >
              Save Changes
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}

function hasAnySmartRule(rules?: SmartCategoryRules | null): boolean {
  if (!rules) return false;
  if (rules.platforms && rules.platforms.length > 0) return true;
  if (rules.controller_mode && rules.controller_mode !== 'both') return true;
  if (rules.completion_statuses && rules.completion_statuses.length > 0) return true;
  if (rules.generation_ids && rules.generation_ids.length > 0) return true;
  if (rules.edition_tags && rules.edition_tags.length > 0) return true;
  return false;
}

function parseCategoryRules(json: string | null | undefined): SmartCategoryRules {
  if (!json) return {};
  try {
    const parsed = JSON.parse(json) as SmartCategoryRules;
    return parsed && typeof parsed === 'object' ? parsed : {};
  } catch {
    return {};
  }
}

export function CategoryEditorModal({
  categoryId,
  initialRules,
  onClose,
}: {
  categoryId?: string;
  initialRules?: SmartCategoryRules;
  onClose: () => void;
}) {
  const {
    games,
    categories,
    settings,
    createCategory,
    updateCategory,
    deleteCategory,
  } = useArcus();

  const isEditing = Boolean(categoryId);
  const target = isEditing ? categories.find((c) => c.id === categoryId) : undefined;

  const startingRules = useMemo(() => {
    if (isEditing && target?.is_smart_filter) {
      return parseCategoryRules(target.filter_rules_json);
    }
    return initialRules ?? {};
  }, [isEditing, target, initialRules]);

  const [name, setName] = useState(target?.name ?? '');
  const [mode, setMode] = useState<'manual' | 'smart'>(
    isEditing
      ? target?.is_smart_filter
        ? 'smart'
        : 'manual'
      : hasAnySmartRule(initialRules)
      ? 'smart'
      : 'manual'
  );
  const [pinToHome, setPinToHome] = useState(target?.pin_to_home ?? false);
  const [selectedPlatforms, setSelectedPlatforms] = useState<string[]>(
    startingRules.platforms ?? []
  );
  const [controllerMode, setControllerMode] = useState<ControllerFilterMode>(
    startingRules.controller_mode ?? 'both'
  );
  const [selectedStatuses, setSelectedStatuses] = useState<CompletionStatus[]>(
    startingRules.completion_statuses ?? []
  );
  const [selectedGenerations, setSelectedGenerations] = useState<string[]>(
    startingRules.generation_ids ?? []
  );
  const [selectedEditionTags, setSelectedEditionTags] = useState<EditionTag[]>(
    startingRules.edition_tags ?? []
  );
  const [saving, setSaving] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const saveRef = useRef<() => void>(() => {});

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        onClose();
        return;
      }
      if (e.key === 'Enter' && !e.shiftKey && !saving && name.trim()) {
        const active = document.activeElement;
        if (active && (active.tagName === 'TEXTAREA' || active.tagName === 'BUTTON')) {
          return;
        }
        e.preventDefault();
        saveRef.current();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [name, onClose, saving]);

  const availablePlatforms = useMemo(() => {
    const set = new Set<string>();
    for (const g of games) {
      for (const s of g.sources ?? []) {
        const label = s.platform_label?.trim();
        if (label) set.add(label);
      }
    }
    for (const p of selectedPlatforms) {
      const label = p.trim();
      if (label) set.add(label);
    }
    return Array.from(set).sort((a, b) => a.localeCompare(b));
  }, [games, selectedPlatforms]);

  const serializedRules = useMemo(() => {
    if (mode !== 'smart') return null;
    const rules: SmartCategoryRules = {};
    if (selectedPlatforms.length > 0) rules.platforms = selectedPlatforms;
    if (controllerMode !== 'both') rules.controller_mode = controllerMode;
    if (selectedStatuses.length > 0) rules.completion_statuses = selectedStatuses;
    if (selectedGenerations.length > 0) rules.generation_ids = selectedGenerations;
    if (selectedEditionTags.length > 0) rules.edition_tags = selectedEditionTags;
    return JSON.stringify(rules);
  }, [
    mode,
    selectedPlatforms,
    controllerMode,
    selectedStatuses,
    selectedGenerations,
    selectedEditionTags,
  ]);

  const matchingCount = useMemo(() => {
    if (mode !== 'smart') return 0;
    let count = 0;
    for (const g of games) {
      if (g.is_hidden) continue;
      if (evaluateSmartCategory(g, serializedRules, settings.generations)) {
        count += 1;
      }
    }
    return count;
  }, [mode, games, serializedRules, settings.generations]);

  if (isEditing && !target) return null;

  const togglePlatform = (platform: string) => {
    setSelectedPlatforms((prev) =>
      prev.includes(platform) ? prev.filter((p) => p !== platform) : [...prev, platform]
    );
  };

  const toggleStatus = (status: CompletionStatus) => {
    setSelectedStatuses((prev) =>
      prev.includes(status) ? prev.filter((s) => s !== status) : [...prev, status]
    );
  };

  const toggleGeneration = (genId: string) => {
    setSelectedGenerations((prev) =>
      prev.includes(genId) ? prev.filter((id) => id !== genId) : [...prev, genId]
    );
  };

  const toggleEditionTag = (tag: EditionTag) => {
    setSelectedEditionTags((prev) =>
      prev.includes(tag) ? prev.filter((t) => t !== tag) : [...prev, tag]
    );
  };

  const handleSave = async () => {
    const formatted = toSmartTitleCase(name);
    if (!formatted || saving) return;
    setSaving(true);
    try {
      const isSmartFilter = mode === 'smart';
      if (isEditing && target) {
        await updateCategory({
          ...target,
          name: formatted,
          is_smart_filter: isSmartFilter,
          filter_rules_json: isSmartFilter ? serializedRules : null,
          pin_to_home: pinToHome,
        });
      } else {
        await createCategory(formatted, {
          isSmartFilter,
          filterRulesJson: isSmartFilter ? serializedRules : null,
          pinToHome,
        });
      }
      onClose();
    } finally {
      setSaving(false);
    }
  };
  saveRef.current = () => {
    void handleSave();
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm"
      onContextMenu={(e) => e.preventDefault()}
      onWheel={(e) => e.stopPropagation()}
    >
      <div
        className="arcus-animate-in flex max-h-[90vh] w-full max-w-lg flex-col overflow-hidden rounded-xl border border-white/12 bg-[#161B26] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex shrink-0 items-center justify-between border-b border-white/[0.07] px-4 py-2.5">
          <div className="flex items-center gap-2">
            <h2 className="text-[13px] font-semibold text-slate-100">
              {isEditing ? 'Edit Category' : 'New Category'}
            </h2>
            {mode === 'smart' && (
              <span className="rounded-full border border-[#06C8C8]/40 bg-[#06C8C8]/14 px-2 py-0.5 text-[10px] font-semibold text-[#2DD4BF]">
                Matches {matchingCount} {matchingCount === 1 ? 'game' : 'games'}
              </span>
            )}
          </div>
          <button type="button" onClick={onClose} className="text-slate-400 hover:text-white">
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="space-y-3 overflow-y-auto p-4">
          <label className="block">
            <span className="mb-1 block text-[11px] font-medium text-slate-400">
              Category Name
            </span>
            <input
              autoFocus={!isEditing}
              value={name}
              onChange={(e) => setName(e.target.value)}
              onBlur={() => setName((prev) => toSmartTitleCase(prev))}
              placeholder={mode === 'smart' ? 'e.g. Controller Retro Classics' : 'e.g. Weekend Replay'}
              className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]"
            />
          </label>

          {/* Category Type Segmented Toggle */}
          <div>
            <span className="mb-1 block text-[11px] font-medium text-slate-400">
              Category Type
            </span>
            <div className="grid grid-cols-2 gap-1 rounded-lg border border-white/[0.08] bg-[#0E1015] p-1">
              <button
                type="button"
                onClick={() => setMode('manual')}
                className={`flex items-center justify-center gap-1.5 rounded-md px-2.5 py-1 text-[12px] font-medium transition-colors ${
                  mode === 'manual'
                    ? 'bg-[#06C8C8]/18 text-[#2DD4BF]'
                    : 'text-slate-400 hover:text-slate-200'
                }`}
              >
                <Tag className="h-3.5 w-3.5" />
                Manual
              </button>
              <button
                type="button"
                onClick={() => setMode('smart')}
                className={`flex items-center justify-center gap-1.5 rounded-md px-2.5 py-1 text-[12px] font-medium transition-colors ${
                  mode === 'smart'
                    ? 'bg-[#06C8C8]/18 text-[#2DD4BF]'
                    : 'text-slate-400 hover:text-slate-200'
                }`}
              >
                <Filter className="h-3.5 w-3.5" />
                Smart Filter
              </button>
            </div>
          </div>

          {mode === 'smart' && (
            <div className="space-y-3 rounded-xl border border-white/[0.08] bg-[#131722] p-3">
              {/* Platforms */}
              <div>
                <span className="mb-1.5 block text-[11px] font-medium text-slate-400">
                  Platforms
                </span>
                {availablePlatforms.length === 0 ? (
                  <p className="text-xs text-slate-500">
                    No platforms detected yet in your library.
                  </p>
                ) : (
                  <div className="flex max-h-28 flex-wrap gap-1.5 overflow-y-auto pr-1">
                    <button
                      type="button"
                      onClick={() => setSelectedPlatforms([])}
                      className={`rounded-full border px-2.5 py-1 text-[11px] font-medium transition-colors ${
                        selectedPlatforms.length === 0
                          ? 'border-[#06C8C8]/60 bg-[#06C8C8]/16 text-[#2DD4BF]'
                          : 'border-white/10 bg-[#0E1015] text-slate-300 hover:border-white/25'
                      }`}
                    >
                      All
                    </button>
                    {availablePlatforms.map((platform) => {
                      const active = selectedPlatforms.includes(platform);
                      return (
                        <button
                          key={platform}
                          type="button"
                          onClick={() => togglePlatform(platform)}
                          className={`rounded-full border px-2.5 py-1 text-[11px] font-medium transition-colors ${
                            active
                              ? 'border-[#06C8C8]/60 bg-[#06C8C8]/16 text-[#2DD4BF]'
                              : 'border-white/10 bg-[#0E1015] text-slate-300 hover:border-white/25'
                          }`}
                        >
                          {platform}
                        </button>
                      );
                    })}
                  </div>
                )}
              </div>

              {/* Input */}
              <div>
                <span className="mb-1.5 block text-[11px] font-medium text-slate-400">
                  Input
                </span>
                <div className="flex flex-wrap gap-1.5">
                  {(
                    [
                      { id: 'both', label: 'Both' },
                      { id: 'controller', label: CONTROLLER_LABELS.controller },
                      { id: 'km_only', label: CONTROLLER_LABELS.km_only },
                    ] as { id: ControllerFilterMode; label: string }[]
                  ).map((opt) => {
                    const active = controllerMode === opt.id;
                    return (
                      <button
                        key={opt.id}
                        type="button"
                        onClick={() => setControllerMode(opt.id)}
                        className={`rounded-full border px-2.5 py-1 text-[11px] font-medium transition-colors ${
                          active
                            ? 'border-[#06C8C8]/60 bg-[#06C8C8]/16 text-[#2DD4BF]'
                            : 'border-white/10 bg-[#0E1015] text-slate-300 hover:border-white/25'
                        }`}
                      >
                        {opt.label}
                      </button>
                    );
                  })}
                </div>
              </div>

              {/* Status */}
              <div>
                <span className="mb-1.5 block text-[11px] font-medium text-slate-400">
                  Status
                </span>
                <div className="flex flex-wrap gap-1.5">
                  <button
                    type="button"
                    onClick={() => setSelectedStatuses([])}
                    className={`rounded-full border px-2.5 py-1 text-[11px] font-medium transition-colors ${
                      selectedStatuses.length === 0
                        ? 'border-[#06C8C8]/60 bg-[#06C8C8]/16 text-[#2DD4BF]'
                        : 'border-white/10 bg-[#0E1015] text-slate-300 hover:border-white/25'
                    }`}
                  >
                    All
                  </button>
                  {(['unplayed', 'playing', 'completed', 'dropped'] as CompletionStatus[]).map(
                    (st) => {
                      const active = selectedStatuses.includes(st);
                      return (
                        <button
                          key={st}
                          type="button"
                          onClick={() => toggleStatus(st)}
                          className={`rounded-full border px-2.5 py-1 text-[11px] font-medium transition-colors ${
                            active
                              ? 'border-[#06C8C8]/60 bg-[#06C8C8]/16 text-[#2DD4BF]'
                              : 'border-white/10 bg-[#0E1015] text-slate-300 hover:border-white/25'
                          }`}
                        >
                          {STATUS_LABELS[st]}
                        </button>
                      );
                    }
                  )}
                </div>
              </div>

              {/* Generation */}
              <div>
                <span className="mb-1.5 block text-[11px] font-medium text-slate-400">
                  Generation
                </span>
                <div className="flex flex-wrap gap-1.5">
                  <button
                    type="button"
                    onClick={() => setSelectedGenerations([])}
                    className={`rounded-full border px-2.5 py-1 text-[11px] font-medium transition-colors ${
                      selectedGenerations.length === 0
                        ? 'border-[#06C8C8]/60 bg-[#06C8C8]/16 text-[#2DD4BF]'
                        : 'border-white/10 bg-[#0E1015] text-slate-300 hover:border-white/25'
                    }`}
                  >
                    All
                  </button>
                  {settings.generations.map((gen) => {
                    const active = selectedGenerations.includes(gen.id);
                    return (
                      <button
                        key={gen.id}
                        type="button"
                        onClick={() => toggleGeneration(gen.id)}
                        className={`rounded-full border px-2.5 py-1 text-[11px] font-medium transition-colors ${
                          active
                            ? 'border-[#06C8C8]/60 bg-[#06C8C8]/16 text-[#2DD4BF]'
                            : 'border-white/10 bg-[#0E1015] text-slate-300 hover:border-white/25'
                        }`}
                      >
                        {gen.name}
                      </button>
                    );
                  })}
                </div>
              </div>

              {/* Release Type */}
              <div>
                <span className="mb-1.5 block text-[11px] font-medium text-slate-400">
                  Release Type
                </span>
                <div className="flex flex-wrap gap-1.5">
                  <button
                    type="button"
                    onClick={() => setSelectedEditionTags([])}
                    className={`rounded-full border px-2.5 py-1 text-[11px] font-medium transition-colors ${
                      selectedEditionTags.length === 0
                        ? 'border-[#06C8C8]/60 bg-[#06C8C8]/16 text-[#2DD4BF]'
                        : 'border-white/10 bg-[#0E1015] text-slate-300 hover:border-white/25'
                    }`}
                  >
                    All
                  </button>
                  {(['remaster', 'remake'] as EditionTag[]).map((tag) => {
                    const active = selectedEditionTags.includes(tag);
                    return (
                      <button
                        key={tag}
                        type="button"
                        onClick={() => toggleEditionTag(tag)}
                        className={`rounded-full border px-2.5 py-1 text-[11px] font-medium transition-colors ${
                          active
                            ? 'border-[#06C8C8]/60 bg-[#06C8C8]/16 text-[#2DD4BF]'
                            : 'border-white/10 bg-[#0E1015] text-slate-300 hover:border-white/25'
                        }`}
                      >
                        {EDITION_TAG_LABELS[tag]}
                      </button>
                    );
                  })}
                </div>
              </div>
            </div>
          )}

          <label className="flex cursor-pointer items-center gap-2 text-[12px] text-slate-300">
            <input
              type="checkbox"
              checked={pinToHome}
              onChange={(e) => setPinToHome(e.target.checked)}
              className="h-3.5 w-3.5 accent-[#06C8C8]"
            />
            Pin this category as a shelf on Home view
          </label>
        </div>

        <div className="flex shrink-0 items-center justify-between border-t border-white/[0.07] bg-[#131722]/70 px-4 py-2.5">
          <div className="flex items-center gap-2">
            {isEditing && target && (
              confirmDelete ? (
                <>
                  <button
                    type="button"
                    onClick={() => {
                      void deleteCategory(target.id);
                      onClose();
                    }}
                    className="flex items-center gap-1 rounded-lg border border-rose-500/40 bg-rose-500/20 px-2.5 py-1 text-[12px] font-semibold text-rose-200 hover:bg-rose-500/30"
                  >
                    <Trash2 className="h-3.5 w-3.5" />
                    Confirm Delete
                  </button>
                  <button
                    type="button"
                    onClick={() => setConfirmDelete(false)}
                    className="rounded-lg border border-white/10 bg-[#1A202E] px-2.5 py-1 text-[12px] text-slate-300 hover:bg-[#232B3D]"
                  >
                    Cancel
                  </button>
                </>
              ) : (
                <button
                  type="button"
                  onClick={() => setConfirmDelete(true)}
                  className="flex items-center gap-1 rounded-lg px-2.5 py-1 text-[12px] text-rose-400 hover:bg-rose-500/12"
                >
                  <Trash2 className="h-3.5 w-3.5" />
                  Delete
                </button>
              )
            )}
          </div>
          <div className="flex gap-2">
            <button
              type="button"
              onClick={onClose}
              className="rounded-lg border border-white/10 bg-[#1A202E] px-3 py-1 text-[12px] text-slate-200 hover:bg-[#232B3D]"
            >
              Cancel
            </button>
            <button
              type="button"
              disabled={!name.trim() || saving}
              onClick={() => void handleSave()}
              className="rounded-lg bg-[#06C8C8] px-3 py-1 text-[12px] font-semibold text-[#081214] hover:bg-[#1ADADA] disabled:opacity-50"
            >
              {saving ? 'Saving...' : isEditing ? 'Save' : 'Create Category'}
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
  return <CategoryEditorModal categoryId={categoryId} onClose={onClose} />;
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
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm"
      onContextMenu={(e) => e.preventDefault()}
      onWheel={(e) => e.stopPropagation()}
    >
      <div
        className="arcus-animate-in w-full max-w-sm overflow-hidden rounded-xl border border-white/12 bg-[#161B26] p-4 shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="mb-2.5 flex items-center justify-between">
          <h3 className="text-[13px] font-semibold text-slate-100">{title}</h3>
          <button type="button" onClick={onClose} className="text-slate-400 hover:text-white">
            <X className="h-4 w-4" />
          </button>
        </div>
        <input
          autoFocus
          value={value}
          onChange={(e) => setValue(e.target.value)}
          placeholder={placeholder}
          className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]"
        />
        <div className="mt-3 flex justify-end gap-2">
          <button
            type="button"
            onClick={onClose}
            className="rounded-lg border border-white/10 bg-[#1A202E] px-3 py-1 text-[12px] text-slate-200"
          >
            Cancel
          </button>
          <button
            type="button"
            onClick={submit}
            className="rounded-lg bg-[#06C8C8] px-3 py-1 text-[12px] font-semibold text-[#081214]"
          >
            {confirmLabel}
          </button>
        </div>
      </div>
    </div>
  );
}
