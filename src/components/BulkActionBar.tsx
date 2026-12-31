import { useEffect, useMemo, useRef, useState } from 'react';
import {
  CheckCircle2,
  Eye,
  EyeOff,
  GitMerge,
  Layers,
  type LucideIcon,
  Pencil,
  Search,
  Trash2,
  X,
} from 'lucide-react';
import { useArcusCore } from '../store/ArcusStore';
import type { CompletionStatus } from '../types/arcus';
import { sortSeriesFlatAZ, STATUS_LABELS } from '../lib/format';
import { CollectionPicker, type CollectionPickerItem } from './CollectionPicker';

const COMPLETION_STATUS_OPTIONS: CompletionStatus[] = ['unplayed', 'playing', 'completed'];

const BAR_BTN_BASE =
  'flex shrink-0 items-center gap-1.5 whitespace-nowrap rounded-none px-2.5 py-1.5 text-xs';

function BarButton({
  icon: Icon,
  label,
  tone = 'default',
  onClick,
}: {
  icon: LucideIcon;
  label: string;
  tone?: 'default' | 'primary' | 'muted' | 'danger';
  onClick: () => void;
}) {
  const toneClass =
    tone === 'primary'
      ? 'bg-[#06C8C8] px-3 font-semibold text-[#081214] hover:bg-[#1ADADA]'
      : tone === 'danger'
      ? 'border border-rose-500/30 bg-rose-500/10 text-rose-300 hover:bg-rose-500/20'
      : tone === 'muted'
      ? 'border border-white/10 bg-[#1A202E] text-slate-200 hover:border-white/25'
      : 'border border-white/10 bg-[#1A202E] text-slate-200 hover:border-[#06C8C8]/50';

  const iconClass =
    tone === 'default' ? 'text-[#06C8C8]' : tone === 'muted' ? 'text-slate-400' : '';

  return (
    <button type="button" onClick={onClick} className={`${BAR_BTN_BASE} ${toneClass}`}>
      <Icon className={`h-3.5 w-3.5 shrink-0 ${iconClass}`} />
      {label}
    </button>
  );
}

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
    if (selectedGameIds.length === 0) setOpenMenu('none');
  }, [selectedGameIds.length]);

  useEffect(() => {
    if (openMenu === 'none') return;
    const onMouseDown = (e: MouseEvent) => {
      if (barRef.current?.contains(e.target as Node)) return;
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
      className="arcus-animate-in fixed inset-x-4 bottom-5 z-40 mx-auto flex w-fit max-w-[calc(100vw-2rem)] flex-wrap items-center justify-center gap-2 rounded-none border border-[#06C8C8]/40 bg-[#131722]/96 px-4 py-2.5 shadow-[0_14px_40px_rgba(0,0,0,0.6)] backdrop-blur select-none"
    >
      <span className="mr-1 shrink-0 whitespace-nowrap rounded-none bg-[#06C8C8]/18 px-2.5 py-0.5 text-xs font-semibold text-[#2DD4BF]">
        ({selectedGameIds.length})
      </span>

      <BarButton
        icon={Pencil}
        label={`Edit Selected (${selectedGameIds.length})`}
        tone="primary"
        onClick={() => {
          setActiveModal(
            selectedGameIds.length === 1
              ? { type: 'edit_game', gameId: selectedGameIds[0] }
              : { type: 'bulk_edit_games', gameIds: selectedGameIds }
          );
          setOpenMenu('none');
        }}
      />

      <BarButton
        icon={Search}
        label="Search Metadata"
        onClick={() => {
          setActiveModal({ type: 'bulk_search_metadata', gameIds: selectedGameIds });
          setOpenMenu('none');
        }}
      />

      {selectedGameIds.length >= 2 && (
        <BarButton
          icon={GitMerge}
          label="Merge"
          onClick={() => {
            setActiveModal({ type: 'merge_games', gameIds: selectedGameIds });
            setOpenMenu('none');
          }}
        />
      )}

      <div className="relative shrink-0">
        <BarButton
          icon={Layers}
          label="Add to Collection"
          onClick={() => setOpenMenu((m) => (m === 'series' ? 'none' : 'series'))}
        />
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

      <div className="relative shrink-0">
        <BarButton
          icon={CheckCircle2}
          label="Set Status"
          onClick={() => setOpenMenu((m) => (m === 'status' ? 'none' : 'status'))}
        />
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
                      const ok = await bulkUpdateGames({
                        game_ids: selectedGameIds,
                        completion_status: st,
                      });
                      if (ok) clearSelection();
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

      <BarButton
        icon={allHidden ? Eye : EyeOff}
        label={allHidden ? 'Unhide' : 'Hide'}
        tone="muted"
        onClick={() => void toggleHideGame(selectedGameIds, !allHidden)}
      />

      <BarButton
        icon={Trash2}
        label="Remove"
        tone="danger"
        onClick={() => {
          requestRemoveGames(selectedGameIds);
          setOpenMenu('none');
        }}
      />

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
