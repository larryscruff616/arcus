import type { Dispatch, MutableRefObject, SetStateAction } from 'react';
import { Split } from 'lucide-react';
import { arcusApi } from '../../lib/api';
import { LAUNCHER_LABELS } from '../../lib/format';
import type { Emulator, Game } from '../../types/arcus';
import { StoreIcon } from '../StoreIcons';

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
  return (
    <div className="space-y-2.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p className="text-[12px] text-slate-400">
          Linked launcher editions and ROM paths for this game.
        </p>
        <span className="text-[11px] text-slate-500">
          Changes on this tab save immediately.
        </span>
      </div>
      {(singleGame.sources ?? []).length === 0 ? (
        <p className="rounded-none border border-dashed border-white/10 p-4 text-center text-[12px] text-slate-500">
          No sources linked to this game.
        </p>
      ) : (
        (singleGame.sources ?? []).map((src) => {
          const isSrcBusy = Boolean(updatingSourceIds[src.id]);
          const setSrcBusy = (busy: boolean) =>
            setUpdatingSourceIds((prev) => ({ ...prev, [src.id]: busy }));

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
              <div className="mt-2 space-y-1 font-mono text-[11px] text-slate-400">
                {src.executable_path && <div>EXE: {src.executable_path}</div>}
                {src.rom_path && <div>ROM: {src.rom_path}</div>}
                {src.install_dir && <div>DIR: {src.install_dir}</div>}
                {src.launch_uri && <div>URI: {src.launch_uri}</div>}
              </div>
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
                      const val = e.target.value;
                      dirtySourceLabelIdsRef.current.add(src.id);
                      setSourceLabelDrafts((prev) => ({
                        ...prev,
                        [src.id]: val,
                      }));
                    }}
                    onBlur={async () => {
                      if (isSrcBusy) return;
                      const raw = sourceLabelDraftsRef.current[src.id] ?? '';
                      const nextLabel = raw.trim() || null;
                      const curLabel = src.edition_label?.trim() || null;
                      if (nextLabel === curLabel) {
                        dirtySourceLabelIdsRef.current.delete(src.id);
                        return;
                      }
                      setSrcBusy(true);
                      try {
                        await arcusApi.patchGameSource(src.id, {
                          edition_label: nextLabel,
                        });
                        if ((sourceLabelDraftsRef.current[src.id] ?? '') === raw) {
                          dirtySourceLabelIdsRef.current.delete(src.id);
                        }
                        await refreshLibrary();
                      } catch (err) {
                        dirtySourceLabelIdsRef.current.delete(src.id);
                        setSourceLabelDrafts((prev) => ({
                          ...prev,
                          [src.id]: src.edition_label ?? '',
                        }));
                        pushToast(
                          `Failed to update play menu label: ${String(err)}`,
                          'error'
                        );
                      } finally {
                        setSrcBusy(false);
                      }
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
                {(singleGame.sources?.length ?? 0) > 1 && (
                  <button
                    type="button"
                    disabled={isSrcBusy || splittingSourceId !== null}
                    onClick={async () => {
                      if (isSrcBusy || splittingSourceIdRef.current !== null) return;
                      splittingSourceIdRef.current = src.id;
                      setSplittingSourceId(src.id);
                      setSrcBusy(true);
                      try {
                        const raw = sourceLabelDraftsRef.current[src.id] ?? '';
                        const nextLabel = raw.trim() || null;
                        const curLabel = src.edition_label?.trim() || null;
                        if (nextLabel !== curLabel) {
                          await arcusApi.patchGameSource(src.id, {
                            edition_label: nextLabel,
                          });
                          dirtySourceLabelIdsRef.current.delete(src.id);
                        }
                        await splitGameSource(src.id);
                      } catch (err) {
                        pushToast(
                          `Failed to split source: ${String(err)}`,
                          'error'
                        );
                      } finally {
                        splittingSourceIdRef.current = null;
                        setSplittingSourceId(null);
                        setSrcBusy(false);
                      }
                    }}
                    className="flex shrink-0 items-center gap-1 rounded-none border border-white/10 bg-[#1A202E] px-2 py-0.5 text-[11px] font-medium text-slate-200 transition-colors hover:border-[#06C8C8]/50 hover:text-[#2DD4BF] disabled:cursor-not-allowed disabled:opacity-50"
                  >
                    <Split className="h-3 w-3" />
                    {splittingSourceId === src.id
                      ? 'Splitting...'
                      : 'Split into Separate Game'}
                  </button>
                )}
              </div>
              {src.launcher_type === 'emulator' && (() => {
                const selectedEmulator = emulators.find((emu) => emu.id === src.emulator_id);
                const hasSelectedEmu = Boolean(selectedEmulator);
                const platforms = selectedEmulator?.platforms ?? [];
                return (
                  <div className="mt-2.5 space-y-2 border-t border-white/[0.06] pt-2">
                    <div className="flex items-center justify-between gap-3">
                      <span className="shrink-0 text-[11px] font-medium text-slate-400">
                        Emulator
                      </span>
                      <select
                        disabled={isSrcBusy}
                        value={hasSelectedEmu ? src.emulator_id ?? '' : ''}
                        onChange={async (e) => {
                          if (isSrcBusy) return;
                          const nextEmuId = e.target.value || null;
                          setSrcBusy(true);
                          try {
                            await arcusApi.patchGameSource(src.id, {
                              emulator_id: nextEmuId,
                              emulator_profile_id: null,
                            });
                            await refreshLibrary();
                          } catch (err) {
                            pushToast(
                              `Failed to update emulator: ${String(err)}`,
                              'error'
                            );
                          } finally {
                            setSrcBusy(false);
                          }
                        }}
                        className="min-w-0 max-w-[320px] rounded-none border border-white/10 bg-[#0E1015] px-2 py-0.5 text-[11px] text-slate-200 outline-none focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50"
                      >
                        {!hasSelectedEmu && (
                          <option value="">Select emulator...</option>
                        )}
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
                          onChange={async (e) => {
                            if (isSrcBusy) return;
                            const nextPlatId = e.target.value || null;
                            const chosenPlat = nextPlatId
                              ? platforms.find((p) => p.id === nextPlatId)
                              : undefined;
                            const nextPlatformLabel = chosenPlat?.platform_name?.trim()
                              ? chosenPlat.platform_name
                              : src.platform_label;
                            setSrcBusy(true);
                            try {
                              await arcusApi.patchGameSource(src.id, {
                                emulator_profile_id: nextPlatId,
                                platform_label: nextPlatformLabel,
                              });
                              await refreshLibrary();
                            } catch (err) {
                              pushToast(
                                `Failed to update emulator profile: ${String(err)}`,
                                'error'
                              );
                            } finally {
                              setSrcBusy(false);
                            }
                          }}
                          className="min-w-0 max-w-[320px] rounded-none border border-white/10 bg-[#0E1015] px-2 py-0.5 text-[11px] text-slate-200 outline-none focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50"
                        >
                          <option value="">
                            Auto (Match by Platform: {src.platform_label})
                          </option>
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
                );
              })()}
              {src.launcher_type !== 'emulator' && (
                <div className="mt-2.5 flex items-center justify-between gap-3 border-t border-white/[0.06] pt-2">
                  <span className="text-[11px] font-medium text-slate-400">
                    Sub-Launcher Skip
                  </span>
                  <select
                    disabled={isSrcBusy}
                    value={
                      src.skip_launcher_override === true
                        ? 'skip'
                        : src.skip_launcher_override === false
                        ? 'keep'
                        : ''
                    }
                    onChange={async (e) => {
                      if (isSrcBusy) return;
                      const raw = e.target.value;
                      const nextVal = raw === 'skip' ? true : raw === 'keep' ? false : null;
                      setSrcBusy(true);
                      try {
                        await arcusApi.patchGameSource(src.id, {
                          skip_launcher_override: nextVal,
                        });
                        await refreshLibrary();
                        pushToast('Updated launcher skip setting', 'success');
                      } catch (err) {
                        pushToast(
                          `Failed to update launcher skip setting: ${String(err)}`,
                          'error'
                        );
                      } finally {
                        setSrcBusy(false);
                      }
                    }}
                    className="rounded-none border border-white/10 bg-[#0E1015] px-2 py-0.5 text-[11px] text-slate-200 outline-none focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50"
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
