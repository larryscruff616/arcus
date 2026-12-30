import { useEffect } from 'react';
import { Trash2, X } from 'lucide-react';
import { useArcus } from '../store/ArcusStore';

export function RemoveConfirmModal() {
  const { games, removeConfirm, closeRemoveConfirm, removeOrBlacklistGames } = useArcus();

  useEffect(() => {
    if (!removeConfirm || removeConfirm.gameIds.length === 0) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        e.stopImmediatePropagation();
        closeRemoveConfirm();
      }
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [removeConfirm, closeRemoveConfirm]);

  if (!removeConfirm || removeConfirm.gameIds.length === 0) return null;

  const ids = removeConfirm.gameIds;
  const matchingGames = games.filter((g) => ids.includes(g.id));
  const isSingle = ids.length === 1;
  const singleTitle = matchingGames[0]?.title ?? 'this game';

  const heading = isSingle ? `Remove "${singleTitle}"?` : `Remove ${ids.length} games?`;

  return (
    <div
      className="fixed inset-0 z-[70] flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm"
      onContextMenu={(e) => e.preventDefault()}
      onWheel={(e) => e.stopPropagation()}
      role="dialog"
      aria-modal="true"
      aria-labelledby="remove-confirm-title"
    >
      <div
        className="arcus-animate-in w-full max-w-md rounded-none border border-white/12 bg-[#131722] p-4 shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-start justify-between gap-2.5">
          <div className="flex items-center gap-2.5">
            <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-none border border-rose-500/30 bg-rose-500/10 text-rose-400">
              <Trash2 className="h-4 w-4" />
            </div>
            <h2
              id="remove-confirm-title"
              className="text-[13px] font-semibold leading-snug text-slate-100"
            >
              {heading}
            </h2>
          </div>
          <button
            type="button"
            onClick={closeRemoveConfirm}
            className="rounded-none p-1 text-slate-400 transition-colors hover:bg-white/6 hover:text-white"
            aria-label="Close"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="mt-3 space-y-2.5 text-[12px] leading-relaxed text-slate-300">
          <p className="rounded-none border border-[#06C8C8]/25 bg-[#06C8C8]/8 px-3 py-1.5 font-medium text-[#5EEAD4]">
            Arcus will never delete game files or ROMs from your disk.
          </p>
          <p>
            <strong className="text-slate-100">Remove</strong> takes{' '}
            {isSingle ? 'this game' : 'these games'} out of your Arcus library.{' '}
            {isSingle ? 'It' : 'They'} will re-appear on the next sync.
          </p>
          <p>
            <strong className="text-slate-100">Blacklist</strong> removes{' '}
            {isSingle ? 'it' : 'them'} and prevents future syncs from re-importing{' '}
            {isSingle ? 'it' : 'them'}. You can restore blacklisted items anytime in{' '}
            <span className="text-slate-100">Settings → Data → Blacklist</span>.
          </p>
        </div>

        <div className="mt-4 flex flex-wrap items-center justify-end gap-2">
          <button
            type="button"
            onClick={closeRemoveConfirm}
            className="rounded-none border border-white/10 bg-[#1A202E] px-3 py-1 text-[12px] font-medium text-slate-200 transition-colors hover:border-white/25 hover:text-white"
          >
            Cancel
          </button>
          <button
            type="button"
            onClick={() => {
              void removeOrBlacklistGames(ids, false);
              closeRemoveConfirm();
            }}
            className="rounded-none border border-white/12 bg-[#1F2738] px-3 py-1 text-[12px] font-semibold text-slate-100 transition-colors hover:bg-[#283248]"
          >
            Remove
          </button>
          <button
            type="button"
            onClick={() => {
              void removeOrBlacklistGames(ids, true);
              closeRemoveConfirm();
            }}
            className="rounded-none border border-rose-500/40 bg-rose-500/20 px-3 py-1 text-[12px] font-semibold text-rose-200 transition-colors hover:bg-rose-500/30"
          >
            Blacklist
          </button>
        </div>
      </div>
    </div>
  );
}
