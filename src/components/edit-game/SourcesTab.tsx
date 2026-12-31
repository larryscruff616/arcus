import type { Dispatch, MutableRefObject, SetStateAction } from 'react';
import { Split } from 'lucide-react';
import { arcusApi } from '../../lib/api';
import { LAUNCHER_LABELS } from '../../lib/format';
import type { Emulator, Game } from '../../types/arcus';
import { StoreIcon } from '../StoreIcons';

const SELECT_CLS =
  'min-w-0 max-w-[320px] rounded-none border border-white/10 bg-[#0E1015] px-2 py-0.5 text-[11px] text-slate-200 outline-none focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50';

interface SourcesTabProps {
  singleGame: Game;
  emulators: Emulator[];
  updatingSourceIds: Record<string, boolean>;
  setUpdatingSourceIds: Dispatch<SetStateAction<Record<string, boolean>>>;
  splittingSourceId: string | null;
  setSplittingSourceId: (id: string | null) => void;
  splittingSourceIdRef: MutableRefObject<string | null>;
  dirtySourceLabelIdsRef: MutableRefObject<Set<string>>;
  sourceLabelDrafts: Record<string, string>;
  setSourceLabelDrafts: Dispatch<SetStateAction<Record<string, string>>>;
  sourceLabelDraftsRef: MutableRefObject<Record<string, string>>;
  splitGameSource: (sourceId: string) => Promise<string | null>;
  refreshLibrary: () => Promise<void>;
  pushToast: (message: string, variant?: 'success' | 'error' | 'info') => void;
}

export function SourcesTab({
  singleGame,
  emulators,
  updatingSourceIds,
  setUpdatingSourceIds,
  splittingSourceId,
  setSplittingSourceId,
  splittingSourceIdRef,
  dirtySourceLabelIdsRef,
  sourceLabelDrafts,
  setSourceLabelDrafts,
  sourceLabelDraftsRef,
  splitGameSource,
  refreshLibrary,
  pushToast,
}: SourcesTabProps) {
  const sources = singleGame.sources ?? [];

  const patchSource = async (
    srcId: string,
    patch: Parameters<typeof arcusApi.patchGameSource>[1],
    errorLabel: string,
    opts?: { successToast?: string; onError?: () => void; onAfterPatch?: () => void }
  ) => {
    setUpdatingSourceIds((prev) => ({ ...prev, [srcId]: true }));
    try {
      await arcusApi.patchGameSource(srcId, patch);
      opts?.onAfterPatch?.();
      await refreshLibrary();
      if (opts?.successToast) pushToast(opts.successToast, 'success');
    } catch (err) {
      opts?.onError?.();
      pushToast(`Failed to update ${errorLabel}: ${String(err)}`, 'error');
    } finally {
      setUpdatingSourceIds((prev) => ({ ...prev, [srcId]: false }));
    }
  };

  return (
    <div className="space-y-2.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p className="text-[12px] text-slate-400">
          Linked launcher editions and ROM paths for this game.
        </p>
        <span className="text-[11px] text-slate-500">Changes on this tab save immediately.</span>
      </div>

      {sources.length === 0 ? (
        <p className="rounded-none border border-dashed border-white/10 p-4 text-center text-[12px] text-slate-500">
          No sources linked to this game.
        </p>
      ) : (
        sources.map((src) => {
          const isSrcBusy = Boolean(updatingSourceIds[src.id]);
          const selectedEmulator = emulators.find((e) => e.id === src.emulator_id);
          const platforms = selectedEmulator?.platforms ?? [];
          const paths = [
            ['EXE', src.executable_path],
            ['ROM', src.rom_path],
            ['DIR', src.install_dir],
            ['URI', src.launch_uri],
          ].filter(([, v]) => Boolean(v));

          return (
            <div
              key={src.id}
              aria-busy={isSrcBusy}
              className="rounded-none border border-white/[0.08] bg-[#131722] p-3"
            >
              <div className="flex items-center justify-between">
                <div className="flex items-center gap-2">
                  <StoreIcon store={src.launcher_type} className="h-4 w-4 text-[#06C8C8]" />
                  <span className="text-[13px] font-semibold text-slate-100">
                    {LAUNCHER_LABELS[src.launcher_type]}
                  </span>
                  <span className="rounded-none bg-white/5 px-2 py-0.5 text-[10px] text-slate-300">
                    {src.platform_label}
                  </span>
                </div>
                <span
                  className={`rounded-none px-2 py-0.5 text-[10px] font-semibold ${
                    src.is_installed
                      ? 'border border-[#06C8C8]/40 bg-[#06C8C8]/14 text-[#2DD4BF]'
                      : 'border border-white/10 bg-white/5 text-slate-400'
                  }`}
                >
                  {src.is_installed ? 'Installed' : 'Uninstalled'}
                </span>
              </div>

              {paths.length > 0 && (
                <div className="mt-2 space-y-1 font-mono text-[11px] text-slate-400">
                  {paths.map(([tag, val]) => (
                    <div key={tag}>
                      {tag}: {val}
                    </div>
                  ))}
                </div>
              )}

              <div className="mt-2.5 flex flex-wrap items-center justify-between gap-2 border-t border-white/[0.06] pt-2">
                <label className="flex min-w-[200px] flex-1 items-center gap-2">
                  <span className="shrink-0 text-[11px] font-medium text-slate-400">
                    Play Menu Label
                  </span>
                  <input
                    type="text"
                    disabled={isSrcBusy}
                    value={sourceLabelDrafts[src.id] ?? ''}
                    placeholder="e.g. Main Game, Bonus Disc..."
                    onChange={(e) => {
                      dirtySourceLabelIdsRef.current.add(src.id);
                      setSourceLabelDrafts((prev) => ({ ...prev, [src.id]: e.target.value }));
                    }}
                    onBlur={() => {
                      if (isSrcBusy) return;
                      const raw = sourceLabelDraftsRef.current[src.id] ?? '';
                      const nextLabel = raw.trim() || null;
                      if (nextLabel === (src.edition_label?.trim() || null)) {
                        dirtySourceLabelIdsRef.current.delete(src.id);
                        return;
                      }
                      void patchSource(src.id, { edition_label: nextLabel }, 'play menu label', {
                        onAfterPatch: () => {
                          if ((sourceLabelDraftsRef.current[src.id] ?? '') === raw) {
                            dirtySourceLabelIdsRef.current.delete(src.id);
                          }
                        },
                        onError: () => {
                          dirtySourceLabelIdsRef.current.delete(src.id);
                          setSourceLabelDrafts((prev) => ({ ...prev, [src.id]: src.edition_label ?? '' }));
                        },
                      });
                    }}
                    onKeyDown={(e) => {
                      if (e.key === 'Enter') {
                        e.preventDefault();
                        e.currentTarget.blur();
                      }
                    }}
                    className="min-w-0 flex-1 rounded-none border border-white/10 bg-[#0E1015] px-2 py-0.5 text-[11px] text-slate-200 placeholder-slate-500 outline-none focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50"
                  />
                </label>

                {sources.length > 1 && (
                  <button
                    type="button"
                    disabled={isSrcBusy || splittingSourceId !== null}
                    onClick={async () => {
                      if (isSrcBusy || splittingSourceIdRef.current !== null) return;
                      splittingSourceIdRef.current = src.id;
                      setSplittingSourceId(src.id);
                      setUpdatingSourceIds((prev) => ({ ...prev, [src.id]: true }));
                      try {
                        const nextLabel = (sourceLabelDraftsRef.current[src.id] ?? '').trim() || null;
                        if (nextLabel !== (src.edition_label?.trim() || null)) {
                          await arcusApi.patchGameSource(src.id, { edition_label: nextLabel });
                          dirtySourceLabelIdsRef.current.delete(src.id);
                        }
                        await splitGameSource(src.id);
                      } catch (err) {
                        pushToast(`Failed to split source: ${String(err)}`, 'error');
                      } finally {
                        splittingSourceIdRef.current = null;
                        setSplittingSourceId(null);
                        setUpdatingSourceIds((prev) => ({ ...prev, [src.id]: false }));
                      }
                    }}
                    className="flex shrink-0 items-center gap-1 rounded-none border border-white/10 bg-[#1A202E] px-2 py-0.5 text-[11px] font-medium text-slate-200 transition-colors hover:border-[#06C8C8]/50 hover:text-[#2DD4BF] disabled:cursor-not-allowed disabled:opacity-50"
                  >
                    <Split className="h-3 w-3" />
                    {splittingSourceId === src.id ? 'Splitting...' : 'Split into Separate Game'}
                  </button>
                )}
              </div>

              {src.launcher_type === 'emulator' ? (
                <div className="mt-2.5 space-y-2 border-t border-white/[0.06] pt-2">
                  <div className="flex items-center justify-between gap-3">
                    <span className="shrink-0 text-[11px] font-medium text-slate-400">Emulator</span>
                    <select
                      disabled={isSrcBusy}
                      value={selectedEmulator ? src.emulator_id ?? '' : ''}
                      onChange={(e) => {
                        if (isSrcBusy) return;
                        void patchSource(
                          src.id,
                          { emulator_id: e.target.value || null, emulator_profile_id: null },
                          'emulator'
                        );
                      }}
                      className={SELECT_CLS}
                    >
                      {!selectedEmulator && <option value="">Select emulator...</option>}
                      {emulators.map((emu) => (
                        <option key={emu.id} value={emu.id}>
                          {emu.name}
                        </option>
                      ))}
                    </select>
                  </div>

                  {selectedEmulator && platforms.length > 0 && (
                    <div className="flex items-center justify-between gap-3">
                      <span className="shrink-0 text-[11px] font-medium text-slate-400">
                        Core / Platform Profile
                      </span>
                      <select
                        disabled={isSrcBusy}
                        value={src.emulator_profile_id ?? ''}
                        onChange={(e) => {
                          if (isSrcBusy) return;
                          const nextPlatId = e.target.value || null;
                          const chosen = nextPlatId ? platforms.find((p) => p.id === nextPlatId) : undefined;
                          void patchSource(
                            src.id,
                            {
                              emulator_profile_id: nextPlatId,
                              platform_label: chosen?.platform_name?.trim() ? chosen.platform_name : src.platform_label,
                            },
                            'emulator profile'
                          );
                        }}
                        className={SELECT_CLS}
                      >
                        <option value="">Auto (Match by Platform: {src.platform_label})</option>
                        {platforms.map((plat) => (
                          <option key={plat.id} value={plat.id}>
                            {plat.profile_name ? `${plat.profile_name} — ` : ''}
                            {plat.platform_name || 'Default'}
                          </option>
                        ))}
                      </select>
                    </div>
                  )}
                </div>
              ) : (
                <div className="mt-2.5 flex items-center justify-between gap-3 border-t border-white/[0.06] pt-2">
                  <span className="text-[11px] font-medium text-slate-400">Sub-Launcher Skip</span>
                  <select
                    disabled={isSrcBusy}
                    value={src.skip_launcher_override === true ? 'skip' : src.skip_launcher_override === false ? 'keep' : ''}
                    onChange={(e) => {
                      if (isSrcBusy) return;
                      const raw = e.target.value;
                      void patchSource(
                        src.id,
                        { skip_launcher_override: raw === 'skip' ? true : raw === 'keep' ? false : null },
                        'launcher skip setting',
                        { successToast: 'Updated launcher skip setting' }
                      );
                    }}
                    className={SELECT_CLS}
                  >
                    <option value="">Auto (Global)</option>
                    <option value="skip">Always Skip</option>
                    <option value="keep">Never Skip</option>
                  </select>
                </div>
              )}
            </div>
          );
        })
      )}
    </div>
  );
}
