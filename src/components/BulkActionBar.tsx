import { useState } from 'react';
import {
  CheckCircle2,
  EyeOff,
  FolderKanban,
  Layers,
  Trash2,
  X,
} from 'lucide-react';
import { useArcus } from '../store/ArcusStore';
import type { CompletionStatus } from '../types/arcus';
import { STATUS_LABELS } from '../lib/format';

export function BulkActionBar() {
  const {
    selectedGameIds,
    clearSelection,
    series,
    categories,
    moveGamesToSeries,
    addGamesToCategory,
    setGameStatus,
    toggleHideGame,
    removeOrBlacklistGames,
  } = useArcus();

  const [openMenu, setOpenMenu] = useState<'none' | 'series' | 'category' | 'status'>('none');

  if (selectedGameIds.length < 2) return null;

  return (
    <div className="arcus-animate-in fixed bottom-5 left-1/2 z-40 flex -translate-x-1/2 items-center gap-2 rounded-2xl border border-[#06C8C8]/40 bg-[#131722]/96 px-4 py-2.5 shadow-[0_14px_40px_rgba(0,0,0,0.6)] backdrop-blur">
      <span className="mr-1 rounded-full bg-[#06C8C8]/18 px-2.5 py-0.5 text-xs font-semibold text-[#2DD4BF]">
        {selectedGameIds.length} selected
      </span>

      {/* Move to Series */}
      <div className="relative">
        <button
          type="button"
          onClick={() => setOpenMenu((m) => (m === 'series' ? 'none' : 'series'))}
          className="flex items-center gap-1.5 rounded-lg border border-white/10 bg-[#1A202E] px-2.5 py-1.5 text-xs text-slate-200 hover:border-[#06C8C8]/50"
        >
          <Layers className="h-3.5 w-3.5 text-[#06C8C8]" />
          Move to Series
        </button>
        {openMenu === 'series' && (
          <div className="absolute bottom-full left-0 mb-2 w-48 rounded-xl border border-white/12 bg-[#161B26] p-1.5 shadow-2xl">
            <button
              type="button"
              onClick={() => {
                moveGamesToSeries(selectedGameIds, null);
                setOpenMenu('none');
              }}
              className="flex w-full rounded-lg px-2.5 py-1.5 text-left text-xs text-slate-300 hover:bg-white/6"
            >
              None / Standalone
            </button>
            {series.map((s) => (
              <button
                key={s.id}
                type="button"
                onClick={() => {
                  moveGamesToSeries(selectedGameIds, s.id);
                  setOpenMenu('none');
                }}
                className="flex w-full truncate rounded-lg px-2.5 py-1.5 text-left text-xs text-slate-200 hover:bg-white/6"
              >
                {s.parent_series_id ? `↳ ${s.name}` : s.name}
              </button>
            ))}
          </div>
        )}
      </div>

      {/* Add to Category */}
      <div className="relative">
        <button
          type="button"
          onClick={() => setOpenMenu((m) => (m === 'category' ? 'none' : 'category'))}
          className="flex items-center gap-1.5 rounded-lg border border-white/10 bg-[#1A202E] px-2.5 py-1.5 text-xs text-slate-200 hover:border-[#06C8C8]/50"
        >
          <FolderKanban className="h-3.5 w-3.5 text-[#06C8C8]" />
          Add to Category
        </button>
        {openMenu === 'category' && (
          <div className="absolute bottom-full left-0 mb-2 w-44 rounded-xl border border-white/12 bg-[#161B26] p-1.5 shadow-2xl">
            {categories.map((c) => (
              <button
                key={c.id}
                type="button"
                onClick={() => {
                  addGamesToCategory(selectedGameIds, c.id);
                  setOpenMenu('none');
                }}
                className="flex w-full truncate rounded-lg px-2.5 py-1.5 text-left text-xs text-slate-200 hover:bg-white/6"
              >
                {c.name}
              </button>
            ))}
          </div>
        )}
      </div>

      {/* Set Status */}
      <div className="relative">
        <button
          type="button"
          onClick={() => setOpenMenu((m) => (m === 'status' ? 'none' : 'status'))}
          className="flex items-center gap-1.5 rounded-lg border border-white/10 bg-[#1A202E] px-2.5 py-1.5 text-xs text-slate-200 hover:border-[#06C8C8]/50"
        >
          <CheckCircle2 className="h-3.5 w-3.5 text-[#06C8C8]" />
          Set Status
        </button>
        {openMenu === 'status' && (
          <div className="absolute bottom-full left-0 mb-2 w-36 rounded-xl border border-white/12 bg-[#161B26] p-1.5 shadow-2xl">
            {(['unplayed', 'playing', 'completed', 'dropped'] as CompletionStatus[]).map((st) => (
              <button
                key={st}
                type="button"
                onClick={() => {
                  selectedGameIds.forEach((id) => setGameStatus(id, st));
                  clearSelection();
                  setOpenMenu('none');
                }}
                className="flex w-full rounded-lg px-2.5 py-1.5 text-left text-xs text-slate-200 hover:bg-white/6"
              >
                {STATUS_LABELS[st]}
              </button>
            ))}
          </div>
        )}
      </div>

      <button
        type="button"
        onClick={() => toggleHideGame(selectedGameIds, true)}
        className="flex items-center gap-1.5 rounded-lg border border-white/10 bg-[#1A202E] px-2.5 py-1.5 text-xs text-slate-200 hover:border-white/25"
      >
        <EyeOff className="h-3.5 w-3.5 text-slate-400" />
        Hide
      </button>

      <button
        type="button"
        onClick={() => removeOrBlacklistGames(selectedGameIds, true)}
        className="flex items-center gap-1.5 rounded-lg border border-rose-500/30 bg-rose-500/10 px-2.5 py-1.5 text-xs text-rose-300 hover:bg-rose-500/20"
      >
        <Trash2 className="h-3.5 w-3.5" />
        Remove / Blacklist
      </button>

      <button
        type="button"
        onClick={clearSelection}
        className="ml-1 rounded-lg p-1.5 text-slate-400 hover:bg-white/5 hover:text-white"
        aria-label="Clear selection"
      >
        <X className="h-4 w-4" />
      </button>
    </div>
  );
}
