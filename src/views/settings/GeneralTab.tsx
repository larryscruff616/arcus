import { Download, Loader2, RefreshCw } from 'lucide-react';
import { SectionCard, SettingRow, ToggleSwitch } from '../../components/ui/SettingsPrimitives';
import { useArcus } from '../../store/ArcusStore';
import type { OnGameLaunchBehavior } from '../../types/arcus';
import { CLS_BTN, CLS_BTN_PRIMARY, CLS_INPUT, TabHeader } from './shared';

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
      <TabHeader
        title="General"
        description="Arcus updates, desktop startup behavior, and game launching preferences."
      />

      <SectionCard
        title={
          <span className="flex flex-wrap items-center gap-2">
            <span>Arcus Updates</span>
            <span className="rounded-none border border-white/10 bg-white/[0.05] px-2 py-0.5 text-[10px] font-semibold text-slate-300 tabular-nums">
              v{appUpdate?.current_version ?? '0.14.6'}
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
          </span>
        }
        description={
          appUpdate?.update_available
            ? `Version v${appUpdate.latest_version} is ready to download and install.`
            : appUpdate
              ? 'You are running the latest version of Arcus.'
              : 'Check GitHub Releases for new Arcus desktop updates.'
        }
        headerAction={
          <>
            <button
              type="button"
              disabled={checkingUpdate || installingUpdate}
              onClick={() => void checkForUpdates(false)}
              className={CLS_BTN}
            >
              <RefreshCw className={`h-3.5 w-3.5 ${checkingUpdate ? 'animate-spin' : ''}`} />
              {checkingUpdate ? 'Checking…' : 'Check for Updates'}
            </button>
            {appUpdate?.update_available && (
              <button
                type="button"
                disabled={checkingUpdate || installingUpdate || isAnySyncRunning}
                onClick={() => void installAppUpdate()}
                className={CLS_BTN_PRIMARY}
              >
                {installingUpdate ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                ) : (
                  <Download className="h-3.5 w-3.5" />
                )}
                {installingUpdate ? 'Installing…' : 'Download & Install Update'}
              </button>
            )}
          </>
        }
      >
        {appUpdate?.update_available && appUpdate.release_notes && (
          <div className="max-h-36 overflow-y-auto rounded-none border border-white/[0.06] bg-[#0E1015] p-2.5 text-[11px] leading-relaxed text-slate-300 whitespace-pre-line">
            {appUpdate.release_notes}
          </div>
        )}
      </SectionCard>

      <SectionCard title="Window, Startup & Launching" className="space-y-2">
        <SettingRow label="Close to system tray">
          <ToggleSwitch
            ariaLabel="Close to system tray"
            checked={settings.close_to_tray}
            onChange={(checked) => void updateSettings({ close_to_tray: checked })}
          />
        </SettingRow>

        <div className="space-y-1.5">
          <SettingRow label="Start Arcus with Windows">
            <ToggleSwitch
              ariaLabel="Start Arcus with Windows"
              checked={settings.start_with_windows}
              onChange={(checked) =>
                void updateSettings({
                  start_with_windows: checked,
                  ...(!checked ? { start_minimized: false } : {}),
                })
              }
            />
          </SettingRow>
          <SettingRow
            label="Start minimized"
            className={`pl-6 ${settings.start_with_windows ? '' : 'opacity-50'}`}
          >
            <ToggleSwitch
              ariaLabel="Start minimized"
              disabled={!settings.start_with_windows}
              checked={Boolean(settings.start_with_windows && settings.start_minimized)}
              onChange={(checked) => void updateSettings({ start_minimized: checked })}
            />
          </SettingRow>
        </div>

        <SettingRow label="Auto-skip in-game sub-launchers (REDlauncher, Larian, Paradox, 2K, etc.)">
          <ToggleSwitch
            ariaLabel="Auto-skip in-game sub-launchers"
            checked={settings.skip_game_launchers}
            onChange={(checked) => void updateSettings({ skip_game_launchers: checked })}
          />
        </SettingRow>

        <SettingRow
          label="Launch GOG games through GOG Galaxy"
          description="Off by default — GOG games launch directly without opening Galaxy."
        >
          <ToggleSwitch
            ariaLabel="Launch GOG games through GOG Galaxy"
            checked={settings.gog_launch_via_galaxy}
            onChange={(checked) => void updateSettings({ gog_launch_via_galaxy: checked })}
          />
        </SettingRow>

        <SettingRow label="When launching a game" htmlFor="arcus-on-game-launch">
          <select
            id="arcus-on-game-launch"
            value={settings.on_game_launch}
            onChange={(e) =>
              void updateSettings({ on_game_launch: e.target.value as OnGameLaunchBehavior })
            }
            className={CLS_INPUT}
          >
            <option value="minimize_to_tray">Minimize to tray</option>
            <option value="minimize">Minimize window</option>
            <option value="stay_open">Stay open</option>
          </select>
        </SettingRow>

        <SettingRow
          label="Restore Arcus when a game or emulator closes"
          description="Automatically brings Arcus back to focus after the launched game or emulator exits."
          className="border-t border-white/[0.06] pt-2"
        >
          <ToggleSwitch
            ariaLabel="Restore Arcus when a game or emulator closes"
            checked={settings.restore_after_game_exit ?? true}
            onChange={(checked) => void updateSettings({ restore_after_game_exit: checked })}
          />
        </SettingRow>
      </SectionCard>
    </>
  );
}
