import { useEffect, useState } from 'react';
import {
  CheckCircle2,
  EyeOff,
  FolderKanban,
  Layers,
  Pencil,
  Plus,
  Trash2,
  X,
} from 'lucide-react';
import { useArcus } from '../store/ArcusStore';
import type { CompletionStatus } from '../types/arcus';
import { STATUS_LABELS } from '../lib/format';

export function BulkActionBar() {
  const {
    selectedKeys,
    selectedGameIds,
    clearSelection,
    series,
    categories,
    createSeries,
    createCategory,
    moveGamesToSeries,
    addGamesToCategory,
    bulkUpdateGames,
    toggleHideGame,
    requestRemoveGames,
    setActiveModal,
  } = useArcus();

  const [openMenu, setOpenMenu] = useState<'none' | 'series' | 'category' | 'status'>('none');
  const [newCollectionName, setNewCollectionName] = useState('');
  const [newCategoryName, setNewCategoryName] = useState('');
  const [creating, setCreating] = useState(false);

  useEffect(() => {
    if (selectedGameIds.length === 0) {
      setOpenMenu('none');
    }
  }, [selectedGameIds.length]);

  if (selectedKeys.length === 0 || selectedGameIds.length === 0) return null;

  const handleCreateCollection = async () => {
    const trimmed = newCollectionName.trim();
    if (!trimmed || creating) return;
    setCreating(true);
    try {
      const created = await createSeries(trimmed, null);
      if (created) {
        void moveGamesToSeries(selectedGameIds, created.id);
        setNewCollectionName('');
        setOpenMenu('none');
      }
    } finally {
      setCreating(false);
    }
  };

  const handleCreateCategory = async () => {
    const trimmed = newCategoryName.trim();
    if (!trimmed || creating) return;
    setCreating(true);
    try {
      const created = await createCategory(trimmed);
      if (created) {
        void addGamesToCategory(selectedGameIds, created.id);
        setNewCategoryName('');
        setOpenMenu('none');
      }
    } finally {
      setCreating(false);
    }
  };

  return (
    <div className="arcus-animate-in fixed bottom-5 left-1/2 z-40 flex max-w-[calc(100vw-2rem)] -translate-x-1/2 flex-nowrap items-center gap-2 rounded-2xl border border-[#06C8C8]/40 bg-[#131722]/96 px-4 py-2.5 shadow-[0_14px_40px_rgba(0,0,0,0.6)] backdrop-blur select-none">
      <span className="mr-1 shrink-0 whitespace-nowrap rounded-full bg-[#06C8C8]/18 px-2.5 py-0.5 text-xs font-semibold text-[#2DD4BF]">
        ({selectedGameIds.length})
      </span>

      <button
        type="button"
        onClick={() => {
          setActiveModal({ type: 'bulk_edit_games', gameIds: selectedGameIds });
          setOpenMenu('none');
        }}
        className="flex shrink-0 items-center gap-1.5 whitespace-nowrap rounded-lg bg-[#06C8C8] px-3 py-1.5 text-xs font-semibold text-[#081214] hover:bg-[#1ADADA]"
      >
        <Pencil className="h-3.5 w-3.5 shrink-0" />
        Edit Selected ({selectedGameIds.length})
      </button>

      {/* Add to Collection */}
      <div className="relative shrink-0">
        <button
          type="button"
          onClick={() => setOpenMenu((m) => (m === 'series' ? 'none' : 'series'))}
          className="flex shrink-0 items-center gap-1.5 whitespace-nowrap rounded-lg border border-white/10 bg-[#1A202E] px-2.5 py-1.5 text-xs text-slate-200 hover:border-[#06C8C8]/50"
        >
          <Layers className="h-3.5 w-3.5 shrink-0 text-[#06C8C8]" />
          Add to Collection
        </button>
        {openMenu === 'series' && (
          <div className="absolute bottom-full left-0 mb-2 flex max-h-64 w-56 flex-col overflow-hidden rounded-xl border border-white/12 bg-[#161B26] p-1.5 shadow-2xl">
            <div className="mb-1 flex items-center gap-1 border-b border-white/8 px-1 pb-1.5">
              <input
                type="text"
                value={newCollectionName}
                onChange={(e) => setNewCollectionName(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') {
                    e.preventDefault();
                    void handleCreateCollection();
                  }
                }}
                placeholder="+ New Collection"
                className="min-w-0 flex-1 rounded-md border border-white/10 bg-[#0E1015] px-2 py-1 text-xs text-slate-100 placeholder-slate-500 outline-none focus:border-[#06C8C8]/60 select-text"
              />
              <button
                type="button"
                onClick={() => void handleCreateCollection()}
                disabled={!newCollectionName.trim() || creating}
                className="flex shrink-0 items-center justify-center rounded-md bg-[#06C8C8] p-1 text-[#081214] transition-colors hover:bg-[#1ADADA] disabled:opacity-40"
                title="Create collection and add selected games"
              >
                <Plus className="h-3.5 w-3.5" />
              </button>
            </div>
            <div className="overflow-y-auto">
              <button
                type="button"
                onClick={() => {
                  void moveGamesToSeries(selectedGameIds, null);
                  setOpenMenu('none');
                }}
                className="flex w-full whitespace-nowrap rounded-lg px-2.5 py-1.5 text-left text-xs text-slate-300 hover:bg-white/6"
              >
                None / Standalone
              </button>
              {series.map((s) => (
                <button
                  key={s.id}
                  type="button"
                  onClick={() => {
                    void moveGamesToSeries(selectedGameIds, s.id);
                    setOpenMenu('none');
                  }}
                  className="flex w-full truncate whitespace-nowrap rounded-lg px-2.5 py-1.5 text-left text-xs text-slate-200 hover:bg-white/6"
                >
                  {s.parent_series_id ? `↳ ${s.name}` : s.name}
                </button>
              ))}
            </div>
          </div>
        )}
      </div>

      {/* Add to Category */}
      <div className="relative shrink-0">
        <button
          type="button"
          onClick={() => setOpenMenu((m) => (m === 'category' ? 'none' : 'category'))}
          className="flex shrink-0 items-center gap-1.5 whitespace-nowrap rounded-lg border border-white/10 bg-[#1A202E] px-2.5 py-1.5 text-xs text-slate-200 hover:border-[#06C8C8]/50"
        >
          <FolderKanban className="h-3.5 w-3.5 shrink-0 text-[#06C8C8]" />
          Add to Category
        </button>
        {openMenu === 'category' && (
          <div className="absolute bottom-full left-0 mb-2 flex max-h-64 w-56 flex-col overflow-hidden rounded-xl border border-white/12 bg-[#161B26] p-1.5 shadow-2xl">
            <div className="mb-1 flex items-center gap-1 border-b border-white/8 px-1 pb-1.5">
              <input
                type="text"
                value={newCategoryName}
                onChange={(e) => setNewCategoryName(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') {
                    e.preventDefault();
                    void handleCreateCategory();
                  }
                }}
                placeholder="+ New Category"
                className="min-w-0 flex-1 rounded-md border border-white/10 bg-[#0E1015] px-2 py-1 text-xs text-slate-100 placeholder-slate-500 outline-none focus:border-[#06C8C8]/60 select-text"
              />
              <button
                type="button"
                onClick={() => void handleCreateCategory()}
                disabled={!newCategoryName.trim() || creating}
                className="flex shrink-0 items-center justify-center rounded-md bg-[#06C8C8] p-1 text-[#081214] transition-colors hover:bg-[#1ADADA] disabled:opacity-40"
                title="Create category and add selected games"
              >
                <Plus className="h-3.5 w-3.5" />
              </button>
            </div>
            <div className="overflow-y-auto">
              {categories.length === 0 ? (
                <div className="px-2.5 py-1.5 text-[11px] text-slate-500">No categories</div>
              ) : (
                categories.map((c) => (
                  <button
                    key={c.id}
                    type="button"
                    onClick={() => {
                      void addGamesToCategory(selectedGameIds, c.id);
                      setOpenMenu('none');
                    }}
                    className="flex w-full truncate whitespace-nowrap rounded-lg px-2.5 py-1.5 text-left text-xs text-slate-200 hover:bg-white/6"
                  >
                    {c.name}
                  </button>
                ))
              )}
            </div>
          </div>
        )}
      </div>

      {/* Set Status */}
      <div className="relative shrink-0">
        <button
          type="button"
          onClick={() => setOpenMenu((m) => (m === 'status' ? 'none' : 'status'))}
          className="flex shrink-0 items-center gap-1.5 whitespace-nowrap rounded-lg border border-white/10 bg-[#1A202E] px-2.5 py-1.5 text-xs text-slate-200 hover:border-[#06C8C8]/50"
        >
          <CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-[#06C8C8]" />
          Set Status
        </button>
        {openMenu === 'status' && (
          <div className="absolute bottom-full right-0 mb-2 max-h-64 w-36 overflow-y-auto rounded-xl border border-white/12 bg-[#161B26] p-1.5 shadow-2xl">
            {(['unplayed', 'playing', 'completed', 'dropped'] as CompletionStatus[]).map((st) => (
              <button
                key={st}
                type="button"
                onClick={() => {
                  void bulkUpdateGames({ game_ids: selectedGameIds, completion_status: st });
                  clearSelection();
                  setOpenMenu('none');
                }}
                className="flex w-full whitespace-nowrap rounded-lg px-2.5 py-1.5 text-left text-xs text-slate-200 hover:bg-white/6"
              >
                {STATUS_LABELS[st]}
              </button>
            ))}
          </div>
        )}
      </div>

      <button
        type="button"
        onClick={() => void toggleHideGame(selectedGameIds, true)}
        className="flex shrink-0 items-center gap-1.5 whitespace-nowrap rounded-lg border border-white/10 bg-[#1A202E] px-2.5 py-1.5 text-xs text-slate-200 hover:border-white/25"
      >
        <EyeOff className="h-3.5 w-3.5 shrink-0 text-slate-400" />
        Hide
      </button>

      <button
        type="button"
        onClick={() => {
          requestRemoveGames(selectedGameIds);
          setOpenMenu('none');
        }}
        className="flex shrink-0 items-center gap-1.5 whitespace-nowrap rounded-lg border border-rose-500/30 bg-rose-500/10 px-2.5 py-1.5 text-xs text-rose-300 hover:bg-rose-500/20"
      >
        <Trash2 className="h-3.5 w-3.5 shrink-0" />
        Remove
      </button>

      <button
        type="button"
        onClick={clearSelection}
        className="ml-1 shrink-0 rounded-lg p-1.5 text-slate-400 hover:bg-white/5 hover:text-white"
        aria-label="Clear selection"
      >
        <X className="h-4 w-4" />
      </button>
    </div>
  );
}
