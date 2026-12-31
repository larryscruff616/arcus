import { Trash2 } from 'lucide-react';
import { useArcus } from '../store/ArcusStore';
import { ModalShell } from './ui/ModalShell';

export function RemoveConfirmModal() {
  const { games, removeConfirm, closeRemoveConfirm, removeOrBlacklistGames } = useArcus();
  if (!removeConfirm || removeConfirm.gameIds.length === 0) return null;

  const ids = removeConfirm.gameIds;
  const matchingGames = games.filter((g) => ids.includes(g.id));
  const isSingle = ids.length === 1;
  const singleTitle = matchingGames[0]?.title ?? 'this game';
  const heading = isSingle ? `Remove "${singleTitle}"?` : `Remove ${ids.length} games?`;

  const handleAction = (blacklist: boolean) => {
    void removeOrBlacklistGames(ids, blacklist);
    closeRemoveConfirm();
  };

  return (
    <ModalShell
      onClose={closeRemoveConfirm}
      zIndexClass="z-[70]"
      maxWidthClass="max-w-md"
      panelClassName="bg-[#131722]"
      headerClassName="border-b-0 pb-0"
      footerClassName="border-t-0 bg-transparent pt-2"
      icon={
        <div className="flex h-8 w-8 items-center justify-center rounded-none border border-rose-500/30 bg-rose-500/10 text-rose-400">
          <Trash2 className="h-4 w-4" />
        </div>
      }
      title={heading}
      footer={
        <>
          <button
            type="button"
            onClick={closeRemoveConfirm}
            className="rounded-none border border-white/10 bg-[#1A202E] px-3 py-1 text-[12px] font-medium text-slate-200 transition-colors hover:border-white/25 hover:text-white"
          >
            Cancel
          </button>
          <button
            type="button"
            onClick={() => handleAction(false)}
            className="rounded-none border border-white/12 bg-[#1F2738] px-3 py-1 text-[12px] font-semibold text-slate-100 transition-colors hover:bg-[#283248]"
          >
            Remove
          </button>
          <button
            type="button"
            onClick={() => handleAction(true)}
            className="rounded-none border border-rose-500/40 bg-rose-500/20 px-3 py-1 text-[12px] font-semibold text-rose-200 transition-colors hover:bg-rose-500/30"
          >
            Blacklist
          </button>
        </>
      }
    >
      <div className="space-y-2.5 px-4 py-3 text-[12px] leading-relaxed text-slate-300">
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
    </ModalShell>
  );
}
