import { useRef, useState } from 'react';
import {
  ArrowLeft,
  Check,
  Database,
  Download,
  Gamepad2,
  HardDrive,
  Info,
  KeyRound,
  Plus,
  RefreshCw,
  RotateCcw,
  Search,
  Settings as SettingsIcon,
  ShieldCheck,
  Trash2,
  Upload,
} from 'lucide-react';
import { useArcus, type SettingsTab } from '../store/ArcusStore';
import type { Emulator, OnGameLaunchBehavior } from '../types/arcus';
import { arcusApi } from '../lib/api';
import {
  EMULATOR_PRESETS,
  formatRelativeDate,
  LAUNCHER_LABELS,
  STORE_LAUNCHERS,
} from '../lib/format';
import { StoreBadge } from '../components/StoreIcons';

function ToggleSwitch({
  checked,
  onChange,
  label,
}: {
  checked: boolean;
  onChange: () => void;
  label?: string;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      onClick={onChange}
      className={`relative inline-flex h-6 w-11 shrink-0 cursor-pointer items-center rounded-full transition-colors ${
        checked ? 'bg-[#06C8C8]' : 'bg-[#283145]'
      }`}
    >
      <span
        className={`inline-block h-4.5 w-4.5 rounded-full bg-white shadow transition-transform ${
          checked ? 'translate-x-5.5' : 'translate-x-1'
        }`}
      />
    </button>
  );
}

export function SettingsView() {
  const {
    activeSettingsTab,
    setActiveSettingsTab,
    navigateLibrary,
    settings,
    bannerManifest,
    emulators,
    blacklist,
    updateSettings,
    toggleStoreEnabled,
    toggleStoreConnected,
    checkBannerUpdates,
    saveEmulator,
    deleteEmulator,
    addDetectedEmulators,
    restoreBlacklistedItem,
    pushToast,
  } = useArcus();

  // Emulator local state
  const [selectedEmuId, setSelectedEmuId] = useState<string>(emulators[0]?.id ?? '');
  const [detectOpen, setDetectOpen] = useState(false);
  const [detectedSelection, setDetectedSelection] = useState<Record<string, boolean>>({
    dolphin: true,
    rpcs3: true,
    cemu: false,
  });

  // API keys local state
  const [igdbClientId, setIgdbClientId] = useState('');
  const [igdbClientSecret, setIgdbClientSecret] = useState('');
  const [sgdbKey, setSgdbKey] = useState('');
  const [includeArtworkBackup, setIncludeArtworkBackup] = useState(true);

  const customBannerInputRef = useRef<HTMLInputElement>(null);
  const customBannerPlatformRef = useRef<string>('pc');

  const navItems: { id: SettingsTab; label: string; icon: React.ReactNode }[] = [
    { id: 'general', label: 'General', icon: <SettingsIcon className="h-4 w-4" /> },
    { id: 'sync', label: 'Library Sync', icon: <RefreshCw className="h-4 w-4" /> },
    { id: 'emulators', label: 'Emulators', icon: <Gamepad2 className="h-4 w-4" /> },
    { id: 'metadata', label: 'Metadata & API Keys', icon: <KeyRound className="h-4 w-4" /> },
    { id: 'backup', label: 'Backup & Blacklist', icon: <ShieldCheck className="h-4 w-4" /> },
  ];

  const activeEmulator = emulators.find((e) => e.id === selectedEmuId) ?? emulators[0];

  const handleApplyPreset = (presetId: string) => {
    if (!activeEmulator) return;
    const preset = EMULATOR_PRESETS.find((p) => p.id === presetId);
    if (!preset) return;
    saveEmulator({
      ...activeEmulator,
      preset_id: preset.id,
      name: preset.name,
      launch_args_template: preset.defaultArgs,
      file_extensions_json: JSON.stringify(preset.extensions),
      platforms: preset.platforms.map((name, idx) => ({
        id: `ep-${activeEmulator.id}-${idx}`,
        emulator_id: activeEmulator.id,
        platform_name: name,
        rom_folders_json: JSON.stringify([`D:\\ROMs\\${name}`]),
        scan_subfolders: true,
        group_multi_disc: true,
        exclude_patterns_json: JSON.stringify(['*BIOS*']),
      })),
    });
  };

  const handleAddEmulator = () => {
    const id = `emu-${Date.now()}`;
    const next: Emulator = {
      id,
      name: 'New Emulator',
      executable_path: 'C:\\Emulators\\emulator.exe',
      working_dir: 'C:\\Emulators',
      launch_args_template: '"{rom_path}"',
      file_extensions_json: JSON.stringify(['.iso', '.chd']),
      preset_id: null,
      auto_update_enabled: false,
      installed_version: '1.0.0',
      platforms: [
        {
          id: `ep-${id}-0`,
          emulator_id: id,
          platform_name: 'Custom Platform',
          rom_folders_json: JSON.stringify(['D:\\ROMs']),
          scan_subfolders: true,
          group_multi_disc: true,
          exclude_patterns_json: JSON.stringify([]),
        },
      ],
    };
    saveEmulator(next);
    setSelectedEmuId(id);
  };

  const handleConfirmDetected = () => {
    const candidates: Record<string, Emulator> = {
      dolphin: {
        id: `emu-det-dolphin-${Date.now()}`,
        name: 'Dolphin',
        executable_path: 'C:\\Emulators\\Dolphin\\Dolphin.exe',
        working_dir: 'C:\\Emulators\\Dolphin',
        launch_args_template: '-b -e "{rom_path}"',
        file_extensions_json: JSON.stringify(['.rvz', '.iso', '.wbfs']),
        preset_id: 'dolphin',
        auto_update_enabled: true,
        installed_version: '2409',
        platforms: [
          {
            id: `ep-det-gc-${Date.now()}`,
            emulator_id: 'dolphin',
            platform_name: 'GameCube',
            rom_folders_json: JSON.stringify(['D:\\ROMs\\GameCube']),
            scan_subfolders: true,
            group_multi_disc: true,
            exclude_patterns_json: JSON.stringify(['*BIOS*']),
          },
          {
            id: `ep-det-wii-${Date.now()}`,
            emulator_id: 'dolphin',
            platform_name: 'Wii',
            rom_folders_json: JSON.stringify(['D:\\ROMs\\Wii']),
            scan_subfolders: true,
            group_multi_disc: false,
            exclude_patterns_json: JSON.stringify([]),
          },
        ],
      },
      rpcs3: {
        id: `emu-det-rpcs3-${Date.now()}`,
        name: 'RPCS3',
        executable_path: 'C:\\Emulators\\RPCS3\\rpcs3.exe',
        working_dir: 'C:\\Emulators\\RPCS3',
        launch_args_template: '--no-gui "{rom_path}"',
        file_extensions_json: JSON.stringify(['.bin', '.iso']),
        preset_id: 'rpcs3',
        auto_update_enabled: true,
        installed_version: '0.0.34',
        platforms: [
          {
            id: `ep-det-ps3-${Date.now()}`,
            emulator_id: 'rpcs3',
            platform_name: 'PS3',
            rom_folders_json: JSON.stringify(['D:\\ROMs\\PS3']),
            scan_subfolders: true,
            group_multi_disc: false,
            exclude_patterns_json: JSON.stringify([]),
          },
        ],
      },
      cemu: {
        id: `emu-det-cemu-${Date.now()}`,
        name: 'Cemu',
        executable_path: 'C:\\Emulators\\Cemu\\Cemu.exe',
        working_dir: 'C:\\Emulators\\Cemu',
        launch_args_template: '-f -g "{rom_path}"',
        file_extensions_json: JSON.stringify(['.wua', '.wux', '.rpx']),
        preset_id: 'cemu',
        auto_update_enabled: false,
        installed_version: '2.4',
        platforms: [
          {
            id: `ep-det-wiiu-${Date.now()}`,
            emulator_id: 'cemu',
            platform_name: 'Wii U',
            rom_folders_json: JSON.stringify(['D:\\ROMs\\WiiU']),
            scan_subfolders: true,
            group_multi_disc: false,
            exclude_patterns_json: JSON.stringify([]),
          },
        ],
      },
    };
    const chosen = Object.entries(detectedSelection)
      .filter(([, checked]) => checked)
      .map(([key]) => candidates[key])
      .filter(Boolean);
    if (chosen.length > 0) {
      addDetectedEmulators(chosen);
      setSelectedEmuId(chosen[0].id);
    }
    setDetectOpen(false);
  };

  const handleTestKey = async (provider: 'igdb' | 'steamgriddb') => {
    if (provider === 'igdb') {
      if (igdbClientId.trim()) await arcusApi.saveCredential('igdb_client_id', igdbClientId.trim());
      if (igdbClientSecret.trim()) await arcusApi.saveCredential('igdb_client_secret', igdbClientSecret.trim());
      const ok = await arcusApi.testIgdbConnection();
      pushToast(
        ok === false ? 'IGDB connection failed' : 'IGDB connection verified',
        ok === false
          ? 'Check your Twitch Client ID and Client Secret.'
          : 'Stored securely in Windows Credential Manager (DPAPI).',
        ok === false ? 'warning' : 'success'
      );
    } else {
      if (sgdbKey.trim()) await arcusApi.saveCredential('steamgriddb_api_key', sgdbKey.trim());
      const ok = await arcusApi.testSteamGridDbConnection();
      pushToast(
        ok === false ? 'SteamGridDB connection failed' : 'SteamGridDB key verified',
        ok === false
          ? 'Check your SteamGridDB API key.'
          : 'Stored securely in Windows Credential Manager (DPAPI).',
        ok === false ? 'warning' : 'success'
      );
    }
  };

  const handleBannerUpload = (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    pushToast('Custom banner uploaded', `${file.name} set for ${customBannerPlatformRef.current.toUpperCase()}.`, 'success');
    e.target.value = '';
  };

  return (
    <div className="flex min-h-0 flex-1 bg-[#0E1015]">
      {/* Settings Sidebar */}
      <aside className="flex w-56 shrink-0 flex-col border-r border-white/[0.06] bg-[#131722] p-3">
        <button
          type="button"
          onClick={() => navigateLibrary()}
          className="mb-5 flex items-center gap-2 rounded-lg px-3 py-2 text-xs font-medium text-slate-400 transition-colors hover:bg-white/[0.04] hover:text-white"
        >
          <ArrowLeft className="h-3.5 w-3.5" />
          Back to Library
        </button>

        <nav className="space-y-1">
          {navItems.map((item) => {
            const active = activeSettingsTab === item.id;
            return (
              <button
                key={item.id}
                type="button"
                onClick={() => setActiveSettingsTab(item.id)}
                className={`relative flex w-full items-center gap-2.5 rounded-lg px-3 py-2.5 text-left text-[13px] font-medium transition-colors ${
                  active
                    ? 'border border-[#06C8C8]/25 bg-[#06C8C8]/14 text-[#2DD4BF]'
                    : 'text-slate-300 hover:bg-white/[0.04] hover:text-white'
                }`}
              >
                {active && (
                  <span className="absolute top-1.5 bottom-1.5 left-0 w-[3px] rounded-full bg-[#06C8C8] shadow-[0_0_8px_#06C8C8]" />
                )}
                {item.icon}
                <span>{item.label}</span>
              </button>
            );
          })}
        </nav>
      </aside>

      {/* Content */}
      <main className="flex-1 overflow-y-auto px-10 py-8">
        <input
          ref={customBannerInputRef}
          type="file"
          accept="image/*"
          className="hidden"
          onChange={handleBannerUpload}
        />

        {/* TAB 1: GENERAL */}
        {activeSettingsTab === 'general' && (
          <div className="max-w-3xl space-y-6">
            <div>
              <h1 className="text-2xl font-bold text-white">General</h1>
              <p className="mt-1 text-sm text-slate-400">
                Library display mode, platform banners, and desktop startup behavior.
              </p>
            </div>

            {/* Library View Mode */}
            <div className="rounded-xl border border-white/[0.08] bg-[#161B26] p-5">
              <div className="flex items-center justify-between gap-4">
                <div>
                  <h2 className="text-sm font-semibold text-slate-100">Library View Mode</h2>
                  <p className="mt-0.5 text-xs text-slate-400">
                    Group related games into clean Series posters or show every game flat.
                  </p>
                </div>
                <div className="flex overflow-hidden rounded-lg border border-white/10 bg-[#0E1015] p-0.5">
                  <button
                    type="button"
                    onClick={() => updateSettings({ library_view_mode: 'series_merged' })}
                    className={`rounded-md px-3 py-1.5 text-xs font-semibold transition-colors ${
                      settings.library_view_mode === 'series_merged'
                        ? 'bg-[#06C8C8] text-[#081214]'
                        : 'text-slate-400 hover:text-white'
                    }`}
                  >
                    Series Merged
                  </button>
                  <button
                    type="button"
                    onClick={() => updateSettings({ library_view_mode: 'flat' })}
                    className={`rounded-md px-3 py-1.5 text-xs font-semibold transition-colors ${
                      settings.library_view_mode === 'flat'
                        ? 'bg-[#06C8C8] text-[#081214]'
                        : 'text-slate-400 hover:text-white'
                    }`}
                  >
                    Flat
                  </button>
                </div>
              </div>
            </div>

            {/* Platform Banners */}
            <div className="rounded-xl border border-white/[0.08] bg-[#161B26] p-5">
              <div className="flex items-center justify-between gap-4">
                <div>
                  <h2 className="text-sm font-semibold text-slate-100">Platform Banners</h2>
                  <p className="mt-0.5 text-xs text-slate-400">
                    Overlay cached Banner Depot platform strips along the top of game posters (EU default).
                  </p>
                </div>
                <ToggleSwitch
                  checked={settings.show_platform_banners}
                  onChange={() =>
                    updateSettings({ show_platform_banners: !settings.show_platform_banners })
                  }
                  label="Show platform banners"
                />
              </div>

              <div className="mt-4 flex items-center justify-between border-t border-white/[0.06] pt-4 text-xs">
                <span className="text-slate-400">
                  Manifest v{bannerManifest.version} • Last checked{' '}
                  {formatRelativeDate(bannerManifest.updated_at)}
                </span>
                <button
                  type="button"
                  onClick={checkBannerUpdates}
                  className="flex items-center gap-1.5 rounded-lg border border-[#06C8C8]/40 bg-[#06C8C8]/12 px-3 py-1.5 font-medium text-[#2DD4BF] hover:bg-[#06C8C8]/20"
                >
                  <RefreshCw className="h-3.5 w-3.5" />
                  Check for New Banners
                </button>
              </div>

              {/* Per-platform variant picker */}
              <div className="mt-4 space-y-3">
                {Object.values(bannerManifest.platforms).map((entry) => {
                  const selectedId =
                    settings.selected_platform_banners[entry.platform_id] ?? entry.default_banner;
                  return (
                    <div
                      key={entry.platform_id}
                      className="rounded-lg border border-white/[0.06] bg-[#0E1015]/80 p-3"
                    >
                      <div className="mb-2 flex items-center justify-between">
                        <span className="text-xs font-semibold text-slate-200">
                          {entry.display_name}
                        </span>
                        <button
                          type="button"
                          onClick={() => {
                            customBannerPlatformRef.current = entry.platform_id;
                            customBannerInputRef.current?.click();
                          }}
                          className="flex items-center gap-1 text-[11px] text-[#2DD4BF] hover:underline"
                        >
                          <Upload className="h-3 w-3" /> Upload Custom
                        </button>
                      </div>
                      <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                        {entry.variants.map((variant) => {
                          const active = selectedId === variant.id;
                          return (
                            <button
                              key={variant.id}
                              type="button"
                              onClick={() =>
                                updateSettings({
                                  selected_platform_banners: {
                                    ...settings.selected_platform_banners,
                                    [entry.platform_id]: variant.id,
                                  },
                                })
                              }
                              className={`overflow-hidden rounded-lg border text-left transition-colors ${
                                active
                                  ? 'border-[#06C8C8] ring-1 ring-[#06C8C8]/50'
                                  : 'border-white/10 hover:border-white/25'
                              }`}
                            >
                              <img
                                src={variant.file_path}
                                alt={variant.label}
                                className="h-8 w-full object-cover"
                              />
                              <div className="flex items-center justify-between bg-[#161B26] px-2.5 py-1 text-[10px]">
                                <span className="truncate text-slate-300">{variant.label}</span>
                                {active && <Check className="h-3 w-3 shrink-0 text-[#06C8C8]" />}
                              </div>
                            </button>
                          );
                        })}
                      </div>
                    </div>
                  );
                })}
              </div>
            </div>

            {/* Desktop Behavior */}
            <div className="rounded-xl border border-white/[0.08] bg-[#161B26] p-5 space-y-4">
              <div className="flex items-center justify-between">
                <div>
                  <h3 className="text-sm font-medium text-slate-100">Close to system tray</h3>
                  <p className="text-xs text-slate-400">
                    Keep Arcus running quietly with minimal RAM when closing the window.
                  </p>
                </div>
                <ToggleSwitch
                  checked={settings.close_to_tray}
                  onChange={() => updateSettings({ close_to_tray: !settings.close_to_tray })}
                />
              </div>

              <div className="h-px bg-white/[0.06]" />

              <div className="flex items-center justify-between">
                <div>
                  <h3 className="text-sm font-medium text-slate-100">Start with Windows</h3>
                  <p className="text-xs text-slate-400">
                    Launch Arcus minimized to tray when signing into Windows.
                  </p>
                </div>
                <ToggleSwitch
                  checked={settings.start_with_windows}
                  onChange={() =>
                    updateSettings({ start_with_windows: !settings.start_with_windows })
                  }
                />
              </div>

              <div className="h-px bg-white/[0.06]" />

              <div className="flex items-center justify-between gap-4">
                <div>
                  <h3 className="text-sm font-medium text-slate-100">On Game Launch</h3>
                  <p className="text-xs text-slate-400">
                    Choose window behavior while playing to keep overhead near zero.
                  </p>
                </div>
                <select
                  value={settings.on_game_launch}
                  onChange={(e) =>
                    updateSettings({ on_game_launch: e.target.value as OnGameLaunchBehavior })
                  }
                  className="rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-xs text-slate-100 outline-none focus:border-[#06C8C8]"
                >
                  <option value="minimize_to_tray">Minimize to tray</option>
                  <option value="minimize">Minimize</option>
                  <option value="stay_open">Stay open</option>
                </select>
              </div>
            </div>
          </div>
        )}

        {/* TAB 2: LIBRARY SYNC (Matches settings.jpg mockup closely) */}
        {activeSettingsTab === 'sync' && (
          <div className="max-w-4xl">
            <h1 className="text-2xl font-bold text-white">Library Sync</h1>
            <p className="mt-1 mb-6 text-sm text-slate-400">
              Connect your PC store accounts. Syncing runs manually from the top bar.
            </p>

            <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
              {STORE_LAUNCHERS.map((store) => {
                const cfg = settings.stores[store];
                return (
                  <div
                    key={store}
                    className="rounded-xl border border-white/[0.08] bg-[#161B26] p-5 transition-colors hover:border-white/15"
                  >
                    <div className="flex items-center justify-between gap-3">
                      <div className="flex items-center gap-3">
                        <StoreBadge store={store} size="lg" />
                        <span className="text-base font-semibold text-slate-100">
                          {LAUNCHER_LABELS[store]}
                        </span>
                      </div>
                      <ToggleSwitch
                        checked={cfg.enabled}
                        onChange={() => toggleStoreEnabled(store)}
                        label={`Enable ${LAUNCHER_LABELS[store]}`}
                      />
                    </div>

                    <div className="mt-5 flex items-center justify-between gap-3">
                      <div className="flex items-center gap-2 text-xs">
                        {cfg.connected ? (
                          <>
                            <span className="h-2 w-2 rounded-full bg-[#06C8C8] shadow-[0_0_8px_#06C8C8]" />
                            <span className="text-slate-300">
                              Connected • {cfg.last_game_count} games
                            </span>
                          </>
                        ) : (
                          <span className="text-slate-500">Not connected</span>
                        )}
                      </div>

                      <button
                        type="button"
                        onClick={() => toggleStoreConnected(store)}
                        className={`rounded-lg border px-3.5 py-1.5 text-xs font-medium transition-colors ${
                          cfg.connected
                            ? 'border-white/12 bg-[#1A202E] text-slate-200 hover:border-white/25'
                            : 'border-[#06C8C8]/50 bg-[#06C8C8]/12 text-[#2DD4BF] hover:bg-[#06C8C8]/22'
                        }`}
                      >
                        {cfg.connected ? 'Sign Out' : 'Sign In'}
                      </button>
                    </div>
                  </div>
                );
              })}
            </div>

            <div className="mt-6 flex items-center gap-2.5 rounded-xl border border-white/[0.08] bg-[#161B26]/80 px-4 py-3 text-xs text-slate-400">
              <Info className="h-4 w-4 shrink-0 text-slate-400" />
              Credentials are stored securely in Windows Credential Manager (DPAPI) via the built-in WebView2 login popup. Sync imports full owned libraries, installed status, and playtime automatically.
            </div>
          </div>
        )}

        {/* TAB 3: EMULATORS */}
        {activeSettingsTab === 'emulators' && (
          <div className="max-w-5xl space-y-5">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div>
                <h1 className="text-2xl font-bold text-white">Emulators</h1>
                <p className="mt-1 text-sm text-slate-400">
                  Configure emulator executables, quick-fill presets, ROM folders, and updates.
                </p>
              </div>
              <div className="flex gap-2">
                <button
                  type="button"
                  onClick={() => setDetectOpen(true)}
                  className="flex items-center gap-1.5 rounded-lg border border-[#06C8C8]/45 bg-[#06C8C8]/12 px-3.5 py-2 text-xs font-semibold text-[#2DD4BF] hover:bg-[#06C8C8]/20"
                >
                  <Search className="h-3.5 w-3.5" />
                  Auto-Detect Emulators
                </button>
                <button
                  type="button"
                  onClick={handleAddEmulator}
                  className="flex items-center gap-1.5 rounded-lg bg-[#06C8C8] px-3.5 py-2 text-xs font-semibold text-[#081214] hover:bg-[#1ADADA]"
                >
                  <Plus className="h-3.5 w-3.5" />
                  Add Emulator
                </button>
              </div>
            </div>

            <div className="grid grid-cols-1 gap-5 lg:grid-cols-[240px_1fr]">
              {/* List */}
              <div className="space-y-1.5">
                {emulators.map((emu) => (
                  <button
                    key={emu.id}
                    type="button"
                    onClick={() => setSelectedEmuId(emu.id)}
                    className={`flex w-full items-center justify-between rounded-xl border px-3.5 py-3 text-left transition-colors ${
                      activeEmulator?.id === emu.id
                        ? 'border-[#06C8C8]/50 bg-[#06C8C8]/12 text-white'
                        : 'border-white/[0.07] bg-[#161B26] text-slate-300 hover:border-white/15'
                    }`}
                  >
                    <div className="min-w-0">
                      <p className="truncate text-sm font-semibold">{emu.name}</p>
                      <p className="text-[11px] text-slate-400">
                        {emu.installed_version ?? 'Custom'} • {emu.platforms?.length ?? 0} platform
                        {(emu.platforms?.length ?? 0) === 1 ? '' : 's'}
                      </p>
                    </div>
                  </button>
                ))}
              </div>

              {/* Editor */}
              {activeEmulator && (
                <div className="space-y-4 rounded-xl border border-white/[0.08] bg-[#161B26] p-5">
                  <div className="flex flex-wrap items-center justify-between gap-3 border-b border-white/[0.06] pb-4">
                    <div className="flex items-center gap-3">
                      <h2 className="text-base font-semibold text-white">{activeEmulator.name}</h2>
                      <select
                        value={activeEmulator.preset_id ?? ''}
                        onChange={(e) => handleApplyPreset(e.target.value)}
                        className="rounded-lg border border-white/10 bg-[#0E1015] px-2.5 py-1.5 text-xs text-slate-200 outline-none focus:border-[#06C8C8]"
                      >
                        <option value="">Quick-Fill Preset...</option>
                        {EMULATOR_PRESETS.map((p) => (
                          <option key={p.id} value={p.id}>
                            {p.name} ({p.platforms.join(', ')})
                          </option>
                        ))}
                      </select>
                    </div>
                    <button
                      type="button"
                      onClick={() => deleteEmulator(activeEmulator.id)}
                      className="flex items-center gap-1 rounded-lg px-2.5 py-1.5 text-xs text-rose-400 hover:bg-rose-500/12"
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                      Remove
                    </button>
                  </div>

                  <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
                    <label className="block">
                      <span className="mb-1 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                        Name
                      </span>
                      <input
                        value={activeEmulator.name}
                        onChange={(e) => saveEmulator({ ...activeEmulator, name: e.target.value })}
                        className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-xs text-slate-100 outline-none focus:border-[#06C8C8]"
                      />
                    </label>
                    <label className="block">
                      <span className="mb-1 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                        File Extensions
                      </span>
                      <input
                        value={(() => {
                          try {
                            return JSON.parse(activeEmulator.file_extensions_json).join(', ');
                          } catch {
                            return '';
                          }
                        })()}
                        onChange={(e) =>
                          saveEmulator({
                            ...activeEmulator,
                            file_extensions_json: JSON.stringify(
                              e.target.value
                                .split(',')
                                .map((s) => s.trim())
                                .filter(Boolean)
                            ),
                          })
                        }
                        className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 font-mono text-xs text-slate-200 outline-none focus:border-[#06C8C8]"
                      />
                    </label>
                    <label className="block md:col-span-2">
                      <span className="mb-1 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                        Executable (.exe) Path
                      </span>
                      <input
                        value={activeEmulator.executable_path}
                        onChange={(e) =>
                          saveEmulator({ ...activeEmulator, executable_path: e.target.value })
                        }
                        className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 font-mono text-xs text-slate-200 outline-none focus:border-[#06C8C8]"
                      />
                    </label>
                    <label className="block">
                      <span className="mb-1 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                        Working Directory
                      </span>
                      <input
                        value={activeEmulator.working_dir ?? ''}
                        onChange={(e) =>
                          saveEmulator({ ...activeEmulator, working_dir: e.target.value })
                        }
                        className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 font-mono text-xs text-slate-200 outline-none focus:border-[#06C8C8]"
                      />
                    </label>
                    <label className="block">
                      <span className="mb-1 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                        Launch Arguments
                      </span>
                      <input
                        value={activeEmulator.launch_args_template}
                        onChange={(e) =>
                          saveEmulator({
                            ...activeEmulator,
                            launch_args_template: e.target.value,
                          })
                        }
                        className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 font-mono text-xs text-slate-200 outline-none focus:border-[#06C8C8]"
                      />
                    </label>
                  </div>

                  {/* Per-Platform ROM Folders */}
                  <div className="border-t border-white/[0.06] pt-4">
                    <h3 className="mb-2.5 text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                      Platforms & ROM Folders
                    </h3>
                    <div className="space-y-2.5">
                      {(activeEmulator.platforms ?? []).map((plat) => {
                        const folders: string[] = (() => {
                          try {
                            return JSON.parse(plat.rom_folders_json);
                          } catch {
                            return [];
                          }
                        })();
                        const excludes: string[] = (() => {
                          try {
                            return JSON.parse(plat.exclude_patterns_json);
                          } catch {
                            return [];
                          }
                        })();

                        return (
                          <div
                            key={plat.id}
                            className="rounded-lg border border-white/[0.06] bg-[#0E1015]/80 p-3 text-xs"
                          >
                            <div className="mb-2 flex items-center justify-between">
                              <span className="font-semibold text-[#2DD4BF]">{plat.platform_name}</span>
                              <span className="text-[11px] text-slate-500">
                                Exclusions: {excludes.join(', ') || 'None'}
                              </span>
                            </div>
                            <p className="mb-2.5 font-mono text-[11px] text-slate-300">
                              {folders.join(' ; ') || 'No ROM folders set'}
                            </p>
                            <div className="flex flex-wrap gap-4 text-[11px] text-slate-300">
                              <label className="flex items-center gap-1.5">
                                <input
                                  type="checkbox"
                                  checked={plat.scan_subfolders}
                                  onChange={() =>
                                    saveEmulator({
                                      ...activeEmulator,
                                      platforms: activeEmulator.platforms?.map((p) =>
                                        p.id === plat.id
                                          ? { ...p, scan_subfolders: !p.scan_subfolders }
                                          : p
                                      ),
                                    })
                                  }
                                  className="accent-[#06C8C8]"
                                />
                                Scan Subfolders
                              </label>
                              <label className="flex items-center gap-1.5">
                                <input
                                  type="checkbox"
                                  checked={plat.group_multi_disc}
                                  onChange={() =>
                                    saveEmulator({
                                      ...activeEmulator,
                                      platforms: activeEmulator.platforms?.map((p) =>
                                        p.id === plat.id
                                          ? { ...p, group_multi_disc: !p.group_multi_disc }
                                          : p
                                      ),
                                    })
                                  }
                                  className="accent-[#06C8C8]"
                                />
                                Multi-Disc Grouping (.m3u / Disc 1–2)
                              </label>
                            </div>
                          </div>
                        );
                      })}
                    </div>
                  </div>

                  {/* Auto-Update */}
                  <div className="flex items-center justify-between border-t border-white/[0.06] pt-4 text-xs">
                    <div className="flex items-center gap-3">
                      <ToggleSwitch
                        checked={activeEmulator.auto_update_enabled}
                        onChange={() =>
                          saveEmulator({
                            ...activeEmulator,
                            auto_update_enabled: !activeEmulator.auto_update_enabled,
                          })
                        }
                      />
                      <div>
                        <p className="font-medium text-slate-200">Auto-Update Emulator</p>
                        <p className="text-[11px] text-slate-500">
                          Installed: {activeEmulator.installed_version ?? 'Unknown'}
                        </p>
                      </div>
                    </div>
                    <button
                      type="button"
                      onClick={() =>
                        pushToast(
                          `${activeEmulator.name} is up to date`,
                          `Latest version ${activeEmulator.installed_version ?? '1.0'} installed.`,
                          'success'
                        )
                      }
                      className="rounded-lg border border-white/12 bg-[#1A202E] px-3 py-1.5 font-medium text-slate-200 hover:border-[#06C8C8]/50"
                    >
                      Check for Update
                    </button>
                  </div>
                </div>
              )}
            </div>

            {/* Auto-Detect Confirmation Checklist Modal */}
            {detectOpen && (
              <div
                className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm"
                onClick={() => setDetectOpen(false)}
              >
                <div
                  className="arcus-animate-in w-full max-w-md rounded-2xl border border-white/12 bg-[#161B26] p-5 shadow-2xl"
                  onClick={(e) => e.stopPropagation()}
                >
                  <h3 className="text-base font-semibold text-white">Detected Emulators</h3>
                  <p className="mt-1 mb-4 text-xs text-slate-400">
                    Scanned C:\Emulators and standard Windows paths using offline definitions.
                  </p>
                  <div className="space-y-2">
                    {[
                      { key: 'dolphin', name: 'Dolphin', detail: 'GameCube, Wii • v2409' },
                      { key: 'rpcs3', name: 'RPCS3', detail: 'PS3 • v0.0.34' },
                      { key: 'cemu', name: 'Cemu', detail: 'Wii U • v2.4' },
                    ].map((item) => (
                      <label
                        key={item.key}
                        className="flex cursor-pointer items-center justify-between rounded-xl border border-white/10 bg-[#0E1015] px-3.5 py-2.5 text-xs"
                      >
                        <div>
                          <p className="font-semibold text-slate-100">{item.name}</p>
                          <p className="text-[11px] text-slate-400">{item.detail}</p>
                        </div>
                        <input
                          type="checkbox"
                          checked={detectedSelection[item.key] ?? false}
                          onChange={() =>
                            setDetectedSelection((prev) => ({
                              ...prev,
                              [item.key]: !prev[item.key],
                            }))
                          }
                          className="h-4 w-4 accent-[#06C8C8]"
                        />
                      </label>
                    ))}
                  </div>
                  <div className="mt-5 flex justify-end gap-2">
                    <button
                      type="button"
                      onClick={() => setDetectOpen(false)}
                      className="rounded-lg border border-white/10 bg-[#1A202E] px-3.5 py-1.5 text-xs text-slate-200"
                    >
                      Cancel
                    </button>
                    <button
                      type="button"
                      onClick={handleConfirmDetected}
                      className="rounded-lg bg-[#06C8C8] px-4 py-1.5 text-xs font-semibold text-[#081214]"
                    >
                      Add Selected
                    </button>
                  </div>
                </div>
              </div>
            )}
          </div>
        )}

        {/* TAB 4: METADATA & API KEYS */}
        {activeSettingsTab === 'metadata' && (
          <div className="max-w-3xl space-y-5">
            <div>
              <h1 className="text-2xl font-bold text-white">Metadata & API Keys</h1>
              <p className="mt-1 text-sm text-slate-400">
                Configure optional free keys for IGDB and SteamGridDB. Stored securely in Windows Credential Manager (DPAPI).
              </p>
            </div>

            <div className="rounded-xl border border-white/[0.08] bg-[#161B26] p-5 space-y-4">
              <div className="flex items-center justify-between">
                <div>
                  <h2 className="text-sm font-semibold text-white">IGDB (via Twitch Developer)</h2>
                  <p className="text-xs text-slate-400">
                    Primary source for franchises, retro/ROM metadata, release dates, and synopses.
                  </p>
                </div>
                <span className="rounded-full bg-[#06C8C8]/14 px-2.5 py-0.5 text-[10px] font-semibold text-[#2DD4BF]">
                  {settings.has_igdb_credentials ? 'Configured' : 'Not set'}
                </span>
              </div>
              <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <input
                  value={igdbClientId}
                  onChange={(e) => setIgdbClientId(e.target.value)}
                  placeholder="Twitch Client ID"
                  className="rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-xs text-slate-100 outline-none focus:border-[#06C8C8]"
                />
                <input
                  type="password"
                  value={igdbClientSecret}
                  onChange={(e) => setIgdbClientSecret(e.target.value)}
                  placeholder="Twitch Client Secret"
                  className="rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-xs text-slate-100 outline-none focus:border-[#06C8C8]"
                />
              </div>
              <button
                type="button"
                onClick={() => handleTestKey('igdb')}
                className="rounded-lg border border-[#06C8C8]/45 bg-[#06C8C8]/12 px-3.5 py-1.5 text-xs font-semibold text-[#2DD4BF] hover:bg-[#06C8C8]/20"
              >
                Test Connection
              </button>
            </div>

            <div className="rounded-xl border border-white/[0.08] bg-[#161B26] p-5 space-y-4">
              <div className="flex items-center justify-between">
                <div>
                  <h2 className="text-sm font-semibold text-white">SteamGridDB</h2>
                  <p className="text-xs text-slate-400">
                    Primary source for individual game 2:3 posters, 16:9 heroes, and transparent clear logos.
                  </p>
                </div>
                <span className="rounded-full bg-[#06C8C8]/14 px-2.5 py-0.5 text-[10px] font-semibold text-[#2DD4BF]">
                  {settings.has_steamgriddb_key ? 'Configured' : 'Not set'}
                </span>
              </div>
              <input
                type="password"
                value={sgdbKey}
                onChange={(e) => setSgdbKey(e.target.value)}
                placeholder="SteamGridDB API Key"
                className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-xs text-slate-100 outline-none focus:border-[#06C8C8]"
              />
              <button
                type="button"
                onClick={() => handleTestKey('steamgriddb')}
                className="rounded-lg border border-[#06C8C8]/45 bg-[#06C8C8]/12 px-3.5 py-1.5 text-xs font-semibold text-[#2DD4BF] hover:bg-[#06C8C8]/20"
              >
                Test Connection
              </button>
            </div>

            <div className="flex items-start gap-2.5 rounded-xl border border-white/[0.08] bg-[#161B26]/70 px-4 py-3 text-xs text-slate-400">
              <Info className="mt-0.5 h-4 w-4 shrink-0 text-[#06C8C8]" />
              <span>
                <strong className="text-slate-200">Zero-Key Fallback:</strong> If either key is left blank, Arcus automatically uses keyless public sources — Steam Store API (metadata & artwork), Wikidata (franchise links), and PCGamingWiki (controller support).
              </span>
            </div>
          </div>
        )}

        {/* TAB 5: BACKUP & BLACKLIST */}
        {activeSettingsTab === 'backup' && (
          <div className="max-w-3xl space-y-6">
            <div>
              <h1 className="text-2xl font-bold text-white">Backup & Blacklist</h1>
              <p className="mt-1 text-sm text-slate-400">
                Export or restore your local SQLite database and manage excluded games.
              </p>
            </div>

            {/* Backup & Restore */}
            <div className="rounded-xl border border-white/[0.08] bg-[#161B26] p-5 space-y-4">
              <div className="flex items-center gap-2.5">
                <Database className="h-4 w-4 text-[#06C8C8]" />
                <h2 className="text-sm font-semibold text-white">Library Backup</h2>
              </div>

              <label className="flex cursor-pointer items-center gap-2.5 text-xs text-slate-300">
                <input
                  type="checkbox"
                  checked={includeArtworkBackup}
                  onChange={(e) => setIncludeArtworkBackup(e.target.checked)}
                  className="h-4 w-4 accent-[#06C8C8]"
                />
                Include cached WebP artwork archive in backup
              </label>

              <div className="flex flex-wrap gap-2.5">
                <button
                  type="button"
                  onClick={() =>
                    pushToast(
                      'Backup exported',
                      includeArtworkBackup
                        ? 'Saved SQLite DB, settings & WebP artwork.'
                        : 'Saved SQLite DB & settings.',
                      'success'
                    )
                  }
                  className="flex items-center gap-1.5 rounded-lg bg-[#06C8C8] px-4 py-2 text-xs font-semibold text-[#081214] hover:bg-[#1ADADA]"
                >
                  <Download className="h-3.5 w-3.5" />
                  Export Backup
                </button>
                <button
                  type="button"
                  onClick={() => pushToast('Import backup', 'Select a .zip or .db backup file.', 'info')}
                  className="flex items-center gap-1.5 rounded-lg border border-white/12 bg-[#1A202E] px-4 py-2 text-xs font-medium text-slate-200 hover:border-white/25"
                >
                  <HardDrive className="h-3.5 w-3.5" />
                  Import Backup
                </button>
              </div>
            </div>

            {/* Blacklist Table */}
            <div className="rounded-xl border border-white/[0.08] bg-[#161B26] p-5">
              <h2 className="mb-1 text-sm font-semibold text-white">Blacklisted Items</h2>
              <p className="mb-4 text-xs text-slate-400">
                Excluded from future store syncs and ROM folder scans. Local files are never deleted.
              </p>

              {blacklist.length === 0 ? (
                <p className="rounded-lg border border-dashed border-white/10 p-6 text-center text-xs text-slate-500">
                  No blacklisted items.
                </p>
              ) : (
                <div className="overflow-hidden rounded-lg border border-white/[0.07]">
                  <table className="w-full text-left text-xs">
                    <thead className="bg-[#0E1015] text-[10px] font-semibold tracking-wider text-slate-400 uppercase">
                      <tr>
                        <th className="px-3.5 py-2.5">Title</th>
                        <th className="px-3.5 py-2.5">Source</th>
                        <th className="px-3.5 py-2.5">Identifier</th>
                        <th className="px-3.5 py-2.5 text-right">Action</th>
                      </tr>
                    </thead>
                    <tbody className="divide-y divide-white/[0.05]">
                      {blacklist.map((item) => (
                        <tr key={item.id} className="hover:bg-white/[0.02]">
                          <td className="px-3.5 py-2.5 font-medium text-slate-200">{item.title}</td>
                          <td className="px-3.5 py-2.5 text-slate-400 uppercase">{item.source_type}</td>
                          <td className="px-3.5 py-2.5 font-mono text-[11px] text-slate-500">
                            {item.identifier}
                          </td>
                          <td className="px-3.5 py-2.5 text-right">
                            <button
                              type="button"
                              onClick={() => restoreBlacklistedItem(item.id)}
                              className="inline-flex items-center gap-1 rounded-md border border-[#06C8C8]/40 bg-[#06C8C8]/10 px-2.5 py-1 text-[11px] font-medium text-[#2DD4BF] hover:bg-[#06C8C8]/20"
                            >
                              <RotateCcw className="h-3 w-3" />
                              Restore
                            </button>
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              )}
            </div>
          </div>
        )}
      </main>
    </div>
  );
}
