import { useEffect, useMemo, useState } from 'react';
import {
  ArrowDown,
  ArrowLeft,
  ArrowUp,
  Ban,
  Check,
  ChevronRight,
  Cpu,
  Database,
  ExternalLink,
  FolderOpen,
  HardDrive,
  KeyRound,
  Loader2,
  Plus,
  RefreshCw,
  RotateCcw,
  Search,
  Sparkles,
  Trash2,
  Upload,
} from 'lucide-react';
import { useArcus, type SettingsTab } from '../store/ArcusStore';
import { arcusApi } from '../lib/api';
import { toAssetUrl } from '../lib/artwork';
import type {
  DetectedEmulator,
  Emulator,
  EmulatorPreset,
  MetadataSourceConfig,
  OnGameLaunchBehavior,
  StoreLauncherType,
} from '../types/arcus';
import {
  formatRelativeDate,
  LAUNCHER_LABELS,
  METADATA_SOURCE_META,
  STORE_LAUNCHERS,
} from '../lib/format';
import { StoreIcon } from '../components/StoreIcons';

const NAV_TABS: { id: SettingsTab; label: string; icon: React.ReactNode }[] = [
  { id: 'general', label: 'General', icon: <HardDrive className="h-4 w-4" /> },
  { id: 'sync', label: 'Library Sync', icon: <RefreshCw className="h-4 w-4" /> },
  { id: 'metadata', label: 'Metadata & Sources', icon: <Sparkles className="h-4 w-4" /> },
  { id: 'emulators', label: 'Emulators', icon: <Cpu className="h-4 w-4" /> },
  { id: 'backup', label: 'Backup', icon: <Database className="h-4 w-4" /> },
  { id: 'blacklist', label: 'Blacklist', icon: <Ban className="h-4 w-4" /> },
];

export function SettingsView() {
  const {
    activeSettingsTab,
    setActiveSettingsTab,
    navigateLibrary,
    settings,
    updateSettings,
    toggleStoreEnabled,
    connectStore,
    disconnectStore,
    triggerSync,
    syncStatus,
    bannerManifest,
    refreshBannerManifest,
    refreshLibrary,
    emulators,
    saveEmulator,
    deleteEmulator,
    scanEmulatorRoms,
    blacklist,
    restoreBlacklistedItem,
    pushToast,
  } = useArcus();

  // Banner browser state
  const [bannerSearch, setBannerSearch] = useState('');
  const [bannerCategory, setBannerCategory] = useState('All');
  const [checkingBanners, setCheckingBanners] = useState(false);

  // Store auth extra state (Steam ID / API Key optional)
  const [steamIdInput, setSteamIdInput] = useState('');
  const [steamApiKeyInput, setSteamApiKeyInput] = useState('');

  // Metadata API key state
  const [igdbClientId, setIgdbClientId] = useState('');
  const [igdbSecret, setIgdbSecret] = useState('');
  const [sgdbKey, setSgdbKey] = useState('');
  const [testingKey, setTestingKey] = useState<'none' | 'igdb' | 'sgdb'>('none');

  // Emulator presets & detection state
  const [presets, setPresets] = useState<EmulatorPreset[]>([]);
  const [presetSearch, setPresetSearch] = useState('');
  const [presetDropdownOpen, setPresetDropdownOpen] = useState(false);
  const [detectingEmus, setDetectingEmus] = useState(false);
  const [detectedResults, setDetectedResults] = useState<DetectedEmulator[] | null>(null);
  const [refreshingDefs, setRefreshingDefs] = useState(false);
  const [scanningEmuId, setScanningEmuId] = useState<string | null>(null);
  const [emuRomFolders, setEmuRomFolders] = useState<Record<string, string>>({});

  useEffect(() => {
    if (activeSettingsTab === 'emulators' && presets.length === 0) {
      void arcusApi
        .listEmulatorPresets()
        .then((db) => {
          setPresets(db.emulators ?? []);
        })
        .catch(() => {});
    }
  }, [activeSettingsTab, presets.length]);

  useEffect(() => {
    const map: Record<string, string> = {};
    for (const emu of emulators) {
      try {
        const raw = emu.platforms?.[0]?.rom_folders_json;
        const arr = raw ? (JSON.parse(raw) as string[]) : [];
        map[emu.id] = arr[0] ?? '';
      } catch {
        map[emu.id] = '';
      }
    }
    setEmuRomFolders(map);
  }, [emulators]);

  const bannerCategories = useMemo(() => {
    if (!bannerManifest) return ['All'];
    const set = new Set<string>();
    for (const p of bannerManifest.platforms) {
      if (p.category) set.add(p.category);
    }
    return ['All', ...Array.from(set).sort()];
  }, [bannerManifest]);

  const filteredBannerPlatforms = useMemo(() => {
    if (!bannerManifest) return [];
    const q = bannerSearch.trim().toLowerCase();
    return bannerManifest.platforms
      .filter((p) => {
        if (bannerCategory !== 'All' && p.category !== bannerCategory) return false;
        if (!q) return true;
        return (
          p.name.toLowerCase().includes(q) ||
          p.id.toLowerCase().includes(q) ||
          p.aliases.some((a) => a.toLowerCase().includes(q))
        );
      })
      .slice(0, 80);
  }, [bannerManifest, bannerSearch, bannerCategory]);

  const filteredPresets = useMemo(() => {
    const q = presetSearch.trim().toLowerCase();
    if (!q) return presets.slice(0, 50);
    return presets
      .filter(
        (p) =>
          p.name.toLowerCase().includes(q) ||
          p.platforms.some((pl) => pl.toLowerCase().includes(q))
      )
      .slice(0, 50);
  }, [presets, presetSearch]);

  const handleCheckBannerUpdates = async () => {
    setCheckingBanners(true);
    try {
      const status = await arcusApi.checkBannerUpdates();
      if (status.error) {
        pushToast(`Banner check failed: ${status.error}`, 'error');
      } else if (status.update_available) {
        pushToast('New Banner Depot updates are available!', 'info');
      } else {
        pushToast('Platform banners are up to date', 'success');
      }
    } catch (err) {
      pushToast(`Banner check failed: ${String(err)}`, 'error');
    } finally {
      setCheckingBanners(false);
    }
  };

  const handleUploadCustomBanner = async (platformId: string) => {
    try {
      const file = await arcusApi.pickFile('Select Custom Platform Banner', [
        'png',
        'jpg',
        'jpeg',
        'webp',
      ]);
      if (!file) return;
      await arcusApi.uploadCustomBanner(platformId, file);
      await refreshLibrary();
      await refreshBannerManifest();
      pushToast(`Updated custom banner for ${platformId}`, 'success');
    } catch (err) {
      pushToast(`Custom banner upload failed: ${String(err)}`, 'error');
    }
  };

  const handleSaveSteamApi = async () => {
    try {
      if (steamApiKeyInput.trim()) {
        await arcusApi.saveCredential('steam_api_key', steamApiKeyInput.trim());
      }
      await connectStore('steam', {
        openPopup: false,
        accountId: steamIdInput.trim() || undefined,
      });
      setSteamApiKeyInput('');
    } catch (err) {
      pushToast(`Failed to save Steam config: ${String(err)}`, 'error');
    }
  };

  const handleTestIgdb = async () => {
    setTestingKey('igdb');
    try {
      if (igdbClientId.trim()) {
        await arcusApi.saveCredential('igdb_client_id', igdbClientId.trim());
      }
      if (igdbSecret.trim()) {
        await arcusApi.saveCredential('igdb_client_secret', igdbSecret.trim());
      }
      const ok = await arcusApi.testIgdbConnection();
      if (ok) {
        await refreshLibrary();
        pushToast('IGDB connection verified & saved', 'success');
      } else {
        pushToast('IGDB authentication failed — check Twitch Client ID & Secret', 'error');
      }
    } catch (err) {
      pushToast(`IGDB test failed: ${String(err)}`, 'error');
    } finally {
      setTestingKey('none');
    }
  };

  const handleTestSgdb = async () => {
    setTestingKey('sgdb');
    try {
      if (sgdbKey.trim()) {
        await arcusApi.saveCredential('steamgriddb_api_key', sgdbKey.trim());
      }
      const ok = await arcusApi.testSteamGridDbConnection();
      if (ok) {
        await refreshLibrary();
        pushToast('SteamGridDB connection verified & saved', 'success');
      } else {
        pushToast('SteamGridDB verification failed — check your API key', 'error');
      }
    } catch (err) {
      pushToast(`SteamGridDB test failed: ${String(err)}`, 'error');
    } finally {
      setTestingKey('none');
    }
  };

  const handleMoveMetadataSource = (index: number, delta: -1 | 1) => {
    const list = [...settings.metadata_sources];
    const target = index + delta;
    if (target < 0 || target >= list.length) return;
    [list[index], list[target]] = [list[target], list[index]];
    void updateSettings({ metadata_sources: list });
  };

  const handleToggleMetadataSource = (id: MetadataSourceConfig['id']) => {
    const next = settings.metadata_sources.map((s) =>
      s.id === id ? { ...s, enabled: !s.enabled } : s
    );
    void updateSettings({ metadata_sources: next });
  };

  const handleAddPresetEmulator = async (preset: EmulatorPreset) => {
    setPresetDropdownOpen(false);
    setPresetSearch('');
    const newEmu: Emulator = {
      id: `emu-${preset.id}-${Date.now()}`,
      name: preset.name,
      executable_path: '',
      working_dir: null,
      launch_args_template: preset.default_args || '"{rom_path}"',
      file_extensions_json: JSON.stringify(preset.file_extensions ?? []),
      preset_id: preset.id,
      auto_update_enabled: Boolean(preset.update_repo),
      installed_version: null,
      platforms: [
        {
          id: `plat-${preset.id}-${Date.now()}`,
          emulator_id: '',
          platform_name: preset.platforms[0] ?? preset.name,
          rom_folders_json: '[]',
          scan_subfolders: true,
          group_multi_disc: true,
          exclude_patterns_json: '[]',
        },
      ],
    };
    newEmu.platforms![0].emulator_id = newEmu.id;
    await saveEmulator(newEmu);
  };

  const handleAutoDetectEmulators = async (pickCustomFolder: boolean) => {
    let dirs: string[] = [];
    if (pickCustomFolder) {
      try {
        const picked = await arcusApi.pickFolder('Select Folder to Scan for Emulators');
        if (!picked) return;
        dirs = [picked];
      } catch (err) {
        pushToast(`Folder picker failed: ${String(err)}`, 'error');
        return;
      }
    }
    setDetectingEmus(true);
    try {
      const found = await arcusApi.detectEmulators(dirs);
      setDetectedResults(found);
      if (found.length === 0) {
        pushToast('No emulators found in the scanned directories.', 'info');
      } else {
        pushToast(`Detected ${found.length} emulator${found.length === 1 ? '' : 's'}!`, 'success');
      }
    } catch (err) {
      pushToast(`Auto-detect failed: ${String(err)}`, 'error');
    } finally {
      setDetectingEmus(false);
    }
  };

  const handleAddDetectedEmulator = async (det: DetectedEmulator) => {
    const id = `emu-${det.preset_id}-${Date.now()}`;
    await saveEmulator({
      id,
      name: det.name,
      executable_path: det.executable_path,
      working_dir: det.working_dir || null,
      launch_args_template: det.launch_args_template || '"{rom_path}"',
      file_extensions_json: JSON.stringify(det.file_extensions ?? []),
      preset_id: det.preset_id,
      auto_update_enabled: Boolean(det.update_repo),
      installed_version: det.installed_version,
      platforms: [
        {
          id: `plat-${id}`,
          emulator_id: id,
          platform_name: det.platforms[0] ?? det.name,
          rom_folders_json: '[]',
          scan_subfolders: true,
          group_multi_disc: true,
          exclude_patterns_json: '[]',
        },
      ],
    });
    setDetectedResults((prev) =>
      prev ? prev.filter((x) => x.executable_path !== det.executable_path) : null
    );
  };

  const handleRefreshEmulatorDefs = async () => {
    setRefreshingDefs(true);
    try {
      const count = await arcusApi.refreshEmulatorDefinitions();
      const db = await arcusApi.listEmulatorPresets();
      setPresets(db.emulators ?? []);
      pushToast(`Refreshed ${count} Playnite emulator definitions`, 'success');
    } catch (err) {
      pushToast(`Refresh failed: ${String(err)}`, 'error');
    } finally {
      setRefreshingDefs(false);
    }
  };

  const handlePickEmuExe = async (emu: Emulator) => {
    try {
      const file = await arcusApi.pickFile(`Select ${emu.name} Executable`, ['exe']);
      if (!file) return;
      await saveEmulator({ ...emu, executable_path: file });
    } catch (err) {
      pushToast(`File picker failed: ${String(err)}`, 'error');
    }
  };

  const handlePickRomFolder = async (emu: Emulator) => {
    try {
      const folder = await arcusApi.pickFolder(`Select ROM Folder for ${emu.name}`);
      if (!folder) return;
      setEmuRomFolders((prev) => ({ ...prev, [emu.id]: folder }));
      const existingPlat = emu.platforms?.[0];
      const nextPlatforms = [
        {
          id: existingPlat?.id ?? `plat-${emu.id}`,
          emulator_id: emu.id,
          platform_name: existingPlat?.platform_name ?? emu.name,
          rom_folders_json: JSON.stringify([folder]),
          scan_subfolders: existingPlat?.scan_subfolders ?? true,
          group_multi_disc: existingPlat?.group_multi_disc ?? true,
          exclude_patterns_json: existingPlat?.exclude_patterns_json ?? '[]',
        },
      ];
      await saveEmulator({ ...emu, platforms: nextPlatforms });
    } catch (err) {
      pushToast(`Folder picker failed: ${String(err)}`, 'error');
    }
  };

  const handleScanEmu = async (emu: Emulator) => {
    setScanningEmuId(emu.id);
    try {
      await scanEmulatorRoms(emu.id);
    } finally {
      setScanningEmuId(null);
    }
  };

  const handleBackup = async () => {
    try {
      const dir = await arcusApi.pickFolder('Select Backup Destination Folder');
      if (!dir) return;
      const sep = dir.includes('\\') ? '\\' : '/';
      const dest = `${dir}${sep}arcus-backup-${new Date().toISOString().slice(0, 10)}.sqlite`;
      const result = await arcusApi.backupLibrary(dest, false);
      pushToast(`Backup saved to ${result.backup_path}`, 'success');
    } catch (err) {
      pushToast(`Backup failed: ${String(err)}`, 'error');
    }
  };

  const handleRestore = async () => {
    try {
      const file = await arcusApi.pickFile('Select Arcus Backup File', ['sqlite', 'db']);
      if (!file) return;
      await arcusApi.restoreLibrary(file);
      await refreshLibrary();
      pushToast('Library restored from backup', 'success');
    } catch (err) {
      pushToast(`Restore failed: ${String(err)}`, 'error');
    }
  };

  return (
    <div className="flex min-h-0 flex-1 bg-[#0E1015]">
      {/* Left Settings Nav */}
      <aside className="flex w-60 shrink-0 flex-col border-r border-white/[0.06] bg-[#131722] p-3">
        <button
          type="button"
          onClick={() => navigateLibrary()}
          className="mb-4 flex items-center gap-2 rounded-lg px-3 py-2 text-xs font-medium text-[#2DD4BF] transition-colors hover:bg-[#06C8C8]/10"
        >
          <ArrowLeft className="h-4 w-4" />
          Back to Library
        </button>

        <div className="mb-2 px-3 text-[10px] font-semibold tracking-[0.14em] text-slate-500 uppercase">
          Settings
        </div>

        <nav className="space-y-0.5">
          {NAV_TABS.map((t) => {
            const active = activeSettingsTab === t.id;
            return (
              <button
                key={t.id}
                type="button"
                onClick={() => setActiveSettingsTab(t.id)}
                className={`relative flex w-full items-center gap-2.5 rounded-lg px-3 py-2 text-xs font-medium transition-colors ${
                  active
                    ? 'bg-[#06C8C8]/14 text-[#2DD4BF]'
                    : 'text-slate-300 hover:bg-white/[0.04] hover:text-white'
                }`}
              >
                {active && (
                  <span className="absolute top-1.5 bottom-1.5 left-0 w-[3px] rounded-full bg-[#06C8C8]" />
                )}
                {t.icon}
                <span>{t.label}</span>
              </button>
            );
          })}
        </nav>

        <div className="mt-auto px-3 pt-4 text-[10px] text-slate-600">
          Arcus v0.2.0 • Local SQLite
        </div>
      </aside>

      {/* Main Content */}
      <main className="flex-1 overflow-y-auto px-8 py-7">
        <div className="mx-auto max-w-4xl space-y-6">
          {/* ─── GENERAL ─────────────────────────────────────────────── */}
          {activeSettingsTab === 'general' && (
            <>
              <div>
                <h1 className="text-xl font-bold text-slate-100">General</h1>
                <p className="mt-1 text-xs text-slate-400">
                  Library layout, desktop startup behavior, and real Banner Depot platform overlays.
                </p>
              </div>

              <section className="rounded-2xl border border-white/[0.08] bg-[#161B26] p-5 space-y-4">
                <h2 className="text-sm font-semibold text-slate-100">Library Organization</h2>
                <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                  {(
                    [
                      {
                        mode: 'series_merged',
                        title: 'Merged Collections',
                        desc: 'Group franchise entries into stacked Collection cards (2×2 collage).',
                      },
                      {
                        mode: 'flat',
                        title: 'Flat Grid',
                        desc: 'Show every individual game directly in the main Library grid.',
                      },
                    ] as const
                  ).map((opt) => {
                    const active = settings.library_view_mode === opt.mode;
                    return (
                      <button
                        key={opt.mode}
                        type="button"
                        onClick={() => void updateSettings({ library_view_mode: opt.mode })}
                        className={`rounded-xl border p-4 text-left transition-colors ${
                          active
                            ? 'border-[#06C8C8] bg-[#06C8C8]/12'
                            : 'border-white/10 bg-[#0E1015] hover:border-white/20'
                        }`}
                      >
                        <div className="flex items-center justify-between">
                          <span className="text-xs font-semibold text-slate-100">{opt.title}</span>
                          {active && <Check className="h-4 w-4 text-[#06C8C8]" />}
                        </div>
                        <p className="mt-1 text-[11px] text-slate-400">{opt.desc}</p>
                      </button>
                    );
                  })}
                </div>
              </section>

              <section className="rounded-2xl border border-white/[0.08] bg-[#161B26] p-5 space-y-3">
                <h2 className="text-sm font-semibold text-slate-100">Window & Startup</h2>
                <label className="flex cursor-pointer items-center justify-between py-1 text-xs text-slate-200">
                  <span>Close to system tray</span>
                  <input
                    type="checkbox"
                    checked={settings.close_to_tray}
                    onChange={(e) => void updateSettings({ close_to_tray: e.target.checked })}
                    className="h-4 w-4 accent-[#06C8C8]"
                  />
                </label>
                <label className="flex cursor-pointer items-center justify-between py-1 text-xs text-slate-200">
                  <span>Start Arcus with Windows</span>
                  <input
                    type="checkbox"
                    checked={settings.start_with_windows}
                    onChange={(e) => void updateSettings({ start_with_windows: e.target.checked })}
                    className="h-4 w-4 accent-[#06C8C8]"
                  />
                </label>
                <label className="flex items-center justify-between py-1 text-xs text-slate-200">
                  <span>When launching a game</span>
                  <select
                    value={settings.on_game_launch}
                    onChange={(e) =>
                      void updateSettings({
                        on_game_launch: e.target.value as OnGameLaunchBehavior,
                      })
                    }
                    className="rounded-lg border border-white/10 bg-[#0E1015] px-3 py-1.5 text-xs text-slate-100 outline-none"
                  >
                    <option value="minimize_to_tray">Minimize to tray</option>
                    <option value="minimize">Minimize window</option>
                    <option value="stay_open">Stay open</option>
                  </select>
                </label>
              </section>

              {/* REAL 564 Banner Depot WebP Browser */}
              <section className="rounded-2xl border border-white/[0.08] bg-[#161B26] p-5 space-y-4">
                <div className="flex flex-wrap items-center justify-between gap-3">
                  <div>
                    <h2 className="text-sm font-semibold text-slate-100">
                      Platform Banners{' '}
                      {bannerManifest && (
                        <span className="ml-1.5 text-[11px] font-normal text-slate-400">
                          ({bannerManifest.platform_count} platforms • {bannerManifest.banner_count} banners • EU defaults)
                        </span>
                      )}
                    </h2>
                    <p className="mt-0.5 text-[11px] text-slate-400">
                      Bundled Banner Depot WebP overlays displayed across the top edge of game posters.
                    </p>
                  </div>
                  <div className="flex items-center gap-3">
                    <button
                      type="button"
                      disabled={checkingBanners}
                      onClick={() => void handleCheckBannerUpdates()}
                      className="flex items-center gap-1.5 rounded-lg border border-white/10 bg-[#1A202E] px-3 py-1.5 text-xs text-slate-200 hover:border-[#06C8C8]/50 disabled:opacity-50"
                    >
                      <RefreshCw className={`h-3.5 w-3.5 ${checkingBanners ? 'animate-spin' : ''}`} />
                      Check Updates
                    </button>
                    <label className="flex cursor-pointer items-center gap-2 text-xs text-slate-200">
                      <input
                        type="checkbox"
                        checked={settings.show_platform_banners}
                        onChange={(e) =>
                          void updateSettings({ show_platform_banners: e.target.checked })
                        }
                        className="h-4 w-4 accent-[#06C8C8]"
                      />
                      Enabled
                    </label>
                  </div>
                </div>

                {/* Search + Category filter pills */}
                <div className="space-y-2.5">
                  <div className="flex items-center gap-2 rounded-lg border border-white/10 bg-[#0E1015] px-3 py-1.5">
                    <Search className="h-3.5 w-3.5 text-slate-400" />
                    <input
                      value={bannerSearch}
                      onChange={(e) => setBannerSearch(e.target.value)}
                      placeholder="Search 265 platforms (e.g. PlayStation 2, Mega Drive, GameCube, PC)..."
                      className="w-full bg-transparent text-xs text-slate-100 placeholder-slate-500 outline-none"
                    />
                  </div>
                  <div className="arcus-no-scrollbar flex gap-1.5 overflow-x-auto pb-1">
                    {bannerCategories.map((cat) => (
                      <button
                        key={cat}
                        type="button"
                        onClick={() => setBannerCategory(cat)}
                        className={`shrink-0 rounded-full px-3 py-1 text-[11px] font-medium transition-colors ${
                          bannerCategory === cat
                            ? 'bg-[#06C8C8] text-[#081214]'
                            : 'border border-white/10 bg-[#0E1015] text-slate-300 hover:border-white/25'
                        }`}
                      >
                        {cat}
                      </button>
                    ))}
                  </div>
                </div>

                {!bannerManifest ? (
                  <p className="py-8 text-center text-xs text-slate-500">
                    Banner Depot manifest is available inside the Arcus desktop runtime.
                  </p>
                ) : (
                  <div className="max-h-[480px] space-y-3 overflow-y-auto pr-1">
                    {filteredBannerPlatforms.map((plat) => {
                      const selectedFile =
                        settings.selected_platform_banners[plat.id] ?? plat.default_banner;
                      const customPath = settings.custom_platform_banners?.[plat.id];
                      return (
                        <div
                          key={plat.id}
                          className="rounded-xl border border-white/[0.06] bg-[#0E1015]/80 p-3"
                        >
                          <div className="mb-2 flex items-center justify-between gap-2">
                            <div className="min-w-0">
                              <span className="text-xs font-semibold text-slate-100">
                                {plat.name}
                              </span>
                              <span className="ml-2 text-[10px] text-slate-500">
                                {plat.category} • {plat.variants.length} variant
                                {plat.variants.length === 1 ? '' : 's'}
                              </span>
                            </div>
                            <button
                              type="button"
                              onClick={() => void handleUploadCustomBanner(plat.id)}
                              className="flex items-center gap-1 rounded-lg border border-white/10 bg-[#161B26] px-2.5 py-1 text-[10px] text-slate-300 hover:border-[#06C8C8]/50 hover:text-white"
                            >
                              <Upload className="h-3 w-3" />
                              Upload Custom
                            </button>
                          </div>

                          <div className="grid grid-cols-2 gap-2 sm:grid-cols-3 md:grid-cols-4">
                            {customPath && (
                              <div className="overflow-hidden rounded-lg border-2 border-[#06C8C8] bg-[#161B26]">
                                <img
                                  src={toAssetUrl(customPath)}
                                  alt={`${plat.name} custom`}
                                  loading="lazy"
                                  className="h-8 w-full object-cover"
                                />
                                <div className="truncate px-1.5 py-1 text-[10px] text-[#2DD4BF]">
                                  Custom Upload
                                </div>
                              </div>
                            )}
                            {plat.variants.map((v) => {
                              const active = !customPath && selectedFile === v.file;
                              const imgSrc = toAssetUrl(v.resolved_file_path ?? v.file);
                              return (
                                <button
                                  key={v.file}
                                  type="button"
                                  onClick={() =>
                                    void updateSettings({
                                      selected_platform_banners: {
                                        ...settings.selected_platform_banners,
                                        [plat.id]: v.file,
                                      },
                                    })
                                  }
                                  className={`overflow-hidden rounded-lg border text-left transition-colors ${
                                    active
                                      ? 'border-[#06C8C8] ring-1 ring-[#06C8C8]/50'
                                      : 'border-white/10 hover:border-white/30'
                                  }`}
                                >
                                  {imgSrc && (
                                    <img
                                      src={imgSrc}
                                      alt={v.label}
                                      loading="lazy"
                                      className="h-8 w-full object-cover bg-[#161B26]"
                                    />
                                  )}
                                  <div className="flex items-center justify-between gap-1 bg-[#161B26] px-1.5 py-1 text-[10px]">
                                    <span className="truncate text-slate-300">{v.label}</span>
                                    <span className="shrink-0 rounded bg-white/5 px-1 text-[9px] text-slate-400">
                                      {v.region}
                                    </span>
                                  </div>
                                </button>
                              );
                            })}
                          </div>
                        </div>
                      );
                    })}
                    {bannerManifest.platforms.length > 80 && !bannerSearch && bannerCategory === 'All' && (
                      <p className="text-center text-[11px] text-slate-500">
                        Showing first 80 of {bannerManifest.platforms.length} platforms. Use search or category pills to browse all.
                      </p>
                    )}
                  </div>
                )}
              </section>
            </>
          )}

          {/* ─── LIBRARY SYNC ────────────────────────────────────────── */}
          {activeSettingsTab === 'sync' && (
            <>
              <div className="flex flex-wrap items-center justify-between gap-3">
                <div>
                  <h1 className="text-xl font-bold text-slate-100">Library Sync</h1>
                  <p className="mt-1 text-xs text-slate-400">
                    All stores start disabled until you connect them. Sync pulls installed & owned games directly into SQLite.
                  </p>
                </div>
                <button
                  type="button"
                  disabled={syncStatus.is_syncing}
                  onClick={() => void triggerSync('all', true)}
                  className="flex items-center gap-1.5 rounded-lg bg-[#06C8C8] px-4 py-2 text-xs font-semibold text-[#081214] hover:bg-[#1ADADA] disabled:opacity-50"
                >
                  <RefreshCw className={`h-3.5 w-3.5 ${syncStatus.is_syncing ? 'animate-spin' : ''}`} />
                  Sync All Enabled Stores
                </button>
              </div>

              <div className="space-y-3">
                {STORE_LAUNCHERS.map((store: StoreLauncherType) => {
                  const cfg = settings.stores[store];
                  const running = syncStatus.stores[store]?.is_running;
                  return (
                    <div
                      key={store}
                      className="rounded-2xl border border-white/[0.08] bg-[#161B26] p-4"
                    >
                      <div className="flex flex-wrap items-center justify-between gap-3">
                        <div className="flex items-center gap-3">
                          <div className="flex h-10 w-10 items-center justify-center rounded-xl bg-[#0E1015]">
                            <StoreIcon store={store} className="h-5 w-5 text-[#06C8C8]" />
                          </div>
                          <div>
                            <div className="flex items-center gap-2">
                              <h3 className="text-sm font-semibold text-slate-100">
                                {LAUNCHER_LABELS[store]}
                              </h3>
                              <span
                                className={`rounded-full px-2 py-0.5 text-[10px] font-semibold ${
                                  cfg.connected
                                    ? 'border border-[#06C8C8]/40 bg-[#06C8C8]/14 text-[#2DD4BF]'
                                    : 'border border-white/10 bg-white/5 text-slate-400'
                                }`}
                              >
                                {cfg.connected ? 'Connected' : 'Not Connected'}
                              </span>
                            </div>
                            <p className="text-[11px] text-slate-400">
                              {cfg.last_game_count} games • Last synced:{' '}
                              {formatRelativeDate(cfg.last_synced_at)}
                            </p>
                          </div>
                        </div>

                        <div className="flex flex-wrap items-center gap-2">
                          <label className="flex cursor-pointer items-center gap-1.5 text-xs text-slate-300 mr-1">
                            <input
                              type="checkbox"
                              checked={cfg.enabled}
                              onChange={(e) => void toggleStoreEnabled(store, e.target.checked)}
                              className="h-4 w-4 accent-[#06C8C8]"
                            />
                            Enable
                          </label>

                          <button
                            type="button"
                            onClick={() => void connectStore(store, { openPopup: true })}
                            className="flex items-center gap-1.5 rounded-lg border border-white/12 bg-[#1A202E] px-3 py-1.5 text-xs text-slate-200 hover:border-[#06C8C8]/50"
                          >
                            <ExternalLink className="h-3.5 w-3.5" />
                            Sign In
                          </button>

                          {cfg.connected ? (
                            <button
                              type="button"
                              onClick={() => void disconnectStore(store)}
                              className="rounded-lg border border-rose-500/30 bg-rose-500/10 px-3 py-1.5 text-xs text-rose-300 hover:bg-rose-500/20"
                            >
                              Disconnect
                            </button>
                          ) : (
                            <button
                              type="button"
                              onClick={() => void connectStore(store, { openPopup: false })}
                              className="rounded-lg border border-[#06C8C8]/40 bg-[#06C8C8]/12 px-3 py-1.5 text-xs font-medium text-[#2DD4BF] hover:bg-[#06C8C8]/20"
                            >
                              Mark Connected
                            </button>
                          )}

                          <button
                            type="button"
                            disabled={running}
                            onClick={() => void triggerSync(store, true)}
                            className="flex items-center gap-1.5 rounded-lg bg-[#06C8C8] px-3 py-1.5 text-xs font-semibold text-[#081214] hover:bg-[#1ADADA] disabled:opacity-50"
                          >
                            <RefreshCw className={`h-3.5 w-3.5 ${running ? 'animate-spin' : ''}`} />
                            Sync Now
                          </button>
                        </div>
                      </div>

                      {store === 'steam' && (
                        <div className="mt-3 flex flex-wrap items-center gap-2 border-t border-white/[0.06] pt-3">
                          <input
                            value={steamIdInput}
                            onChange={(e) => setSteamIdInput(e.target.value)}
                            placeholder="SteamID64 (optional for full owned games)"
                            className="min-w-[210px] flex-1 rounded-lg border border-white/10 bg-[#0E1015] px-3 py-1.5 text-xs text-slate-100 outline-none focus:border-[#06C8C8]/60"
                          />
                          <input
                            type="password"
                            value={steamApiKeyInput}
                            onChange={(e) => setSteamApiKeyInput(e.target.value)}
                            placeholder="Steam Web API Key (saved via DPAPI)"
                            className="min-w-[210px] flex-1 rounded-lg border border-white/10 bg-[#0E1015] px-3 py-1.5 text-xs text-slate-100 outline-none focus:border-[#06C8C8]/60"
                          />
                          <button
                            type="button"
                            onClick={() => void handleSaveSteamApi()}
                            className="rounded-lg border border-white/12 bg-[#1A202E] px-3 py-1.5 text-xs font-medium text-slate-200 hover:border-[#06C8C8]/50"
                          >
                            Save Steam ID / Key
                          </button>
                        </div>
                      )}
                    </div>
                  );
                })}
              </div>
            </>
          )}

          {/* ─── METADATA & SOURCES ──────────────────────────────────── */}
          {activeSettingsTab === 'metadata' && (
            <>
              <div>
                <h1 className="text-xl font-bold text-slate-100">Metadata & Sources</h1>
                <p className="mt-1 text-xs text-slate-400">
                  Order and toggle metadata & artwork providers. Arcus merges fields in priority order from top to bottom.
                </p>
              </div>

              <section className="rounded-2xl border border-white/[0.08] bg-[#161B26] p-5 space-y-2.5">
                <h2 className="mb-3 text-sm font-semibold text-slate-100">Source Priority Order</h2>
                {settings.metadata_sources.map((src, idx) => {
                  const meta = METADATA_SOURCE_META[src.id];
                  return (
                    <div
                      key={src.id}
                      className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-white/[0.06] bg-[#0E1015] px-4 py-3"
                    >
                      <div className="flex items-center gap-3">
                        <span className="flex h-6 w-6 items-center justify-center rounded-full bg-white/5 text-[11px] font-bold text-slate-400">
                          {idx + 1}
                        </span>
                        <div>
                          <div className="flex items-center gap-2">
                            <span className="text-xs font-semibold text-slate-100">
                              {meta.name}
                            </span>
                            {!meta.requiresKey ? (
                              <span className="rounded-full border border-emerald-500/30 bg-emerald-500/12 px-2 py-0.5 text-[10px] font-medium text-emerald-300">
                                Keyless — ready out of the box
                              </span>
                            ) : (
                              <span className="rounded-full border border-amber-400/30 bg-amber-400/12 px-2 py-0.5 text-[10px] font-medium text-amber-300">
                                API Key Required
                              </span>
                            )}
                          </div>
                          <p className="mt-0.5 text-[11px] text-slate-500">{meta.description}</p>
                        </div>
                      </div>

                      <div className="flex items-center gap-2">
                        <button
                          type="button"
                          disabled={idx === 0}
                          onClick={() => handleMoveMetadataSource(idx, -1)}
                          className="rounded-lg border border-white/10 bg-[#161B26] p-1.5 text-slate-300 hover:border-[#06C8C8]/50 disabled:opacity-30"
                          title="Move up"
                        >
                          <ArrowUp className="h-3.5 w-3.5" />
                        </button>
                        <button
                          type="button"
                          disabled={idx === settings.metadata_sources.length - 1}
                          onClick={() => handleMoveMetadataSource(idx, 1)}
                          className="rounded-lg border border-white/10 bg-[#161B26] p-1.5 text-slate-300 hover:border-[#06C8C8]/50 disabled:opacity-30"
                          title="Move down"
                        >
                          <ArrowDown className="h-3.5 w-3.5" />
                        </button>
                        <label className="ml-2 flex cursor-pointer items-center gap-1.5 text-xs text-slate-200">
                          <input
                            type="checkbox"
                            checked={src.enabled}
                            onChange={() => handleToggleMetadataSource(src.id)}
                            className="h-4 w-4 accent-[#06C8C8]"
                          />
                          Enabled
                        </label>
                      </div>
                    </div>
                  );
                })}
              </section>

              {/* IGDB Credentials */}
              <section className="rounded-2xl border border-white/[0.08] bg-[#161B26] p-5 space-y-3">
                <div className="flex items-center justify-between">
                  <div className="flex items-center gap-2">
                    <KeyRound className="h-4 w-4 text-[#06C8C8]" />
                    <h2 className="text-sm font-semibold text-slate-100">IGDB (Twitch OAuth)</h2>
                  </div>
                  {settings.has_igdb_credentials && (
                    <span className="rounded-full border border-[#06C8C8]/40 bg-[#06C8C8]/14 px-2 py-0.5 text-[10px] font-semibold text-[#2DD4BF]">
                      Saved in DPAPI
                    </span>
                  )}
                </div>
                <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                  <input
                    value={igdbClientId}
                    onChange={(e) => setIgdbClientId(e.target.value)}
                    placeholder="Twitch Client ID"
                    className="rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-xs text-slate-100 outline-none focus:border-[#06C8C8]/60"
                  />
                  <input
                    type="password"
                    value={igdbSecret}
                    onChange={(e) => setIgdbSecret(e.target.value)}
                    placeholder="Twitch Client Secret"
                    className="rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-xs text-slate-100 outline-none focus:border-[#06C8C8]/60"
                  />
                </div>
                <button
                  type="button"
                  disabled={testingKey === 'igdb'}
                  onClick={() => void handleTestIgdb()}
                  className="flex items-center gap-1.5 rounded-lg bg-[#06C8C8] px-4 py-1.5 text-xs font-semibold text-[#081214] disabled:opacity-50"
                >
                  {testingKey === 'igdb' && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                  Save & Test IGDB
                </button>
              </section>

              {/* SteamGridDB Credentials */}
              <section className="rounded-2xl border border-white/[0.08] bg-[#161B26] p-5 space-y-3">
                <div className="flex items-center justify-between">
                  <div className="flex items-center gap-2">
                    <KeyRound className="h-4 w-4 text-[#06C8C8]" />
                    <h2 className="text-sm font-semibold text-slate-100">SteamGridDB</h2>
                  </div>
                  {settings.has_steamgriddb_key && (
                    <span className="rounded-full border border-[#06C8C8]/40 bg-[#06C8C8]/14 px-2 py-0.5 text-[10px] font-semibold text-[#2DD4BF]">
                      Saved in DPAPI
                    </span>
                  )}
                </div>
                <div className="flex flex-wrap gap-2">
                  <input
                    type="password"
                    value={sgdbKey}
                    onChange={(e) => setSgdbKey(e.target.value)}
                    placeholder="SteamGridDB API Key"
                    className="flex-1 rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-xs text-slate-100 outline-none focus:border-[#06C8C8]/60"
                  />
                  <button
                    type="button"
                    disabled={testingKey === 'sgdb'}
                    onClick={() => void handleTestSgdb()}
                    className="flex items-center gap-1.5 rounded-lg bg-[#06C8C8] px-4 py-2 text-xs font-semibold text-[#081214] disabled:opacity-50"
                  >
                    {testingKey === 'sgdb' && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                    Save & Test Key
                  </button>
                </div>
              </section>
            </>
          )}

          {/* ─── EMULATORS (PLAYNITE 100+ DATABASE) ──────────────────── */}
          {activeSettingsTab === 'emulators' && (
            <>
              <div className="flex flex-wrap items-center justify-between gap-3">
                <div>
                  <h1 className="text-xl font-bold text-slate-100">Emulators</h1>
                  <p className="mt-1 text-xs text-slate-400">
                    Powered by Playnite&apos;s emulator database ({presets.length || '100+'} presets). Scan real folders — no fake auto-detections.
                  </p>
                </div>
                <div className="flex flex-wrap gap-2">
                  <button
                    type="button"
                    disabled={refreshingDefs}
                    onClick={() => void handleRefreshEmulatorDefs()}
                    className="flex items-center gap-1.5 rounded-lg border border-white/12 bg-[#161B26] px-3 py-1.5 text-xs text-slate-200 hover:border-[#06C8C8]/50 disabled:opacity-50"
                  >
                    <RefreshCw className={`h-3.5 w-3.5 ${refreshingDefs ? 'animate-spin' : ''}`} />
                    Refresh Emulator Database
                  </button>
                  <button
                    type="button"
                    disabled={detectingEmus}
                    onClick={() => void handleAutoDetectEmulators(true)}
                    className="flex items-center gap-1.5 rounded-lg border border-white/12 bg-[#161B26] px-3 py-1.5 text-xs text-slate-200 hover:border-[#06C8C8]/50 disabled:opacity-50"
                  >
                    <FolderOpen className="h-3.5 w-3.5 text-[#06C8C8]" />
                    Scan Folder
                  </button>
                  <button
                    type="button"
                    disabled={detectingEmus}
                    onClick={() => void handleAutoDetectEmulators(false)}
                    className="flex items-center gap-1.5 rounded-lg bg-[#06C8C8] px-3.5 py-1.5 text-xs font-semibold text-[#081214] hover:bg-[#1ADADA] disabled:opacity-50"
                  >
                    {detectingEmus ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <Search className="h-3.5 w-3.5" />
                    )}
                    Auto-Detect Emulators
                  </button>
                </div>
              </div>

              {/* Real detected emulators banner */}
              {detectedResults && detectedResults.length > 0 && (
                <section className="rounded-2xl border border-[#06C8C8]/40 bg-[#06C8C8]/10 p-4 space-y-2.5">
                  <div className="flex items-center justify-between">
                    <h3 className="text-xs font-semibold text-[#2DD4BF]">
                      Detected Emulators ({detectedResults.length})
                    </h3>
                    <button
                      type="button"
                      onClick={() => setDetectedResults(null)}
                      className="text-[11px] text-slate-400 hover:text-white"
                    >
                      Dismiss
                    </button>
                  </div>
                  {detectedResults.map((det) => (
                    <div
                      key={det.executable_path}
                      className="flex items-center justify-between gap-3 rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2"
                    >
                      <div className="min-w-0">
                        <p className="text-xs font-semibold text-slate-100">
                          {det.name}{' '}
                          {det.installed_version && (
                            <span className="text-[10px] font-normal text-slate-400">
                              v{det.installed_version}
                            </span>
                          )}
                        </p>
                        <p className="truncate font-mono text-[10px] text-slate-500">
                          {det.executable_path}
                        </p>
                      </div>
                      <button
                        type="button"
                        onClick={() => void handleAddDetectedEmulator(det)}
                        className="shrink-0 rounded-lg bg-[#06C8C8] px-3 py-1 text-xs font-semibold text-[#081214]"
                      >
                        Add
                      </button>
                    </div>
                  ))}
                </section>
              )}

              {/* Searchable Playnite Preset Picker */}
              <div className="relative">
                <button
                  type="button"
                  onClick={() => setPresetDropdownOpen((o) => !o)}
                  className="flex items-center gap-2 rounded-lg border border-white/12 bg-[#161B26] px-3.5 py-2 text-xs font-medium text-slate-200 hover:border-[#06C8C8]/50"
                >
                  <Plus className="h-3.5 w-3.5 text-[#06C8C8]" />
                  Add Emulator from Playnite Presets ({presets.length})
                  <ChevronRight
                    className={`h-3.5 w-3.5 transition-transform ${
                      presetDropdownOpen ? 'rotate-90' : ''
                    }`}
                  />
                </button>
                {presetDropdownOpen && (
                  <div className="arcus-animate-in mt-2 rounded-xl border border-white/12 bg-[#161B26] p-3 shadow-2xl">
                    <input
                      autoFocus
                      value={presetSearch}
                      onChange={(e) => setPresetSearch(e.target.value)}
                      placeholder="Search emulators or platforms (e.g. PCSX2, Dolphin, SNES, RetroArch)..."
                      className="mb-2.5 w-full rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-xs text-slate-100 outline-none focus:border-[#06C8C8]/60"
                    />
                    <div className="max-h-64 space-y-1 overflow-y-auto">
                      {filteredPresets.map((p) => (
                        <button
                          key={p.id}
                          type="button"
                          onClick={() => void handleAddPresetEmulator(p)}
                          className="flex w-full items-center justify-between rounded-lg px-3 py-2 text-left text-xs text-slate-200 hover:bg-white/6"
                        >
                          <span className="font-medium">{p.name}</span>
                          <span className="truncate pl-4 text-[10px] text-slate-500">
                            {p.platforms.slice(0, 3).join(', ')}
                          </span>
                        </button>
                      ))}
                      {filteredPresets.length === 0 && (
                        <p className="py-4 text-center text-xs text-slate-500">
                          No matching presets found.
                        </p>
                      )}
                    </div>
                  </div>
                )}
              </div>

              {/* Configured emulators */}
              <div className="space-y-3">
                {emulators.length === 0 ? (
                  <div className="rounded-xl border border-dashed border-white/10 p-10 text-center text-xs text-slate-500">
                    No emulators configured yet. Use Auto-Detect Emulators or add one from Playnite presets above.
                  </div>
                ) : (
                  emulators.map((emu) => (
                    <div
                      key={emu.id}
                      className="rounded-2xl border border-white/[0.08] bg-[#161B26] p-4 space-y-3"
                    >
                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <div className="flex items-center gap-2.5">
                          <Cpu className="h-4 w-4 text-[#06C8C8]" />
                          <span className="text-sm font-semibold text-slate-100">{emu.name}</span>
                          {emu.installed_version && (
                            <span className="rounded bg-white/5 px-2 py-0.5 text-[10px] text-slate-400">
                              v{emu.installed_version}
                            </span>
                          )}
                        </div>
                        <div className="flex items-center gap-2">
                          <button
                            type="button"
                            disabled={scanningEmuId === emu.id}
                            onClick={() => void handleScanEmu(emu)}
                            className="flex items-center gap-1.5 rounded-lg bg-[#06C8C8] px-3 py-1.5 text-xs font-semibold text-[#081214] disabled:opacity-50"
                          >
                            <RefreshCw
                              className={`h-3.5 w-3.5 ${
                                scanningEmuId === emu.id ? 'animate-spin' : ''
                              }`}
                            />
                            Scan ROMs Now
                          </button>
                          <button
                            type="button"
                            onClick={() => void deleteEmulator(emu.id)}
                            className="rounded-lg border border-rose-500/30 bg-rose-500/10 p-1.5 text-rose-300 hover:bg-rose-500/20"
                            title="Delete emulator"
                          >
                            <Trash2 className="h-3.5 w-3.5" />
                          </button>
                        </div>
                      </div>

                      <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
                        <div>
                          <span className="mb-1 block text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                            Executable (.exe)
                          </span>
                          <div className="flex gap-2">
                            <input
                              readOnly
                              value={emu.executable_path}
                              placeholder="Select executable..."
                              className="flex-1 rounded-lg border border-white/10 bg-[#0E1015] px-2.5 py-1.5 font-mono text-[11px] text-slate-300"
                            />
                            <button
                              type="button"
                              onClick={() => void handlePickEmuExe(emu)}
                              className="rounded-lg border border-white/10 bg-[#1A202E] px-2.5 py-1.5 text-xs text-slate-200 hover:border-[#06C8C8]/50"
                            >
                              Browse
                            </button>
                          </div>
                        </div>
                        <div>
                          <span className="mb-1 block text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                            ROM Folder
                          </span>
                          <div className="flex gap-2">
                            <input
                              readOnly
                              value={emuRomFolders[emu.id] ?? ''}
                              placeholder="Select ROM folder..."
                              className="flex-1 rounded-lg border border-white/10 bg-[#0E1015] px-2.5 py-1.5 font-mono text-[11px] text-slate-300"
                            />
                            <button
                              type="button"
                              onClick={() => void handlePickRomFolder(emu)}
                              className="rounded-lg border border-white/10 bg-[#1A202E] px-2.5 py-1.5 text-xs text-slate-200 hover:border-[#06C8C8]/50"
                            >
                              Browse
                            </button>
                          </div>
                        </div>
                      </div>
                    </div>
                  ))
                )}
              </div>
            </>
          )}

          {/* ─── BACKUP ──────────────────────────────────────────────── */}
          {activeSettingsTab === 'backup' && (
            <>
              <div>
                <h1 className="text-xl font-bold text-slate-100">Backup & Restore</h1>
                <p className="mt-1 text-xs text-slate-400">
                  Export or restore your complete SQLite library (games, collections, categories, settings).
                </p>
              </div>
              <section className="flex flex-wrap gap-3 rounded-2xl border border-white/[0.08] bg-[#161B26] p-5">
                <button
                  type="button"
                  onClick={() => void handleBackup()}
                  className="flex items-center gap-2 rounded-lg bg-[#06C8C8] px-4 py-2 text-xs font-semibold text-[#081214]"
                >
                  <Database className="h-4 w-4" />
                  Export Backup (.sqlite)
                </button>
                <button
                  type="button"
                  onClick={() => void handleRestore()}
                  className="flex items-center gap-2 rounded-lg border border-white/12 bg-[#1A202E] px-4 py-2 text-xs font-medium text-slate-200 hover:border-[#06C8C8]/50"
                >
                  <RotateCcw className="h-4 w-4 text-[#06C8C8]" />
                  Restore from Backup
                </button>
              </section>
            </>
          )}

          {/* ─── BLACKLIST ───────────────────────────────────────────── */}
          {activeSettingsTab === 'blacklist' && (
            <>
              <div>
                <h1 className="text-xl font-bold text-slate-100">Blacklist</h1>
                <p className="mt-1 text-xs text-slate-400">
                  Games removed & blacklisted from Arcus will be skipped during future syncs. Restoring never touches disk files.
                </p>
              </div>
              <div className="space-y-2">
                {blacklist.length === 0 ? (
                  <div className="rounded-xl border border-dashed border-white/10 p-10 text-center text-xs text-slate-500">
                    Blacklist is empty.
                  </div>
                ) : (
                  blacklist.map((item) => (
                    <div
                      key={item.id}
                      className="flex items-center justify-between gap-3 rounded-xl border border-white/[0.08] bg-[#161B26] px-4 py-3"
                    >
                      <div>
                        <p className="text-xs font-semibold text-slate-100">{item.title}</p>
                        <p className="text-[10px] text-slate-500">
                          {item.source_type} • {item.identifier}
                        </p>
                      </div>
                      <button
                        type="button"
                        onClick={() => void restoreBlacklistedItem(item.id)}
                        className="rounded-lg border border-[#06C8C8]/40 bg-[#06C8C8]/12 px-3 py-1.5 text-xs font-medium text-[#2DD4BF] hover:bg-[#06C8C8]/20"
                      >
                        Restore
                      </button>
                    </div>
                  ))
                )}
              </div>
            </>
          )}
        </div>
      </main>
    </div>
  );
}
