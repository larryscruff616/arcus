import { useEffect, useMemo, useRef, useState } from 'react';
import {
  CheckCircle2,
  Eye,
  EyeOff,
  GitMerge,
  Layers,
  Pencil,
  Search,
  Trash2,
  X,
} from 'lucide-react';
import { useArcusCore } from '../store/ArcusStore';
import type { CompletionStatus } from '../types/arcus';
import { sortSeriesFlatAZ, STATUS_LABELS } from '../lib/format';
import { CollectionPicker, type CollectionPickerItem } from './CollectionPicker';

const COMPLETION_STATUS_OPTIONS: CompletionStatus[] = [
  'unplayed',
  'playing',
  'completed',
];

export function BulkActionBar() {
  const {
    games,
    selectedKeys,
    selectedGameIds,
    clearSelection,
    series,
    createSeries,
    moveGamesToSeries,
    bulkUpdateGames,
    toggleHideGame,
    requestRemoveGames,
    setActiveModal,
  } = useArcusCore();

  const [openMenu, setOpenMenu] = useState<'none' | 'series' | 'status'>('none');
  const barRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (selectedGameIds.length === 0) {
      setOpenMenu('none');
    }
  }, [selectedGameIds.length]);

  useEffect(() => {
    if (openMenu === 'none') return;
    const onMouseDown = (e: MouseEvent) => {
      if (barRef.current && barRef.current.contains(e.target as Node)) return;
      setOpenMenu('none');
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        setOpenMenu('none');
      }
    };
    document.addEventListener('mousedown', onMouseDown);
    window.addEventListener('keydown', onKey, true);
    return () => {
      document.removeEventListener('mousedown', onMouseDown);
      window.removeEventListener('keydown', onKey, true);
    };
  }, [openMenu]);

  const allHidden = useMemo(() => {
    if (selectedGameIds.length === 0) return false;
    const byId = new Map(games.map((g) => [g.id, g]));
    return selectedGameIds.every((id) => Boolean(byId.get(id)?.is_hidden));
  }, [games, selectedGameIds]);

  const seriesItems = useMemo<CollectionPickerItem[]>(() => {
    const sorted = sortSeriesFlatAZ(series);
    const byId = new Map(series.map((s) => [s.id, s]));
    return sorted.map((s) => ({
      id: s.id,
      label: s.name,
      isSub: Boolean(s.parent_series_id),
      parentLabel: s.parent_series_id ? byId.get(s.parent_series_id)?.name : undefined,
    }));
  }, [series]);

  if (selectedKeys.length === 0 || selectedGameIds.length === 0) return null;

  return (
    <div
      ref={barRef}
      data-bulk-action-bar="true"
      className="arcus-animate-in fixed bottom-5 left-1/2 z-40 flex max-w-[calc(100vw-2rem)] -translate-x-1/2 flex-nowrap items-center gap-2 rounded-none border border-[#06C8C8]/40 bg-[#131722]/96 px-4 py-2.5 shadow-[0_14px_40px_rgba(0,0,0,0.6)] backdrop-blur select-none"
    >
      <span className="mr-1 shrink-0 whitespace-nowrap rounded-none bg-[#06C8C8]/18 px-2.5 py-0.5 text-xs font-semibold text-[#2DD4BF]">
        ({selectedGameIds.length})
      </span>

      <button
        type="button"
        onClick={() => {
          if (selectedGameIds.length === 1) {
            setActiveModal({ type: 'edit_game', gameId: selectedGameIds[0] });
          } else {
            setActiveModal({ type: 'bulk_edit_games', gameIds: selectedGameIds });
          }
          setOpenMenu('none');
        }}
        className="flex shrink-0 items-center gap-1.5 whitespace-nowrap rounded-none bg-[#06C8C8] px-3 py-1.5 text-xs font-semibold text-[#081214] hover:bg-[#1ADADA]"
      >
        <Pencil className="h-3.5 w-3.5 shrink-0" />
        Edit Selected ({selectedGameIds.length})
      </button>

      <button
        type="button"
        onClick={() => {
          setActiveModal({ type: 'bulk_search_metadata', gameIds: selectedGameIds });
          setOpenMenu('none');
        }}
        className="flex shrink-0 items-center gap-1.5 whitespace-nowrap rounded-none border border-white/10 bg-[#1A202E] px-2.5 py-1.5 text-xs text-slate-200 hover:border-[#06C8C8]/50"
      >
        <Search className="h-3.5 w-3.5 shrink-0 text-[#06C8C8]" />
        Search Metadata
      </button>

      {selectedGameIds.length >= 2 && (
        <button
          type="button"
          onClick={() => {
            setActiveModal({ type: 'merge_games', gameIds: selectedGameIds });
            setOpenMenu('none');
          }}
          className="flex shrink-0 items-center gap-1.5 whitespace-nowrap rounded-none border border-white/10 bg-[#1A202E] px-2.5 py-1.5 text-xs text-slate-200 hover:border-[#06C8C8]/50"
        >
          <GitMerge className="h-3.5 w-3.5 shrink-0 text-[#06C8C8]" />
          Merge
        </button>
      )}

      {/* Add to Collection */}
      <div className="relative shrink-0">
        <button
          type="button"
          onClick={() => setOpenMenu((m) => (m === 'series' ? 'none' : 'series'))}
          className="flex shrink-0 items-center gap-1.5 whitespace-nowrap rounded-none border border-white/10 bg-[#1A202E] px-2.5 py-1.5 text-xs text-slate-200 hover:border-[#06C8C8]/50"
        >
          <Layers className="h-3.5 w-3.5 shrink-0 text-[#06C8C8]" />
          Add to Collection
        </button>
        {openMenu === 'series' && (
          <div className="absolute bottom-full left-0 mb-2">
            <CollectionPicker
              items={seriesItems}
              placeholder="Search or create collection..."
              showStandalone
              standaloneLabel="None / Standalone"
              onSelectStandalone={() => {
                void moveGamesToSeries(selectedGameIds, null);
                setOpenMenu('none');
              }}
              onSelect={(seriesId) => {
                void moveGamesToSeries(selectedGameIds, seriesId);
                setOpenMenu('none');
              }}
              onCreate={async (name) => {
                const created = await createSeries(name, null);
                if (created) {
                  void moveGamesToSeries(selectedGameIds, created.id);
                  setOpenMenu('none');
                }
              }}
              emptyLabel="No collections yet"
              autoFocusSearch
              className="w-60"
            />
          </div>
        )}
      </div>

      {/* Set Status */}
      <div className="relative shrink-0">
        <button
          type="button"
          onClick={() => setOpenMenu((m) => (m === 'status' ? 'none' : 'status'))}
          className="flex shrink-0 items-center gap-1.5 whitespace-nowrap rounded-none border border-white/10 bg-[#1A202E] px-2.5 py-1.5 text-xs text-slate-200 hover:border-[#06C8C8]/50"
        >
          <CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-[#06C8C8]" />
          Set Status
        </button>
        {openMenu === 'status' && (
          <div className="absolute bottom-full right-0 mb-2 max-h-64 w-36 overflow-y-auto rounded-none border border-white/12 bg-[#161B26] p-1.5 shadow-2xl">
            {COMPLETION_STATUS_OPTIONS.map((st) => (
              <button
                key={st}
                type="button"
                onClick={() => {
                  setOpenMenu('none');
                  void (async () => {
                    try {
                      const ok: unknown = await bulkUpdateGames({
                        game_ids: selectedGameIds,
                        completion_status: st,
                      });
                      if (ok !== false) {
                        clearSelection();
                      }
                    } catch {
                      // Store surfaces the error toast.
                    }
                  })();
                }}
                className="flex w-full whitespace-nowrap rounded-none px-2.5 py-1.5 text-left text-xs text-slate-200 hover:bg-white/6"
              >
                {STATUS_LABELS[st]}
              </button>
            ))}
          </div>
        )}
      </div>

      <button
        type="button"
        onClick={() => void toggleHideGame(selectedGameIds, !allHidden)}
        className="flex shrink-0 items-center gap-1.5 whitespace-nowrap rounded-none border border-white/10 bg-[#1A202E] px-2.5 py-1.5 text-xs text-slate-200 hover:border-white/25"
      >
        {allHidden ? (
          <Eye className="h-3.5 w-3.5 shrink-0 text-slate-400" />
        ) : (
          <EyeOff className="h-3.5 w-3.5 shrink-0 text-slate-400" />
        )}
        {allHidden ? 'Unhide' : 'Hide'}
      </button>

      <button
        type="button"
        onClick={() => {
          requestRemoveGames(selectedGameIds);
          setOpenMenu('none');
        }}
        className="flex shrink-0 items-center gap-1.5 whitespace-nowrap rounded-none border border-rose-500/30 bg-rose-500/10 px-2.5 py-1.5 text-xs text-rose-300 hover:bg-rose-500/20"
      >
        <Trash2 className="h-3.5 w-3.5 shrink-0" />
        Remove
      </button>

      <button
        type="button"
        onClick={clearSelection}
        className="ml-1 shrink-0 rounded-none p-1.5 text-slate-400 hover:bg-white/5 hover:text-white"
        aria-label="Clear selection"
      >
        <X className="h-4 w-4" />
      </button>
    </div>
  );
}
