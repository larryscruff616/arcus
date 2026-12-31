import { useCallback, useEffect, useRef, useState } from 'react';
import { AlertTriangle, CheckCircle2, Edit3, Loader2, RefreshCw, Trash2 } from 'lucide-react';
import { arcusApi } from '../lib/api';
import { useArcusCore, useArcusToasts } from '../store/ArcusStore';
import type { MissingFileEntry } from '../types/arcus';
import { ModalShell } from './ui/ModalShell';

export function MissingFilesModal({ onClose }: { onClose: () => void }) {
  const { setActiveModal, requestRemoveGames, refreshLibrary, removeConfirm, games } = useArcusCore();
  const { pushToast } = useArcusToasts();

  const [entries, setEntries] = useState<MissingFileEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [removingSourceId, setRemovingSourceId] = useState<string | null>(null);
  const mountedRef = useRef(true);
  const reqIdRef = useRef(0);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const runCheck = useCallback(async () => {
    const reqId = ++reqIdRef.current;
    setLoading(true);
    setError(null);
    try {
      const result = await arcusApi.checkMissingFiles();
      if (!mountedRef.current || reqId !== reqIdRef.current) return;
      setEntries(Array.isArray(result) ? result : []);
    } catch (err) {
      if (!mountedRef.current || reqId !== reqIdRef.current) return;
      setError(err instanceof Error ? err.message : String(err));
      setEntries([]);
    } finally {
      if (mountedRef.current && reqId === reqIdRef.current) setLoading(false);
    }
  }, []);

  useEffect(() => {
    void runCheck();
  }, [runCheck]);

  // Prune rows whose source has already been removed from the library.
  useEffect(() => {
    if (loading) return;
    const sourceIdSet = new Set(games.flatMap((g) => (g.sources ?? []).map((s) => s.id)));
    setEntries((prev) => prev.filter((entry) => sourceIdSet.has(entry.source_id)));
  }, [games, loading]);

  const handleRemoveEntry = async (entry: MissingFileEntry) => {
    if (removingSourceId !== null) return;
    const game = games.find((g) => g.id === entry.game_id);
    const sources = game?.sources ?? [];
    if (!game || !sources.some((s) => s.id === entry.source_id)) {
      pushToast('This game source is no longer in your library.', 'info');
      setEntries((prev) => prev.filter((item) => item.source_id !== entry.source_id));
      return;
    }
    if (sources.length <= 1) {
      requestRemoveGames([entry.game_id]);
      return;
    }
    setRemovingSourceId(entry.source_id);
    try {
      await arcusApi.unlinkGameSource(entry.source_id);
      if (mountedRef.current) {
        setEntries((prev) => prev.filter((item) => item.source_id !== entry.source_id));
      }
      pushToast(`Removed broken source from "${entry.game_title}".`, 'success');
      await refreshLibrary();
    } catch (err) {
      pushToast(`Failed to remove source: ${err instanceof Error ? err.message : String(err)}`, 'error');
    } finally {
      if (mountedRef.current) setRemovingSourceId(null);
    }
  };

  return (
    <ModalShell
      onClose={onClose}
      maxWidthClass="max-w-4xl"
      maxHeightClass="max-h-[85vh]"
      panelClassName="bg-[#0E1015]"
      headerClassName="border-white/8 bg-[#131722]"
      footerClassName="justify-between border-white/8 bg-[#131722]"
      bodyClassName="min-h-[220px] overflow-y-auto p-4"
      canClose={removingSourceId === null}
      disableEscape={removeConfirm !== null}
      icon={<AlertTriangle className="h-3.5 w-3.5 text-amber-400" />}
      title={
        <span className="flex items-center gap-2">
          Missing Files Checker
          {!loading && !error && (
            <span className="rounded-none border border-white/10 bg-[#0E1015] px-2 py-0.5 text-[10px] font-medium text-slate-300">
              {entries.length} {entries.length === 1 ? 'issue' : 'issues'}
            </span>
          )}
        </span>
      }
      headerExtra={
        <button
          type="button"
          disabled={loading}
          onClick={() => void runCheck()}
          className="inline-flex items-center gap-1.5 rounded-none border border-white/10 bg-[#161B26] px-2.5 py-1 text-[11px] font-medium text-slate-200 transition-colors hover:border-[#06C8C8]/50 hover:text-white disabled:opacity-50"
        >
          <RefreshCw className={`h-3 w-3 ${loading ? 'animate-spin' : ''}`} />
          Re-check
        </button>
      }
      footer={
        <>
          <span className="text-[11px] text-slate-400">
            Arcus never deletes files from disk when removing entries.
          </span>
          <button
            type="button"
            onClick={onClose}
            className="rounded-none border border-white/10 bg-[#161B26] px-3 py-1 text-[12px] font-medium text-slate-200 transition-colors hover:bg-white/6 hover:text-white"
          >
            Close
          </button>
        </>
      }
    >
      {loading ? (
        <div className="flex h-48 flex-col items-center justify-center gap-2 text-[12px] text-slate-400">
          <Loader2 className="h-5 w-5 animate-spin text-[#06C8C8]" />
          Checking installed executables and ROM paths...
        </div>
      ) : error ? (
        <div className="flex h-48 flex-col items-center justify-center gap-2 px-4 text-center">
          <p className="text-[12px] font-medium text-rose-400">Check failed</p>
          <p className="text-[11px] text-slate-400">{error}</p>
        </div>
      ) : entries.length === 0 ? (
        <div className="flex h-48 flex-col items-center justify-center gap-2 text-center">
          <CheckCircle2 className="h-6 w-6 text-[#06C8C8]" />
          <p className="text-[13px] font-semibold text-slate-100">All game files look good.</p>
          <p className="text-[11px] text-slate-400">
            No missing executables or broken ROM paths were detected.
          </p>
        </div>
      ) : (
        <div className="overflow-x-auto border border-white/10 bg-[#131722]">
          <table className="w-full border-collapse text-left text-[12px]">
            <thead>
              <tr className="border-b border-white/10 bg-[#161B26] text-[10px] font-semibold tracking-wider text-slate-400 uppercase">
                <th className="px-3 py-2">Game</th>
                <th className="px-3 py-2">Source</th>
                <th className="px-3 py-2">Platform</th>
                <th className="px-3 py-2">Missing Path</th>
                <th className="px-3 py-2 text-right">Actions</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-white/[0.06]">
              {entries.map((entry) => (
                <tr key={entry.source_id} className="transition-colors hover:bg-white/[0.03]">
                  <td className="px-3 py-2 font-medium text-slate-100">{entry.game_title}</td>
                  <td className="px-3 py-2 text-[11px] whitespace-nowrap text-slate-300 uppercase">
                    {entry.source_type}
                  </td>
                  <td className="px-3 py-2 whitespace-nowrap">
                    <span className="rounded-none border border-white/10 bg-[#0E1015] px-1.5 py-0.5 text-[10px] text-slate-300">
                      {entry.platform}
                    </span>
                  </td>
                  <td
                    className="max-w-[300px] truncate px-3 py-2 font-mono text-[11px] text-rose-300/90"
                    title={entry.executable_path}
                  >
                    {entry.executable_path}
                  </td>
                  <td className="px-3 py-2 text-right whitespace-nowrap">
                    <div className="inline-flex items-center gap-1.5">
                      <button
                        type="button"
                        onClick={() => setActiveModal({ type: 'edit_game', gameId: entry.game_id })}
                        className="inline-flex items-center gap-1 rounded-none border border-white/10 bg-[#161B26] px-2 py-1 text-[11px] font-medium text-slate-200 transition-colors hover:border-[#06C8C8]/50 hover:text-white"
                      >
                        <Edit3 className="h-3 w-3" />
                        Edit Game
                      </button>
                      <button
                        type="button"
                        disabled={removingSourceId !== null}
                        onClick={() => void handleRemoveEntry(entry)}
                        className="inline-flex items-center gap-1 rounded-none border border-rose-500/35 bg-rose-500/10 px-2 py-1 text-[11px] font-medium text-rose-300 transition-colors hover:bg-rose-500/20 disabled:opacity-50"
                      >
                        {removingSourceId === entry.source_id ? (
                          <Loader2 className="h-3 w-3 animate-spin" />
                        ) : (
                          <Trash2 className="h-3 w-3" />
                        )}
                        Remove
                      </button>
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </ModalShell>
  );
}
