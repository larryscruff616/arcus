import { useEffect, useMemo, useState } from 'react';
import { Eye, EyeOff, Loader2, Pencil, Plus, RotateCcw, Search, Trash2, X } from 'lucide-react';
import { useArcus } from '../../store/ArcusStore';
import type { CollectionVisibilitySettings } from '../../types/arcus';
import {
  compareNamesAZ,
  DEFAULT_COLLECTION_VISIBILITY,
  getCategoryShowsCollections,
  isDefaultFlatCategory,
  sortSeriesFlatAZ,
} from '../../lib/format';
import { COLLECTION_VISIBILITY_OPTIONS } from './types';

export function CollectionsTab() {
  const {
    settings,
    updateSettings,
    series,
    categories,
    getSeriesMembers,
    hideSeries,
    deleteSeries,
    deleteUnusedSeries,
    setActiveModal,
    activeSettingsTab,
    activeModal,
    removeConfirm,
  } = useArcus();

  // Collections management state
  const [seriesSearch, setSeriesSearch] = useState('');
  const [confirmDeleteSeriesId, setConfirmDeleteSeriesId] = useState<string | null>(null);
  const [confirmDeleteUnused, setConfirmDeleteUnused] = useState(false);
  const [deletingUnused, setDeletingUnused] = useState(false);
  const [confirmResetCollections, setConfirmResetCollections] = useState(false);

  const allSortedCategories = useMemo(
    () => [...categories].sort((a, b) => compareNamesAZ(a.name, b.name)),
    [categories]
  );

  const filteredSeriesRows = useMemo(() => {
    const allSorted = sortSeriesFlatAZ(series);
    const seriesById = new Map(allSorted.map((s) => [s.id, s]));
    const getDepth = (id: string, allowedIds: Set<string>): number => {
      let depth = 0;
      const visited = new Set<string>([id]);
      let cur = seriesById.get(id);
      while (cur?.parent_series_id && allowedIds.has(cur.parent_series_id) && !visited.has(cur.parent_series_id)) {
        visited.add(cur.parent_series_id);
        depth += 1;
        cur = seriesById.get(cur.parent_series_id);
      }
      return depth;
    };
    const allIds = new Set(seriesById.keys());
    const q = seriesSearch.trim().toLowerCase();
    if (!q) {
      return allSorted.map((item) => ({
        item,
        depth: getDepth(item.id, allIds),
      }));
    }
    const visibleIds = new Set<string>();
    for (const s of allSorted) {
      if (!s.name.toLowerCase().includes(q)) continue;
      let cur: (typeof allSorted)[number] | undefined = s;
      const visited = new Set<string>();
      while (cur && !visited.has(cur.id)) {
        visited.add(cur.id);
        visibleIds.add(cur.id);
        cur = cur.parent_series_id ? seriesById.get(cur.parent_series_id) : undefined;
      }
    }
    return allSorted
      .filter((s) => visibleIds.has(s.id))
      .map((item) => ({
        item,
        depth: getDepth(item.id, visibleIds),
      }));
  }, [series, seriesSearch]);

  const unusedSeriesCount = useMemo(() => {
    const childrenByParent = new Map<string, typeof series>();
    for (const s of series) {
      if (s.parent_series_id !== null) {
        const list = childrenByParent.get(s.parent_series_id) ?? [];
        list.push(s);
        childrenByParent.set(s.parent_series_id, list);
      }
    }
    let count = 0;
    const countSubtree = (nodeId: string, visited: Set<string>): number => {
      if (visited.has(nodeId)) return 0;
      visited.add(nodeId);
      let c = 1;
      for (const child of childrenByParent.get(nodeId) ?? []) {
        c += countSubtree(child.id, visited);
      }
      return c;
    };
    const visit = (nodeId: string, visited: Set<string>) => {
      if (visited.has(nodeId)) return;
      visited.add(nodeId);
      const total = getSeriesMembers(nodeId, true).length;
      if (total <= 1) {
        count += countSubtree(nodeId, new Set<string>());
      } else {
        for (const child of childrenByParent.get(nodeId) ?? []) {
          if (getSeriesMembers(child.id, true).length === 0) {
            count += countSubtree(child.id, new Set<string>());
          } else {
            visit(child.id, visited);
          }
        }
      }
    };
    const visited = new Set<string>();
    for (const s of series) {
      if (s.parent_series_id === null) {
        visit(s.id, visited);
      }
    }
    return count;
  }, [series, getSeriesMembers]);

  const collectionVis: CollectionVisibilitySettings = useMemo(
    () => ({
      ...DEFAULT_COLLECTION_VISIBILITY,
      ...(settings.collection_visibility ?? {}),
      category_overrides: {
        ...(settings.collection_visibility?.category_overrides ?? {}),
      },
    }),
    [settings.collection_visibility]
  );

  const [minGamesDraft, setMinGamesDraft] = useState(() =>
    String(collectionVis.min_games_for_collection)
  );

  useEffect(() => {
    setMinGamesDraft(String(collectionVis.min_games_for_collection));
  }, [collectionVis.min_games_for_collection]);

  const updateCollectionVisibility = (patch: Partial<CollectionVisibilitySettings>) => {
    void updateSettings({
      collection_visibility: {
        ...collectionVis,
        ...patch,
      },
    });
  };

  const commitMinGamesDraft = () => {
    const parsed = parseInt(minGamesDraft, 10);
    const clamped = Number.isFinite(parsed)
      ? Math.max(2, Math.min(50, parsed))
      : DEFAULT_COLLECTION_VISIBILITY.min_games_for_collection;
    setMinGamesDraft(String(clamped));
    if (clamped !== collectionVis.min_games_for_collection) {
      updateCollectionVisibility({ min_games_for_collection: clamped });
    }
  };

  useEffect(() => {
    if (activeSettingsTab !== 'collections') return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      if (activeModal.type !== 'none' || removeConfirm !== null) return;
      if (confirmDeleteSeriesId) {
        e.preventDefault();
        e.stopPropagation();
        setConfirmDeleteSeriesId(null);
      } else if (confirmDeleteUnused) {
        e.preventDefault();
        e.stopPropagation();
        setConfirmDeleteUnused(false);
      } else if (confirmResetCollections) {
        e.preventDefault();
        e.stopPropagation();
        setConfirmResetCollections(false);
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [activeSettingsTab, activeModal.type, removeConfirm, confirmDeleteSeriesId, confirmDeleteUnused, confirmResetCollections]);

  return (
    <>
      <div>
        <h1 className="text-[15px] font-bold text-slate-100">Collections</h1>
        <p className="mt-0.5 text-[11px] text-slate-400">
          Configure collection visibility rules, minimum game threshold, and manage franchise collections across your library.
        </p>
      </div>

      {/* Where Collections Appear Card */}
      <section className="rounded-none border border-white/[0.08] bg-[#161B26] p-3.5 space-y-3">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div>
            <h2 className="text-[13px] font-semibold text-slate-100">
              Where Collections Appear
            </h2>
            <p className="mt-0.5 text-[11px] text-slate-400">
              Choose which views, filters, and categories group games into collections. When off, matching games appear individually.
            </p>
          </div>
          {confirmResetCollections ? (
            <div className="flex shrink-0 items-center gap-1.5">
              <button
                type="button"
                onClick={() => {
                  void updateSettings({
                    collection_visibility: {
                      ...DEFAULT_COLLECTION_VISIBILITY,
                      category_overrides: {},
                    },
                  });
                  setConfirmResetCollections(false);
                }}
                className="rounded-none border border-rose-500/40 bg-rose-500/20 px-2.5 py-1 text-[11px] font-semibold text-rose-200 hover:bg-rose-500/30"
              >
                Confirm Reset
              </button>
              <button
                type="button"
                onClick={() => setConfirmResetCollections(false)}
                className="rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[11px] text-slate-300 hover:text-white"
              >
                Cancel
              </button>
            </div>
          ) : (
            <button
              type="button"
              onClick={() => setConfirmResetCollections(true)}
              className="inline-flex shrink-0 items-center gap-1.5 rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[11px] font-medium text-slate-200 hover:border-[#06C8C8]/50"
            >
              <RotateCcw className="h-3 w-3" />
              Reset Defaults
            </button>
          )}
        </div>

        <div className="space-y-1.5">
          <div className="text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
            Views &amp; Toolbar Filters
          </div>
          <div className="grid grid-cols-1 gap-1.5 sm:grid-cols-2 md:grid-cols-3">
            {COLLECTION_VISIBILITY_OPTIONS.map((opt) => (
              <label
                key={opt.key}
                className="flex cursor-pointer items-center gap-2 rounded-none border border-white/[0.06] bg-[#0E1015] px-2.5 py-1.5 text-[11px] text-slate-200 hover:border-white/15"
              >
                <input
                  type="checkbox"
                  checked={collectionVis[opt.key]}
                  onChange={(e) =>
                    updateCollectionVisibility({ [opt.key]: e.target.checked })
                  }
                  className="h-3.5 w-3.5 shrink-0 accent-[#06C8C8]"
                />
                <span className="truncate">{opt.label}</span>
              </label>
            ))}
          </div>
        </div>

        <div className="flex flex-wrap items-center justify-between gap-3 border-t border-white/[0.06] pt-2.5">
          <div>
            <div className="text-[11px] font-medium text-slate-200">
              Minimum Games to Show Collection
            </div>
            <p className="mt-0.5 text-[10px] text-slate-400">
              Only show a collection when it has at least this many matching games (otherwise show games individually).
            </p>
          </div>
          <input
            type="number"
            min={2}
            max={50}
            value={minGamesDraft}
            onChange={(e) => setMinGamesDraft(e.target.value)}
            onBlur={commitMinGamesDraft}
            onKeyDown={(e) => {
              if (e.key === 'Enter') {
                e.currentTarget.blur();
              }
            }}
            aria-label="Minimum games to show collection"
            className="w-16 rounded-none border border-white/10 bg-[#0E1015] px-2 py-1 text-center text-[12px] font-medium text-slate-100 tabular-nums outline-none focus:border-[#06C8C8]/60"
          />
        </div>

        <div className="space-y-1.5 border-t border-white/[0.06] pt-2.5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <span className="text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
              Per-Category Visibility ({allSortedCategories.length})
            </span>
            {allSortedCategories.length > 0 && (
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={() => {
                    const next: Record<string, boolean> = {};
                    for (const cat of allSortedCategories) next[cat.id] = true;
                    updateCollectionVisibility({ category_overrides: next });
                  }}
                  className="rounded-none border border-white/12 bg-[#1A202E] px-2 py-0.5 text-[10px] font-medium text-slate-200 hover:border-[#06C8C8]/50"
                >
                  All On
                </button>
                <button
                  type="button"
                  onClick={() => {
                    const next: Record<string, boolean> = {};
                    for (const cat of allSortedCategories) next[cat.id] = false;
                    updateCollectionVisibility({ category_overrides: next });
                  }}
                  className="rounded-none border border-white/12 bg-[#1A202E] px-2 py-0.5 text-[10px] font-medium text-slate-200 hover:border-[#06C8C8]/50"
                >
                  All Off
                </button>
              </div>
            )}
          </div>

          {allSortedCategories.length === 0 ? (
            <div className="rounded-none border border-dashed border-white/10 px-3 py-3 text-center text-[11px] text-slate-500">
              No categories created yet.
            </div>
          ) : (
            <div className="max-h-52 overflow-y-auto grid grid-cols-1 sm:grid-cols-2 md:grid-cols-3 gap-1.5 pr-1">
              {allSortedCategories.map((cat) => {
                const checked = getCategoryShowsCollections(cat, collectionVis);
                const defaultFlat = isDefaultFlatCategory(cat);
                return (
                  <label
                    key={cat.id}
                    title={
                      defaultFlat
                        ? `${cat.name} (defaults to individual games)`
                        : cat.name
                    }
                    className="flex cursor-pointer items-center gap-2 rounded-none border border-white/[0.06] bg-[#0E1015] px-2.5 py-1.5 text-[11px] text-slate-200 hover:border-white/15"
                  >
                    <input
                      type="checkbox"
                      checked={checked}
                      onChange={(e) =>
                        updateCollectionVisibility({
                          category_overrides: {
                            ...collectionVis.category_overrides,
                            [cat.id]: e.target.checked,
                          },
                        })
                      }
                      className="h-3.5 w-3.5 shrink-0 accent-[#06C8C8]"
                    />
                    <span className="min-w-0 flex-1 truncate">{cat.name}</span>
                    {defaultFlat &&
                      typeof collectionVis.category_overrides[cat.id] !== 'boolean' && (
                        <span className="shrink-0 text-[9px] text-slate-500">flat</span>
                      )}
                  </label>
                );
              })}
            </div>
          )}
        </div>
      </section>

      {/* Collections Card */}
      <section className="rounded-none border border-white/[0.08] bg-[#161B26] p-3.5 space-y-2.5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div>
            <div className="flex items-center gap-2">
              <h2 className="text-[13px] font-semibold text-slate-100">Collections</h2>
              <span className="rounded-none border border-white/10 bg-white/[0.05] px-2 py-0.5 text-[10px] font-semibold text-slate-300 tabular-nums">
                {seriesSearch.trim()
                  ? `${filteredSeriesRows.length} / ${series.length}`
                  : series.length}
              </span>
            </div>
            <p className="mt-0.5 text-[11px] text-slate-400">
              Edit, hide, or remove collections and sub-collections. Deleting a collection keeps all games in your library.
            </p>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              disabled={unusedSeriesCount === 0 || deletingUnused}
              onClick={() => setConfirmDeleteUnused((prev) => !prev)}
              className="flex items-center gap-1.5 rounded-none border border-rose-500/30 bg-rose-500/10 px-2.5 py-1 text-[12px] font-medium text-rose-300 transition hover:bg-rose-500/20 disabled:cursor-not-allowed disabled:opacity-40"
            >
              <Trash2 className="h-3.5 w-3.5" />
              Delete Unused ({unusedSeriesCount})
            </button>
            <button
              type="button"
              onClick={() => setActiveModal({ type: 'create_sub_series', parentSeriesId: '' })}
              className="flex items-center gap-1.5 rounded-none bg-[#06C8C8] px-2.5 py-1 text-[12px] font-semibold text-[#081214] hover:bg-[#1ADADA]"
            >
              <Plus className="h-3.5 w-3.5" />
              New Collection
            </button>
          </div>
        </div>

        {confirmDeleteUnused && unusedSeriesCount > 0 && (
          <div className="flex flex-wrap items-center justify-between gap-3 rounded-none border border-rose-500/30 bg-rose-500/10 px-2.5 py-1">
            <p className="text-[12px] text-rose-100">
              Delete {unusedSeriesCount} unused collection(s) (0–1 games)? All games and their Franchise fields stay in your library.
            </p>
            <div className="flex shrink-0 items-center gap-2">
              <button
                type="button"
                disabled={deletingUnused}
                onClick={async () => {
                  setDeletingUnused(true);
                  try {
                    await deleteUnusedSeries();
                    setConfirmDeleteUnused(false);
                  } finally {
                    setDeletingUnused(false);
                  }
                }}
                className="inline-flex items-center gap-1.5 rounded-none border border-rose-500/40 bg-rose-500/20 px-2.5 py-1 text-[12px] font-semibold text-rose-100 hover:bg-rose-500/30 disabled:cursor-not-allowed disabled:opacity-50"
              >
                {deletingUnused && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                Confirm Delete
              </button>
              <button
                type="button"
                disabled={deletingUnused}
                onClick={() => setConfirmDeleteUnused(false)}
                className="rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[12px] text-slate-300 hover:text-white disabled:cursor-not-allowed disabled:opacity-50"
              >
                Cancel
              </button>
            </div>
          </div>
        )}

        <div className="flex items-center gap-2 rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1">
          <Search className="h-3.5 w-3.5 text-slate-400" />
          <input
            value={seriesSearch}
            onChange={(e) => setSeriesSearch(e.target.value)}
            placeholder="Search collections..."
            className="w-full bg-transparent text-[12px] text-slate-100 placeholder-slate-500 outline-none"
          />
          {seriesSearch && (
            <button
              type="button"
              onClick={() => setSeriesSearch('')}
              className="text-slate-500 hover:text-slate-200"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          )}
        </div>

        {series.length === 0 ? (
          <div className="rounded-none border border-dashed border-white/10 px-3 py-5 text-center text-[12px] text-slate-500">
            No collections yet. Click &ldquo;New Collection&rdquo; to create one.
          </div>
        ) : filteredSeriesRows.length === 0 ? (
          <div className="rounded-none border border-dashed border-white/10 px-3 py-5 text-center text-[12px] text-slate-500">
            No collections match &ldquo;{seriesSearch}&rdquo;.
          </div>
        ) : (
          <div className="space-y-2">
            {filteredSeriesRows.map(({ item: s, depth }) => {
              const isSub = depth > 0;
              const members = getSeriesMembers(s.id, true);
              const allHidden = members.length > 0 && members.every((g) => g.is_hidden);
              const isConfirming = confirmDeleteSeriesId === s.id;
              return (
                <div
                  key={s.id}
                  style={isSub ? { marginLeft: `${Math.min(depth, 5) * 20}px` } : undefined}
                  className={`flex flex-wrap items-center justify-between gap-3 rounded-none border border-white/[0.06] bg-[#0E1015] px-2.5 py-1 ${
                    isSub ? 'border-l-2 border-l-[#06C8C8]/40' : ''
                  }`}
                >
                  <div className="flex min-w-0 flex-wrap items-center gap-2">
                    <span className="truncate text-[12px] font-semibold text-slate-100">
                      {s.name}
                    </span>
                    {isSub && (
                      <span className="rounded-none border border-white/10 bg-white/[0.04] px-2 py-0.5 text-[10px] text-slate-400">
                        Sub-Collection
                      </span>
                    )}
                    {allHidden && (
                      <span className="rounded-none border border-amber-400/30 bg-amber-400/10 px-2 py-0.5 text-[10px] font-medium text-amber-300">
                        Hidden
                      </span>
                    )}
                    <span className="text-[11px] text-slate-500 tabular-nums">
                      {members.length} {members.length === 1 ? 'game' : 'games'}
                    </span>
                  </div>

                  <div className="flex shrink-0 flex-wrap items-center gap-1.5">
                    {isConfirming ? (
                      <>
                        <span className="mr-1 text-[10px] text-slate-400">
                          Games stay in library
                        </span>
                        <button
                          type="button"
                          onClick={() => {
                            void deleteSeries(s.id);
                            setConfirmDeleteSeriesId(null);
                          }}
                          className="rounded-none border border-rose-500/40 bg-rose-500/20 px-2.5 py-1 text-[11px] font-semibold text-rose-200 hover:bg-rose-500/30"
                        >
                          Confirm
                        </button>
                        <button
                          type="button"
                          onClick={() => setConfirmDeleteSeriesId(null)}
                          className="rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[11px] text-slate-300 hover:text-white"
                        >
                          Cancel
                        </button>
                      </>
                    ) : (
                      <>
                        <button
                          type="button"
                          onClick={() =>
                            setActiveModal({ type: 'edit_series', seriesId: s.id })
                          }
                          className="inline-flex items-center gap-1 rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[11px] text-slate-200 hover:border-[#06C8C8]/50 hover:text-white"
                        >
                          <Pencil className="h-3 w-3" />
                          Edit
                        </button>
                        <button
                          type="button"
                          disabled={members.length === 0}
                          onClick={() => void hideSeries(s.id, !allHidden)}
                          className="inline-flex items-center gap-1 rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[11px] text-slate-200 hover:border-[#06C8C8]/50 hover:text-white disabled:cursor-not-allowed disabled:opacity-40"
                        >
                          {allHidden ? (
                            <>
                              <Eye className="h-3 w-3 text-[#2DD4BF]" />
                              Unhide
                            </>
                          ) : (
                            <>
                              <EyeOff className="h-3 w-3" />
                              Hide
                            </>
                          )}
                        </button>
                        <button
                          type="button"
                          onClick={() => setConfirmDeleteSeriesId(s.id)}
                          className="inline-flex items-center gap-1 rounded-none border border-rose-500/30 bg-rose-500/10 px-2.5 py-1 text-[11px] text-rose-300 hover:bg-rose-500/20"
                        >
                          <Trash2 className="h-3 w-3" />
                          Delete
                        </button>
                      </>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </section>

    </>
  );
}
