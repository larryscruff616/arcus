import { Download, Loader2, RefreshCw } from 'lucide-react';
import { useArcus } from '../../store/ArcusStore';
import type { OnGameLaunchBehavior } from '../../types/arcus';

export function GeneralTab() {
  const {
    settings,
    updateSettings,
    syncStatus,
    appUpdate,
    checkingUpdate,
    installingUpdate,
    checkForUpdates,
    installAppUpdate,
  } = useArcus();

  const isAnySyncRunning =
    syncStatus.is_syncing || Object.values(syncStatus.stores).some((s) => s.is_running);

  return (
    <>
      <div>
        <h1 className="text-[15px] font-bold text-slate-100">General</h1>
        <p className="mt-0.5 text-[11px] text-slate-400">
          Arcus updates, desktop startup behavior, and game launching preferences.
        </p>
      </div>

      <section className="space-y-2.5 rounded-none border border-white/[0.08] bg-[#161B26] p-3.5">
        <div className="flex flex-wrap items-center justify-between gap-2.5">
          <div>
            <div className="flex items-center gap-2">
              <h2 className="text-[13px] font-semibold text-slate-100">Arcus Updates</h2>
              <span className="rounded-none border border-white/10 bg-white/[0.05] px-2 py-0.5 text-[10px] font-semibold text-slate-300 tabular-nums">
                v{appUpdate?.current_version ?? '0.14.5'}
              </span>
              {appUpdate?.update_available ? (
                <span className="rounded-none border border-[#06C8C8]/40 bg-[#06C8C8]/14 px-2 py-0.5 text-[10px] font-semibold text-[#2DD4BF]">
                  Update available: v{appUpdate.latest_version}
                </span>
              ) : appUpdate ? (
                <span className="rounded-none border border-emerald-500/30 bg-emerald-500/12 px-2 py-0.5 text-[10px] font-medium text-emerald-300">
                  Up to date
                </span>
              ) : null}
            </div>
            <p className="mt-0.5 text-[11px] text-slate-400">
              {appUpdate?.update_available
                ? `Version v${appUpdate.latest_version} is ready to download and install.`
                : appUpdate
                  ? 'You are running the latest version of Arcus.'
                  : 'Check GitHub Releases for new Arcus desktop updates.'}
            </p>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              disabled={checkingUpdate || installingUpdate}
              onClick={() => void checkForUpdates(false)}
              className="flex items-center gap-1.5 rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[12px] text-slate-200 hover:border-[#06C8C8]/50 disabled:opacity-50"
            >
              <RefreshCw className={`h-3.5 w-3.5 ${checkingUpdate ? 'animate-spin' : ''}`} />
              {checkingUpdate ? 'Checking…' : 'Check for Updates'}
            </button>
            {appUpdate?.update_available && (
              <button
                type="button"
                disabled={checkingUpdate || installingUpdate || isAnySyncRunning}
                onClick={() => void installAppUpdate()}
                className="flex items-center gap-1.5 rounded-none bg-[#06C8C8] px-2.5 py-1 text-[12px] font-semibold text-[#081214] hover:bg-[#1ADADA] disabled:cursor-not-allowed disabled:opacity-50"
              >
                {installingUpdate ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                ) : (
                  <Download className="h-3.5 w-3.5" />
                )}
                {installingUpdate ? 'Installing…' : 'Download & Install Update'}
              </button>
            )}
          </div>
        </div>

        {appUpdate?.update_available && appUpdate.release_notes && (
          <div className="max-h-36 overflow-y-auto rounded-none border border-white/[0.06] bg-[#0E1015] p-2.5 text-[11px] leading-relaxed text-slate-300 whitespace-pre-line">
            {appUpdate.release_notes}
          </div>
        )}
      </section>

      <section className="space-y-2 rounded-none border border-white/[0.08] bg-[#161B26] p-3.5">
        <h2 className="text-[13px] font-semibold text-slate-100">
          Window, Startup &amp; Launching
        </h2>
        <label className="flex cursor-pointer items-center justify-between py-0.5 text-[12px] text-slate-200">
          <span>Close to system tray</span>
          <input
            type="checkbox"
            checked={settings.close_to_tray}
            onChange={(e) => void updateSettings({ close_to_tray: e.target.checked })}
            className="h-3.5 w-3.5 accent-[#06C8C8]"
          />
        </label>
        <div className="space-y-1.5">
          <label className="flex cursor-pointer items-center justify-between py-0.5 text-[12px] text-slate-200">
            <span>Start Arcus with Windows</span>
            <input
              type="checkbox"
              checked={settings.start_with_windows}
              onChange={(e) =>
                void updateSettings({
                  start_with_windows: e.target.checked,
                  ...(!e.target.checked ? { start_minimized: false } : {}),
                })
              }
              className="h-3.5 w-3.5 accent-[#06C8C8]"
            />
          </label>
          <label
            className={`flex items-center justify-between py-0.5 pl-6 text-[12px] ${
              settings.start_with_windows
                ? 'cursor-pointer text-slate-300'
                : 'cursor-not-allowed text-slate-500 opacity-50'
            }`}
          >
            <span>Start minimized</span>
            <input
              type="checkbox"
              disabled={!settings.start_with_windows}
              checked={Boolean(settings.start_with_windows && settings.start_minimized)}
              onChange={(e) => void updateSettings({ start_minimized: e.target.checked })}
              className="h-3.5 w-3.5 accent-[#06C8C8] disabled:cursor-not-allowed"
            />
          </label>
        </div>
        <label className="flex cursor-pointer items-center justify-between py-0.5 text-[12px] text-slate-200">
          <span>Auto-skip in-game sub-launchers (REDlauncher, Larian, Paradox, 2K, etc.)</span>
          <input
            type="checkbox"
            checked={settings.skip_game_launchers}
            onChange={(e) =>
              void updateSettings({ skip_game_launchers: e.target.checked })
            }
            className="h-3.5 w-3.5 shrink-0 accent-[#06C8C8]"
          />
        </label>
        <label className="flex cursor-pointer items-start justify-between gap-3 py-0.5 text-[12px] text-slate-200">
          <div>
            <div>Launch GOG games through GOG Galaxy</div>
            <p className="text-[11px] text-slate-400">
              Off by default — GOG games launch directly without opening Galaxy.
            </p>
          </div>
          <input
            type="checkbox"
            checked={settings.gog_launch_via_galaxy}
            onChange={(e) =>
              void updateSettings({ gog_launch_via_galaxy: e.target.checked })
            }
            className="mt-0.5 h-3.5 w-3.5 shrink-0 accent-[#06C8C8]"
          />
        </label>
        <label className="flex items-center justify-between py-0.5 text-[12px] text-slate-200">
          <span>When launching a game</span>
          <select
            value={settings.on_game_launch}
            onChange={(e) =>
              void updateSettings({
                on_game_launch: e.target.value as OnGameLaunchBehavior,
              })
            }
            className="rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
          >
            <option value="minimize_to_tray">Minimize to tray</option>
            <option value="minimize">Minimize window</option>
            <option value="stay_open">Stay open</option>
          </select>
        </label>
        <label className="flex cursor-pointer items-center justify-between gap-3 border-t border-white/[0.06] pt-2 text-[12px] text-slate-200">
          <div>
            <span>Restore Arcus when a game or emulator closes</span>
            <p className="text-[11px] text-slate-400">
              Automatically brings Arcus back to focus after the launched game or emulator exits.
            </p>
          </div>
          <input
            type="checkbox"
            checked={settings.restore_after_game_exit ?? true}
            onChange={(e) =>
              void updateSettings({ restore_after_game_exit: e.target.checked })
            }
            className="h-3.5 w-3.5 shrink-0 accent-[#06C8C8]"
          />
        </label>
      </section>
    </>
  );
}
