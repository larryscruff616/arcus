import { useCallback, useEffect, useRef, useState } from 'react';
import { AlertTriangle, CheckCircle2, Edit3, Loader2, RefreshCw, Trash2, X } from 'lucide-react';
import { arcusApi } from '../lib/api';
import { useArcusCore, useArcusToasts } from '../store/ArcusStore';
import type { MissingFileEntry } from '../types/arcus';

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
      const message = err instanceof Error ? err.message : String(err);
      setError(message);
      setEntries([]);
    } finally {
      if (mountedRef.current && reqId === reqIdRef.current) {
        setLoading(false);
      }
    }
  }, []);

  useEffect(() => {
    void runCheck();
  }, [runCheck]);

  // Prune rows whose source has already been removed from the library.
  useEffect(() => {
    if (loading) return;
    const sourceIdSet = new Set<string>();
    for (const game of games) {
      for (const src of game.sources ?? []) {
        sourceIdSet.add(src.id);
      }
    }
    setEntries((prev) => prev.filter((entry) => sourceIdSet.has(entry.source_id)));
  }, [games, loading]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (removeConfirm !== null || removingSourceId !== null) return;
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [onClose, removeConfirm, removingSourceId]);

  const handleEditGame = (gameId: string) => {
    setActiveModal({ type: 'edit_game', gameId });
  };

  const handleRemoveEntry = async (entry: MissingFileEntry) => {
    if (removingSourceId !== null) return;
    const game = games.find((g) => g.id === entry.game_id);
    const sources = game?.sources ?? [];
    const exists = Boolean(game && sources.some((s) => s.id === entry.source_id));
    if (!exists) {
      pushToast('This game source is no longer in your library.', 'info');
      setEntries((prev) => prev.filter((item) => item.source_id !== entry.source_id));
      return;
    }
    if (sources.length > 1) {
      setRemovingSourceId(entry.source_id);
      try {
        await arcusApi.unlinkGameSource(entry.source_id);
        if (mountedRef.current) {
          setEntries((prev) => prev.filter((item) => item.source_id !== entry.source_id));
        }
        pushToast(`Removed broken source from "${entry.game_title}".`, 'success');
        await refreshLibrary();
      } catch (err) {
        const message = err instanceof Error ? err.message : String(err);
        pushToast(`Failed to remove source: ${message}`, 'error');
      } finally {
        if (mountedRef.current) {
          setRemovingSourceId(null);
        }
      }
      return;
    }
    requestRemoveGames([entry.game_id]);
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm"
      onContextMenu={(e) => e.preventDefault()}
      onWheel={(e) => e.stopPropagation()}
    >
      <div
        className="arcus-animate-in flex max-h-[85vh] w-full max-w-4xl flex-col overflow-hidden rounded-none border border-white/12 bg-[#0E1015] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header */}
        <div className="flex shrink-0 items-center justify-between border-b border-white/8 bg-[#131722] px-4 py-2.5">
          <div className="flex items-center gap-2">
            <AlertTriangle className="h-3.5 w-3.5 text-amber-400" />
            <h2 className="text-[13px] font-semibold text-slate-100">
              Missing Files Checker
            </h2>
            {!loading && !error && (
              <span className="rounded-none border border-white/10 bg-[#0E1015] px-2 py-0.5 text-[10px] font-medium text-slate-300">
                {entries.length} {entries.length === 1 ? 'issue' : 'issues'}
              </span>
            )}
          </div>
          <div className="flex items-center gap-2">
            <button
              type="button"
              disabled={loading}
              onClick={() => void runCheck()}
              className="inline-flex items-center gap-1.5 rounded-none border border-white/10 bg-[#161B26] px-2.5 py-1 text-[11px] font-medium text-slate-200 transition-colors hover:border-[#06C8C8]/50 hover:text-white disabled:opacity-50"
            >
              <RefreshCw className={`h-3 w-3 ${loading ? 'animate-spin' : ''}`} />
              Re-check
            </button>
            <button
              type="button"
              onClick={onClose}
              className="rounded-none p-1 text-slate-400 transition-colors hover:bg-white/6 hover:text-slate-100"
              aria-label="Close"
            >
              <X className="h-4 w-4" />
            </button>
          </div>
        </div>

        {/* Body */}
        <div className="min-h-[220px] flex-1 overflow-y-auto p-4">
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
              <p className="text-[13px] font-semibold text-slate-100">
                All game files look good.
              </p>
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
                    <tr
                      key={entry.source_id}
                      className="transition-colors hover:bg-white/[0.03]"
                    >
                      <td className="px-3 py-2 font-medium text-slate-100">
                        {entry.game_title}
                      </td>
                      <td className="px-3 py-2 whitespace-nowrap text-slate-300 uppercase text-[11px]">
                        {entry.source_type}
                      </td>
                      <td className="px-3 py-2 whitespace-nowrap">
                        <span className="rounded-none border border-white/10 bg-[#0E1015] px-1.5 py-0.5 text-[10px] text-slate-300">
                          {entry.platform}
                        </span>
                      </td>
                      <td className="max-w-[300px] truncate px-3 py-2 font-mono text-[11px] text-rose-300/90" title={entry.executable_path}>
                        {entry.executable_path}
                      </td>
                      <td className="px-3 py-2 whitespace-nowrap text-right">
                        <div className="inline-flex items-center gap-1.5">
                          <button
                            type="button"
                            onClick={() => handleEditGame(entry.game_id)}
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
        </div>

        {/* Footer */}
        <div className="flex shrink-0 items-center justify-between border-t border-white/8 bg-[#131722] px-4 py-2.5">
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
        </div>
      </div>
    </div>
  );
}
