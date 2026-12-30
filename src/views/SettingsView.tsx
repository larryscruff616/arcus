import { useEffect, useMemo, useRef, useState } from 'react';
import {
  AlertTriangle,
  Ban,
  CalendarRange,
  Check,
  ChevronDown,
  ChevronRight,
  Clock,
  Cpu,
  Database,
  Download,
  ExternalLink,
  Eye,
  EyeOff,
  FolderOpen,
  HardDrive,
  KeyRound,
  Layers,
  Loader2,
  Palette,
  Pencil,
  Plus,
  RefreshCw,
  RotateCcw,
  Search,
  Sparkles,
  Store,
  Trash2,
  Upload,
  X,
} from 'lucide-react';
import { useArcus, type SettingsTab } from '../store/ArcusStore';
import { arcusApi } from '../lib/api';
import { getStorefrontBannerVariants, toAssetUrl } from '../lib/artwork';
import type {
  ArtworkProviderId,
  AutoBackupEntry,
  CollectionVisibilitySettings,
  CoverFitMode,
  PlatformBannerEntry,
  DetectedEmulator,
  Emulator,
  EmulatorPlatform,
  EmulatorPreset,
  GenerationRule,
  MetadataProviderId,
  MetadataRoutingKey,
  OnGameLaunchBehavior,
  RetroArchCoreInfo,
  SourceMetadataRoute,
  StoreLauncherType,
} from '../types/arcus';
import {
  compareNamesAZ,
  DEFAULT_COLLECTION_VISIBILITY,
  DEFAULT_GENERATIONS,
  DEFAULT_SOURCE_METADATA_ROUTES,
  formatIsoToDDMMYYYY,
  formatRelativeDate,
  getCategoryShowsCollections,
  getGenerationRangeLabel,
  isDefaultFlatCategory,
  LAUNCHER_LABELS,
  METADATA_ROUTING_KEYS,
  parseDDMMYYYYToIso,
  sortSeriesFlatAZ,
  STORE_LAUNCHERS,
  toSmartTitleCase,
} from '../lib/format';
import { StoreIcon } from '../components/StoreIcons';

type CollectionVisibilityToggleKey = Exclude<
  keyof CollectionVisibilitySettings,
  'category_overrides' | 'min_games_for_collection'
>;

const COLLECTION_VISIBILITY_OPTIONS: { key: CollectionVisibilityToggleKey; label: string }[] = [
  { key: 'show_in_library', label: 'All Games Library' },
  { key: 'show_in_favorites', label: 'Favorites' },
  { key: 'show_in_sources', label: 'Store / Source Filters' },
  { key: 'show_in_platform_filter', label: 'Platform Filter' },
  { key: 'show_in_controller_filter', label: 'Controller Filter' },
  { key: 'show_in_status_filter', label: 'Status Filter' },
  { key: 'show_in_generation_filter', label: 'Generation Filter' },
  { key: 'show_in_type_filter', label: 'Type (Remaster / Remake)' },
  { key: 'show_in_search', label: 'Search Results' },
];

function parseJsonStringArray(
  raw: string | null | undefined,
  keepEmpty = false
): string[] {
  if (!raw) return [];
  try {
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    const mapped = parsed.map((v) => String(v));
    return keepEmpty ? mapped : mapped.filter((v) => v.length > 0);
  } catch {
    return [];
  }
}

function formatExtensionsDraft(rawJson: string | null | undefined): string {
  return parseJsonStringArray(rawJson)
    .map((ext) => ext.trim().replace(/^\.+/, '').toLowerCase())
    .filter(Boolean)
    .join(', ');
}

function normalizeExtensionsInput(raw: string): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const token of raw.split(/[\s,;]+/)) {
    const clean = token.trim().replace(/^\.+/, '').toLowerCase();
    if (!clean) continue;
    const dotted = `.${clean}`;
    if (!seen.has(dotted)) {
      seen.add(dotted);
      out.push(dotted);
    }
  }
  return out;
}

function parseExcludePatternsInput(raw: string): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const token of raw.split(',')) {
    const clean = token.trim();
    if (!clean || seen.has(clean)) continue;
    seen.add(clean);
    out.push(clean);
  }
  return out;
}

function cloneEmulatorDraft(emu: Emulator): Emulator {
  return {
    ...emu,
    platforms: (emu.platforms ?? []).map((p) => ({ ...p })),
  };
}

function isRetroArchEmulator(
  emu: Pick<Emulator, 'preset_id' | 'name' | 'executable_path'>
): boolean {
  return (
    emu.preset_id === 'retroarch' ||
    emu.name.toLowerCase().includes('retroarch') ||
    emu.executable_path.toLowerCase().endsWith('retroarch.exe')
  );
}

function findMatchingRetroArchCore(
  plat: EmulatorPlatform,
  cores: RetroArchCoreInfo[]
): RetroArchCoreInfo | null {
  if (plat.profile_name === null) {
    return null;
  }
  if (plat.profile_name) {
    const byName = cores.find((c) => c.name === plat.profile_name);
    if (byName) return byName;
  }
  const argsLower = (plat.launch_args_template ?? '').toLowerCase();
  if (argsLower) {
    const byFile = cores.find(
      (c) => c.core_file && argsLower.includes(c.core_file.toLowerCase())
    );
    if (byFile) return byFile;
  }
  return null;
}

const NAV_TABS: { id: SettingsTab; label: string; icon: React.ReactNode }[] = [
  { id: 'general', label: 'General', icon: <HardDrive className="h-3.5 w-3.5" /> },
  { id: 'appearance', label: 'Appearance', icon: <Palette className="h-3.5 w-3.5" /> },
  { id: 'stores', label: 'Stores', icon: <Store className="h-3.5 w-3.5" /> },
  { id: 'emulators', label: 'Emulators', icon: <Cpu className="h-3.5 w-3.5" /> },
  { id: 'metadata', label: 'Metadata', icon: <Sparkles className="h-3.5 w-3.5" /> },
  { id: 'collections', label: 'Collections', icon: <Layers className="h-3.5 w-3.5" /> },
  { id: 'generations', label: 'Generations', icon: <CalendarRange className="h-3.5 w-3.5" /> },
  { id: 'data', label: 'Data', icon: <Database className="h-3.5 w-3.5" /> },
];

const ROUTING_SOURCE_LABELS: Record<MetadataRoutingKey, string> = {
  gog: 'GOG',
  steam: 'Steam',
  epic: 'Epic Games',
  ea: 'EA App',
  xbox: 'Xbox',
  ubisoft: 'Ubisoft Connect',
  emulator: 'ROMs / Emulators',
  custom: 'Manual / Custom',
};

const METADATA_PROVIDER_OPTIONS: { value: MetadataProviderId; label: string }[] = [
  { value: 'igdb', label: 'IGDB' },
  { value: 'gog', label: 'GOG' },
  { value: 'steam', label: 'Steam' },
  { value: 'launchbox', label: 'LaunchBox' },
];

const ARTWORK_PROVIDER_OPTIONS: { value: ArtworkProviderId; label: string }[] = [
  { value: 'same', label: 'Same as Metadata' },
  { value: 'igdb', label: 'IGDB' },
  { value: 'gog', label: 'GOG' },
  { value: 'steam', label: 'Steam' },
  { value: 'launchbox', label: 'LaunchBox' },
  { value: 'steamgriddb', label: 'SteamGridDB' },
];

const BANNER_GROUP_ORDER = [
  'PC Storefronts',
  'Collections',
  'Nintendo',
  'PlayStation',
  'Sega',
  'Xbox',
  'Classics & Arcade',
] as const;

type BannerGroupName = (typeof BANNER_GROUP_ORDER)[number];

const PC_STOREFRONT_BANNER_IDS = [
  'gog',
  'steam',
  'epic-games',
  'ea-app',
  'xbox-pc',
  'ubisoft-connect',
  'pc',
] as const;

const PC_STOREFRONT_ORDER_MAP = new Map<string, number>(
  PC_STOREFRONT_BANNER_IDS.map((id, idx) => [id, idx])
);

function getBannerGroup(plat: PlatformBannerEntry): BannerGroupName {
  if (plat.id === 'multi-system' || (plat.category ?? '').toLowerCase() === 'collections') {
    return 'Collections';
  }
  if (PC_STOREFRONT_ORDER_MAP.has(plat.id)) return 'PC Storefronts';
  const cat = (plat.category ?? '').toLowerCase();
  if (cat === 'nintendo') return 'Nintendo';
  if (cat === 'playstation') return 'PlayStation';
  if (cat === 'sega') return 'Sega';
  if (cat === 'xbox') return 'Xbox';
  return 'Classics & Arcade';
}

function groupBannerPlatforms(
  platforms: PlatformBannerEntry[]
): { group: BannerGroupName; platforms: PlatformBannerEntry[] }[] {
  const buckets = new Map<BannerGroupName, PlatformBannerEntry[]>();
  for (const name of BANNER_GROUP_ORDER) buckets.set(name, []);
  for (const plat of platforms) {
    buckets.get(getBannerGroup(plat))!.push(plat);
  }
  const result: { group: BannerGroupName; platforms: PlatformBannerEntry[] }[] = [];
  for (const group of BANNER_GROUP_ORDER) {
    const items = buckets.get(group)!;
    if (items.length === 0) continue;
    if (group === 'PC Storefronts') {
      items.sort(
        (a, b) =>
          (PC_STOREFRONT_ORDER_MAP.get(a.id) ?? 999) -
          (PC_STOREFRONT_ORDER_MAP.get(b.id) ?? 999)
      );
    } else {
      items.sort((a, b) => a.name.localeCompare(b.name));
    }
    result.push({ group, platforms: items });
  }
  return result;
}

function formatLauncherLabel(key: string): string {
  return (LAUNCHER_LABELS as Record<string, string>)[key] ?? key;
}

export function SettingsView() {
  const {
    activeSettingsTab,
    setActiveSettingsTab,
    closeSettingsModal,
    settings,
    updateSettings,
    updateSettingsNow,
    cancelPendingSaves,
    registerBeforeExitFlush,
    toggleStoreEnabled,
    connectStore,
    disconnectStore,
    triggerSync,
    cancelSync,
    syncStatus,
    bulkUpdateMetadata,
    games,
    series,
    categories,
    getSeriesMembers,
    hideSeries,
    deleteSeries,
    deleteUnusedSeries,
    setActiveModal,
    activeModal,
    removeConfirm,
    bannerManifest,
    refreshBannerManifest,
    refreshLibrary,
    emulators,
    saveEmulator,
    deleteEmulator,
    scanEmulatorRoms,
    blacklist,
    clearBlacklist,
    restoreBlacklistedItem,
    appUpdate,
    checkingUpdate,
    installingUpdate,
    checkForUpdates,
    installAppUpdate,
    pushToast,
  } = useArcus();

  const isAnySyncRunning =
    syncStatus.is_syncing || Object.values(syncStatus.stores).some((s) => s.is_running);

  // Banner browser state
  const [bannerSearch, setBannerSearch] = useState('');
  const [checkingBanners, setCheckingBanners] = useState(false);
  const [confirmClearBanners, setConfirmClearBanners] = useState(false);
  const [failedBannerImgs, setFailedBannerImgs] = useState<Record<string, boolean>>({});

  // Stores auth state
  const [confirmSignOutStore, setConfirmSignOutStore] = useState<StoreLauncherType | null>(null);
  const [storeAuthBusy, setStoreAuthBusy] = useState<StoreLauncherType | null>(null);

  // Bulk metadata update state
  const [overwriteArtwork, setOverwriteArtwork] = useState(false);
  const [selectedBulkStore, setSelectedBulkStore] = useState<MetadataRoutingKey>('gog');
  const [selectedBulkPlatform, setSelectedBulkPlatform] = useState('');

  // Collections management state
  const [seriesSearch, setSeriesSearch] = useState('');
  const [confirmDeleteSeriesId, setConfirmDeleteSeriesId] = useState<string | null>(null);
  const [confirmDeleteUnused, setConfirmDeleteUnused] = useState(false);
  const [deletingUnused, setDeletingUnused] = useState(false);
  const [confirmResetCollections, setConfirmResetCollections] = useState(false);

  // Metadata API key state
  const [igdbClientId, setIgdbClientId] = useState('');
  const [igdbSecret, setIgdbSecret] = useState('');
  const [sgdbKey, setSgdbKey] = useState('');
  const [testingKey, setTestingKey] = useState<'none' | 'igdb' | 'sgdb'>('none');
  const [clearingKey, setClearingKey] = useState<'none' | 'igdb' | 'sgdb'>('none');
  const [confirmClearKey, setConfirmClearKey] = useState<'none' | 'igdb' | 'sgdb'>('none');

  // Generations draft state
  const [genDraft, setGenDraft] = useState<GenerationRule[]>(() =>
    settings.generations.map((g) => ({ ...g, platforms: [...g.platforms] }))
  );
  const [genDateDrafts, setGenDateDrafts] = useState<Record<string, string>>(() => {
    const map: Record<string, string> = {};
    for (const g of settings.generations) {
      map[g.id] = formatIsoToDDMMYYYY(g.start_date);
    }
    return map;
  });
  const [genDateErrors, setGenDateErrors] = useState<Record<string, string>>({});
  const [newPlatformInputs, setNewPlatformInputs] = useState<Record<string, string>>({});
  const [savingGenerations, setSavingGenerations] = useState(false);
  const [genDirty, setGenDirty] = useState(false);
  const [confirmDeleteGenId, setConfirmDeleteGenId] = useState<string | null>(null);
  const [expandedGens, setExpandedGens] = useState<Record<string, boolean>>({});
  const genDirtyRef = useRef(false);

  // Blacklist & auto-backup state
  const [blacklistSearch, setBlacklistSearch] = useState('');
  const [confirmClearBlacklist, setConfirmClearBlacklist] = useState(false);
  const [clearingBlacklist, setClearingBlacklist] = useState(false);
  const [autoBackups, setAutoBackups] = useState<AutoBackupEntry[]>([]);
  const [loadingAutoBackups, setLoadingAutoBackups] = useState(false);
  const [runningAutoBackup, setRunningAutoBackup] = useState(false);
  const [pendingRestorePath, setPendingRestorePath] = useState<string | null>(null);
  const [backingUp, setBackingUp] = useState(false);
  const [restoringLibrary, setRestoringLibrary] = useState(false);

  // Custom PC games import state
  const [scanningCustomFolder, setScanningCustomFolder] = useState(false);
  const [importingShortcuts, setImportingShortcuts] = useState(false);

  // Emulator presets & detection state
  const [presets, setPresets] = useState<EmulatorPreset[]>([]);
  const [presetSearch, setPresetSearch] = useState('');
  const [presetDropdownOpen, setPresetDropdownOpen] = useState(false);
  const [detectingEmus, setDetectingEmus] = useState(false);
  const [detectedResults, setDetectedResults] = useState<DetectedEmulator[] | null>(null);
  const [addingDetectedPaths, setAddingDetectedPaths] = useState<Record<string, boolean>>({});
  const [refreshingDefs, setRefreshingDefs] = useState(false);
  const [scanningEmuId, setScanningEmuId] = useState<string | null>(null);

  // Master-detail emulator editor state
  const [selectedEmuId, setSelectedEmuId] = useState<string | null>(null);
  const [emuDraft, setEmuDraft] = useState<Emulator | null>(null);
  const [extensionsDraft, setExtensionsDraft] = useState('');
  const [excludeDrafts, setExcludeDrafts] = useState<Record<string, string>>({});
  const [profileExtDrafts, setProfileExtDrafts] = useState<Record<string, string>>({});
  const [emuDirty, setEmuDirty] = useState(false);
  const [savingEmu, setSavingEmu] = useState(false);
  const [confirmDeleteEmuId, setConfirmDeleteEmuId] = useState<string | null>(null);
  const [confirmRemovePlatformId, setConfirmRemovePlatformId] = useState<string | null>(null);
  const [retroArchCores, setRetroArchCores] = useState<RetroArchCoreInfo[]>([]);
  const [loadingRetroArchCores, setLoadingRetroArchCores] = useState(false);
  const [corePickerOpen, setCorePickerOpen] = useState(false);
  const [corePickerSearch, setCorePickerSearch] = useState('');
  const [expandedRetroArchProfiles, setExpandedRetroArchProfiles] = useState<Record<string, boolean>>({});

  const dialogRef = useRef<HTMLDivElement>(null);
  const previousFocusRef = useRef<HTMLElement | null>(null);
  const mouseDownOnBackdropRef = useRef(false);
  const presetPickerRef = useRef<HTMLDivElement>(null);
  const inFlightSavePromiseRef = useRef<Promise<Emulator | null> | null>(null);

  const lastSyncedEmuRef = useRef<{ id: string | null; snapshot: string }>({
    id: null,
    snapshot: '',
  });
  const emuDraftRef = useRef<Emulator | null>(null);
  const extensionsDraftRef = useRef<string>('');
  const excludeDraftsRef = useRef<Record<string, string>>({});
  const profileExtDraftsRef = useRef<Record<string, string>>({});
  const emuDirtyRef = useRef(false);
  const savingEmuRef = useRef(false);
  const queuedAutoSaveRef = useRef<
    Map<
      string,
      {
        draft: Emulator;
        extsDraft: string;
        exclsDraft: Record<string, string>;
        profExtDrafts: Record<string, string>;
      }
    >
  >(new Map());
  const autoSaveTimerRef = useRef<number | null>(null);
  const draftVersionRef = useRef(0);
  const saveEmulatorRef = useRef(saveEmulator);
  const flushAutoSaveRef = useRef<() => Promise<void>>(async () => {});

  useEffect(() => {
    saveEmulatorRef.current = saveEmulator;
  }, [saveEmulator]);

  useEffect(() => {
    previousFocusRef.current =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;
    dialogRef.current?.focus();
    return () => {
      previousFocusRef.current?.focus();
    };
  }, []);

  useEffect(() => {
    return registerBeforeExitFlush(() => flushAutoSaveRef.current());
  }, [registerBeforeExitFlush]);

  useEffect(() => {
    setConfirmDeleteEmuId(null);
    setConfirmRemovePlatformId(null);
    setConfirmDeleteSeriesId(null);
    setConfirmDeleteUnused(false);
    setConfirmResetCollections(false);
    setConfirmClearBlacklist(false);
    setConfirmClearBanners(false);
    setConfirmSignOutStore(null);
    setConfirmDeleteGenId(null);
    setConfirmClearKey('none');
    setPendingRestorePath(null);
    setCorePickerOpen(false);
    setPresetDropdownOpen(false);
  }, [activeSettingsTab]);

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
    if (emulators.length === 0) {
      setSelectedEmuId(null);
      return;
    }
    if (!selectedEmuId || !emulators.some((e) => e.id === selectedEmuId)) {
      setSelectedEmuId(emulators[0].id);
    }
  }, [emulators, selectedEmuId]);

  useEffect(() => {
    if (!selectedEmuId) {
      emuDraftRef.current = null;
      extensionsDraftRef.current = '';
      excludeDraftsRef.current = {};
      profileExtDraftsRef.current = {};
      emuDirtyRef.current = false;
      setEmuDraft(null);
      setExtensionsDraft('');
      setExcludeDrafts({});
      setProfileExtDrafts({});
      setEmuDirty(false);
      setConfirmDeleteEmuId(null);
      setConfirmRemovePlatformId(null);
      setExpandedRetroArchProfiles({});
      setCorePickerOpen(false);
      setCorePickerSearch('');
      lastSyncedEmuRef.current = { id: null, snapshot: '' };
      return;
    }
    const target = emulators.find((e) => e.id === selectedEmuId);
    if (!target) return;
    const snapshot = JSON.stringify(target);
    const idChanged = lastSyncedEmuRef.current.id !== selectedEmuId;
    const snapshotChanged = lastSyncedEmuRef.current.snapshot !== snapshot;
    if (!idChanged && (!snapshotChanged || emuDirtyRef.current || savingEmuRef.current)) {
      return;
    }
    const cloned = cloneEmulatorDraft(target);
    const nextExts = formatExtensionsDraft(target.file_extensions_json);
    const nextExcludes: Record<string, string> = {};
    const nextProfExts: Record<string, string> = {};
    for (const p of target.platforms ?? []) {
      nextExcludes[p.id] = parseJsonStringArray(p.exclude_patterns_json).join(', ');
      nextProfExts[p.id] = formatExtensionsDraft(p.file_extensions_json);
    }
    emuDraftRef.current = cloned;
    extensionsDraftRef.current = nextExts;
    excludeDraftsRef.current = nextExcludes;
    profileExtDraftsRef.current = nextProfExts;
    emuDirtyRef.current = false;
    setEmuDraft(cloned);
    setExtensionsDraft(nextExts);
    setExcludeDrafts(nextExcludes);
    setProfileExtDrafts(nextProfExts);
    setEmuDirty(false);
    if (idChanged) {
      setConfirmDeleteEmuId(null);
      setConfirmRemovePlatformId(null);
      setExpandedRetroArchProfiles({});
      setCorePickerOpen(false);
      setCorePickerSearch('');
    }
    lastSyncedEmuRef.current = { id: selectedEmuId, snapshot };
  }, [emulators, selectedEmuId]);

  const selectedIsRetroArch = emuDraft ? isRetroArchEmulator(emuDraft) : false;

  useEffect(() => {
    if (!emuDraft || !selectedIsRetroArch) {
      setRetroArchCores([]);
      setLoadingRetroArchCores(false);
      return;
    }
    let cancelled = false;
    setLoadingRetroArchCores(true);
    void arcusApi
      .listRetroArchCores(emuDraft.executable_path)
      .then((cores) => {
        if (!cancelled) {
          setRetroArchCores(Array.isArray(cores) ? cores : []);
        }
      })
      .catch(() => {
        if (!cancelled) {
          setRetroArchCores([]);
        }
      })
      .finally(() => {
        if (!cancelled) {
          setLoadingRetroArchCores(false);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [emuDraft?.id, emuDraft?.executable_path, selectedIsRetroArch]);

  useEffect(() => {
    if (activeSettingsTab !== 'emulators') return;
    return () => {
      void flushAutoSaveRef.current();
    };
  }, [activeSettingsTab]);

  const availablePlatforms = useMemo(() => {
    const set = new Set<string>();
    for (const game of games) {
      for (const src of game.sources ?? []) {
        const label = src.platform_label?.trim();
        if (label) set.add(label);
      }
    }
    return Array.from(set).sort(compareNamesAZ);
  }, [games]);

  const activeBulkPlatform = useMemo(() => {
    if (selectedBulkPlatform && availablePlatforms.includes(selectedBulkPlatform)) {
      return selectedBulkPlatform;
    }
    return availablePlatforms[0] ?? '';
  }, [availablePlatforms, selectedBulkPlatform]);

  const allSortedCategories = useMemo(
    () => [...categories].sort((a, b) => compareNamesAZ(a.name, b.name)),
    [categories]
  );

  const filteredSeriesRows = useMemo(() => {
    const allSorted = sortSeriesFlatAZ(series);
    const seriesById = new Map(allSorted.map((s) => [s.id, s]));
    const getDepth = (id: string, allowedIds: Set<string>): number => {
      let depth = 0;
      const visited = new Set<string>([id]);
      let cur = seriesById.get(id);
      while (cur?.parent_series_id && allowedIds.has(cur.parent_series_id) && !visited.has(cur.parent_series_id)) {
        visited.add(cur.parent_series_id);
        depth += 1;
        cur = seriesById.get(cur.parent_series_id);
      }
      return depth;
    };
    const allIds = new Set(seriesById.keys());
    const q = seriesSearch.trim().toLowerCase();
    if (!q) {
      return allSorted.map((item) => ({
        item,
        depth: getDepth(item.id, allIds),
      }));
    }
    const visibleIds = new Set<string>();
    for (const s of allSorted) {
      if (!s.name.toLowerCase().includes(q)) continue;
      let cur: (typeof allSorted)[number] | undefined = s;
      const visited = new Set<string>();
      while (cur && !visited.has(cur.id)) {
        visited.add(cur.id);
        visibleIds.add(cur.id);
        cur = cur.parent_series_id ? seriesById.get(cur.parent_series_id) : undefined;
      }
    }
    return allSorted
      .filter((s) => visibleIds.has(s.id))
      .map((item) => ({
        item,
        depth: getDepth(item.id, visibleIds),
      }));
  }, [series, seriesSearch]);

  const unusedSeriesCount = useMemo(() => {
    const childrenByParent = new Map<string, typeof series>();
    for (const s of series) {
      if (s.parent_series_id !== null) {
        const list = childrenByParent.get(s.parent_series_id) ?? [];
        list.push(s);
        childrenByParent.set(s.parent_series_id, list);
      }
    }
    let count = 0;
    const countSubtree = (nodeId: string, visited: Set<string>): number => {
      if (visited.has(nodeId)) return 0;
      visited.add(nodeId);
      let c = 1;
      for (const child of childrenByParent.get(nodeId) ?? []) {
        c += countSubtree(child.id, visited);
      }
      return c;
    };
    const visit = (nodeId: string, visited: Set<string>) => {
      if (visited.has(nodeId)) return;
      visited.add(nodeId);
      const total = getSeriesMembers(nodeId, true).length;
      if (total <= 1) {
        count += countSubtree(nodeId, new Set<string>());
      } else {
        for (const child of childrenByParent.get(nodeId) ?? []) {
          if (getSeriesMembers(child.id, true).length === 0) {
            count += countSubtree(child.id, new Set<string>());
          } else {
            visit(child.id, visited);
          }
        }
      }
    };
    const visited = new Set<string>();
    for (const s of series) {
      if (s.parent_series_id === null) {
        visit(s.id, visited);
      }
    }
    return count;
  }, [series, getSeriesMembers]);

  const enabledBannerIds = useMemo(
    () => settings.enabled_banner_platforms ?? [],
    [settings.enabled_banner_platforms]
  );

  const enabledBannerSet = useMemo(() => new Set(enabledBannerIds), [enabledBannerIds]);

  const groupedBannerPlatforms = useMemo(() => {
    if (!bannerManifest) return [];
    const q = bannerSearch.trim().toLowerCase();
    const matched = bannerManifest.platforms.filter((p) => {
      if (!q) return true;
      return (
        p.name.toLowerCase().includes(q) ||
        p.id.toLowerCase().includes(q) ||
        p.aliases.some((a) => a.toLowerCase().includes(q))
      );
    });
    return groupBannerPlatforms(matched);
  }, [bannerManifest, bannerSearch]);

  const enabledGroupedBannerPlatforms = useMemo(() => {
    if (!bannerManifest) return [];
    const enabledPlats = bannerManifest.platforms.filter(
      (p) => enabledBannerSet.has(p.id) || p.id === 'multi-system'
    );
    return groupBannerPlatforms(enabledPlats);
  }, [bannerManifest, enabledBannerSet]);

  const visibleBannerPlatformCount = useMemo(
    () => enabledGroupedBannerPlatforms.reduce((sum, g) => sum + g.platforms.length, 0),
    [enabledGroupedBannerPlatforms]
  );

  const handleToggleBannerPlatform = (platId: string) => {
    const next = enabledBannerSet.has(platId)
      ? enabledBannerIds.filter((id) => id !== platId)
      : [...enabledBannerIds, platId];
    void updateSettings({ enabled_banner_platforms: next });
  };

  const handleEnablePcStoreBanners = () => {
    const availableIds = bannerManifest
      ? new Set(bannerManifest.platforms.map((p) => p.id))
      : null;
    const toAdd = PC_STOREFRONT_BANNER_IDS.filter(
      (id) => (!availableIds || availableIds.has(id)) && !enabledBannerSet.has(id)
    );
    if (toAdd.length === 0 && settings.show_platform_banners) return;
    void updateSettings({
      show_platform_banners: true,
      enabled_banner_platforms: toAdd.length > 0 ? [...enabledBannerIds, ...toAdd] : enabledBannerIds,
    });
  };

  const handleClearBannerPlatforms = () => {
    setConfirmClearBanners(false);
    if (enabledBannerIds.length === 0) return;
    void updateSettings({ enabled_banner_platforms: [] });
  };

  const filteredPresets = useMemo(() => {
    const q = presetSearch.trim().toLowerCase();
    const list = q
      ? presets.filter(
          (p) =>
            p.name.toLowerCase().includes(q) ||
            p.platforms.some((pl) => pl.toLowerCase().includes(q))
        )
      : presets;
    return [...list].sort((a, b) =>
      a.name.localeCompare(b.name, undefined, { sensitivity: 'base' })
    );
  }, [presets, presetSearch]);

  const platformSuggestions = useMemo(() => {
    const set = new Set<string>();
    for (const g of settings.generations) {
      for (const p of g.platforms) {
        const trimmed = p.trim();
        if (trimmed) set.add(trimmed);
      }
    }
    for (const preset of presets) {
      for (const p of preset.platforms) {
        const trimmed = p.trim();
        if (trimmed) set.add(trimmed);
      }
    }
    return Array.from(set).sort((a, b) =>
      a.localeCompare(b, undefined, { sensitivity: 'base' })
    );
  }, [settings.generations, presets]);

  const matchedEmuPreset = useMemo(() => {
    if (!emuDraft?.preset_id) return null;
    return presets.find((p) => p.id === emuDraft.preset_id) ?? null;
  }, [emuDraft?.preset_id, presets]);

  const filteredRetroArchCores = useMemo(() => {
    const q = corePickerSearch.trim().toLowerCase();
    const list = q
      ? retroArchCores.filter(
          (c) =>
            c.name.toLowerCase().includes(q) ||
            c.core_file.toLowerCase().includes(q) ||
            c.platforms.some((pl) => pl.toLowerCase().includes(q))
        )
      : retroArchCores;
    return [...list].sort((a, b) => {
      if (a.installed !== b.installed) return a.installed ? -1 : 1;
      return a.name.localeCompare(b.name, undefined, { sensitivity: 'base' });
    });
  }, [retroArchCores, corePickerSearch]);

  const collectionVis: CollectionVisibilitySettings = useMemo(
    () => ({
      ...DEFAULT_COLLECTION_VISIBILITY,
      ...(settings.collection_visibility ?? {}),
      category_overrides: {
        ...(settings.collection_visibility?.category_overrides ?? {}),
      },
    }),
    [settings.collection_visibility]
  );

  const [minGamesDraft, setMinGamesDraft] = useState(() =>
    String(collectionVis.min_games_for_collection)
  );

  useEffect(() => {
    setMinGamesDraft(String(collectionVis.min_games_for_collection));
  }, [collectionVis.min_games_for_collection]);

  const updateCollectionVisibility = (patch: Partial<CollectionVisibilitySettings>) => {
    void updateSettings({
      collection_visibility: {
        ...collectionVis,
        ...patch,
      },
    });
  };

  const commitMinGamesDraft = () => {
    const parsed = parseInt(minGamesDraft, 10);
    const clamped = Number.isFinite(parsed)
      ? Math.max(2, Math.min(50, parsed))
      : DEFAULT_COLLECTION_VISIBILITY.min_games_for_collection;
    setMinGamesDraft(String(clamped));
    if (clamped !== collectionVis.min_games_for_collection) {
      updateCollectionVisibility({ min_games_for_collection: clamped });
    }
  };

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

  const handleRemoveCustomBanner = async (platformId: string) => {
    const currentCustom = settings.custom_platform_banners ?? {};
    if (!(platformId in currentCustom)) return;
    const nextCustom = { ...currentCustom };
    delete nextCustom[platformId];
    await updateSettings({ custom_platform_banners: nextCustom });
    pushToast(`Removed custom banner for ${platformId}`, 'info');
  };

  const handleTestIgdb = async () => {
    const hadExisting = Boolean(settings.has_igdb_credentials);
    const newClientId = igdbClientId.trim();
    const newSecret = igdbSecret.trim();
    let wroteClientId = false;
    let wroteSecret = false;
    setTestingKey('igdb');
    try {
      if (newClientId) {
        await arcusApi.saveCredential('igdb_client_id', newClientId);
        wroteClientId = true;
      }
      if (newSecret) {
        await arcusApi.saveCredential('igdb_client_secret', newSecret);
        wroteSecret = true;
      }
      const ok = await arcusApi.testIgdbConnection();
      if (ok) {
        setIgdbClientId('');
        setIgdbSecret('');
        pushToast('IGDB connection verified & saved', 'success');
      } else {
        if (!hadExisting && (wroteClientId || wroteSecret)) {
          await arcusApi.saveCredential('igdb_client_id', '').catch(() => {});
          await arcusApi.saveCredential('igdb_client_secret', '').catch(() => {});
        }
        pushToast('IGDB authentication failed — check Twitch Client ID & Secret', 'error');
      }
    } catch (err) {
      if (!hadExisting && (wroteClientId || wroteSecret)) {
        await arcusApi.saveCredential('igdb_client_id', '').catch(() => {});
        await arcusApi.saveCredential('igdb_client_secret', '').catch(() => {});
      }
      pushToast(`IGDB test failed: ${String(err)}`, 'error');
    } finally {
      await refreshLibrary().catch(() => {});
      setTestingKey('none');
    }
  };

  const handleTestSgdb = async () => {
    const hadExisting = Boolean(settings.has_steamgriddb_key);
    const newKey = sgdbKey.trim();
    let wroteKey = false;
    setTestingKey('sgdb');
    try {
      if (newKey) {
        await arcusApi.saveCredential('steamgriddb_api_key', newKey);
        wroteKey = true;
      }
      const ok = await arcusApi.testSteamGridDbConnection();
      if (ok) {
        setSgdbKey('');
        pushToast('SteamGridDB connection verified & saved', 'success');
      } else {
        if (!hadExisting && wroteKey) {
          await arcusApi.saveCredential('steamgriddb_api_key', '').catch(() => {});
        }
        pushToast('SteamGridDB verification failed — check your API key', 'error');
      }
    } catch (err) {
      if (!hadExisting && wroteKey) {
        await arcusApi.saveCredential('steamgriddb_api_key', '').catch(() => {});
      }
      pushToast(`SteamGridDB test failed: ${String(err)}`, 'error');
    } finally {
      await refreshLibrary().catch(() => {});
      setTestingKey('none');
    }
  };

  const handleClearIgdb = async () => {
    setClearingKey('igdb');
    try {
      await arcusApi.saveCredential('igdb_client_id', '');
      await arcusApi.saveCredential('igdb_client_secret', '');
      setIgdbClientId('');
      setIgdbSecret('');
      setConfirmClearKey('none');
      await refreshLibrary();
      pushToast('IGDB credentials cleared', 'info');
    } catch (err) {
      pushToast(`Failed to clear IGDB credentials: ${String(err)}`, 'error');
    } finally {
      setClearingKey('none');
    }
  };

  const handleClearSgdb = async () => {
    setClearingKey('sgdb');
    try {
      await arcusApi.saveCredential('steamgriddb_api_key', '');
      setSgdbKey('');
      setConfirmClearKey('none');
      await refreshLibrary();
      pushToast('SteamGridDB API key cleared', 'info');
    } catch (err) {
      pushToast(`Failed to clear SteamGridDB key: ${String(err)}`, 'error');
    } finally {
      setClearingKey('none');
    }
  };

  const markGenDirty = () => {
    genDirtyRef.current = true;
    setGenDirty(true);
  };

  useEffect(() => {
    if (genDirtyRef.current) return;
    setGenDraft(settings.generations.map((g) => ({ ...g, platforms: [...g.platforms] })));
    const nextDates: Record<string, string> = {};
    for (const g of settings.generations) {
      nextDates[g.id] = formatIsoToDDMMYYYY(g.start_date);
    }
    setGenDateDrafts(nextDates);
    setGenDateErrors({});
  }, [settings.generations]);

  const handleUpdateMetadataRoute = (
    key: MetadataRoutingKey,
    patch: Partial<SourceMetadataRoute>
  ) => {
    const current = settings.source_metadata_routes?.[key] ?? DEFAULT_SOURCE_METADATA_ROUTES[key];
    const nextRoute: SourceMetadataRoute = {
      ...current,
      ...patch,
    };
    if (nextRoute.fallback && nextRoute.fallback === nextRoute.primary) {
      nextRoute.fallback = null;
    }
    void updateSettings({
      source_metadata_routes: {
        ...settings.source_metadata_routes,
        [key]: nextRoute,
      },
    });
  };

  const handleResetMetadataRoutes = () => {
    void updateSettings({
      source_metadata_routes: { ...DEFAULT_SOURCE_METADATA_ROUTES },
    });
    pushToast('Metadata routing reset to defaults', 'info');
  };

  const handleGenNameChange = (id: string, name: string) => {
    setGenDraft((prev) => prev.map((g) => (g.id === id ? { ...g, name } : g)));
    markGenDirty();
  };

  const handleGenNameBlur = (id: string) => {
    setGenDraft((prev) =>
      prev.map((g) => (g.id === id ? { ...g, name: toSmartTitleCase(g.name) } : g))
    );
  };

  const handleGenDateChange = (id: string, raw: string) => {
    setGenDateDrafts((prev) => ({ ...prev, [id]: raw }));
    markGenDirty();
    const parsed = parseDDMMYYYYToIso(raw);
    if (parsed) {
      setGenDateErrors((prev) => {
        if (!prev[id]) return prev;
        const copy = { ...prev };
        delete copy[id];
        return copy;
      });
      setGenDraft((prev) => prev.map((g) => (g.id === id ? { ...g, start_date: parsed } : g)));
    } else {
      setGenDateErrors((prev) => ({ ...prev, [id]: 'Use DD/MM/YYYY format' }));
    }
  };

  const handleAddGenPlatform = (id: string) => {
    const raw = (newPlatformInputs[id] ?? '').trim();
    if (!raw) return;
    setGenDraft((prev) =>
      prev.map((g) => {
        if (g.id !== id) return g;
        if (g.platforms.some((p) => p.toLowerCase() === raw.toLowerCase())) return g;
        return { ...g, platforms: [...g.platforms, raw] };
      })
    );
    setNewPlatformInputs((prev) => ({ ...prev, [id]: '' }));
    markGenDirty();
  };

  const handleRemoveGenPlatform = (id: string, platform: string) => {
    setGenDraft((prev) =>
      prev.map((g) =>
        g.id === id
          ? { ...g, platforms: g.platforms.filter((p) => p !== platform) }
          : g
      )
    );
    markGenDirty();
  };

  const allGensExpanded =
    genDraft.length > 0 && genDraft.every((g) => Boolean(expandedGens[g.id]));

  const handleToggleAllGens = () => {
    if (allGensExpanded) {
      setExpandedGens({});
    } else {
      const next: Record<string, boolean> = {};
      for (const g of genDraft) next[g.id] = true;
      setExpandedGens(next);
    }
  };

  const handleAddCustomGeneration = () => {
    const usedDates = new Set<string>();
    for (const g of genDraft) {
      const raw = genDateDrafts[g.id];
      const parsed = raw ? parseDDMMYYYYToIso(raw) : g.start_date;
      if (parsed) usedDates.add(parsed);
      else if (g.start_date) usedDates.add(g.start_date);
    }
    const cursor = new Date();
    let candidateIso = cursor.toISOString().slice(0, 10);
    while (usedDates.has(candidateIso)) {
      cursor.setUTCDate(cursor.getUTCDate() + 1);
      candidateIso = cursor.toISOString().slice(0, 10);
    }
    const id = `gen-custom-${Date.now()}`;
    const nextNum = genDraft.length + 1;
    const newRule: GenerationRule = {
      id,
      name: `Generation ${nextNum}`,
      start_date: candidateIso,
      platforms: [],
      is_custom: true,
    };
    setGenDraft((prev) => [...prev, newRule]);
    setGenDateDrafts((prev) => ({ ...prev, [id]: formatIsoToDDMMYYYY(candidateIso) }));
    setExpandedGens((prev) => ({ ...prev, [id]: true }));
    markGenDirty();
  };

  const handleDeleteGeneration = (id: string) => {
    setGenDraft((prev) => prev.filter((g) => g.id !== id));
    setGenDateDrafts((prev) => {
      const copy = { ...prev };
      delete copy[id];
      return copy;
    });
    setGenDateErrors((prev) => {
      const copy = { ...prev };
      delete copy[id];
      return copy;
    });
    setNewPlatformInputs((prev) => {
      if (!(id in prev)) return prev;
      const copy = { ...prev };
      delete copy[id];
      return copy;
    });
    setExpandedGens((prev) => {
      if (!prev[id]) return prev;
      const copy = { ...prev };
      delete copy[id];
      return copy;
    });
    if (confirmDeleteGenId === id) {
      setConfirmDeleteGenId(null);
    }
    markGenDirty();
  };

  const handleResetGenerations = () => {
    const defaults = DEFAULT_GENERATIONS.map((g) => ({ ...g, platforms: [...g.platforms] }));
    setGenDraft(defaults);
    const nextDates: Record<string, string> = {};
    for (const g of defaults) {
      nextDates[g.id] = formatIsoToDDMMYYYY(g.start_date);
    }
    setGenDateDrafts(nextDates);
    setGenDateErrors({});
    setNewPlatformInputs({});
    setConfirmDeleteGenId(null);
    markGenDirty();
    pushToast('Loaded default generations — click Save & Re-apply to persist', 'info');
  };

  const handleSaveGenerations = async () => {
    const errors: Record<string, string> = {};
    const emptyNameIds: string[] = [];
    const nextRules: GenerationRule[] = [];
    const dateToIds = new Map<string, string[]>();
    for (const g of genDraft) {
      const trimmedName = toSmartTitleCase(g.name).trim();
      if (!trimmedName) {
        emptyNameIds.push(g.id);
      }
      const rawDate = genDateDrafts[g.id] ?? formatIsoToDDMMYYYY(g.start_date);
      const iso = parseDDMMYYYYToIso(rawDate);
      if (!iso) {
        errors[g.id] = 'Invalid date — use DD/MM/YYYY';
      } else {
        const list = dateToIds.get(iso) ?? [];
        list.push(g.id);
        dateToIds.set(iso, list);
        if (trimmedName) {
          nextRules.push({
            ...g,
            name: trimmedName,
            start_date: iso,
          });
        }
      }
    }
    let hasDuplicateDate = false;
    for (const [, ids] of dateToIds) {
      if (ids.length > 1) {
        hasDuplicateDate = true;
        for (const id of ids) {
          errors[id] = 'Duplicate start date — each generation must be unique';
        }
      }
    }
    if (emptyNameIds.length > 0 || Object.keys(errors).length > 0) {
      setGenDateErrors(errors);
      setExpandedGens((prev) => {
        const next = { ...prev };
        for (const errId of Object.keys(errors)) {
          next[errId] = true;
        }
        for (const id of emptyNameIds) {
          next[id] = true;
        }
        return next;
      });
      if (emptyNameIds.length > 0) {
        pushToast('Generation name cannot be empty', 'error');
      } else if (hasDuplicateDate) {
        pushToast('Each generation must have a unique start date before saving', 'error');
      } else {
        pushToast('Fix invalid generation start dates (DD/MM/YYYY) before saving', 'error');
      }
      return;
    }
    setGenDateErrors({});
    setSavingGenerations(true);
    try {
      await updateSettingsNow({ generations: nextRules });
      genDirtyRef.current = false;
      setGenDirty(false);
    } catch {
      /* toasted in ArcusStore */
    } finally {
      setSavingGenerations(false);
    }
  };

  const filteredBlacklist = useMemo(() => {
    const q = blacklistSearch.trim().toLowerCase();
    if (!q) return blacklist;
    return blacklist.filter(
      (item) =>
        item.title.toLowerCase().includes(q) ||
        item.source_type.toLowerCase().includes(q) ||
        item.identifier.toLowerCase().includes(q)
    );
  }, [blacklist, blacklistSearch]);

  const buildFinalEmulatorFromDraft = (
    draft: Emulator,
    extsDraft: string = extensionsDraftRef.current,
    exclsDraft: Record<string, string> = excludeDraftsRef.current,
    profExtDrafts: Record<string, string> = profileExtDraftsRef.current
  ): Emulator => {
    const isRa = isRetroArchEmulator(draft);
    const normalizedExts = normalizeExtensionsInput(extsDraft);
    const platforms = (draft.platforms ?? []).map((p) => {
      const cleanedFolders = parseJsonStringArray(p.rom_folders_json)
        .map((f) => f.trim())
        .filter(Boolean);
      const excludeGlobs = parseExcludePatternsInput(exclsDraft[p.id] ?? '');
      const hasProfileExtDraft = p.id in profExtDrafts;
      const profileExtJson = isRa
        ? JSON.stringify(
            normalizeExtensionsInput(
              hasProfileExtDraft
                ? profExtDrafts[p.id]
                : formatExtensionsDraft(p.file_extensions_json)
            )
          )
        : hasProfileExtDraft
          ? (() => {
              const norm = normalizeExtensionsInput(profExtDrafts[p.id]);
              return norm.length > 0 ? JSON.stringify(norm) : null;
            })()
          : (p.file_extensions_json ?? null);
      return {
        ...p,
        emulator_id: draft.id,
        platform_name: p.platform_name.trim(),
        rom_folders_json: JSON.stringify(cleanedFolders),
        exclude_patterns_json: JSON.stringify(excludeGlobs),
        profile_name: p.profile_name?.trim() || null,
        launch_args_template:
          p.launch_args_template != null ? p.launch_args_template : null,
        file_extensions_json: profileExtJson,
      };
    });
    return {
      ...draft,
      name: draft.name.trim() || 'Custom Emulator',
      executable_path: draft.executable_path.trim(),
      working_dir: draft.working_dir?.trim() || null,
      launch_args_template: draft.launch_args_template || '"{rom_path}"',
      file_extensions_json: JSON.stringify(normalizedExts),
      platforms,
    };
  };

  const saveDraftDirect = async (
    draft: Emulator | null,
    extsDraft: string = extensionsDraftRef.current,
    exclsDraft: Record<string, string> = excludeDraftsRef.current,
    profExtDrafts: Record<string, string> = profileExtDraftsRef.current
  ): Promise<Emulator | null> => {
    if (!draft) return null;
    if (savingEmuRef.current) {
      queuedAutoSaveRef.current.set(draft.id, {
        draft: cloneEmulatorDraft(draft),
        extsDraft,
        exclsDraft: { ...exclsDraft },
        profExtDrafts: { ...profExtDrafts },
      });
      return null;
    }
    const versionAtStart = draftVersionRef.current;
    const finalEmu = buildFinalEmulatorFromDraft(
      draft,
      extsDraft,
      exclsDraft,
      profExtDrafts
    );
    savingEmuRef.current = true;
    setSavingEmu(true);
    let savePromise: Promise<Emulator | null> | null = null;
    savePromise = (async (): Promise<Emulator | null> => {
      try {
        await saveEmulatorRef.current(finalEmu);
        if (lastSyncedEmuRef.current.id === finalEmu.id) {
          lastSyncedEmuRef.current = {
            id: finalEmu.id,
            snapshot: JSON.stringify(finalEmu),
          };
        }
        if (
          emuDraftRef.current?.id === finalEmu.id &&
          draftVersionRef.current === versionAtStart
        ) {
          emuDirtyRef.current = false;
          setEmuDirty(false);
        }
        return finalEmu;
      } catch (err) {
        pushToast(`Failed to save emulator: ${String(err)}`, 'error');
        return null;
      } finally {
        savingEmuRef.current = false;
        setSavingEmu(false);
        if (savePromise && inFlightSavePromiseRef.current === savePromise) {
          inFlightSavePromiseRef.current = null;
        }
        if (queuedAutoSaveRef.current.size > 0) {
          const nextEntry = queuedAutoSaveRef.current.entries().next();
          if (!nextEntry.done) {
            const [nextId, queued] = nextEntry.value;
            queuedAutoSaveRef.current.delete(nextId);
            void saveDraftDirect(
              queued.draft,
              queued.extsDraft,
              queued.exclsDraft,
              queued.profExtDrafts
            );
          }
        }
      }
    })();
    inFlightSavePromiseRef.current = savePromise;
    return savePromise;
  };

  const flushAutoSave = async (): Promise<void> => {
    if (autoSaveTimerRef.current !== null) {
      window.clearTimeout(autoSaveTimerRef.current);
      autoSaveTimerRef.current = null;
    }
    if (emuDirtyRef.current && emuDraftRef.current) {
      await saveDraftDirect(
        emuDraftRef.current,
        extensionsDraftRef.current,
        excludeDraftsRef.current,
        profileExtDraftsRef.current
      );
    }
    let guard = 0;
    while ((inFlightSavePromiseRef.current || queuedAutoSaveRef.current.size > 0) && guard < 10) {
      guard += 1;
      if (inFlightSavePromiseRef.current) {
        await inFlightSavePromiseRef.current;
      } else if (queuedAutoSaveRef.current.size > 0) {
        const nextEntry = queuedAutoSaveRef.current.entries().next();
        if (!nextEntry.done) {
          const [nextId, queued] = nextEntry.value;
          queuedAutoSaveRef.current.delete(nextId);
          await saveDraftDirect(
            queued.draft,
            queued.extsDraft,
            queued.exclsDraft,
            queued.profExtDrafts
          );
        }
      }
    }
  };
  flushAutoSaveRef.current = flushAutoSave;

  const scheduleAutoSave = (immediate = false) => {
    if (autoSaveTimerRef.current !== null) {
      window.clearTimeout(autoSaveTimerRef.current);
      autoSaveTimerRef.current = null;
    }
    if (immediate) {
      if (emuDraftRef.current) {
        void saveDraftDirect(
          emuDraftRef.current,
          extensionsDraftRef.current,
          excludeDraftsRef.current,
          profileExtDraftsRef.current
        );
      }
      return;
    }
    autoSaveTimerRef.current = window.setTimeout(() => {
      autoSaveTimerRef.current = null;
      if (emuDirtyRef.current && emuDraftRef.current) {
        void saveDraftDirect(
          emuDraftRef.current,
          extensionsDraftRef.current,
          excludeDraftsRef.current,
          profileExtDraftsRef.current
        );
      }
    }, 650);
  };

  const markEmuDirty = (immediate = false) => {
    draftVersionRef.current += 1;
    emuDirtyRef.current = true;
    setEmuDirty(true);
    scheduleAutoSave(immediate);
  };

  const handleSelectEmulator = (nextId: string) => {
    if (nextId === selectedEmuId) return;
    void flushAutoSave();
    setSelectedEmuId(nextId);
  };

  const handleAddPresetEmulator = async (preset: EmulatorPreset) => {
    await flushAutoSave();
    setPresetDropdownOpen(false);
    setPresetSearch('');
    const id = `emu-${preset.id}-${Date.now()}`;
    const isRa = isRetroArchEmulator({
      preset_id: preset.id,
      name: preset.name,
      executable_path: '',
    });
    const newEmu: Emulator = {
      id,
      name: preset.name,
      executable_path: '',
      working_dir: null,
      launch_args_template: isRa ? '"{rom_path}"' : preset.default_args || '"{rom_path}"',
      file_extensions_json: JSON.stringify(preset.file_extensions ?? []),
      preset_id: preset.id,
      auto_update_enabled: Boolean(preset.update_repo),
      installed_version: null,
      platforms: isRa
        ? []
        : [
            {
              id: `plat-${id}`,
              emulator_id: id,
              platform_name: preset.platforms[0] ?? preset.name,
              rom_folders_json: '[]',
              scan_subfolders: false,
              group_multi_disc: true,
              exclude_patterns_json: '[]',
            },
          ],
    };
    await saveEmulator(newEmu);
    setSelectedEmuId(id);
  };

  const handleAddCustomEmulator = async () => {
    await flushAutoSave();
    const id = `emu-custom-${Date.now()}`;
    const newEmu: Emulator = {
      id,
      name: 'Custom Emulator',
      executable_path: '',
      working_dir: null,
      launch_args_template: '"{rom_path}"',
      file_extensions_json: '[]',
      preset_id: null,
      auto_update_enabled: false,
      installed_version: null,
      platforms: [
        {
          id: `plat-${id}`,
          emulator_id: id,
          platform_name: '',
          rom_folders_json: '[]',
          scan_subfolders: false,
          group_multi_disc: true,
          exclude_patterns_json: '[]',
        },
      ],
    };
    await saveEmulator(newEmu);
    setSelectedEmuId(id);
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
    const key = det.executable_path;
    if (addingDetectedPaths[key]) return;
    setAddingDetectedPaths((prev) => ({ ...prev, [key]: true }));
    try {
      await flushAutoSave();
      const id = `emu-${det.preset_id}-${Date.now()}`;
      const isRa = isRetroArchEmulator({
        preset_id: det.preset_id,
        name: det.name,
        executable_path: det.executable_path,
      });
      await saveEmulator({
        id,
        name: det.name,
        executable_path: det.executable_path,
        working_dir: det.working_dir || null,
        launch_args_template: isRa ? '"{rom_path}"' : det.launch_args_template || '"{rom_path}"',
        file_extensions_json: JSON.stringify(det.file_extensions ?? []),
        preset_id: det.preset_id,
        auto_update_enabled: Boolean(det.update_repo),
        installed_version: det.installed_version,
        platforms: isRa
          ? []
          : [
              {
                id: `plat-${id}`,
                emulator_id: id,
                platform_name: det.platforms[0] ?? det.name,
                rom_folders_json: '[]',
                scan_subfolders: false,
                group_multi_disc: true,
                exclude_patterns_json: '[]',
              },
            ],
      });
      setSelectedEmuId(id);
      setDetectedResults((prev) =>
        prev ? prev.filter((x) => x.executable_path !== det.executable_path) : null
      );
    } finally {
      setAddingDetectedPaths((prev) => {
        const copy = { ...prev };
        delete copy[key];
        return copy;
      });
    }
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

  const updateEmuDraft = (patch: Partial<Emulator>, immediate = false) => {
    if (!emuDraftRef.current) return;
    const next = { ...emuDraftRef.current, ...patch };
    emuDraftRef.current = next;
    setEmuDraft(next);
    markEmuDirty(immediate);
  };

  const updatePlatformDraft = (
    platId: string,
    patch: Partial<EmulatorPlatform>,
    immediate = false
  ) => {
    if (!emuDraftRef.current) return;
    const nextPlatforms = (emuDraftRef.current.platforms ?? []).map((p) =>
      p.id === platId ? { ...p, ...patch } : p
    );
    const next = { ...emuDraftRef.current, platforms: nextPlatforms };
    emuDraftRef.current = next;
    setEmuDraft(next);
    markEmuDirty(immediate);
  };

  const handlePickDraftExe = async () => {
    if (!emuDraftRef.current) return;
    const targetEmuId = emuDraftRef.current.id;
    try {
      const file = await arcusApi.pickFile(
        `Select ${emuDraftRef.current.name || 'Emulator'} Executable`,
        ['exe']
      );
      if (!file) return;
      if (emuDraftRef.current?.id !== targetEmuId) return;
      updateEmuDraft({ executable_path: file }, true);
    } catch (err) {
      pushToast(`File picker failed: ${String(err)}`, 'error');
    }
  };

  const handlePickDraftWorkingDir = async () => {
    if (!emuDraftRef.current) return;
    const targetEmuId = emuDraftRef.current.id;
    try {
      const folder = await arcusApi.pickFolder(
        `Select Working Directory for ${emuDraftRef.current.name || 'Emulator'}`
      );
      if (!folder) return;
      if (emuDraftRef.current?.id !== targetEmuId) return;
      updateEmuDraft({ working_dir: folder }, true);
    } catch (err) {
      pushToast(`Folder picker failed: ${String(err)}`, 'error');
    }
  };

  const handleResetEmuToPreset = () => {
    if (!emuDraftRef.current || !matchedEmuPreset) return;
    const isRa = isRetroArchEmulator(emuDraftRef.current);
    const nextExts = (matchedEmuPreset.file_extensions ?? [])
      .map((ext) => ext.trim().replace(/^\.+/, '').toLowerCase())
      .filter(Boolean)
      .join(', ');
    extensionsDraftRef.current = nextExts;
    setExtensionsDraft(nextExts);
    updateEmuDraft(
      {
        launch_args_template: isRa
          ? '"{rom_path}"'
          : matchedEmuPreset.default_args || '"{rom_path}"',
      },
      true
    );
    pushToast(`Restored ${matchedEmuPreset.name} defaults`, 'info');
  };

  const handleAddPlatformRow = () => {
    if (!emuDraftRef.current) return;
    const isRa = isRetroArchEmulator(emuDraftRef.current);
    const newPlatId = `plat-${emuDraftRef.current.id}-${Date.now()}`;
    const newPlat: EmulatorPlatform = {
      id: newPlatId,
      emulator_id: emuDraftRef.current.id,
      platform_name: '',
      rom_folders_json: '[]',
      scan_subfolders: false,
      group_multi_disc: true,
      exclude_patterns_json: '[]',
      ...(isRa
        ? {
            profile_name: null,
            launch_args_template: '',
            file_extensions_json: '[]',
          }
        : {}),
    };
    const next = {
      ...emuDraftRef.current,
      platforms: [...(emuDraftRef.current.platforms ?? []), newPlat],
    };
    const nextExcludes = { ...excludeDraftsRef.current, [newPlatId]: '' };
    const nextProfExts = { ...profileExtDraftsRef.current, [newPlatId]: '' };
    emuDraftRef.current = next;
    excludeDraftsRef.current = nextExcludes;
    profileExtDraftsRef.current = nextProfExts;
    setEmuDraft(next);
    setExcludeDrafts(nextExcludes);
    setProfileExtDrafts(nextProfExts);
    if (isRa) {
      setExpandedRetroArchProfiles((prev) => ({ ...prev, [newPlatId]: true }));
    }
    markEmuDirty(true);
  };

  const handleAddRetroArchCoreProfile = (core: RetroArchCoreInfo) => {
    if (!emuDraftRef.current) return;
    const newPlatId = `plat-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`;
    const extJson = JSON.stringify(core.file_extensions ?? []);
    const newPlat: EmulatorPlatform = {
      id: newPlatId,
      emulator_id: emuDraftRef.current.id,
      platform_name: core.platforms[0] ?? '',
      rom_folders_json: '[]',
      scan_subfolders: false,
      group_multi_disc: true,
      exclude_patterns_json: '[]',
      profile_name: core.name,
      launch_args_template: core.default_args,
      file_extensions_json: extJson,
    };
    const next = {
      ...emuDraftRef.current,
      platforms: [...(emuDraftRef.current.platforms ?? []), newPlat],
    };
    const nextExcludes = { ...excludeDraftsRef.current, [newPlatId]: '' };
    const nextProfExts = {
      ...profileExtDraftsRef.current,
      [newPlatId]: formatExtensionsDraft(extJson),
    };
    emuDraftRef.current = next;
    excludeDraftsRef.current = nextExcludes;
    profileExtDraftsRef.current = nextProfExts;
    setEmuDraft(next);
    setExcludeDrafts(nextExcludes);
    setProfileExtDrafts(nextProfExts);
    setExpandedRetroArchProfiles((prev) => ({ ...prev, [newPlatId]: true }));
    setCorePickerOpen(false);
    setCorePickerSearch('');
    markEmuDirty(true);
  };

  const handleChangePlatformCore = (plat: EmulatorPlatform, coreId: string) => {
    if (!emuDraftRef.current) return;
    if (coreId === 'saved-missing') return;
    if (coreId === 'custom') {
      updatePlatformDraft(plat.id, { profile_name: null }, true);
      return;
    }
    const core = retroArchCores.find((c) => c.id === coreId);
    if (!core) return;
    const extJson = JSON.stringify(core.file_extensions ?? []);
    const nextProfExts = {
      ...profileExtDraftsRef.current,
      [plat.id]: formatExtensionsDraft(extJson),
    };
    profileExtDraftsRef.current = nextProfExts;
    setProfileExtDrafts(nextProfExts);
    const currentPlatLower = plat.platform_name.trim().toLowerCase();
    const matchesNewCore =
      currentPlatLower.length > 0 &&
      core.platforms.some((p) => p.toLowerCase() === currentPlatLower);
    const nextPlatformName = matchesNewCore
      ? plat.platform_name
      : (core.platforms[0] ?? plat.platform_name);
    updatePlatformDraft(
      plat.id,
      {
        profile_name: core.name,
        launch_args_template: core.default_args,
        file_extensions_json: extJson,
        platform_name: nextPlatformName,
      },
      true
    );
  };

  const handleRemovePlatformRow = (platId: string) => {
    if (!emuDraftRef.current) return;
    const next = {
      ...emuDraftRef.current,
      platforms: (emuDraftRef.current.platforms ?? []).filter((p) => p.id !== platId),
    };
    emuDraftRef.current = next;
    setEmuDraft(next);
    if (platId in excludeDraftsRef.current) {
      const copy = { ...excludeDraftsRef.current };
      delete copy[platId];
      excludeDraftsRef.current = copy;
      setExcludeDrafts(copy);
    }
    if (platId in profileExtDraftsRef.current) {
      const copy = { ...profileExtDraftsRef.current };
      delete copy[platId];
      profileExtDraftsRef.current = copy;
      setProfileExtDrafts(copy);
    }
    setExpandedRetroArchProfiles((prev) => {
      if (!(platId in prev)) return prev;
      const copy = { ...prev };
      delete copy[platId];
      return copy;
    });
    if (confirmRemovePlatformId === platId) {
      setConfirmRemovePlatformId(null);
    }
    markEmuDirty(true);
  };

  const handleBrowseRomFolder = async (plat: EmulatorPlatform, index: number) => {
    if (!emuDraftRef.current) return;
    const targetEmuId = emuDraftRef.current.id;
    try {
      const label = plat.platform_name.trim() || plat.profile_name?.trim() || emuDraftRef.current.name || 'Emulator';
      const folder = await arcusApi.pickFolder(`Select ROM Folder for ${label}`);
      if (!folder) return;
      if (emuDraftRef.current?.id !== targetEmuId) return;
      const latestPlat = (emuDraftRef.current.platforms ?? []).find((p) => p.id === plat.id);
      if (!latestPlat) return;
      const current = parseJsonStringArray(latestPlat.rom_folders_json, true);
      const next = [...current];
      if (index < next.length) {
        next[index] = folder;
      } else {
        next.push(folder);
      }
      updatePlatformDraft(
        plat.id,
        { rom_folders_json: JSON.stringify(next) },
        true
      );
    } catch (err) {
      pushToast(`Folder picker failed: ${String(err)}`, 'error');
    }
  };

  const handleAddRomFolder = async (plat: EmulatorPlatform) => {
    if (!emuDraftRef.current) return;
    const targetEmuId = emuDraftRef.current.id;
    try {
      const label = plat.platform_name.trim() || plat.profile_name?.trim() || emuDraftRef.current.name || 'Emulator';
      const folder = await arcusApi.pickFolder(`Select ROM Folder for ${label}`);
      if (!folder) return;
      if (emuDraftRef.current?.id !== targetEmuId) return;
      const latestPlat = (emuDraftRef.current.platforms ?? []).find((p) => p.id === plat.id);
      if (!latestPlat) return;
      const current = parseJsonStringArray(latestPlat.rom_folders_json, true);
      if (current.some((f) => f.toLowerCase() === folder.toLowerCase())) {
        return;
      }
      updatePlatformDraft(
        plat.id,
        { rom_folders_json: JSON.stringify([...current, folder]) },
        true
      );
    } catch (err) {
      pushToast(`Folder picker failed: ${String(err)}`, 'error');
    }
  };

  const handleUpdateRomFolder = (plat: EmulatorPlatform, index: number, value: string) => {
    const latestPlat =
      (emuDraftRef.current?.platforms ?? []).find((p) => p.id === plat.id) ?? plat;
    const current = parseJsonStringArray(latestPlat.rom_folders_json, true);
    const next = [...current];
    next[index] = value;
    updatePlatformDraft(
      plat.id,
      { rom_folders_json: JSON.stringify(next) },
      false
    );
  };

  const handleRemoveRomFolder = (plat: EmulatorPlatform, index: number) => {
    const latestPlat =
      (emuDraftRef.current?.platforms ?? []).find((p) => p.id === plat.id) ?? plat;
    const current = parseJsonStringArray(latestPlat.rom_folders_json, true);
    const next = current.filter((_, i) => i !== index);
    updatePlatformDraft(
      plat.id,
      { rom_folders_json: JSON.stringify(next) },
      true
    );
  };

  const handleSaveEmuDraft = async (): Promise<Emulator | null> => {
    if (!emuDraftRef.current) return null;
    if (autoSaveTimerRef.current !== null) {
      window.clearTimeout(autoSaveTimerRef.current);
      autoSaveTimerRef.current = null;
    }
    const saved = await saveDraftDirect(
      emuDraftRef.current,
      extensionsDraftRef.current,
      excludeDraftsRef.current,
      profileExtDraftsRef.current
    );
    if (saved) {
      const cloned = cloneEmulatorDraft(saved);
      const nextExts = formatExtensionsDraft(saved.file_extensions_json);
      const nextExcludes: Record<string, string> = {};
      const nextProfExts: Record<string, string> = {};
      for (const p of saved.platforms ?? []) {
        nextExcludes[p.id] = parseJsonStringArray(p.exclude_patterns_json).join(', ');
        nextProfExts[p.id] = formatExtensionsDraft(p.file_extensions_json);
      }
      if (emuDraftRef.current?.id === saved.id && !emuDirtyRef.current) {
        emuDraftRef.current = cloned;
        extensionsDraftRef.current = nextExts;
        excludeDraftsRef.current = nextExcludes;
        profileExtDraftsRef.current = nextProfExts;
        setEmuDraft(cloned);
        setExtensionsDraft(nextExts);
        setExcludeDrafts(nextExcludes);
        setProfileExtDrafts(nextProfExts);
      }
    }
    return saved;
  };

  const handleScanEmu = async () => {
    if (!emuDraftRef.current || isAnySyncRunning) return;
    setScanningEmuId(emuDraftRef.current.id);
    try {
      if (autoSaveTimerRef.current !== null) {
        window.clearTimeout(autoSaveTimerRef.current);
        autoSaveTimerRef.current = null;
      }
      if (
        emuDirtyRef.current ||
        inFlightSavePromiseRef.current !== null ||
        queuedAutoSaveRef.current.size > 0
      ) {
        await flushAutoSave();
        if (emuDirtyRef.current) return;
      }
      const targetId = emuDraftRef.current?.id;
      if (!targetId) return;
      await scanEmulatorRoms(targetId);
    } finally {
      setScanningEmuId(null);
    }
  };

  const handleDeleteEmu = async (emuId: string) => {
    if (savingEmuRef.current) return;
    queuedAutoSaveRef.current.delete(emuId);
    if (selectedEmuId === emuId && autoSaveTimerRef.current !== null) {
      window.clearTimeout(autoSaveTimerRef.current);
      autoSaveTimerRef.current = null;
    }
    if (selectedEmuId === emuId) {
      emuDirtyRef.current = false;
      setEmuDirty(false);
    }
    await deleteEmulator(emuId);
    setConfirmDeleteEmuId(null);
    if (selectedEmuId === emuId) {
      const remaining = emulators.filter((e) => e.id !== emuId);
      setSelectedEmuId(remaining[0]?.id ?? null);
    }
  };

  const handleBackup = async () => {
    if (backingUp || isAnySyncRunning || restoringLibrary) return;
    setBackingUp(true);
    try {
      const dir = await arcusApi.pickFolder('Select Backup Destination Folder');
      if (!dir) return;
      const cleanDir = dir.replace(/[\\/]+$/, '');
      const sep = cleanDir.includes('\\') ? '\\' : '/';
      const now = new Date();
      const datePart = now.toISOString().slice(0, 10);
      const timePart = `${String(now.getHours()).padStart(2, '0')}${String(now.getMinutes()).padStart(2, '0')}${String(now.getSeconds()).padStart(2, '0')}`;
      const dest = `${cleanDir}${sep}arcus-backup-${datePart}-${timePart}.sqlite`;
      const result = await arcusApi.backupLibrary(dest, false);
      pushToast(`Backup saved to ${result.backup_path}`, 'success');
    } catch (err) {
      pushToast(`Backup failed: ${String(err)}`, 'error');
    } finally {
      setBackingUp(false);
    }
  };

  const handleRestore = async () => {
    if (isAnySyncRunning || restoringLibrary || backingUp) return;
    try {
      const file = await arcusApi.pickFile('Select Arcus Backup File', ['sqlite', 'db']);
      if (!file) return;
      setPendingRestorePath(file);
    } catch (err) {
      pushToast(`Restore failed: ${String(err)}`, 'error');
    }
  };

  const handleConfirmRestore = async (file: string) => {
    if (isAnySyncRunning || restoringLibrary || backingUp) return;
    setRestoringLibrary(true);
    try {
      if (autoSaveTimerRef.current !== null) {
        window.clearTimeout(autoSaveTimerRef.current);
        autoSaveTimerRef.current = null;
      }
      await cancelPendingSaves();
      await arcusApi.restoreLibrary(file);
      queuedAutoSaveRef.current.clear();
      emuDirtyRef.current = false;
      setEmuDirty(false);
      genDirtyRef.current = false;
      setGenDirty(false);
      setPendingRestorePath(null);
      await refreshLibrary();
      pushToast('Library restored from backup', 'success');
    } catch (err) {
      pushToast(`Restore failed: ${String(err)}`, 'error');
    } finally {
      setRestoringLibrary(false);
    }
  };

  useEffect(() => {
    if (activeSettingsTab !== 'data') return;
    let active = true;
    setLoadingAutoBackups(true);
    void arcusApi
      .listAutoBackups()
      .then((list) => {
        if (active) setAutoBackups(Array.isArray(list) ? list : []);
      })
      .catch(() => {
        if (active) setAutoBackups([]);
      })
      .finally(() => {
        if (active) setLoadingAutoBackups(false);
      });
    return () => {
      active = false;
    };
  }, [activeSettingsTab]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      if (activeModal.type !== 'none' || removeConfirm !== null) return;
      if (activeSettingsTab === 'emulators') {
        if (corePickerOpen) {
          e.preventDefault();
          e.stopPropagation();
          setCorePickerOpen(false);
        } else if (presetDropdownOpen) {
          e.preventDefault();
          e.stopPropagation();
          setPresetDropdownOpen(false);
        } else if (confirmRemovePlatformId) {
          e.preventDefault();
          e.stopPropagation();
          setConfirmRemovePlatformId(null);
        } else if (confirmDeleteEmuId) {
          e.preventDefault();
          e.stopPropagation();
          setConfirmDeleteEmuId(null);
        }
      } else if (activeSettingsTab === 'collections') {
        if (confirmDeleteSeriesId) {
          e.preventDefault();
          e.stopPropagation();
          setConfirmDeleteSeriesId(null);
        } else if (confirmDeleteUnused) {
          e.preventDefault();
          e.stopPropagation();
          setConfirmDeleteUnused(false);
        } else if (confirmResetCollections) {
          e.preventDefault();
          e.stopPropagation();
          setConfirmResetCollections(false);
        }
      } else if (activeSettingsTab === 'data') {
        if (pendingRestorePath && !restoringLibrary) {
          e.preventDefault();
          e.stopPropagation();
          setPendingRestorePath(null);
        } else if (confirmClearBlacklist) {
          e.preventDefault();
          e.stopPropagation();
          setConfirmClearBlacklist(false);
        }
      } else if (activeSettingsTab === 'appearance' && confirmClearBanners) {
        e.preventDefault();
        e.stopPropagation();
        setConfirmClearBanners(false);
      } else if (activeSettingsTab === 'stores' && confirmSignOutStore) {
        e.preventDefault();
        e.stopPropagation();
        setConfirmSignOutStore(null);
      } else if (activeSettingsTab === 'generations' && confirmDeleteGenId) {
        e.preventDefault();
        e.stopPropagation();
        setConfirmDeleteGenId(null);
      } else if (activeSettingsTab === 'metadata' && confirmClearKey !== 'none') {
        e.preventDefault();
        e.stopPropagation();
        setConfirmClearKey('none');
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [
    activeSettingsTab,
    activeModal.type,
    removeConfirm,
    corePickerOpen,
    presetDropdownOpen,
    confirmRemovePlatformId,
    confirmDeleteEmuId,
    confirmDeleteSeriesId,
    confirmDeleteUnused,
    confirmResetCollections,
    pendingRestorePath,
    restoringLibrary,
    confirmClearBlacklist,
    confirmClearBanners,
    confirmSignOutStore,
    confirmDeleteGenId,
    confirmClearKey,
  ]);

  const handleRunAutoBackupNow = async () => {
    setRunningAutoBackup(true);
    try {
      const entry = await arcusApi.runAutoBackupNow();
      const updated = await arcusApi.listAutoBackups();
      setAutoBackups(Array.isArray(updated) ? updated : []);
      if (entry) {
        pushToast(`Automatic backup created: ${entry.file_name}`, 'success');
      } else {
        pushToast("Today's automatic backup already exists", 'info');
      }
    } catch (err) {
      pushToast(`Auto backup failed: ${String(err)}`, 'error');
    } finally {
      setRunningAutoBackup(false);
    }
  };

  const handleScanCustomGamesFolder = async () => {
    if (scanningCustomFolder || importingShortcuts) return;
    setScanningCustomFolder(true);
    try {
      const folder = await arcusApi.pickFolder('Select Folder to Scan for PC Games');
      if (!folder) return;
      const items = await arcusApi.scanCustomGamesFolder(folder);
      if (!items || items.length === 0) {
        pushToast('No PC games found in that folder', 'info');
        return;
      }
      setActiveModal({ type: 'shortcut_import', items });
    } catch (err) {
      pushToast(`Folder scan failed: ${String(err)}`, 'error');
    } finally {
      setScanningCustomFolder(false);
    }
  };

  const handleImportShortcuts = async () => {
    if (scanningCustomFolder || importingShortcuts) return;
    setImportingShortcuts(true);
    try {
      const files = await arcusApi.pickFiles('Select Shortcut(s) or Executable(s)', ['lnk', 'url', 'exe']);
      if (files.length === 0) return;
      const items = await arcusApi.parseShortcuts(files);
      if (!items || items.length === 0) {
        pushToast('Could not parse the selected shortcut or executable', 'warning');
        return;
      }
      setActiveModal({ type: 'shortcut_import', items });
    } catch (err) {
      pushToast(`Shortcut import failed: ${String(err)}`, 'error');
    } finally {
      setImportingShortcuts(false);
    }
  };

  const formatBackupSize = (bytes: number): string => {
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
    return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
  };

  return (
    <div
      className="fixed inset-0 z-40 flex items-center justify-center bg-black/70 p-6"
      onMouseDown={(e) => {
        mouseDownOnBackdropRef.current = e.target === e.currentTarget;
      }}
      onClick={(e) => {
        if (mouseDownOnBackdropRef.current && e.target === e.currentTarget) {
          closeSettingsModal();
        }
        mouseDownOnBackdropRef.current = false;
      }}
    >
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-labelledby="arcus-settings-title"
        tabIndex={-1}
        className="flex h-[82vh] max-h-[820px] w-full max-w-5xl flex-col rounded-none border border-white/10 bg-[#131722] shadow-2xl outline-none"
      >
        {/* Modal Top Bar */}
        <header className="flex shrink-0 items-center justify-between border-b border-white/10 bg-[#0E1015] px-5 py-3">
          <div className="flex items-center gap-2.5">
            <h1 id="arcus-settings-title" className="text-[14px] font-semibold tracking-wide text-slate-100">
              Settings
            </h1>
            <span className="rounded-none border border-white/10 bg-white/[0.04] px-1.5 py-0.5 font-mono text-[10px] text-slate-400 tabular-nums">
              v{appUpdate?.current_version ?? '0.14.4'}
            </span>
          </div>
          <button
            type="button"
            onClick={closeSettingsModal}
            aria-label="Close Settings"
            title="Close Settings (Esc)"
            className="flex h-7 w-7 items-center justify-center rounded-none border border-white/10 bg-[#161B26] text-slate-400 transition-colors hover:border-[#06C8C8]/50 hover:text-white"
          >
            <X className="h-4 w-4" />
          </button>
        </header>

        <div className="flex min-h-0 flex-1 overflow-hidden">
          {/* Left Vertical Tab Rail */}
          <aside className="flex w-48 shrink-0 flex-col border-r border-white/10 bg-[#0E1015] p-2">
            <nav className="space-y-0.5">
              {NAV_TABS.map((t) => {
                const active = activeSettingsTab === t.id;
                return (
                  <button
                    key={t.id}
                    type="button"
                    onClick={() => setActiveSettingsTab(t.id)}
                    className={`relative flex w-full items-center gap-2.5 rounded-none px-3 py-2 text-[12px] font-medium transition-colors ${
                      active
                        ? 'bg-[#06C8C8]/14 text-[#2DD4BF]'
                        : 'text-slate-300 hover:bg-white/[0.04] hover:text-white'
                    }`}
                  >
                    {active && (
                      <span className="absolute top-0 bottom-0 left-0 w-[3px] rounded-none bg-[#06C8C8]" />
                    )}
                    {t.icon}
                    <span className="flex-1 truncate text-left">{t.label}</span>
                    {t.id === 'data' && blacklist.length > 0 && (
                      <span className="rounded-none border border-white/10 bg-white/[0.06] px-1.5 py-0.5 text-[10px] font-semibold text-slate-300 tabular-nums">
                        {blacklist.length}
                      </span>
                    )}
                  </button>
                );
              })}
            </nav>

            <div className="mt-auto border-t border-white/[0.06] px-2.5 pt-2.5 text-[10px] text-slate-500">
              Arcus v{appUpdate?.current_version ?? '0.14.4'} • Local SQLite
            </div>
          </aside>

          {/* Main Content */}
          <main className="flex-1 overflow-y-auto bg-[#131722] p-5">
            <div className="mx-auto max-w-4xl space-y-4">
              {/* ─── GENERAL ─────────────────────────────────────────────── */}
              {activeSettingsTab === 'general' && (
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
                        v{appUpdate?.current_version ?? '0.14.4'}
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
                        ? "cursor-pointer text-slate-300"
                        : "cursor-not-allowed text-slate-500 opacity-50"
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
          )}

          {/* ─── APPEARANCE ──────────────────────────────────────────── */}
          {activeSettingsTab === 'appearance' && (
            <>
              <div>
                <h1 className="text-[15px] font-bold text-slate-100">Appearance</h1>
                <p className="mt-0.5 text-[11px] text-slate-400">
                  Library grid layout, cover display options, and Banner Depot platform overlays.
                </p>
              </div>

              <section className="space-y-2.5 rounded-none border border-white/[0.08] bg-[#161B26] p-3.5">
                <h2 className="text-[13px] font-semibold text-slate-100">Library Organization</h2>
                <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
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
                        className={`rounded-none border p-2.5 text-left transition-colors ${
                          active
                            ? 'border-[#06C8C8] bg-[#06C8C8]/12'
                            : 'border-white/10 bg-[#0E1015] hover:border-white/20'
                        }`}
                      >
                        <div className="flex items-center justify-between">
                          <span className="text-[12px] font-semibold text-slate-100">{opt.title}</span>
                          {active && <Check className="h-3.5 w-3.5 text-[#06C8C8]" />}
                        </div>
                        <p className="mt-0.5 text-[11px] text-slate-400">{opt.desc}</p>
                      </button>
                    );
                  })}
                </div>

                <div className="border-t border-white/[0.06] pt-2.5">
                  <div className="mb-1.5 text-[11px] font-semibold text-slate-300">
                    Cover Display (Playnite Style)
                  </div>
                  <p className="mb-2 text-[11px] text-slate-400">
                    Covers use the locked IGDB DVD box aspect ratio (264:374).
                  </p>
                  <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                    <label className="space-y-1">
                      <span className="block text-[11px] text-slate-400">Cover Fit Mode</span>
                      <select
                        value={settings.cover_fit_mode}
                        onChange={(e) =>
                          void updateSettings({
                            cover_fit_mode: e.target.value as CoverFitMode,
                          })
                        }
                        className="w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
                      >
                        <option value="auto">Smart Auto (Scale Close, Crop Square)</option>
                        <option value="fill">Stretch to Fill (Fill)</option>
                        <option value="cover">Crop to Fill (UniformToFill)</option>
                        <option value="contain">Fit Inside (Uniform)</option>
                      </select>
                    </label>
                  </div>
                </div>

                <label className="flex cursor-pointer items-center justify-between border-t border-white/[0.06] pt-2.5 text-[12px] text-slate-200">
                  <div>
                    <span>Dim uninstalled games</span>
                    <p className="text-[11px] text-slate-400">
                      Uncheck to display uninstalled games at full brightness.
                    </p>
                  </div>
                  <input
                    type="checkbox"
                    checked={settings.dim_uninstalled_games}
                    onChange={(e) =>
                      void updateSettings({ dim_uninstalled_games: e.target.checked })
                    }
                    className="h-3.5 w-3.5 shrink-0 accent-[#06C8C8]"
                  />
                </label>

                <label className="flex cursor-pointer items-center justify-between border-t border-white/[0.06] pt-2.5 text-[12px] text-slate-200">
                  <div>
                    <span>Show stacked card edge on collections</span>
                    <p className="text-[11px] text-slate-400">
                      Displays a subtle stacked-edge indicator above collection cover art.
                    </p>
                  </div>
                  <input
                    type="checkbox"
                    checked={settings.show_collection_stack_edge ?? true}
                    onChange={(e) =>
                      void updateSettings({ show_collection_stack_edge: e.target.checked })
                    }
                    className="h-3.5 w-3.5 shrink-0 accent-[#06C8C8]"
                  />
                </label>

                <label className="flex cursor-pointer items-center justify-between border-t border-white/[0.06] pt-2.5 text-[12px] text-slate-200">
                  <div>
                    <span>Show game count under collections</span>
                    <p className="text-[11px] text-slate-400">
                      Shows the number of games beneath collection titles instead of on the cover.
                    </p>
                  </div>
                  <input
                    type="checkbox"
                    checked={settings.show_collection_game_count ?? true}
                    onChange={(e) =>
                      void updateSettings({ show_collection_game_count: e.target.checked })
                    }
                    className="h-3.5 w-3.5 shrink-0 accent-[#06C8C8]"
                  />
                </label>
              </section>

              {/* Curated Opt-In Platform Banners (Banner Depot WebP) */}
              <section className="space-y-2.5 rounded-none border border-white/[0.08] bg-[#161B26] p-3.5">
                <div className="flex flex-wrap items-center justify-between gap-2.5">
                  <div>
                    <h2 className="text-[13px] font-semibold text-slate-100">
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
                  <div className="flex items-center gap-2.5">
                    <button
                      type="button"
                      disabled={checkingBanners}
                      onClick={() => void handleCheckBannerUpdates()}
                      className="flex items-center gap-1.5 rounded-none border border-white/10 bg-[#1A202E] px-2.5 py-1 text-[12px] text-slate-200 hover:border-[#06C8C8]/50 disabled:opacity-50"
                    >
                      <RefreshCw className={`h-3.5 w-3.5 ${checkingBanners ? 'animate-spin' : ''}`} />
                      Check Updates
                    </button>
                    <label className="flex cursor-pointer items-center gap-1.5 text-[12px] text-slate-200">
                      <input
                        type="checkbox"
                        checked={settings.show_platform_banners}
                        onChange={(e) =>
                          void updateSettings({ show_platform_banners: e.target.checked })
                        }
                        className="h-3.5 w-3.5 accent-[#06C8C8]"
                      />
                      Enabled
                    </label>
                  </div>
                </div>

                {!bannerManifest ? (
                  <p className="py-6 text-center text-[12px] text-slate-500">
                    Banner Depot manifest is available inside the Arcus desktop runtime.
                  </p>
                ) : (
                  <div className={`space-y-3 transition-opacity ${settings.show_platform_banners ? '' : 'opacity-50'}`}>
                    {/* Step 1 — Choose Platforms (Opt-In Enable Grid) */}
                    <div className="space-y-2.5 rounded-none border border-white/[0.06] bg-[#0E1015]/70 p-3">
                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <div className="flex items-center gap-2">
                          <span className="text-[11px] font-semibold tracking-wider text-slate-200 uppercase">
                            Step 1 — Choose Platforms
                          </span>
                          <span className="rounded-none border border-[#06C8C8]/25 bg-[#06C8C8]/10 px-2 py-0.5 text-[10px] font-medium text-[#2DD4BF]">
                            {enabledBannerIds.length} enabled
                          </span>
                        </div>
                        <div className="flex items-center gap-1.5">
                          <button
                            type="button"
                            onClick={handleEnablePcStoreBanners}
                            className="rounded-none border border-white/10 bg-[#161B26] px-2.5 py-1 text-[10px] font-medium text-slate-200 hover:border-[#06C8C8]/50 hover:text-white"
                          >
                            PC Stores
                          </button>
                          {enabledBannerIds.length > 0 &&
                            (confirmClearBanners ? (
                              <>
                                <button
                                  type="button"
                                  onClick={handleClearBannerPlatforms}
                                  className="rounded-none border border-rose-500/40 bg-rose-500/20 px-2.5 py-1 text-[10px] font-semibold text-rose-200 hover:bg-rose-500/30"
                                >
                                  Confirm Clear
                                </button>
                                <button
                                  type="button"
                                  onClick={() => setConfirmClearBanners(false)}
                                  className="rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[10px] text-slate-300 hover:text-white"
                                >
                                  Cancel
                                </button>
                              </>
                            ) : (
                              <button
                                type="button"
                                onClick={() => setConfirmClearBanners(true)}
                                className="rounded-none border border-white/10 bg-[#161B26] px-2.5 py-1 text-[10px] font-medium text-slate-300 hover:border-rose-400/50 hover:text-rose-200"
                              >
                                Clear All
                              </button>
                            ))}
                        </div>
                      </div>

                      <div className="flex items-center gap-2 rounded-none border border-white/10 bg-[#161B26] px-2.5 py-1">
                        <Search className="h-3.5 w-3.5 text-slate-400" />
                        <input
                          value={bannerSearch}
                          onChange={(e) => setBannerSearch(e.target.value)}
                          placeholder="Search platforms (e.g. GOG, Steam, PS2, GameCube)..."
                          className="w-full bg-transparent text-[12px] text-slate-100 placeholder-slate-500 outline-none"
                        />
                        {bannerSearch && (
                          <button
                            type="button"
                            onClick={() => setBannerSearch('')}
                            aria-label="Clear platform search"
                            className="text-slate-500 hover:text-slate-200"
                          >
                            <X className="h-3.5 w-3.5" />
                          </button>
                        )}
                      </div>

                      {groupedBannerPlatforms.length === 0 ? (
                        <p className="py-4 text-center text-[11px] text-slate-500">
                          No platforms match &ldquo;{bannerSearch}&rdquo;.
                        </p>
                      ) : (
                        <div className="space-y-3">
                          {groupedBannerPlatforms.map(({ group, platforms }) => (
                            <div key={group} className="space-y-1.5">
                              <div className="text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                                {group}
                              </div>
                              <div className="flex flex-wrap gap-1.5">
                                {platforms.map((plat) => {
                                  const isEnabled = enabledBannerSet.has(plat.id);
                                  return (
                                    <button
                                      key={plat.id}
                                      type="button"
                                      onClick={() => handleToggleBannerPlatform(plat.id)}
                                      className={`inline-flex items-center gap-1 rounded-none border px-2.5 py-1 text-[11px] font-medium transition-colors ${
                                        isEnabled
                                          ? 'border-[#06C8C8] bg-[#06C8C8]/15 text-[#2DD4BF]'
                                          : 'border-white/10 bg-[#161B26] text-slate-300 hover:border-white/25 hover:text-white'
                                      }`}
                                    >
                                      {isEnabled && <Check className="h-3 w-3 shrink-0" />}
                                      {plat.name}
                                    </button>
                                  );
                                })}
                              </div>
                            </div>
                          ))}
                        </div>
                      )}
                    </div>

                    {/* Step 2 — Customize Banners (Enabled Platforms + Always-Visible Multi-System) */}
                    <div className="space-y-3">
                      <div className="flex items-center justify-between gap-2">
                        <span className="text-[11px] font-semibold tracking-wider text-slate-200 uppercase">
                          Step 2 — Customize Banners
                        </span>
                        {visibleBannerPlatformCount > 0 && (
                          <span className="text-[10px] text-slate-400">
                            Showing {visibleBannerPlatformCount} platform
                            {visibleBannerPlatformCount === 1 ? '' : 's'}
                          </span>
                        )}
                      </div>

                      {enabledGroupedBannerPlatforms.length === 0 ? (
                        <div className="rounded-none border border-dashed border-white/10 bg-[#0E1015]/50 px-3 py-5 text-center text-[12px] text-slate-400">
                          Select platforms above to customize their poster banners.
                        </div>
                      ) : (
                        <div className="max-h-[540px] space-y-3 overflow-y-auto pr-1">
                          {enabledGroupedBannerPlatforms.map(({ group, platforms }) => (
                            <div key={group} className="space-y-2.5">
                              <div className="text-[10px] font-semibold tracking-wider text-slate-400 uppercase">
                                {group}
                              </div>
                              {platforms.map((plat) => {
                                const variants = getStorefrontBannerVariants(bannerManifest, plat);
                                const ownVariantFiles = new Set(plat.variants.map((v) => v.file));
                                const selectedFile =
                                  settings.selected_platform_banners[plat.id] ?? plat.default_banner;
                                const customPath = settings.custom_platform_banners?.[plat.id];
                                const customImgKey = `custom:${plat.id}:${customPath ?? ''}`;
                                return (
                                  <div
                                    key={plat.id}
                                    className="rounded-none border border-white/[0.06] bg-[#0E1015]/80 p-3"
                                  >
                                    <div className="mb-2 flex items-center justify-between gap-2">
                                      <div className="min-w-0">
                                        <span className="text-[12px] font-semibold text-slate-100">
                                          {plat.name}
                                        </span>
                                        <span className="ml-2 text-[10px] text-slate-500">
                                          {plat.category} • {variants.length} variant
                                          {variants.length === 1 ? '' : 's'}
                                        </span>
                                      </div>
                                      <button
                                        type="button"
                                        onClick={() => void handleUploadCustomBanner(plat.id)}
                                        className="flex items-center gap-1 rounded-none border border-white/10 bg-[#161B26] px-2.5 py-1 text-[10px] text-slate-300 hover:border-[#06C8C8]/50 hover:text-white"
                                      >
                                        <Upload className="h-3 w-3" />
                                        Upload Custom
                                      </button>
                                    </div>

                                    <div className="grid grid-cols-2 gap-2 sm:grid-cols-3 md:grid-cols-4">
                                      {customPath && (
                                        <div className="overflow-hidden rounded-none border-2 border-[#06C8C8] bg-[#161B26]">
                                          {failedBannerImgs[customImgKey] ? (
                                            <div className="flex aspect-[6/1] w-full items-center justify-center bg-[#161B26] text-[9px] text-slate-500">
                                              Image unavailable
                                            </div>
                                          ) : (
                                            <img
                                              src={toAssetUrl(customPath)}
                                              alt={`${plat.name} custom`}
                                              loading="lazy"
                                              decoding="async"
                                              onError={() =>
                                                setFailedBannerImgs((prev) => ({
                                                  ...prev,
                                                  [customImgKey]: true,
                                                }))
                                              }
                                              className="aspect-[6/1] w-full bg-[#161B26] object-contain"
                                            />
                                          )}
                                          <div className="flex items-center justify-between gap-1 px-1.5 py-1">
                                            <span className="truncate text-[10px] text-[#2DD4BF]">
                                              Custom Upload
                                            </span>
                                            <button
                                              type="button"
                                              onClick={() => void handleRemoveCustomBanner(plat.id)}
                                              className="shrink-0 rounded-none border border-rose-500/35 bg-rose-500/12 px-1.5 py-0.5 text-[9px] font-medium text-rose-300 hover:bg-rose-500/25"
                                            >
                                              Remove
                                            </button>
                                          </div>
                                        </div>
                                      )}
                                      {variants.map((v) => {
                                        const active = !customPath && selectedFile === v.file;
                                        const imgSrc = toAssetUrl(v.resolved_file_path ?? v.file);
                                        const variantImgKey = `var:${plat.id}:${v.file}`;
                                        const isFromPc = !ownVariantFiles.has(v.file);
                                        return (
                                          <button
                                            key={v.file}
                                            type="button"
                                            onClick={() => {
                                              const nextSelected = {
                                                ...settings.selected_platform_banners,
                                                [plat.id]: v.file,
                                              };
                                              if (settings.custom_platform_banners?.[plat.id]) {
                                                const nextCustom = {
                                                  ...settings.custom_platform_banners,
                                                };
                                                delete nextCustom[plat.id];
                                                void updateSettings({
                                                  selected_platform_banners: nextSelected,
                                                  custom_platform_banners: nextCustom,
                                                });
                                              } else {
                                                void updateSettings({
                                                  selected_platform_banners: nextSelected,
                                                });
                                              }
                                            }}
                                            className={`overflow-hidden rounded-none border text-left transition-colors ${
                                              active
                                                ? 'border-[#06C8C8] ring-1 ring-[#06C8C8]/50'
                                                : 'border-white/10 hover:border-white/30'
                                            }`}
                                          >
                                            {imgSrc && !failedBannerImgs[variantImgKey] ? (
                                              <img
                                                src={imgSrc}
                                                alt={v.label}
                                                loading="lazy"
                                                decoding="async"
                                                onError={() =>
                                                  setFailedBannerImgs((prev) => ({
                                                    ...prev,
                                                    [variantImgKey]: true,
                                                  }))
                                                }
                                                className="aspect-[6/1] w-full bg-[#161B26] object-contain"
                                              />
                                            ) : (
                                              <div className="flex aspect-[6/1] w-full items-center justify-center bg-[#161B26] text-[9px] text-slate-500">
                                                Preview unavailable
                                              </div>
                                            )}
                                            <div className="flex items-center justify-between gap-1 bg-[#161B26] px-1.5 py-1 text-[10px]">
                                              <span className="truncate text-slate-300">{v.label}</span>
                                              <div className="flex shrink-0 items-center gap-1">
                                                {isFromPc && (
                                                  <span className="rounded-none border border-[#06C8C8]/30 bg-[#06C8C8]/12 px-1 text-[9px] font-medium text-[#2DD4BF]">
                                                    PC
                                                  </span>
                                                )}
                                                {v.region && (
                                                  <span className="rounded-none bg-white/5 px-1 text-[9px] text-slate-400">
                                                    {v.region}
                                                  </span>
                                                )}
                                              </div>
                                            </div>
                                          </button>
                                        );
                                      })}
                                    </div>
                                  </div>
                                );
                              })}
                            </div>
                          ))}
                        </div>
                      )}
                    </div>
                  </div>
                )}
              </section>
            </>
          )}

          {/* ─── STORES ──────────────────────────────────────────────── */}
          {activeSettingsTab === 'stores' && (
            <>
              <div className="flex flex-wrap items-center justify-between gap-3">
                <div>
                  <h1 className="text-[15px] font-bold text-slate-100">Stores</h1>
                  <p className="mt-0.5 text-[11px] text-slate-400">
                    All stores start disabled until you connect them. Sync pulls installed &amp; owned games directly into SQLite.
                  </p>
                </div>
                <div className="flex flex-wrap items-center gap-2">
                  {syncStatus.is_syncing && (
                    <button
                      type="button"
                      onClick={() => void cancelSync()}
                      className="flex items-center gap-1.5 rounded-none border border-rose-500/35 bg-rose-500/12 px-2.5 py-1 text-[12px] font-medium text-rose-300 hover:bg-rose-500/20"
                    >
                      <X className="h-3.5 w-3.5" />
                      Cancel Sync
                    </button>
                  )}
                  <button
                    type="button"
                    disabled={isAnySyncRunning || storeAuthBusy !== null}
                    onClick={() => void triggerSync('all', true)}
                    className="flex items-center gap-1.5 rounded-none bg-[#06C8C8] px-3 py-1 text-[12px] font-semibold text-[#081214] hover:bg-[#1ADADA] disabled:cursor-not-allowed disabled:opacity-50"
                  >
                    <RefreshCw className={`h-3.5 w-3.5 ${syncStatus.is_syncing ? 'animate-spin' : ''}`} />
                    Sync All Enabled Stores
                  </button>
                </div>
              </div>

              {syncStatus.is_syncing && (() => {
                const activeStoreEntry = Object.values(syncStatus.stores).find((s) => s.is_running);
                const msg =
                  activeStoreEntry?.detail_message ||
                  (syncStatus.active_store === 'all'
                    ? 'Syncing enabled stores…'
                    : syncStatus.active_store
                      ? `Syncing ${formatLauncherLabel(syncStatus.active_store)}…`
                      : 'Syncing library…');
                const cur = activeStoreEntry?.progress_current ?? 0;
                const tot = activeStoreEntry?.progress_total ?? 0;
                const pct = tot > 0 ? Math.min(100, Math.round((cur / tot) * 100)) : 0;
                return (
                  <div className="space-y-2 rounded-none border border-[#06C8C8]/30 bg-[#06C8C8]/10 p-3">
                    <div className="flex items-center justify-between gap-3 text-[12px]">
                      <span className="flex items-center gap-2 font-medium text-[#2DD4BF]">
                        <Loader2 className="h-3.5 w-3.5 animate-spin shrink-0" />
                        <span className="truncate">{msg}</span>
                      </span>
                      {tot > 0 && (
                        <span className="shrink-0 font-mono text-[11px] text-slate-300 tabular-nums">
                          {cur} / {tot}
                        </span>
                      )}
                    </div>
                    {tot > 0 && (
                      <div className="h-1.5 w-full overflow-hidden rounded-none bg-white/10">
                        <div
                          className="h-full rounded-none bg-[#06C8C8] transition-all duration-200"
                          style={{ width: `${pct}%` }}
                        />
                      </div>
                    )}
                  </div>
                );
              })()}

              <div className="space-y-3">
                {STORE_LAUNCHERS.map((store: StoreLauncherType) => {
                  const cfg = settings.stores[store] ?? {
                    enabled: false,
                    connected: false,
                    last_synced_at: null,
                    last_game_count: 0,
                  };
                  const storeStatus = syncStatus.stores[store];
                  const running = storeStatus?.is_running;
                  const authBusy = storeAuthBusy === store;
                  const storeControlsDisabled = isAnySyncRunning || storeAuthBusy !== null;
                  return (
                    <div
                      key={store}
                      className="rounded-none border border-white/[0.08] bg-[#161B26] p-3"
                    >
                      <div className="flex flex-wrap items-center justify-between gap-3">
                        <div className="flex items-center gap-3">
                          <div className="flex h-8 w-8 items-center justify-center rounded-none bg-[#0E1015]">
                            <StoreIcon store={store} className="h-4 w-4 text-[#06C8C8]" />
                          </div>
                          <div>
                            <div className="flex items-center gap-2">
                              <h3 className="text-[13px] font-semibold text-slate-100">
                                {LAUNCHER_LABELS[store]}
                              </h3>
                              <span
                                className={`rounded-none px-2 py-0.5 text-[10px] font-semibold ${
                                  store === 'ubisoft'
                                    ? 'border border-[#06C8C8]/30 bg-[#06C8C8]/10 text-[#2DD4BF]'
                                    : cfg.connected
                                      ? 'border border-[#06C8C8]/40 bg-[#06C8C8]/14 text-[#2DD4BF]'
                                      : 'border border-white/10 bg-white/5 text-slate-400'
                                }`}
                              >
                                {store === 'ubisoft'
                                  ? 'Local Client'
                                  : cfg.connected
                                    ? 'Connected'
                                    : 'Not Connected'}
                              </span>
                            </div>
                            <p className="text-[11px] text-slate-400">
                              {cfg.last_game_count} games • Last synced:{' '}
                              {formatRelativeDate(cfg.last_synced_at)}
                            </p>
                          </div>
                        </div>

                        <div className="flex flex-wrap items-center gap-2">
                          <label
                            className={`mr-1 flex items-center gap-1.5 text-[12px] ${
                              storeControlsDisabled
                                ? 'cursor-not-allowed text-slate-500 opacity-60'
                                : 'cursor-pointer text-slate-300'
                            }`}
                          >
                            <input
                              type="checkbox"
                              disabled={storeControlsDisabled}
                              checked={cfg.enabled}
                              onChange={(e) => void toggleStoreEnabled(store, e.target.checked)}
                              className="h-3.5 w-3.5 accent-[#06C8C8] disabled:cursor-not-allowed"
                            />
                            Enable
                          </label>

                          {store === 'ubisoft' ? null : !cfg.connected ? (
                            <button
                              type="button"
                              disabled={storeControlsDisabled}
                              onClick={async () => {
                                setStoreAuthBusy(store);
                                try {
                                  await connectStore(store);
                                } finally {
                                  setStoreAuthBusy(null);
                                }
                              }}
                              className="flex items-center gap-1.5 rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[12px] text-slate-200 hover:border-[#06C8C8]/50 disabled:cursor-not-allowed disabled:opacity-50"
                            >
                              {authBusy ? (
                                <Loader2 className="h-3.5 w-3.5 animate-spin" />
                              ) : (
                                <ExternalLink className="h-3.5 w-3.5" />
                              )}
                              {authBusy ? 'Signing In…' : 'Sign In'}
                            </button>
                          ) : confirmSignOutStore === store ? (
                            <div className="flex items-center gap-1.5">
                              <button
                                type="button"
                                disabled={storeControlsDisabled}
                                onClick={async () => {
                                  setStoreAuthBusy(store);
                                  try {
                                    await disconnectStore(store);
                                    setConfirmSignOutStore(null);
                                  } finally {
                                    setStoreAuthBusy(null);
                                  }
                                }}
                                className="inline-flex items-center gap-1 rounded-none border border-rose-500/40 bg-rose-500/20 px-2.5 py-1 text-[12px] font-semibold text-rose-200 hover:bg-rose-500/30 disabled:cursor-not-allowed disabled:opacity-50"
                              >
                                {authBusy && <Loader2 className="h-3 w-3 animate-spin" />}
                                Confirm
                              </button>
                              <button
                                type="button"
                                disabled={authBusy}
                                onClick={() => setConfirmSignOutStore(null)}
                                className="rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[12px] text-slate-300 hover:text-white disabled:opacity-50"
                              >
                                Cancel
                              </button>
                            </div>
                          ) : (
                            <button
                              type="button"
                              disabled={storeControlsDisabled}
                              onClick={() => setConfirmSignOutStore(store)}
                              className="rounded-none border border-rose-500/30 bg-rose-500/10 px-2.5 py-1 text-[12px] text-rose-300 hover:bg-rose-500/20 disabled:cursor-not-allowed disabled:opacity-50"
                            >
                              Sign Out
                            </button>
                          )}

                          <button
                            type="button"
                            disabled={running || storeControlsDisabled}
                            onClick={() => void triggerSync(store, true)}
                            className="flex items-center gap-1.5 rounded-none bg-[#06C8C8] px-2.5 py-1 text-[12px] font-semibold text-[#081214] hover:bg-[#1ADADA] disabled:cursor-not-allowed disabled:opacity-50"
                          >
                            <RefreshCw className={`h-3.5 w-3.5 ${running ? 'animate-spin' : ''}`} />
                            Sync Now
                          </button>
                        </div>
                      </div>

                      {running && (storeStatus?.detail_message || storeStatus.progress_total > 0) && (
                        <div className="mt-3 flex items-center justify-between gap-2 rounded-none border border-[#06C8C8]/20 bg-[#0E1015] px-2.5 py-1 text-[11px]">
                          <span className="truncate text-[#2DD4BF]">
                            {storeStatus.detail_message || 'Syncing…'}
                          </span>
                          {storeStatus.progress_total > 0 && (
                            <span className="shrink-0 font-mono text-slate-400 tabular-nums">
                              {storeStatus.progress_current} / {storeStatus.progress_total}
                            </span>
                          )}
                        </div>
                      )}

                      {store === 'xbox' && (
                        <p className="mt-2.5 text-[11px] text-slate-500">
                          Syncs owned PC games only — Xbox Game Pass subscription titles and console-only games are excluded.
                        </p>
                      )}
                      {store === 'epic' && (
                        <p className="mt-2.5 text-[11px] text-slate-500">
                          Signs in automatically — no link copying required.
                        </p>
                      )}
                      {store === 'ea' && (
                        <p className="mt-2.5 text-[11px] text-slate-500">
                          Syncs owned EA App PC games and local installs
                        </p>
                      )}
                      {store === 'ubisoft' && (
                        <p className="mt-2.5 text-[11px] text-slate-500">
                          Scans installed &amp; cached Ubisoft Connect games locally — no sign-in required (open Ubisoft Connect once to cache your library).
                        </p>
                      )}
                    </div>
                  );
                })}
              </div>

              {/* Custom PC Games */}
              <section className="space-y-3 rounded-none border border-white/[0.08] bg-[#161B26] p-4">
                <div>
                  <h2 className="text-[13px] font-semibold text-slate-100">Custom PC Games</h2>
                  <p className="mt-0.5 text-[11px] text-slate-400">
                    Import non-storefront PC games, portable builds, or desktop shortcuts directly into Arcus.
                  </p>
                </div>
                <div className="flex flex-wrap gap-2">
                  <button
                    type="button"
                    disabled={scanningCustomFolder || importingShortcuts}
                    onClick={() => void handleScanCustomGamesFolder()}
                    className="flex items-center gap-2 rounded-none bg-[#06C8C8] px-3 py-1.5 text-[12px] font-semibold text-[#081214] hover:bg-[#1ADADA] disabled:opacity-50"
                  >
                    {scanningCustomFolder ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <FolderOpen className="h-3.5 w-3.5" />
                    )}
                    {scanningCustomFolder ? 'Scanning…' : 'Scan Folder for PC Games'}
                  </button>
                  <button
                    type="button"
                    disabled={scanningCustomFolder || importingShortcuts}
                    onClick={() => void handleImportShortcuts()}
                    className="flex items-center gap-2 rounded-none border border-white/12 bg-[#1A202E] px-3 py-1.5 text-[12px] font-medium text-slate-200 hover:border-[#06C8C8]/50 disabled:opacity-50"
                  >
                    {importingShortcuts ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <Plus className="h-3.5 w-3.5 text-[#06C8C8]" />
                    )}
                    {importingShortcuts ? 'Reading…' : 'Import Shortcuts'}
                  </button>
                </div>
                <p className="text-[10px] text-slate-500">
                  Supports <code className="font-mono">.lnk</code>, <code className="font-mono">.url</code>, and <code className="font-mono">.exe</code> files. Scanned candidates open in the review dialog before being added to your library.
                </p>
              </section>
            </>
          )}

          {/* ─── METADATA ────────────────────────────────────────────── */}
          {activeSettingsTab === 'metadata' && (
            <>
              <div>
                <h1 className="text-[15px] font-bold text-slate-100">Metadata</h1>
                <p className="mt-0.5 text-[11px] text-slate-400">
                  Configure per-source routing for Metadata, Cover Art, Background, and Clear Logo, plus optional API keys.
                </p>
              </div>

              {syncStatus.is_syncing && (() => {
                const activeStoreEntry = Object.values(syncStatus.stores).find((s) => s.is_running);
                const msg =
                  activeStoreEntry?.detail_message ||
                  (syncStatus.active_store === 'all'
                    ? 'Syncing enabled stores…'
                    : syncStatus.active_store
                      ? `Syncing ${formatLauncherLabel(syncStatus.active_store)}…`
                      : 'Updating metadata…');
                const cur = activeStoreEntry?.progress_current ?? 0;
                const tot = activeStoreEntry?.progress_total ?? 0;
                const pct = tot > 0 ? Math.min(100, Math.round((cur / tot) * 100)) : 0;
                return (
                  <div className="space-y-2 rounded-none border border-[#06C8C8]/30 bg-[#06C8C8]/10 p-3">
                    <div className="flex items-center justify-between gap-3 text-[12px]">
                      <span className="flex min-w-0 items-center gap-2 font-medium text-[#2DD4BF]">
                        <Loader2 className="h-3.5 w-3.5 shrink-0 animate-spin" />
                        <span className="truncate">{msg}</span>
                      </span>
                      <div className="flex shrink-0 items-center gap-2.5">
                        {tot > 0 && (
                          <span className="font-mono text-[11px] text-slate-300 tabular-nums">
                            {cur} / {tot}
                          </span>
                        )}
                        <button
                          type="button"
                          onClick={() => void cancelSync()}
                          className="flex items-center gap-1 rounded-none border border-rose-500/35 bg-rose-500/12 px-2 py-0.5 text-[11px] font-medium text-rose-300 hover:bg-rose-500/20"
                        >
                          <X className="h-3 w-3" />
                          Cancel
                        </button>
                      </div>
                    </div>
                    {tot > 0 && (
                      <div className="h-1.5 w-full overflow-hidden rounded-none bg-white/10">
                        <div
                          className="h-full rounded-none bg-[#06C8C8] transition-all duration-200"
                          style={{ width: `${pct}%` }}
                        />
                      </div>
                    )}
                  </div>
                );
              })()}

              {/* Section 1 — Per-Source Metadata Routing */}
              <section className="rounded-none border border-white/[0.08] bg-[#161B26] p-4 space-y-3">
                <div className="flex flex-wrap items-center justify-between gap-3">
                  <div>
                    <h2 className="text-[13px] font-semibold text-slate-100">
                      Per-Source Metadata &amp; Artwork Routing
                    </h2>
                    <p className="mt-0.5 text-[11px] text-slate-400">
                      Route Metadata, Cover Art, Background, and Clear Logo independently per launcher or ROM source. Clear Logos default to SteamGridDB.
                    </p>
                  </div>
                  <button
                    type="button"
                    onClick={handleResetMetadataRoutes}
                    className="flex items-center gap-1.5 rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[12px] text-slate-200 hover:border-[#06C8C8]/50"
                  >
                    <RotateCcw className="h-3.5 w-3.5" />
                    Reset Defaults
                  </button>
                </div>

                <div className="space-y-2">
                  {METADATA_ROUTING_KEYS.map((key) => {
                    const route =
                      settings.source_metadata_routes?.[key] ?? DEFAULT_SOURCE_METADATA_ROUTES[key];
                    const coverVal: ArtworkProviderId = route.cover_artwork ?? route.artwork ?? 'same';
                    const heroVal: ArtworkProviderId = route.hero_artwork ?? route.artwork ?? 'same';
                    const logoVal: ArtworkProviderId = route.logo_artwork ?? 'steamgriddb';

                    const missingIgdb =
                      !settings.has_igdb_credentials &&
                      (route.primary === 'igdb' ||
                        route.fallback === 'igdb' ||
                        coverVal === 'igdb' ||
                        heroVal === 'igdb' ||
                        logoVal === 'igdb');
                    const missingSgdb =
                      !settings.has_steamgriddb_key &&
                      (coverVal === 'steamgriddb' ||
                        heroVal === 'steamgriddb' ||
                        logoVal === 'steamgriddb');

                    return (
                      <div
                        key={key}
                        className="rounded-none border border-white/[0.06] bg-[#0E1015] p-3 space-y-2.5"
                      >
                        <div className="flex flex-wrap items-center justify-between gap-2">
                          <div className="flex flex-wrap items-center gap-2">
                            <span className="text-[12px] font-semibold text-slate-100">
                              {ROUTING_SOURCE_LABELS[key]}
                            </span>
                            {missingIgdb && (
                              <span className="inline-flex items-center gap-1 rounded-none border border-amber-400/30 bg-amber-400/12 px-1.5 py-0.5 text-[10px] font-medium text-amber-300">
                                <AlertTriangle className="h-2.5 w-2.5" />
                                IGDB key missing
                              </span>
                            )}
                            {missingSgdb && (
                              <span className="inline-flex items-center gap-1 rounded-none border border-amber-400/30 bg-amber-400/12 px-1.5 py-0.5 text-[10px] font-medium text-amber-300">
                                <AlertTriangle className="h-2.5 w-2.5" />
                                SteamGridDB key missing
                              </span>
                            )}
                          </div>
                          <button
                            type="button"
                            disabled={isAnySyncRunning}
                            onClick={() => void bulkUpdateMetadata('store', key, overwriteArtwork).catch(() => {})}
                            className="inline-flex shrink-0 items-center justify-center gap-1.5 rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[11px] font-medium text-slate-200 transition-colors hover:border-[#06C8C8]/50 hover:text-white disabled:cursor-not-allowed disabled:opacity-50"
                          >
                            <RefreshCw className="h-3 w-3 text-[#06C8C8]" />
                            Update Metadata
                          </button>
                        </div>

                        <div className="grid grid-cols-1 gap-2 sm:grid-cols-2 lg:grid-cols-5">
                          <label className="block">
                            <span className="mb-1 block text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                              Metadata
                            </span>
                            <select
                              value={route.primary}
                              onChange={(e) =>
                                handleUpdateMetadataRoute(key, {
                                  primary: e.target.value as MetadataProviderId,
                                })
                              }
                              className="w-full rounded-none border border-white/10 bg-[#161B26] px-2 py-1 text-[11px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
                            >
                              {METADATA_PROVIDER_OPTIONS.map((opt) => (
                                <option key={opt.value} value={opt.value}>
                                  {opt.label}
                                </option>
                              ))}
                            </select>
                          </label>

                          <label className="block">
                            <span className="mb-1 block text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                              Fallback
                            </span>
                            <select
                              value={route.fallback === route.primary ? '' : (route.fallback ?? '')}
                              onChange={(e) =>
                                handleUpdateMetadataRoute(key, {
                                  fallback: e.target.value
                                    ? (e.target.value as MetadataProviderId)
                                    : null,
                                })
                              }
                              className="w-full rounded-none border border-white/10 bg-[#161B26] px-2 py-1 text-[11px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
                            >
                              <option value="">None</option>
                              {METADATA_PROVIDER_OPTIONS.map((opt) => (
                                <option
                                  key={opt.value}
                                  value={opt.value}
                                  disabled={opt.value === route.primary}
                                >
                                  {opt.label}
                                </option>
                              ))}
                            </select>
                          </label>

                          <label className="block">
                            <span className="mb-1 block text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                              Cover Art
                            </span>
                            <select
                              value={coverVal}
                              onChange={(e) =>
                                handleUpdateMetadataRoute(key, {
                                  cover_artwork: e.target.value as ArtworkProviderId,
                                })
                              }
                              className="w-full rounded-none border border-white/10 bg-[#161B26] px-2 py-1 text-[11px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
                            >
                              {ARTWORK_PROVIDER_OPTIONS.map((opt) => (
                                <option key={opt.value} value={opt.value}>
                                  {opt.label}
                                </option>
                              ))}
                            </select>
                          </label>

                          <label className="block">
                            <span className="mb-1 block text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                              Background
                            </span>
                            <select
                              value={heroVal}
                              onChange={(e) =>
                                handleUpdateMetadataRoute(key, {
                                  hero_artwork: e.target.value as ArtworkProviderId,
                                })
                              }
                              className="w-full rounded-none border border-white/10 bg-[#161B26] px-2 py-1 text-[11px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
                            >
                              {ARTWORK_PROVIDER_OPTIONS.map((opt) => (
                                <option key={opt.value} value={opt.value}>
                                  {opt.label}
                                </option>
                              ))}
                            </select>
                          </label>

                          <label className="block">
                            <span className="mb-1 block text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                              Clear Logo
                            </span>
                            <select
                              value={logoVal}
                              onChange={(e) =>
                                handleUpdateMetadataRoute(key, {
                                  logo_artwork: e.target.value as ArtworkProviderId,
                                })
                              }
                              className="w-full rounded-none border border-white/10 bg-[#161B26] px-2 py-1 text-[11px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
                            >
                              {ARTWORK_PROVIDER_OPTIONS.map((opt) => (
                                <option key={opt.value} value={opt.value}>
                                  {opt.label}
                                </option>
                              ))}
                            </select>
                          </label>
                        </div>
                      </div>
                    );
                  })}
                </div>
              </section>

              {/* Bulk Metadata Update */}
              <section className="rounded-none border border-white/[0.08] bg-[#161B26] p-3.5 space-y-2.5">
                <div>
                  <h2 className="text-[13px] font-semibold text-slate-100">Bulk Metadata Update</h2>
                  <p className="mt-0.5 text-[11px] text-slate-400">
                    Refresh metadata for an entire storefront or platform using the routing rules above. Live progress and a Cancel bar appear at the top, and Franchise Lock, Collection Lock, and manual Generation overrides are respected.
                  </p>
                </div>

                <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
                  <div className="space-y-1.5 rounded-none border border-white/[0.06] bg-[#0E1015] p-3">
                    <span className="block text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                      By Store
                    </span>
                    <div className="flex items-center gap-2">
                      <select
                        value={selectedBulkStore}
                        onChange={(e) => setSelectedBulkStore(e.target.value as MetadataRoutingKey)}
                        className="min-w-0 flex-1 rounded-none border border-white/10 bg-[#161B26] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
                      >
                        {METADATA_ROUTING_KEYS.map((key) => (
                          <option key={key} value={key}>
                            {ROUTING_SOURCE_LABELS[key]}
                          </option>
                        ))}
                      </select>
                      <button
                        type="button"
                        disabled={isAnySyncRunning}
                        onClick={() =>
                          void bulkUpdateMetadata('store', selectedBulkStore, overwriteArtwork).catch(() => {})
                        }
                        className="inline-flex shrink-0 items-center gap-1.5 rounded-none bg-[#06C8C8] px-2.5 py-1 text-[12px] font-semibold text-[#081214] hover:bg-[#1ADADA] disabled:cursor-not-allowed disabled:opacity-50"
                      >
                        <RefreshCw className="h-3.5 w-3.5" />
                        Update Store
                      </button>
                    </div>
                  </div>

                  <div className="space-y-1.5 rounded-none border border-white/[0.06] bg-[#0E1015] p-3">
                    <span className="block text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                      By Platform
                    </span>
                    <div className="flex items-center gap-2">
                      <select
                        value={activeBulkPlatform}
                        disabled={availablePlatforms.length === 0}
                        onChange={(e) => setSelectedBulkPlatform(e.target.value)}
                        className="min-w-0 flex-1 rounded-none border border-white/10 bg-[#161B26] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60 disabled:opacity-50"
                      >
                        {availablePlatforms.length === 0 ? (
                          <option value="">No platforms in library</option>
                        ) : (
                          availablePlatforms.map((plat) => (
                            <option key={plat} value={plat}>
                              {plat}
                            </option>
                          ))
                        )}
                      </select>
                      <button
                        type="button"
                        disabled={isAnySyncRunning || !activeBulkPlatform}
                        onClick={() =>
                          void bulkUpdateMetadata('platform', activeBulkPlatform, overwriteArtwork).catch(() => {})
                        }
                        className="inline-flex shrink-0 items-center gap-1.5 rounded-none bg-[#06C8C8] px-2.5 py-1 text-[12px] font-semibold text-[#081214] hover:bg-[#1ADADA] disabled:cursor-not-allowed disabled:opacity-50"
                      >
                        <RefreshCw className="h-3.5 w-3.5" />
                        Update Platform
                      </button>
                    </div>
                  </div>
                </div>

                <label className="flex cursor-pointer items-center gap-2.5 text-[12px] text-slate-200">
                  <input
                    type="checkbox"
                    checked={overwriteArtwork}
                    onChange={(e) => setOverwriteArtwork(e.target.checked)}
                    className="h-3.5 w-3.5 accent-[#06C8C8]"
                  />
                  <span>Overwrite existing artwork</span>
                  <span className="text-[11px] text-slate-500">
                    (Leave unchecked to keep existing and custom artwork safe)
                  </span>
                </label>
              </section>

              {/* Section 2 — Metadata Providers & API Keys */}
              <div className="space-y-3 pt-1">
                <div>
                  <h2 className="text-[13px] font-semibold text-slate-100">
                    Metadata Providers & API Keys
                  </h2>
                  <p className="mt-0.5 text-[11px] text-slate-400">
                    GOG, Steam, and LaunchBox work without keys. Add optional IGDB or SteamGridDB credentials to unlock extra metadata and community artwork.
                  </p>
                </div>

                <div className="flex flex-wrap gap-2">
                  {(['GOG', 'Steam', 'LaunchBox'] as const).map((provider) => (
                    <span
                      key={provider}
                      className="inline-flex items-center gap-1.5 rounded-none border border-emerald-500/30 bg-emerald-500/10 px-3 py-1 text-[11px] font-medium text-emerald-300"
                    >
                      <Check className="h-3 w-3" />
                      {provider} — Ready out of the box
                    </span>
                  ))}
                </div>
              </div>

              {/* IGDB Credentials */}
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  if (testingKey === 'igdb' || clearingKey !== 'none') return;
                  if (!settings.has_igdb_credentials && (!igdbClientId.trim() || !igdbSecret.trim())) return;
                  void handleTestIgdb();
                }}
                className="rounded-none border border-white/[0.08] bg-[#161B26] p-3.5 space-y-2.5"
              >
                <div className="flex items-center justify-between gap-2">
                  <div className="flex items-center gap-2">
                    <KeyRound className="h-3.5 w-3.5 text-[#06C8C8]" />
                    <h2 className="text-[13px] font-semibold text-slate-100">IGDB (Twitch OAuth)</h2>
                  </div>
                  {settings.has_igdb_credentials && (
                    <span className="rounded-none border border-[#06C8C8]/40 bg-[#06C8C8]/14 px-2 py-0.5 text-[10px] font-semibold text-[#2DD4BF]">
                      Saved in DPAPI
                    </span>
                  )}
                </div>
                <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                  <input
                    value={igdbClientId}
                    onChange={(e) => setIgdbClientId(e.target.value)}
                    placeholder="Twitch Client ID"
                    className="rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
                  />
                  <input
                    type="password"
                    value={igdbSecret}
                    onChange={(e) => setIgdbSecret(e.target.value)}
                    placeholder="Twitch Client Secret"
                    className="rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
                  />
                </div>
                <div className="flex flex-wrap items-center gap-2">
                  <button
                    type="submit"
                    disabled={
                      testingKey === 'igdb' ||
                      clearingKey !== 'none' ||
                      (!settings.has_igdb_credentials && (!igdbClientId.trim() || !igdbSecret.trim()))
                    }
                    className="flex items-center gap-1.5 rounded-none bg-[#06C8C8] px-3 py-1 text-[12px] font-semibold text-[#081214] disabled:cursor-not-allowed disabled:opacity-50"
                  >
                    {testingKey === 'igdb' && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                    Save & Test IGDB
                  </button>
                  {settings.has_igdb_credentials &&
                    (confirmClearKey === 'igdb' ? (
                      <>
                        <button
                          type="button"
                          disabled={clearingKey !== 'none'}
                          onClick={() => void handleClearIgdb()}
                          className="inline-flex items-center gap-1 rounded-none border border-rose-500/40 bg-rose-500/20 px-2.5 py-1 text-[12px] font-semibold text-rose-200 hover:bg-rose-500/30 disabled:opacity-50"
                        >
                          {clearingKey === 'igdb' && <Loader2 className="h-3 w-3 animate-spin" />}
                          Confirm Clear
                        </button>
                        <button
                          type="button"
                          disabled={clearingKey !== 'none'}
                          onClick={() => setConfirmClearKey('none')}
                          className="rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[12px] text-slate-300 hover:text-white"
                        >
                          Cancel
                        </button>
                      </>
                    ) : (
                      <button
                        type="button"
                        disabled={testingKey === 'igdb' || clearingKey !== 'none'}
                        onClick={() => setConfirmClearKey('igdb')}
                        className="rounded-none border border-rose-500/30 bg-rose-500/10 px-2.5 py-1 text-[12px] text-rose-300 hover:bg-rose-500/20 disabled:opacity-50"
                      >
                        Clear
                      </button>
                    ))}
                </div>
              </form>

              {/* SteamGridDB Credentials */}
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  if (testingKey === 'sgdb' || clearingKey !== 'none') return;
                  if (!settings.has_steamgriddb_key && !sgdbKey.trim()) return;
                  void handleTestSgdb();
                }}
                className="rounded-none border border-white/[0.08] bg-[#161B26] p-3.5 space-y-2.5"
              >
                <div className="flex items-center justify-between gap-2">
                  <div className="flex items-center gap-2">
                    <KeyRound className="h-3.5 w-3.5 text-[#06C8C8]" />
                    <h2 className="text-[13px] font-semibold text-slate-100">SteamGridDB</h2>
                  </div>
                  {settings.has_steamgriddb_key && (
                    <span className="rounded-none border border-[#06C8C8]/40 bg-[#06C8C8]/14 px-2 py-0.5 text-[10px] font-semibold text-[#2DD4BF]">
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
                    className="flex-1 rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
                  />
                  <button
                    type="submit"
                    disabled={
                      testingKey === 'sgdb' ||
                      clearingKey !== 'none' ||
                      (!settings.has_steamgriddb_key && !sgdbKey.trim())
                    }
                    className="flex items-center gap-1.5 rounded-none bg-[#06C8C8] px-3 py-1 text-[12px] font-semibold text-[#081214] disabled:cursor-not-allowed disabled:opacity-50"
                  >
                    {testingKey === 'sgdb' && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                    Save & Test Key
                  </button>
                  {settings.has_steamgriddb_key &&
                    (confirmClearKey === 'sgdb' ? (
                      <>
                        <button
                          type="button"
                          disabled={clearingKey !== 'none'}
                          onClick={() => void handleClearSgdb()}
                          className="inline-flex items-center gap-1 rounded-none border border-rose-500/40 bg-rose-500/20 px-2.5 py-1 text-[12px] font-semibold text-rose-200 hover:bg-rose-500/30 disabled:opacity-50"
                        >
                          {clearingKey === 'sgdb' && <Loader2 className="h-3 w-3 animate-spin" />}
                          Confirm Clear
                        </button>
                        <button
                          type="button"
                          disabled={clearingKey !== 'none'}
                          onClick={() => setConfirmClearKey('none')}
                          className="rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[12px] text-slate-300 hover:text-white"
                        >
                          Cancel
                        </button>
                      </>
                    ) : (
                      <button
                        type="button"
                        disabled={testingKey === 'sgdb' || clearingKey !== 'none'}
                        onClick={() => setConfirmClearKey('sgdb')}
                        className="rounded-none border border-rose-500/30 bg-rose-500/10 px-2.5 py-1 text-[12px] text-rose-300 hover:bg-rose-500/20 disabled:opacity-50"
                      >
                        Clear
                      </button>
                    ))}
                </div>
              </form>
            </>
          )}

          {/* ─── EMULATORS (PLAYNITE 100+ DATABASE) ──────────────────── */}
          {activeSettingsTab === 'emulators' && (
            <>
              <div className="flex flex-wrap items-center justify-between gap-3">
                <div>
                  <h1 className="text-[15px] font-bold text-slate-100">Emulators</h1>
                  <p className="mt-0.5 text-[11px] text-slate-400">
                    Powered by Playnite&apos;s emulator database ({presets.length || '100+'} presets). Pick a folder to scan for installed emulators, add from presets, or configure a custom emulator.
                  </p>
                </div>
                <div className="flex flex-wrap gap-2">
                  <button
                    type="button"
                    disabled={refreshingDefs}
                    onClick={() => void handleRefreshEmulatorDefs()}
                    className="flex items-center gap-1.5 rounded-none border border-white/12 bg-[#161B26] px-2.5 py-1 text-[12px] text-slate-200 hover:border-[#06C8C8]/50 disabled:opacity-50"
                  >
                    <RefreshCw className={`h-3.5 w-3.5 ${refreshingDefs ? 'animate-spin' : ''}`} />
                    Refresh Emulator Database
                  </button>
                  <button
                    type="button"
                    onClick={() => void handleAddCustomEmulator()}
                    className="flex items-center gap-1.5 rounded-none border border-white/12 bg-[#161B26] px-2.5 py-1 text-[12px] text-slate-200 hover:border-[#06C8C8]/50"
                  >
                    <Plus className="h-3.5 w-3.5 text-[#06C8C8]" />
                    Add Custom Emulator
                  </button>
                </div>
              </div>

              {/* Real detected emulators banner */}
              {detectedResults && detectedResults.length > 0 && (
                <section className="rounded-none border border-[#06C8C8]/40 bg-[#06C8C8]/10 p-3 space-y-2">
                  <div className="flex items-center justify-between">
                    <h3 className="text-[12px] font-semibold text-[#2DD4BF]">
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
                      className="flex items-center justify-between gap-3 rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1"
                    >
                      <div className="min-w-0">
                        <p className="text-[12px] font-semibold text-slate-100">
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
                        disabled={Boolean(addingDetectedPaths[det.executable_path])}
                        onClick={() => void handleAddDetectedEmulator(det)}
                        className="inline-flex shrink-0 items-center gap-1.5 rounded-none bg-[#06C8C8] px-3 py-1 text-[12px] font-semibold text-[#081214] disabled:cursor-not-allowed disabled:opacity-50"
                      >
                        {addingDetectedPaths[det.executable_path] && (
                          <Loader2 className="h-3 w-3 animate-spin" />
                        )}
                        {addingDetectedPaths[det.executable_path] ? 'Adding…' : 'Add'}
                      </button>
                    </div>
                  ))}
                </section>
              )}

              {/* Searchable Playnite Preset Picker */}
              <div ref={presetPickerRef} className="relative">
                <button
                  type="button"
                  onClick={() => setPresetDropdownOpen((o) => !o)}
                  className="flex items-center gap-2 rounded-none border border-white/12 bg-[#161B26] px-2.5 py-1 text-[12px] font-medium text-slate-200 hover:border-[#06C8C8]/50"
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
                  <div className="arcus-animate-in mt-2 rounded-none border border-white/12 bg-[#161B26] p-3 shadow-2xl">
                    <input
                      autoFocus
                      value={presetSearch}
                      onChange={(e) => setPresetSearch(e.target.value)}
                      placeholder="Search emulators or platforms (e.g. PCSX2, Dolphin, SNES, RetroArch)..."
                      className="mb-2.5 w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
                    />
                    <div className="max-h-[min(28rem,55vh)] space-y-1 overflow-y-auto">
                      {filteredPresets.map((p) => (
                        <button
                          key={p.id}
                          type="button"
                          onClick={() => void handleAddPresetEmulator(p)}
                          className="flex w-full items-center justify-between rounded-none px-2.5 py-1 text-left text-[12px] text-slate-200 hover:bg-white/6"
                        >
                          <span className="font-medium">{p.name}</span>
                          <span className="truncate pl-4 text-[10px] text-slate-500">
                            {p.platforms.slice(0, 3).join(', ')}
                          </span>
                        </button>
                      ))}
                      {filteredPresets.length === 0 && (
                        <p className="py-4 text-center text-[12px] text-slate-500">
                          No matching presets found.
                        </p>
                      )}
                    </div>
                  </div>
                )}
              </div>

              {/* Shared platform suggestions datalist */}
              <datalist id="arcus-platform-suggestions">
                {platformSuggestions.map((plat) => (
                  <option key={plat} value={plat} />
                ))}
              </datalist>

              {/* Master-Detail Playnite-Style Emulator Editor */}
              <div className="grid grid-cols-1 gap-3 md:grid-cols-[232px_1fr]">
                {/* Left pane: bordered emulator list box + Auto-Detect underneath */}
                <div className="flex flex-col gap-2 self-start">
                  <div className="flex flex-col rounded-none border border-white/[0.08] bg-[#161B26]">
                    <div className="flex items-center justify-between border-b border-white/[0.06] px-2.5 py-2">
                      <span className="text-[10px] font-semibold tracking-wider text-slate-400 uppercase">
                        Configured ({emulators.length})
                      </span>
                      <button
                        type="button"
                        onClick={() => {
                          setPresetDropdownOpen(true);
                          window.setTimeout(() => {
                            presetPickerRef.current?.scrollIntoView({
                              behavior: 'smooth',
                              block: 'start',
                            });
                          }, 0);
                        }}
                        className="inline-flex items-center gap-1 rounded-none border border-[#06C8C8]/40 bg-[#06C8C8]/12 px-2 py-0.5 text-[11px] font-semibold text-[#2DD4BF] hover:bg-[#06C8C8]/20"
                        title="Add emulator from Playnite presets"
                      >
                        <Plus className="h-3 w-3" />
                        Add
                      </button>
                    </div>
                    <div className="max-h-[min(36rem,60vh)] space-y-0.5 overflow-y-auto p-1.5">
                      {emulators.length === 0 ? (
                        <div className="px-2 py-5 text-center text-[11px] text-slate-500">
                          No emulators yet.
                        </div>
                      ) : (
                        emulators.map((emu) => {
                          const isSelected = selectedEmuId === emu.id;
                          const platCount = emu.platforms?.length ?? 0;
                          return (
                            <button
                              key={emu.id}
                              type="button"
                              onClick={() => handleSelectEmulator(emu.id)}
                              className={`relative flex w-full flex-col gap-0.5 rounded-none px-2.5 py-2 text-left transition-colors ${
                                isSelected
                                  ? 'bg-[#06C8C8]/14 text-slate-100'
                                  : 'text-slate-300 hover:bg-white/[0.04] hover:text-white'
                              }`}
                            >
                              {isSelected && (
                                <span className="absolute top-1 bottom-1 left-0 w-[3px] rounded-none bg-[#06C8C8]" />
                              )}
                              <div className="flex items-center justify-between gap-1.5">
                                <span className="truncate text-[12px] font-semibold">
                                  {isSelected && emuDraft ? emuDraft.name || emu.name : emu.name}
                                </span>
                                {emu.installed_version && (
                                  <span className="shrink-0 rounded-none bg-white/[0.06] px-1.5 py-0.5 text-[9px] text-slate-400">
                                    v{emu.installed_version}
                                  </span>
                                )}
                              </div>
                              <div className="flex items-center gap-1.5 text-[10px] text-slate-500">
                                <span>
                                  {platCount}{' '}
                                  {isRetroArchEmulator(emu)
                                    ? platCount === 1
                                      ? 'profile'
                                      : 'profiles'
                                    : platCount === 1
                                      ? 'platform'
                                      : 'platforms'}
                                </span>
                                {isSelected && emuDirty && (
                                  <span className="font-medium text-[#2DD4BF]">• Unsaved</span>
                                )}
                              </div>
                            </button>
                          );
                        })
                      )}
                    </div>
                  </div>

                  {/* Auto-Detect cleanly underneath the bordered list box */}
                  <button
                    type="button"
                    disabled={detectingEmus}
                    onClick={() => void handleAutoDetectEmulators(true)}
                    className="flex w-full items-center justify-center gap-1.5 rounded-none bg-[#06C8C8] px-3 py-1.5 text-[12px] font-semibold text-[#081214] hover:bg-[#1ADADA] disabled:opacity-50"
                  >
                    {detectingEmus ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <Search className="h-3.5 w-3.5" />
                    )}
                    Auto-Detect
                  </button>
                </div>

                {/* Right pane: emulator configuration editor */}
                {emulators.length === 0 ? (
                  <div className="rounded-none border border-dashed border-white/10 p-6 text-center text-[12px] text-slate-500 self-start">
                    No emulators configured yet. Click <span className="text-slate-300 font-medium">+ Add</span> inside the list header, <span className="text-slate-300 font-medium">Auto-Detect</span> underneath it, or <span className="text-slate-300 font-medium">Add Custom Emulator</span> above.
                  </div>
                ) : emuDraft ? (
                    <section className="rounded-none border border-white/[0.08] bg-[#161B26] p-3.5 space-y-3.5">
                      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-white/[0.06] pb-2.5">
                        <div className="flex min-w-0 items-center gap-2">
                          <Cpu className="h-4 w-4 shrink-0 text-[#06C8C8]" />
                          <h2 className="truncate text-[13px] font-semibold text-slate-100">
                            {emuDraft.name || 'Custom Emulator'}
                          </h2>
                          {emuDraft.installed_version && (
                            <span className="rounded-none bg-white/[0.06] px-1.5 py-0.5 text-[10px] text-slate-400">
                              v{emuDraft.installed_version}
                            </span>
                          )}
                          {savingEmu ? (
                            <span className="inline-flex items-center gap-1 rounded-none border border-[#06C8C8]/30 bg-[#06C8C8]/10 px-2 py-0.5 text-[10px] font-medium text-[#2DD4BF]">
                              <Loader2 className="h-2.5 w-2.5 animate-spin" />
                              Saving…
                            </span>
                          ) : emuDirty ? (
                            <span className="rounded-none border border-amber-400/30 bg-amber-400/10 px-2 py-0.5 text-[10px] font-medium text-amber-300">
                              Unsaved changes
                            </span>
                          ) : null}
                        </div>
                        {matchedEmuPreset && (
                          <button
                            type="button"
                            onClick={handleResetEmuToPreset}
                            className="inline-flex items-center gap-1 rounded-none border border-white/12 bg-[#1A202E] px-2 py-1 text-[11px] text-slate-300 hover:border-[#06C8C8]/50 hover:text-white"
                          >
                            <RotateCcw className="h-3 w-3 text-[#06C8C8]" />
                            Reset to Preset Defaults
                          </button>
                        )}
                      </div>

                      {/* Core fields */}
                      <div className="space-y-2.5">
                        <label className="block">
                          <span className="mb-1 block text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                            Name
                          </span>
                          <input
                            value={emuDraft.name}
                            onChange={(e) => updateEmuDraft({ name: e.target.value })}
                            placeholder="Emulator name"
                            className="w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
                          />
                        </label>

                        <div>
                          <span className="mb-1 block text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                            Executable
                          </span>
                          <div className="flex gap-2">
                            <input
                              value={emuDraft.executable_path}
                              onChange={(e) => updateEmuDraft({ executable_path: e.target.value })}
                              placeholder="Path to emulator executable (.exe)"
                              className="min-w-0 flex-1 rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 font-mono text-[11px] text-slate-200 outline-none focus:border-[#06C8C8]/60"
                            />
                            <button
                              type="button"
                              onClick={() => void handlePickDraftExe()}
                              className="shrink-0 rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[12px] text-slate-200 hover:border-[#06C8C8]/50"
                            >
                              Browse
                            </button>
                          </div>
                        </div>

                        <div>
                          <div className="mb-1 flex items-center justify-between gap-2">
                            <span className="text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                              Working Directory
                            </span>
                            <span className="text-[10px] text-slate-500">
                              defaults to executable folder
                            </span>
                          </div>
                          <div className="flex gap-2">
                            <input
                              value={emuDraft.working_dir ?? ''}
                              onChange={(e) =>
                                updateEmuDraft({ working_dir: e.target.value || null })
                              }
                              placeholder="Leave blank to use executable folder"
                              className="min-w-0 flex-1 rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 font-mono text-[11px] text-slate-200 outline-none focus:border-[#06C8C8]/60"
                            />
                            <button
                              type="button"
                              onClick={() => void handlePickDraftWorkingDir()}
                              className="shrink-0 rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[12px] text-slate-200 hover:border-[#06C8C8]/50"
                            >
                              Browse
                            </button>
                          </div>
                        </div>

                        <div>
                          <span className="mb-1 block text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                            Arguments
                          </span>
                          <input
                            value={emuDraft.launch_args_template}
                            onChange={(e) =>
                              updateEmuDraft({ launch_args_template: e.target.value })
                            }
                            placeholder='"{rom_path}"'
                            className="w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 font-mono text-[11px] text-slate-200 outline-none focus:border-[#06C8C8]/60"
                          />
                          <p className="mt-1 text-[10px] text-slate-500">
                            {selectedIsRetroArch
                              ? 'Fallback default — per-profile Core Arguments below override this when configured.'
                              : (
                                <>
                                  Placeholders: <code className="text-slate-400">{'{rom_path}'}</code> /{' '}
                                  <code className="text-slate-400">{'{ImagePath}'}</code>,{' '}
                                  <code className="text-slate-400">{'{rom_dir}'}</code>,{' '}
                                  <code className="text-slate-400">{'{rom_name}'}</code> /{' '}
                                  <code className="text-slate-400">{'{ImageNameNoExt}'}</code>,{' '}
                                  <code className="text-slate-400">{'{EmulatorDir}'}</code>
                                </>
                              )}
                          </p>
                        </div>

                        <div>
                          <span className="mb-1 block text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                            Supported File Types
                          </span>
                          <input
                            value={extensionsDraft}
                            onChange={(e) => {
                              extensionsDraftRef.current = e.target.value;
                              setExtensionsDraft(e.target.value);
                              markEmuDirty(false);
                            }}
                            placeholder="iso, chd, zso, bin, cue"
                            className="w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 font-mono text-[11px] text-slate-200 outline-none focus:border-[#06C8C8]/60"
                          />
                          <p className="mt-1 text-[10px] text-slate-500">
                            {selectedIsRetroArch ? (
                              'Fallback default — per-profile File Types below override this when configured.'
                            ) : (
                              <>
                                Comma-separated extensions (saved normalized as dotted lowercase list, e.g. <code>.iso</code>, <code>.chd</code>).
                              </>
                            )}
                          </p>
                        </div>
                      </div>

                      {/* Platforms / RetroArch Core Profiles & ROM Folders */}
                      <div className="space-y-2.5 border-t border-white/[0.06] pt-3">
                        <div className="flex flex-wrap items-center justify-between gap-2">
                          <div>
                            <h3 className="text-[12px] font-semibold text-slate-100">
                              {selectedIsRetroArch
                                ? 'RetroArch Core Profiles & ROM Folders'
                                : 'Platforms & ROM Folders'}
                            </h3>
                            <p className="text-[10px] text-slate-500">
                              {selectedIsRetroArch
                                ? 'Add one profile per RetroArch core/system to configure its core DLL, launch arguments, file types, and ROM folder.'
                                : 'Configure auto-scan folders, subfolder recursion, multi-disc grouping, and exclude globs per platform.'}
                            </p>
                          </div>
                          <div className="flex flex-wrap items-center gap-1.5">
                            {selectedIsRetroArch && (emuDraft.platforms ?? []).length > 0 && (
                              <>
                                <button
                                  type="button"
                                  onClick={() => {
                                    const next: Record<string, boolean> = {};
                                    for (const p of emuDraft.platforms ?? []) next[p.id] = true;
                                    setExpandedRetroArchProfiles(next);
                                  }}
                                  className="rounded-none border border-white/12 bg-[#1A202E] px-2 py-1 text-[11px] font-medium text-slate-300 hover:border-[#06C8C8]/50 hover:text-white"
                                >
                                  Expand All
                                </button>
                                <button
                                  type="button"
                                  onClick={() => setExpandedRetroArchProfiles({})}
                                  className="rounded-none border border-white/12 bg-[#1A202E] px-2 py-1 text-[11px] font-medium text-slate-300 hover:border-[#06C8C8]/50 hover:text-white"
                                >
                                  Collapse All
                                </button>
                              </>
                            )}
                            {selectedIsRetroArch && (
                              <button
                                type="button"
                                onClick={() => setCorePickerOpen((o) => !o)}
                                className="inline-flex items-center gap-1 rounded-none bg-[#06C8C8] px-2.5 py-1 text-[11px] font-semibold text-[#081214] hover:bg-[#1ADADA]"
                              >
                                <Plus className="h-3 w-3" />
                                Add Core Profile
                              </button>
                            )}
                            <button
                              type="button"
                              onClick={handleAddPlatformRow}
                              className="inline-flex items-center gap-1 rounded-none border border-white/12 bg-[#1A202E] px-2 py-1 text-[11px] font-medium text-slate-200 hover:border-[#06C8C8]/50"
                            >
                              <Plus className="h-3 w-3 text-[#06C8C8]" />
                              {selectedIsRetroArch ? 'Custom Profile' : 'Add Platform'}
                            </button>
                          </div>
                        </div>

                        {!selectedIsRetroArch &&
                          /rpcs3|vita3k|shadps4/i.test(
                            `${emuDraft.preset_id ?? ''} ${emuDraft.name} ${emuDraft.executable_path}`
                          ) && (
                            <div className="rounded-none border border-[#06C8C8]/30 bg-[#06C8C8]/10 px-3 py-2 text-[11px] leading-relaxed text-[#2DD4BF]">
                              <strong>Digital Game Scanning:</strong> For RPCS3, Vita3K, and shadPS4, Arcus scans digital games strictly via <code className="font-mono">PARAM.SFO</code> playable categories, automatically skipping updates, DLC, and stray <code className="font-mono">.bin</code> files.
                            </div>
                          )}

                        {/* Searchable RetroArch Core Picker */}
                        {selectedIsRetroArch && corePickerOpen && (
                          <div className="arcus-animate-in rounded-none border border-[#06C8C8]/30 bg-[#0E1015] p-2.5 space-y-2">
                            <div className="flex items-center gap-2">
                              <div className="flex flex-1 items-center gap-1.5 rounded-none border border-white/10 bg-[#161B26] px-2.5 py-1">
                                <Search className="h-3.5 w-3.5 shrink-0 text-slate-400" />
                                <input
                                  autoFocus
                                  value={corePickerSearch}
                                  onChange={(e) => setCorePickerSearch(e.target.value)}
                                  placeholder="Search cores or platforms (e.g. mGBA, Genesis, SNES, PS1)..."
                                  className="w-full bg-transparent text-[11px] text-slate-100 placeholder-slate-500 outline-none"
                                />
                              </div>
                              <button
                                type="button"
                                onClick={() => setCorePickerOpen(false)}
                                className="rounded-none border border-white/10 bg-[#161B26] p-1 text-slate-400 hover:text-white"
                                title="Close core picker"
                              >
                                <X className="h-3.5 w-3.5" />
                              </button>
                            </div>
                            <div className="max-h-56 space-y-1 overflow-y-auto pr-0.5">
                              {loadingRetroArchCores ? (
                                <div className="flex items-center justify-center gap-2 py-4 text-[11px] text-slate-400">
                                  <Loader2 className="h-3.5 w-3.5 animate-spin text-[#06C8C8]" />
                                  Loading RetroArch cores…
                                </div>
                              ) : filteredRetroArchCores.length === 0 ? (
                                <p className="py-4 text-center text-[11px] text-slate-500">
                                  {retroArchCores.length === 0
                                    ? 'No RetroArch cores detected. Set the RetroArch executable path above or add a Custom Profile.'
                                    : 'No matching cores found.'}
                                </p>
                              ) : (
                                filteredRetroArchCores.map((core) => (
                                  <button
                                    key={core.id}
                                    type="button"
                                    onClick={() => handleAddRetroArchCoreProfile(core)}
                                    className="flex w-full items-center justify-between gap-2 rounded-none border border-transparent px-2.5 py-1.5 text-left transition-colors hover:border-[#06C8C8]/30 hover:bg-white/[0.05]"
                                  >
                                    <div className="min-w-0">
                                      <div className="flex items-center gap-1.5">
                                        <span className="truncate text-[12px] font-medium text-slate-100">
                                          {core.name}
                                        </span>
                                        {core.installed && (
                                          <span className="shrink-0 rounded-none border border-[#06C8C8]/40 bg-[#06C8C8]/14 px-1.5 py-0.5 text-[9px] font-semibold text-[#2DD4BF]">
                                            Installed
                                          </span>
                                        )}
                                      </div>
                                      <p className="truncate text-[10px] text-slate-400">
                                        {core.platforms.join(', ')}
                                      </p>
                                    </div>
                                    <span className="shrink-0 font-mono text-[10px] text-slate-500">
                                      {core.core_file}
                                    </span>
                                  </button>
                                ))
                              )}
                            </div>
                          </div>
                        )}

                        {(emuDraft.platforms ?? []).length === 0 ? (
                          <div className="rounded-none border border-dashed border-white/10 px-3 py-4 text-center text-[11px] text-slate-500">
                            {selectedIsRetroArch
                              ? 'No core profiles configured yet. Click "+ Add Core Profile" to pick a RetroArch core and ROM folder.'
                              : 'No platforms configured yet. Click "+ Add Platform" to add a ROM scan folder.'}
                          </div>
                        ) : (
                          <div className="space-y-2.5">
                            {(emuDraft.platforms ?? []).map((plat) => {
                              const romFolders = parseJsonStringArray(plat.rom_folders_json, true);
                              const validRomFolderCount = romFolders.filter((f) => f.trim().length > 0).length;
                              const matchedCore = selectedIsRetroArch
                                ? findMatchingRetroArchCore(plat, retroArchCores)
                                : null;
                              const coreSelectValue = matchedCore
                                ? matchedCore.id
                                : plat.profile_name
                                  ? 'saved-missing'
                                  : 'custom';
                              const corePlatformListId = `arcus-core-platforms-${plat.id}`;
                              const corePlatformOptions = matchedCore
                                ? [
                                    ...matchedCore.platforms,
                                    ...platformSuggestions.filter(
                                      (s) =>
                                        !matchedCore.platforms.some(
                                          (cp) => cp.toLowerCase() === s.toLowerCase()
                                        )
                                    ),
                                  ]
                                : platformSuggestions;

                              const isExpanded = !selectedIsRetroArch || Boolean(expandedRetroArchProfiles[plat.id]);
                              const profileTitle = matchedCore?.name || plat.profile_name || plat.platform_name || 'Core Profile';

                              return (
                                <div
                                  key={plat.id}
                                  className="rounded-none border border-white/[0.08] bg-[#0E1015]"
                                >
                                  {selectedIsRetroArch && (
                                    <div className="flex items-center justify-between gap-2 px-2.5 py-2 hover:bg-white/[0.03]">
                                      <button
                                        type="button"
                                        onClick={() =>
                                          setExpandedRetroArchProfiles((prev) => ({
                                            ...prev,
                                            [plat.id]: !prev[plat.id],
                                          }))
                                        }
                                        className="flex min-w-0 flex-1 items-center gap-2 text-left"
                                      >
                                        {isExpanded ? (
                                          <ChevronDown className="h-3.5 w-3.5 shrink-0 text-[#06C8C8]" />
                                        ) : (
                                          <ChevronRight className="h-3.5 w-3.5 shrink-0 text-slate-400" />
                                        )}
                                        <span className="truncate text-[12px] font-semibold text-slate-100">
                                          {profileTitle}
                                        </span>
                                        {plat.platform_name && (
                                          <span className="shrink-0 rounded-none border border-white/10 bg-[#161B26] px-1.5 py-0.5 text-[10px] text-slate-300">
                                            {plat.platform_name}
                                          </span>
                                        )}
                                        <span className="truncate text-[10px] text-slate-500">
                                          {validRomFolderCount}{' '}
                                          {validRomFolderCount === 1 ? 'folder' : 'folders'}
                                        </span>
                                      </button>
                                      {confirmRemovePlatformId === plat.id ? (
                                        <div className="flex shrink-0 items-center gap-1">
                                          <button
                                            type="button"
                                            onClick={() => {
                                              handleRemovePlatformRow(plat.id);
                                              setConfirmRemovePlatformId(null);
                                            }}
                                            className="rounded-none border border-rose-500/40 bg-rose-500/20 px-2 py-0.5 text-[10px] font-semibold text-rose-200 hover:bg-rose-500/30"
                                          >
                                            Confirm
                                          </button>
                                          <button
                                            type="button"
                                            onClick={() => setConfirmRemovePlatformId(null)}
                                            className="rounded-none border border-white/12 bg-[#1A202E] px-2 py-0.5 text-[10px] text-slate-300 hover:text-white"
                                          >
                                            Cancel
                                          </button>
                                        </div>
                                      ) : (
                                        <button
                                          type="button"
                                          onClick={() => setConfirmRemovePlatformId(plat.id)}
                                          className="shrink-0 rounded-none border border-rose-500/30 bg-rose-500/10 p-1 text-rose-300 hover:bg-rose-500/20"
                                          title="Remove core profile"
                                        >
                                          <Trash2 className="h-3.5 w-3.5" />
                                        </button>
                                      )}
                                    </div>
                                  )}
                                  {isExpanded && (
                                    <div
                                      className={`space-y-2.5 p-2.5 ${
                                        selectedIsRetroArch ? 'border-t border-white/[0.06]' : ''
                                      }`}
                                    >
                                  {selectedIsRetroArch ? (
                                    <>
                                      <label className="block">
                                        <span className="mb-1 block text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                                          Core / Profile
                                        </span>
                                        <select
                                          value={coreSelectValue}
                                          onChange={(e) =>
                                            handleChangePlatformCore(plat, e.target.value)
                                          }
                                          className="w-full rounded-none border border-white/10 bg-[#161B26] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
                                        >
                                          {plat.profile_name && !matchedCore && (
                                            <option value="saved-missing">
                                              {plat.profile_name} (not detected)
                                            </option>
                                          )}
                                          {retroArchCores.map((core) => (
                                            <option key={core.id} value={core.id}>
                                              {core.name}
                                              {core.installed ? ' (Installed)' : ''}
                                            </option>
                                          ))}
                                          <option value="custom">Custom</option>
                                        </select>
                                      </label>

                                      <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                                        <label className="block">
                                          <span className="mb-1 block text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                                            Platform Name
                                          </span>
                                          <input
                                            list={corePlatformListId}
                                            value={plat.platform_name}
                                            onChange={(e) =>
                                              updatePlatformDraft(plat.id, {
                                                platform_name: e.target.value,
                                              })
                                            }
                                            placeholder={
                                              matchedCore?.platforms[0] ?? 'e.g. Sega Genesis, Game Boy Advance'
                                            }
                                            className="w-full rounded-none border border-white/10 bg-[#161B26] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
                                          />
                                          <datalist id={corePlatformListId}>
                                            {corePlatformOptions.map((opt) => (
                                              <option key={opt} value={opt} />
                                            ))}
                                          </datalist>
                                        </label>
                                        <label className="block">
                                          <span className="mb-1 block text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                                            File Types (Profile)
                                          </span>
                                          <input
                                            value={
                                              profileExtDrafts[plat.id] ??
                                              formatExtensionsDraft(plat.file_extensions_json)
                                            }
                                            onChange={(e) => {
                                              const nextProfExts = {
                                                ...profileExtDraftsRef.current,
                                                [plat.id]: e.target.value,
                                              };
                                              profileExtDraftsRef.current = nextProfExts;
                                              setProfileExtDrafts(nextProfExts);
                                              markEmuDirty(false);
                                            }}
                                            placeholder="gba, zip, 7z"
                                            className="w-full rounded-none border border-white/10 bg-[#161B26] px-2.5 py-1 font-mono text-[11px] text-slate-200 outline-none focus:border-[#06C8C8]/60"
                                          />
                                        </label>
                                      </div>

                                      <label className="block">
                                        <span className="mb-1 block text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                                          Core Arguments
                                        </span>
                                        <input
                                          value={plat.launch_args_template ?? ''}
                                          onChange={(e) =>
                                            updatePlatformDraft(plat.id, {
                                              launch_args_template: e.target.value,
                                            })
                                          }
                                          placeholder='-L ".\cores\mgba_libretro.dll" "{rom_path}"'
                                          className="w-full rounded-none border border-white/10 bg-[#161B26] px-2.5 py-1 font-mono text-[11px] text-slate-200 outline-none focus:border-[#06C8C8]/60"
                                        />
                                      </label>
                                    </>
                                  ) : (
                                    <div className="flex items-end gap-2">
                                      <label className="min-w-0 flex-1">
                                        <span className="mb-1 block text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                                          Platform Name
                                        </span>
                                        <input
                                          list="arcus-platform-suggestions"
                                          value={plat.platform_name}
                                          onChange={(e) =>
                                            updatePlatformDraft(plat.id, {
                                              platform_name: e.target.value,
                                            })
                                          }
                                          placeholder="e.g. PlayStation 2, GameCube, SNES"
                                          className="w-full rounded-none border border-white/10 bg-[#161B26] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
                                        />
                                      </label>
                                      <button
                                        type="button"
                                        onClick={() => handleRemovePlatformRow(plat.id)}
                                        className="shrink-0 rounded-none border border-rose-500/30 bg-rose-500/10 p-1.5 text-rose-300 hover:bg-rose-500/20"
                                        title="Remove platform"
                                      >
                                        <Trash2 className="h-3.5 w-3.5" />
                                      </button>
                                    </div>
                                  )}

                                  {/* Always-visible ROM Folder input + Browse */}
                                  <div className="space-y-1.5">
                                    <span className="block text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                                      ROM Folders ({romFolders.length})
                                    </span>

                                    <div className="space-y-1.5">
                                      {(romFolders.length === 0 ? [''] : romFolders).map(
                                        (folder, idx) => (
                                          <div
                                            key={`${plat.id}-folder-${idx}`}
                                            className="flex gap-2"
                                          >
                                            <input
                                              value={folder}
                                              onChange={(e) =>
                                                handleUpdateRomFolder(plat, idx, e.target.value)
                                              }
                                              placeholder="Paste or browse ROM folder path..."
                                              className="min-w-0 flex-1 rounded-none border border-white/10 bg-[#161B26] px-2.5 py-1 font-mono text-[11px] text-slate-200 outline-none focus:border-[#06C8C8]/60"
                                            />
                                            <button
                                              type="button"
                                              onClick={() => void handleBrowseRomFolder(plat, idx)}
                                              className="shrink-0 rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[12px] text-slate-200 hover:border-[#06C8C8]/50"
                                            >
                                              Browse
                                            </button>
                                            {romFolders.length >= 1 && (
                                              <button
                                                type="button"
                                                onClick={() => handleRemoveRomFolder(plat, idx)}
                                                className="shrink-0 rounded-none border border-white/10 bg-[#161B26] px-1.5 text-slate-400 hover:border-rose-500/40 hover:text-rose-300"
                                                title="Remove folder"
                                              >
                                                <X className="h-3.5 w-3.5" />
                                              </button>
                                            )}
                                          </div>
                                        )
                                      )}
                                    </div>

                                    {romFolders.length >= 1 && (
                                      <button
                                        type="button"
                                        onClick={() => void handleAddRomFolder(plat)}
                                        className="inline-flex items-center gap-1 rounded-none border border-white/12 bg-[#161B26] px-2 py-0.5 text-[10px] font-medium text-slate-200 hover:border-[#06C8C8]/50"
                                      >
                                        <FolderOpen className="h-3 w-3 text-[#06C8C8]" />
                                        + Add Another Folder
                                      </button>
                                    )}
                                  </div>

                                  <div className="flex flex-wrap items-center gap-x-4 gap-y-1.5 pt-0.5">
                                    <label className="inline-flex cursor-pointer items-center gap-2 text-[11px] text-slate-200">
                                      <input
                                        type="checkbox"
                                        checked={plat.scan_subfolders}
                                        onChange={(e) =>
                                          updatePlatformDraft(
                                            plat.id,
                                            { scan_subfolders: e.target.checked },
                                            true
                                          )
                                        }
                                        className="h-3.5 w-3.5 accent-[#06C8C8]"
                                      />
                                      Scan Subfolders
                                    </label>
                                    <label className="inline-flex cursor-pointer items-center gap-2 text-[11px] text-slate-200">
                                      <input
                                        type="checkbox"
                                        checked={plat.group_multi_disc}
                                        onChange={(e) =>
                                          updatePlatformDraft(
                                            plat.id,
                                            { group_multi_disc: e.target.checked },
                                            true
                                          )
                                        }
                                        className="h-3.5 w-3.5 accent-[#06C8C8]"
                                      />
                                      Group Multi-Disc Games
                                    </label>
                                  </div>

                                  <label className="block">
                                    <span className="mb-1 block text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                                      Exclude Patterns
                                    </span>
                                    <input
                                      value={excludeDrafts[plat.id] ?? ''}
                                      onChange={(e) => {
                                        const nextExcludes = {
                                          ...excludeDraftsRef.current,
                                          [plat.id]: e.target.value,
                                        };
                                        excludeDraftsRef.current = nextExcludes;
                                        setExcludeDrafts(nextExcludes);
                                        markEmuDirty(false);
                                      }}
                                      placeholder="*BIOS*, *.sav"
                                      className="w-full rounded-none border border-white/10 bg-[#161B26] px-2.5 py-1 font-mono text-[11px] text-slate-200 outline-none focus:border-[#06C8C8]/60"
                                    />
                                  </label>
                                    </div>
                                  )}
                                </div>
                              );
                            })}
                          </div>
                        )}
                      </div>

                      {/* Footer actions */}
                      <div className="flex flex-wrap items-center justify-between gap-2 border-t border-white/[0.06] pt-3">
                        <div className="flex flex-wrap items-center gap-2">
                          <button
                            type="button"
                            disabled={savingEmu || !emuDirty}
                            onClick={() => void handleSaveEmuDraft()}
                            className={`inline-flex items-center gap-1.5 rounded-none px-3 py-1 text-[12px] font-semibold transition-colors ${
                              emuDirty || savingEmu
                                ? 'bg-[#06C8C8] text-[#081214] hover:bg-[#1ADADA] disabled:opacity-60'
                                : 'border border-white/10 bg-white/[0.04] text-slate-400 cursor-default'
                            }`}
                          >
                            {savingEmu ? (
                              <Loader2 className="h-3.5 w-3.5 animate-spin" />
                            ) : (
                              <Check className="h-3.5 w-3.5" />
                            )}
                            {savingEmu ? 'Saving…' : emuDirty ? 'Save Changes' : 'Saved'}
                          </button>
                          <button
                            type="button"
                            disabled={scanningEmuId === emuDraft.id || savingEmu || isAnySyncRunning}
                            onClick={() => void handleScanEmu()}
                            className="inline-flex items-center gap-1.5 rounded-none border border-[#06C8C8]/40 bg-[#06C8C8]/12 px-3 py-1 text-[12px] font-medium text-[#2DD4BF] hover:bg-[#06C8C8]/20 disabled:opacity-50"
                          >
                            <RefreshCw
                              className={`h-3.5 w-3.5 ${
                                scanningEmuId === emuDraft.id ? 'animate-spin' : ''
                              }`}
                            />
                            Scan ROMs Now
                          </button>
                        </div>

                        <div className="flex items-center gap-1.5">
                          {confirmDeleteEmuId === emuDraft.id ? (
                            <>
                              <button
                                type="button"
                                disabled={savingEmu}
                                onClick={() => void handleDeleteEmu(emuDraft.id)}
                                className="rounded-none border border-rose-500/40 bg-rose-500/20 px-2.5 py-1 text-[11px] font-semibold text-rose-200 hover:bg-rose-500/30 disabled:opacity-50"
                              >
                                Confirm Delete
                              </button>
                              <button
                                type="button"
                                onClick={() => setConfirmDeleteEmuId(null)}
                                className="rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[11px] text-slate-300 hover:text-white"
                              >
                                Cancel
                              </button>
                            </>
                          ) : (
                            <button
                              type="button"
                              disabled={savingEmu}
                              onClick={() => setConfirmDeleteEmuId(emuDraft.id)}
                              className="inline-flex items-center gap-1.5 rounded-none border border-rose-500/30 bg-rose-500/10 px-2.5 py-1 text-[12px] font-medium text-rose-300 hover:bg-rose-500/20 disabled:opacity-50"
                            >
                              <Trash2 className="h-3.5 w-3.5" />
                              Delete Emulator
                            </button>
                          )}
                        </div>
                      </div>
                    </section>
                  ) : (
                    <div className="rounded-none border border-dashed border-white/10 p-6 text-center text-[12px] text-slate-500">
                      Select an emulator from the list to edit its configuration.
                    </div>
                  )}
                </div>
            </>
          )}

          {/* ─── GENERATIONS ─────────────────────────────────────────── */}
          {activeSettingsTab === 'generations' && (
            <>
              <div className="flex flex-wrap items-start justify-between gap-3">
                <div>
                  <h1 className="text-[15px] font-bold text-slate-100">Generations</h1>
                  <p className="mt-0.5 text-[11px] text-slate-400">
                    PC games map automatically by release date; emulated ROMs map by console platform. Manual overrides in Edit Game are preserved.
                  </p>
                </div>
                <div className="flex flex-wrap items-center gap-2">
                  <button
                    type="button"
                    onClick={handleToggleAllGens}
                    className="flex items-center gap-1.5 rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[12px] text-slate-200 hover:border-[#06C8C8]/50"
                  >
                    {allGensExpanded ? (
                      <ChevronDown className="h-3.5 w-3.5 text-slate-400" />
                    ) : (
                      <ChevronRight className="h-3.5 w-3.5 text-slate-400" />
                    )}
                    {allGensExpanded ? 'Collapse All' : 'Expand All'}
                  </button>
                  <button
                    type="button"
                    onClick={handleResetGenerations}
                    className="flex items-center gap-1.5 rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[12px] text-slate-200 hover:border-[#06C8C8]/50"
                  >
                    <RotateCcw className="h-3.5 w-3.5" />
                    Reset Defaults
                  </button>
                  <button
                    type="button"
                    onClick={handleAddCustomGeneration}
                    className="flex items-center gap-1.5 rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[12px] text-slate-200 hover:border-[#06C8C8]/50"
                  >
                    <Plus className="h-3.5 w-3.5 text-[#06C8C8]" />
                    Add Generation
                  </button>
                  {genDirty && (
                    <span className="rounded-none border border-amber-400/30 bg-amber-400/10 px-2 py-0.5 text-[10px] font-medium text-amber-300">
                      Unsaved changes
                    </span>
                  )}
                  <button
                    type="button"
                    disabled={savingGenerations || !genDirty}
                    onClick={() => void handleSaveGenerations()}
                    className="flex items-center gap-1.5 rounded-none bg-[#06C8C8] px-2.5 py-1 text-[12px] font-semibold text-[#081214] hover:bg-[#1ADADA] disabled:cursor-not-allowed disabled:opacity-50"
                  >
                    {savingGenerations ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <Check className="h-3.5 w-3.5" />
                    )}
                    Save & Re-apply
                  </button>
                </div>
              </div>

              <datalist id="arcus-gen-platform-suggestions">
                {platformSuggestions.map((plat) => (
                  <option key={plat} value={plat} />
                ))}
              </datalist>

              <div className="space-y-2.5">
                {genDraft.map((g) => {
                  const dateError = genDateErrors[g.id];
                  const rawDate = genDateDrafts[g.id] ?? formatIsoToDDMMYYYY(g.start_date);
                  const rangeLabel = getGenerationRangeLabel(g, genDraft);
                  const addInput = newPlatformInputs[g.id] ?? '';
                  const isExpanded = Boolean(expandedGens[g.id]);
                  const nameId = `arcus-gen-name-${g.id}`;
                  const dateId = `arcus-gen-date-${g.id}`;

                  return (
                    <section
                      key={g.id}
                      className={`overflow-hidden rounded-none border bg-[#161B26] transition-colors ${
                        dateError ? 'border-rose-500/50' : 'border-white/[0.08]'
                      }`}
                    >
                      <div className="flex items-center gap-2 px-2.5 py-1">
                        <button
                          type="button"
                          onClick={() =>
                            setExpandedGens((prev) => ({
                              ...prev,
                              [g.id]: !prev[g.id],
                            }))
                          }
                          aria-expanded={isExpanded}
                          className="flex min-w-0 flex-1 flex-wrap items-center gap-2.5 text-left"
                        >
                          {isExpanded ? (
                            <ChevronDown className="h-3.5 w-3.5 shrink-0 text-slate-400" />
                          ) : (
                            <ChevronRight className="h-3.5 w-3.5 shrink-0 text-slate-400" />
                          )}
                          <span className="truncate text-[12px] font-semibold text-slate-100">
                            {g.name || 'Unnamed generation'}
                          </span>
                          <span className="inline-flex items-center rounded-none border border-[#06C8C8]/25 bg-[#06C8C8]/10 px-2 py-0.5 font-mono text-[11px] font-medium text-[#2DD4BF]">
                            {rangeLabel}
                          </span>
                          <span className="inline-flex items-center rounded-none border border-white/10 bg-[#0E1015] px-2 py-0.5 text-[10px] font-medium text-slate-400">
                            {g.platforms.length} platform{g.platforms.length === 1 ? '' : 's'}
                          </span>
                          {dateError && (
                            <span className="inline-flex items-center gap-1 rounded-none border border-rose-500/40 bg-rose-500/15 px-2 py-0.5 text-[10px] font-medium text-rose-300">
                              <AlertTriangle className="h-3 w-3" />
                              Invalid date
                            </span>
                          )}
                        </button>

                        {g.is_custom && (
                          confirmDeleteGenId === g.id ? (
                            <div className="flex shrink-0 items-center gap-1">
                              <button
                                type="button"
                                onClick={(e) => {
                                  e.stopPropagation();
                                  handleDeleteGeneration(g.id);
                                }}
                                className="rounded-none border border-rose-500/40 bg-rose-500/20 px-2 py-0.5 text-[10px] font-semibold text-rose-200 hover:bg-rose-500/30"
                              >
                                Confirm
                              </button>
                              <button
                                type="button"
                                onClick={(e) => {
                                  e.stopPropagation();
                                  setConfirmDeleteGenId(null);
                                }}
                                className="rounded-none border border-white/12 bg-[#1A202E] px-2 py-0.5 text-[10px] text-slate-300 hover:text-white"
                              >
                                Cancel
                              </button>
                            </div>
                          ) : (
                            <button
                              type="button"
                              onClick={(e) => {
                                e.stopPropagation();
                                setConfirmDeleteGenId(g.id);
                              }}
                              className="shrink-0 rounded-none border border-rose-500/30 bg-rose-500/10 p-1.5 text-rose-300 hover:bg-rose-500/20"
                              title="Delete custom generation"
                            >
                              <Trash2 className="h-3.5 w-3.5" />
                            </button>
                          )
                        )}
                      </div>

                      {isExpanded && (
                        <div className="border-t border-white/[0.06] px-4 pb-4 pt-3.5 space-y-3">
                          <div className="flex flex-wrap items-start gap-3">
                            <div className="w-44">
                              <label
                                htmlFor={nameId}
                                className="mb-1 block text-[10px] font-semibold tracking-wider text-slate-500 uppercase"
                              >
                                Name
                              </label>
                              <input
                                id={nameId}
                                value={g.name}
                                onChange={(e) => handleGenNameChange(g.id, e.target.value)}
                                onBlur={() => handleGenNameBlur(g.id)}
                                placeholder="e.g. Generation 1"
                                className={`w-full rounded-none border bg-[#0E1015] px-2.5 py-1 text-[12px] font-semibold text-slate-100 outline-none ${
                                  !g.name.trim()
                                    ? 'border-rose-500 ring-1 ring-rose-500/40'
                                    : 'border-white/10 focus:border-[#06C8C8]/60'
                                }`}
                              />
                            </div>

                            <div className="w-40">
                              <label
                                htmlFor={dateId}
                                className="mb-1 block text-[10px] font-semibold tracking-wider text-slate-500 uppercase"
                              >
                                Start Date (DD/MM/YYYY)
                              </label>
                              <input
                                id={dateId}
                                value={rawDate}
                                onChange={(e) => handleGenDateChange(g.id, e.target.value)}
                                placeholder="DD/MM/YYYY"
                                className={`w-full rounded-none border bg-[#0E1015] px-2.5 py-1 font-mono text-[12px] text-slate-100 outline-none ${
                                  dateError
                                    ? 'border-rose-500 ring-1 ring-rose-500/40'
                                    : 'border-white/10 focus:border-[#06C8C8]/60'
                                }`}
                              />
                              {dateError && (
                                <p className="mt-1 text-[10px] text-rose-400">{dateError}</p>
                              )}
                            </div>

                            <div className="min-w-[180px]">
                              <span className="mb-1 block text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                                PC Date Range
                              </span>
                              <span className="inline-flex items-center rounded-none border border-[#06C8C8]/25 bg-[#06C8C8]/10 px-2.5 py-1 font-mono text-[11px] font-medium text-[#2DD4BF]">
                                {rangeLabel}
                              </span>
                            </div>
                          </div>

                          <div className="space-y-2">
                            <span className="block text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                              Assigned Console Platforms ({g.platforms.length})
                            </span>
                            <div className="flex flex-wrap items-center gap-1.5">
                              {g.platforms.map((plat) => (
                                <span
                                  key={plat}
                                  className="inline-flex items-center gap-1 rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[11px] text-slate-200"
                                >
                                  {plat}
                                  <button
                                    type="button"
                                    onClick={() => handleRemoveGenPlatform(g.id, plat)}
                                    className="rounded-none p-0.5 text-slate-500 hover:bg-white/10 hover:text-rose-300"
                                    title={`Remove ${plat}`}
                                  >
                                    <X className="h-2.5 w-2.5" />
                                  </button>
                                </span>
                              ))}
                              <div className="inline-flex items-center gap-1">
                                <input
                                  list="arcus-gen-platform-suggestions"
                                  value={addInput}
                                  onChange={(e) =>
                                    setNewPlatformInputs((prev) => ({
                                      ...prev,
                                      [g.id]: e.target.value,
                                    }))
                                  }
                                  onKeyDown={(e) => {
                                    if (e.key === 'Enter') {
                                      e.preventDefault();
                                      handleAddGenPlatform(g.id);
                                    }
                                  }}
                                  placeholder="+ Add platform"
                                  className="w-36 rounded-none border border-dashed border-white/15 bg-[#0E1015] px-2.5 py-1 text-[11px] text-slate-200 placeholder-slate-500 outline-none focus:border-[#06C8C8]/60"
                                />
                                {addInput.trim() && (
                                  <button
                                    type="button"
                                    onClick={() => handleAddGenPlatform(g.id)}
                                    className="rounded-none bg-[#06C8C8]/15 px-2 py-1 text-[10px] font-semibold text-[#2DD4BF] hover:bg-[#06C8C8]/25"
                                  >
                                    Add
                                  </button>
                                )}
                              </div>
                            </div>
                          </div>
                        </div>
                      )}
                    </section>
                  );
                })}
              </div>
            </>
          )}

          {/* ─── COLLECTIONS & CATEGORIES ────────────────────────────── */}
          {activeSettingsTab === 'collections' && (
            <>
              <div>
                <h1 className="text-[15px] font-bold text-slate-100">Collections</h1>
                <p className="mt-0.5 text-[11px] text-slate-400">
                  Configure collection visibility rules, minimum game threshold, and manage franchise collections across your library.
                </p>
              </div>

              {/* Where Collections Appear Card */}
              <section className="rounded-none border border-white/[0.08] bg-[#161B26] p-3.5 space-y-3">
                <div className="flex flex-wrap items-start justify-between gap-3">
                  <div>
                    <h2 className="text-[13px] font-semibold text-slate-100">
                      Where Collections Appear
                    </h2>
                    <p className="mt-0.5 text-[11px] text-slate-400">
                      Choose which views, filters, and categories group games into collections. When off, matching games appear individually.
                    </p>
                  </div>
                  {confirmResetCollections ? (
                    <div className="flex shrink-0 items-center gap-1.5">
                      <button
                        type="button"
                        onClick={() => {
                          void updateSettings({
                            collection_visibility: {
                              ...DEFAULT_COLLECTION_VISIBILITY,
                              category_overrides: {},
                            },
                          });
                          setConfirmResetCollections(false);
                        }}
                        className="rounded-none border border-rose-500/40 bg-rose-500/20 px-2.5 py-1 text-[11px] font-semibold text-rose-200 hover:bg-rose-500/30"
                      >
                        Confirm Reset
                      </button>
                      <button
                        type="button"
                        onClick={() => setConfirmResetCollections(false)}
                        className="rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[11px] text-slate-300 hover:text-white"
                      >
                        Cancel
                      </button>
                    </div>
                  ) : (
                    <button
                      type="button"
                      onClick={() => setConfirmResetCollections(true)}
                      className="inline-flex shrink-0 items-center gap-1.5 rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[11px] font-medium text-slate-200 hover:border-[#06C8C8]/50"
                    >
                      <RotateCcw className="h-3 w-3" />
                      Reset Defaults
                    </button>
                  )}
                </div>

                <div className="space-y-1.5">
                  <div className="text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                    Views &amp; Toolbar Filters
                  </div>
                  <div className="grid grid-cols-1 gap-1.5 sm:grid-cols-2 md:grid-cols-3">
                    {COLLECTION_VISIBILITY_OPTIONS.map((opt) => (
                      <label
                        key={opt.key}
                        className="flex cursor-pointer items-center gap-2 rounded-none border border-white/[0.06] bg-[#0E1015] px-2.5 py-1.5 text-[11px] text-slate-200 hover:border-white/15"
                      >
                        <input
                          type="checkbox"
                          checked={collectionVis[opt.key]}
                          onChange={(e) =>
                            updateCollectionVisibility({ [opt.key]: e.target.checked })
                          }
                          className="h-3.5 w-3.5 shrink-0 accent-[#06C8C8]"
                        />
                        <span className="truncate">{opt.label}</span>
                      </label>
                    ))}
                  </div>
                </div>

                <div className="flex flex-wrap items-center justify-between gap-3 border-t border-white/[0.06] pt-2.5">
                  <div>
                    <div className="text-[11px] font-medium text-slate-200">
                      Minimum Games to Show Collection
                    </div>
                    <p className="mt-0.5 text-[10px] text-slate-400">
                      Only show a collection when it has at least this many matching games (otherwise show games individually).
                    </p>
                  </div>
                  <input
                    type="number"
                    min={2}
                    max={50}
                    value={minGamesDraft}
                    onChange={(e) => setMinGamesDraft(e.target.value)}
                    onBlur={commitMinGamesDraft}
                    onKeyDown={(e) => {
                      if (e.key === 'Enter') {
                        e.currentTarget.blur();
                      }
                    }}
                    aria-label="Minimum games to show collection"
                    className="w-16 rounded-none border border-white/10 bg-[#0E1015] px-2 py-1 text-center text-[12px] font-medium text-slate-100 tabular-nums outline-none focus:border-[#06C8C8]/60"
                  />
                </div>

                <div className="space-y-1.5 border-t border-white/[0.06] pt-2.5">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <span className="text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                      Per-Category Visibility ({allSortedCategories.length})
                    </span>
                    {allSortedCategories.length > 0 && (
                      <div className="flex items-center gap-1.5">
                        <button
                          type="button"
                          onClick={() => {
                            const next: Record<string, boolean> = {};
                            for (const cat of allSortedCategories) next[cat.id] = true;
                            updateCollectionVisibility({ category_overrides: next });
                          }}
                          className="rounded-none border border-white/12 bg-[#1A202E] px-2 py-0.5 text-[10px] font-medium text-slate-200 hover:border-[#06C8C8]/50"
                        >
                          All On
                        </button>
                        <button
                          type="button"
                          onClick={() => {
                            const next: Record<string, boolean> = {};
                            for (const cat of allSortedCategories) next[cat.id] = false;
                            updateCollectionVisibility({ category_overrides: next });
                          }}
                          className="rounded-none border border-white/12 bg-[#1A202E] px-2 py-0.5 text-[10px] font-medium text-slate-200 hover:border-[#06C8C8]/50"
                        >
                          All Off
                        </button>
                      </div>
                    )}
                  </div>

                  {allSortedCategories.length === 0 ? (
                    <div className="rounded-none border border-dashed border-white/10 px-3 py-3 text-center text-[11px] text-slate-500">
                      No categories created yet.
                    </div>
                  ) : (
                    <div className="max-h-52 overflow-y-auto grid grid-cols-1 sm:grid-cols-2 md:grid-cols-3 gap-1.5 pr-1">
                      {allSortedCategories.map((cat) => {
                        const checked = getCategoryShowsCollections(cat, collectionVis);
                        const defaultFlat = isDefaultFlatCategory(cat);
                        return (
                          <label
                            key={cat.id}
                            title={
                              defaultFlat
                                ? `${cat.name} (defaults to individual games)`
                                : cat.name
                            }
                            className="flex cursor-pointer items-center gap-2 rounded-none border border-white/[0.06] bg-[#0E1015] px-2.5 py-1.5 text-[11px] text-slate-200 hover:border-white/15"
                          >
                            <input
                              type="checkbox"
                              checked={checked}
                              onChange={(e) =>
                                updateCollectionVisibility({
                                  category_overrides: {
                                    ...collectionVis.category_overrides,
                                    [cat.id]: e.target.checked,
                                  },
                                })
                              }
                              className="h-3.5 w-3.5 shrink-0 accent-[#06C8C8]"
                            />
                            <span className="min-w-0 flex-1 truncate">{cat.name}</span>
                            {defaultFlat &&
                              typeof collectionVis.category_overrides[cat.id] !== 'boolean' && (
                                <span className="shrink-0 text-[9px] text-slate-500">flat</span>
                              )}
                          </label>
                        );
                      })}
                    </div>
                  )}
                </div>
              </section>

              {/* Collections Card */}
              <section className="rounded-none border border-white/[0.08] bg-[#161B26] p-3.5 space-y-2.5">
                <div className="flex flex-wrap items-center justify-between gap-3">
                  <div>
                    <div className="flex items-center gap-2">
                      <h2 className="text-[13px] font-semibold text-slate-100">Collections</h2>
                      <span className="rounded-none border border-white/10 bg-white/[0.05] px-2 py-0.5 text-[10px] font-semibold text-slate-300 tabular-nums">
                        {seriesSearch.trim()
                          ? `${filteredSeriesRows.length} / ${series.length}`
                          : series.length}
                      </span>
                    </div>
                    <p className="mt-0.5 text-[11px] text-slate-400">
                      Edit, hide, or remove collections and sub-collections. Deleting a collection keeps all games in your library.
                    </p>
                  </div>
                  <div className="flex flex-wrap items-center gap-2">
                    <button
                      type="button"
                      disabled={unusedSeriesCount === 0 || deletingUnused}
                      onClick={() => setConfirmDeleteUnused((prev) => !prev)}
                      className="flex items-center gap-1.5 rounded-none border border-rose-500/30 bg-rose-500/10 px-2.5 py-1 text-[12px] font-medium text-rose-300 transition hover:bg-rose-500/20 disabled:cursor-not-allowed disabled:opacity-40"
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                      Delete Unused ({unusedSeriesCount})
                    </button>
                    <button
                      type="button"
                      onClick={() => setActiveModal({ type: 'create_sub_series', parentSeriesId: '' })}
                      className="flex items-center gap-1.5 rounded-none bg-[#06C8C8] px-2.5 py-1 text-[12px] font-semibold text-[#081214] hover:bg-[#1ADADA]"
                    >
                      <Plus className="h-3.5 w-3.5" />
                      New Collection
                    </button>
                  </div>
                </div>

                {confirmDeleteUnused && unusedSeriesCount > 0 && (
                  <div className="flex flex-wrap items-center justify-between gap-3 rounded-none border border-rose-500/30 bg-rose-500/10 px-2.5 py-1">
                    <p className="text-[12px] text-rose-100">
                      Delete {unusedSeriesCount} unused collection(s) (0–1 games)? All games and their Franchise fields stay in your library.
                    </p>
                    <div className="flex shrink-0 items-center gap-2">
                      <button
                        type="button"
                        disabled={deletingUnused}
                        onClick={async () => {
                          setDeletingUnused(true);
                          try {
                            await deleteUnusedSeries();
                            setConfirmDeleteUnused(false);
                          } finally {
                            setDeletingUnused(false);
                          }
                        }}
                        className="inline-flex items-center gap-1.5 rounded-none border border-rose-500/40 bg-rose-500/20 px-2.5 py-1 text-[12px] font-semibold text-rose-100 hover:bg-rose-500/30 disabled:cursor-not-allowed disabled:opacity-50"
                      >
                        {deletingUnused && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                        Confirm Delete
                      </button>
                      <button
                        type="button"
                        disabled={deletingUnused}
                        onClick={() => setConfirmDeleteUnused(false)}
                        className="rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[12px] text-slate-300 hover:text-white disabled:cursor-not-allowed disabled:opacity-50"
                      >
                        Cancel
                      </button>
                    </div>
                  </div>
                )}

                <div className="flex items-center gap-2 rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1">
                  <Search className="h-3.5 w-3.5 text-slate-400" />
                  <input
                    value={seriesSearch}
                    onChange={(e) => setSeriesSearch(e.target.value)}
                    placeholder="Search collections..."
                    className="w-full bg-transparent text-[12px] text-slate-100 placeholder-slate-500 outline-none"
                  />
                  {seriesSearch && (
                    <button
                      type="button"
                      onClick={() => setSeriesSearch('')}
                      className="text-slate-500 hover:text-slate-200"
                    >
                      <X className="h-3.5 w-3.5" />
                    </button>
                  )}
                </div>

                {series.length === 0 ? (
                  <div className="rounded-none border border-dashed border-white/10 px-3 py-5 text-center text-[12px] text-slate-500">
                    No collections yet. Click &ldquo;New Collection&rdquo; to create one.
                  </div>
                ) : filteredSeriesRows.length === 0 ? (
                  <div className="rounded-none border border-dashed border-white/10 px-3 py-5 text-center text-[12px] text-slate-500">
                    No collections match &ldquo;{seriesSearch}&rdquo;.
                  </div>
                ) : (
                  <div className="space-y-2">
                    {filteredSeriesRows.map(({ item: s, depth }) => {
                      const isSub = depth > 0;
                      const members = getSeriesMembers(s.id, true);
                      const allHidden = members.length > 0 && members.every((g) => g.is_hidden);
                      const isConfirming = confirmDeleteSeriesId === s.id;
                      return (
                        <div
                          key={s.id}
                          style={isSub ? { marginLeft: `${Math.min(depth, 5) * 20}px` } : undefined}
                          className={`flex flex-wrap items-center justify-between gap-3 rounded-none border border-white/[0.06] bg-[#0E1015] px-2.5 py-1 ${
                            isSub ? 'border-l-2 border-l-[#06C8C8]/40' : ''
                          }`}
                        >
                          <div className="flex min-w-0 flex-wrap items-center gap-2">
                            <span className="truncate text-[12px] font-semibold text-slate-100">
                              {s.name}
                            </span>
                            {isSub && (
                              <span className="rounded-none border border-white/10 bg-white/[0.04] px-2 py-0.5 text-[10px] text-slate-400">
                                Sub-Collection
                              </span>
                            )}
                            {allHidden && (
                              <span className="rounded-none border border-amber-400/30 bg-amber-400/10 px-2 py-0.5 text-[10px] font-medium text-amber-300">
                                Hidden
                              </span>
                            )}
                            <span className="text-[11px] text-slate-500 tabular-nums">
                              {members.length} {members.length === 1 ? 'game' : 'games'}
                            </span>
                          </div>

                          <div className="flex shrink-0 flex-wrap items-center gap-1.5">
                            {isConfirming ? (
                              <>
                                <span className="mr-1 text-[10px] text-slate-400">
                                  Games stay in library
                                </span>
                                <button
                                  type="button"
                                  onClick={() => {
                                    void deleteSeries(s.id);
                                    setConfirmDeleteSeriesId(null);
                                  }}
                                  className="rounded-none border border-rose-500/40 bg-rose-500/20 px-2.5 py-1 text-[11px] font-semibold text-rose-200 hover:bg-rose-500/30"
                                >
                                  Confirm
                                </button>
                                <button
                                  type="button"
                                  onClick={() => setConfirmDeleteSeriesId(null)}
                                  className="rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[11px] text-slate-300 hover:text-white"
                                >
                                  Cancel
                                </button>
                              </>
                            ) : (
                              <>
                                <button
                                  type="button"
                                  onClick={() =>
                                    setActiveModal({ type: 'edit_series', seriesId: s.id })
                                  }
                                  className="inline-flex items-center gap-1 rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[11px] text-slate-200 hover:border-[#06C8C8]/50 hover:text-white"
                                >
                                  <Pencil className="h-3 w-3" />
                                  Edit
                                </button>
                                <button
                                  type="button"
                                  disabled={members.length === 0}
                                  onClick={() => void hideSeries(s.id, !allHidden)}
                                  className="inline-flex items-center gap-1 rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[11px] text-slate-200 hover:border-[#06C8C8]/50 hover:text-white disabled:cursor-not-allowed disabled:opacity-40"
                                >
                                  {allHidden ? (
                                    <>
                                      <Eye className="h-3 w-3 text-[#2DD4BF]" />
                                      Unhide
                                    </>
                                  ) : (
                                    <>
                                      <EyeOff className="h-3 w-3" />
                                      Hide
                                    </>
                                  )}
                                </button>
                                <button
                                  type="button"
                                  onClick={() => setConfirmDeleteSeriesId(s.id)}
                                  className="inline-flex items-center gap-1 rounded-none border border-rose-500/30 bg-rose-500/10 px-2.5 py-1 text-[11px] text-rose-300 hover:bg-rose-500/20"
                                >
                                  <Trash2 className="h-3 w-3" />
                                  Delete
                                </button>
                              </>
                            )}
                          </div>
                        </div>
                      );
                    })}
                  </div>
                )}
              </section>
            </>
          )}

          {/* ─── DATA (BACKUP & BLACKLIST) ───────────────────────────── */}
          {activeSettingsTab === 'data' && (
            <>
              <div>
                <h1 className="text-[15px] font-bold text-slate-100">Data</h1>
                <p className="mt-0.5 text-[11px] text-slate-400">
                  Manage manual and automatic SQLite library backups, plus games excluded from future syncs.
                </p>
              </div>

              {/* Backup & Restore */}
              <section className="space-y-3 rounded-none border border-white/[0.08] bg-[#161B26] p-4">
                <div>
                  <h2 className="text-[13px] font-semibold text-slate-100">Backup &amp; Restore</h2>
                  <p className="mt-0.5 text-[11px] text-slate-400">
                    Export or restore your complete SQLite library (games, collections, settings).
                  </p>
                </div>

                <div className="flex flex-wrap gap-2">
                  <button
                    type="button"
                    disabled={isAnySyncRunning || restoringLibrary || backingUp}
                    onClick={() => void handleBackup()}
                    className="flex items-center gap-2 rounded-none bg-[#06C8C8] px-3 py-1.5 text-[12px] font-semibold text-[#081214] hover:bg-[#1ADADA] disabled:cursor-not-allowed disabled:opacity-50"
                  >
                    {backingUp ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <Database className="h-3.5 w-3.5" />
                    )}
                    {backingUp ? 'Exporting…' : 'Export Backup (.sqlite)'}
                  </button>
                  <button
                    type="button"
                    disabled={isAnySyncRunning || restoringLibrary || backingUp}
                    onClick={() => void handleRestore()}
                    className="flex items-center gap-2 rounded-none border border-white/12 bg-[#1A202E] px-3 py-1.5 text-[12px] font-medium text-slate-200 hover:border-[#06C8C8]/50 disabled:cursor-not-allowed disabled:opacity-50"
                  >
                    <RotateCcw className="h-3.5 w-3.5 text-[#06C8C8]" />
                    Restore from Backup
                  </button>
                </div>

                {pendingRestorePath && (
                  <div className="flex flex-wrap items-center justify-between gap-3 rounded-none border border-amber-500/40 bg-amber-500/10 px-3 py-2">
                    <div className="min-w-0 text-[12px] text-amber-100">
                      <span className="font-semibold">Confirm Restore:</span> Replace your current library with{' '}
                      <code className="font-mono text-[11px] text-amber-200">
                        {pendingRestorePath.split(/[\\/]/).pop() || pendingRestorePath}
                      </code>
                      ? This overwrites the live database.
                    </div>
                    <div className="flex shrink-0 items-center gap-2">
                      <button
                        type="button"
                        disabled={restoringLibrary || isAnySyncRunning}
                        onClick={() => void handleConfirmRestore(pendingRestorePath)}
                        className="inline-flex items-center gap-1.5 rounded-none border border-amber-500/50 bg-amber-500/20 px-2.5 py-1 text-[11px] font-semibold text-amber-100 hover:bg-amber-500/30 disabled:cursor-not-allowed disabled:opacity-50"
                      >
                        {restoringLibrary && <Loader2 className="h-3 w-3 animate-spin" />}
                        {restoringLibrary ? 'Restoring…' : 'Confirm Restore'}
                      </button>
                      <button
                        type="button"
                        disabled={restoringLibrary}
                        onClick={() => setPendingRestorePath(null)}
                        className="rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[11px] text-slate-300 hover:text-white disabled:cursor-not-allowed disabled:opacity-50"
                      >
                        Cancel
                      </button>
                    </div>
                  </div>
                )}

                <div className="space-y-2.5 border-t border-white/[0.06] pt-3">
                  <div className="flex flex-wrap items-center justify-between gap-3">
                    <label className="flex cursor-pointer items-center gap-2.5 text-[12px] text-slate-200">
                      <input
                        type="checkbox"
                        checked={settings.auto_daily_backup ?? false}
                        onChange={(e) =>
                          void updateSettings({ auto_daily_backup: e.target.checked })
                        }
                        className="h-3.5 w-3.5 accent-[#06C8C8]"
                      />
                      <div>
                        <span className="font-medium">Automatic daily backups (keep last 5)</span>
                        <p className="text-[11px] text-slate-400">
                          Creates a rotating daily SQLite snapshot inside Arcus&apos;s app data folder.
                        </p>
                      </div>
                    </label>
                    <button
                      type="button"
                      disabled={runningAutoBackup || isAnySyncRunning || restoringLibrary || backingUp}
                      onClick={() => void handleRunAutoBackupNow()}
                      className="flex shrink-0 items-center gap-1.5 rounded-none border border-[#06C8C8]/40 bg-[#06C8C8]/12 px-3 py-1.5 text-[12px] font-medium text-[#2DD4BF] hover:bg-[#06C8C8]/20 disabled:cursor-not-allowed disabled:opacity-50"
                    >
                      {runningAutoBackup ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <Clock className="h-3.5 w-3.5" />
                      )}
                      {runningAutoBackup ? 'Backing Up…' : 'Back Up Now'}
                    </button>
                  </div>

                  <div className="space-y-1.5">
                    <div className="text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                      Recent Automatic Snapshots ({autoBackups.length})
                    </div>
                    {loadingAutoBackups ? (
                      <div className="flex items-center gap-2 rounded-none border border-white/[0.06] bg-[#0E1015] px-3 py-2.5 text-[11px] text-slate-400">
                        <Loader2 className="h-3.5 w-3.5 animate-spin text-[#06C8C8]" />
                        Loading snapshots…
                      </div>
                    ) : autoBackups.length === 0 ? (
                      <div className="rounded-none border border-dashed border-white/10 bg-[#0E1015] px-3 py-3 text-center text-[11px] text-slate-500">
                        No automatic backup snapshots yet. Click &ldquo;Back Up Now&rdquo; to create one.
                      </div>
                    ) : (
                      <div className="divide-y divide-white/[0.06] border border-white/[0.08] bg-[#0E1015]">
                        {autoBackups.map((snap) => (
                          <div
                            key={snap.path}
                            className="flex flex-wrap items-center justify-between gap-2 px-3 py-2"
                          >
                            <div className="min-w-0">
                              <p className="truncate font-mono text-[11px] font-medium text-slate-200">
                                {snap.file_name}
                              </p>
                              <p className="text-[10px] text-slate-500">
                                {formatRelativeDate(snap.created_at)}
                              </p>
                            </div>
                            <div className="flex shrink-0 items-center gap-1.5">
                              <span className="rounded-none border border-white/10 bg-white/[0.04] px-2 py-0.5 font-mono text-[10px] text-slate-300 tabular-nums">
                                {formatBackupSize(snap.size_bytes)}
                              </span>
                              <button
                                type="button"
                                onClick={() => void arcusApi.openInstallFolder(snap.path).catch((err) => pushToast(`Could not open folder: ${String(err)}`, 'error'))}
                                className="inline-flex items-center gap-1 rounded-none border border-white/12 bg-[#1A202E] px-2 py-0.5 text-[10px] text-slate-300 hover:border-[#06C8C8]/50 hover:text-white"
                                title="Open snapshot folder"
                              >
                                <FolderOpen className="h-3 w-3" />
                                Open Folder
                              </button>
                              <button
                                type="button"
                                disabled={isAnySyncRunning || restoringLibrary || backingUp}
                                onClick={() => setPendingRestorePath(snap.path)}
                                className="inline-flex items-center gap-1 rounded-none border border-[#06C8C8]/35 bg-[#06C8C8]/10 px-2 py-0.5 text-[10px] font-medium text-[#2DD4BF] hover:bg-[#06C8C8]/20 disabled:cursor-not-allowed disabled:opacity-50"
                              >
                                <RotateCcw className="h-3 w-3" />
                                Restore
                              </button>
                            </div>
                          </div>
                        ))}
                      </div>
                    )}
                  </div>
                </div>
              </section>

              {/* Blacklist */}
              <section className="space-y-3 rounded-none border border-white/[0.08] bg-[#161B26] p-4">
                <div className="flex flex-wrap items-start justify-between gap-3">
                  <div>
                    <div className="flex items-center gap-2">
                      <Ban className="h-3.5 w-3.5 text-slate-400" />
                      <h2 className="text-[13px] font-semibold text-slate-100">Blacklist</h2>
                      <span className="rounded-none border border-white/10 bg-white/[0.06] px-2 py-0.5 text-[10px] font-semibold text-slate-300 tabular-nums">
                        {blacklistSearch.trim()
                          ? `${filteredBlacklist.length} / ${blacklist.length}`
                          : blacklist.length}
                      </span>
                    </div>
                    <p className="mt-0.5 text-[11px] text-slate-400">
                      Games removed &amp; blacklisted from Arcus will be skipped during future syncs. Removing from blacklist never touches disk files.
                    </p>
                  </div>

                  {blacklist.length > 0 && (
                    <div className="flex items-center gap-2">
                      {confirmClearBlacklist ? (
                        <>
                          <button
                            type="button"
                            disabled={clearingBlacklist}
                            onClick={async () => {
                              if (clearingBlacklist) return;
                              setClearingBlacklist(true);
                              try {
                                await clearBlacklist();
                                setConfirmClearBlacklist(false);
                              } finally {
                                setClearingBlacklist(false);
                              }
                            }}
                            className="inline-flex items-center gap-1.5 rounded-none border border-rose-500/40 bg-rose-500/20 px-2.5 py-1 text-[12px] font-semibold text-rose-200 hover:bg-rose-500/30 disabled:cursor-not-allowed disabled:opacity-50"
                          >
                            {clearingBlacklist && <Loader2 className="h-3 w-3 animate-spin" />}
                            Confirm Clear All
                          </button>
                          <button
                            type="button"
                            disabled={clearingBlacklist}
                            onClick={() => setConfirmClearBlacklist(false)}
                            className="rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[12px] text-slate-300 hover:text-white disabled:cursor-not-allowed disabled:opacity-50"
                          >
                            Cancel
                          </button>
                        </>
                      ) : (
                        <button
                          type="button"
                          onClick={() => setConfirmClearBlacklist(true)}
                          className="flex items-center gap-1.5 rounded-none border border-rose-500/30 bg-rose-500/10 px-2.5 py-1 text-[12px] font-medium text-rose-300 hover:bg-rose-500/20"
                        >
                          <Trash2 className="h-3.5 w-3.5" />
                          Clear All
                        </button>
                      )}
                    </div>
                  )}
                </div>

                {blacklist.length > 0 && (
                  <div className="flex items-center gap-2 rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1.5">
                    <Search className="h-3.5 w-3.5 text-slate-400" />
                    <input
                      value={blacklistSearch}
                      onChange={(e) => setBlacklistSearch(e.target.value)}
                      placeholder="Search blacklisted titles or sources..."
                      className="w-full bg-transparent text-[12px] text-slate-100 placeholder-slate-500 outline-none"
                    />
                    {blacklistSearch && (
                      <button
                        type="button"
                        onClick={() => setBlacklistSearch('')}
                        className="text-slate-500 hover:text-slate-200"
                      >
                        <X className="h-3.5 w-3.5" />
                      </button>
                    )}
                  </div>
                )}

                <div className="space-y-2">
                  {blacklist.length === 0 ? (
                    <div className="rounded-none border border-dashed border-white/10 bg-[#0E1015] p-5 text-center text-[12px] text-slate-500">
                      Blacklist is empty.
                    </div>
                  ) : filteredBlacklist.length === 0 ? (
                    <div className="rounded-none border border-dashed border-white/10 bg-[#0E1015] p-5 text-center text-[12px] text-slate-500">
                      No blacklisted items match &ldquo;{blacklistSearch}&rdquo;.
                    </div>
                  ) : (
                    filteredBlacklist.map((item) => (
                      <div
                        key={item.id}
                        className="flex flex-wrap items-center justify-between gap-3 rounded-none border border-white/[0.08] bg-[#0E1015] px-3 py-2"
                      >
                        <div className="min-w-0">
                          <p className="truncate text-[12px] font-semibold text-slate-100">
                            {item.title}
                          </p>
                          <p className="truncate text-[10px] text-slate-500">
                            {formatLauncherLabel(item.source_type)} • {item.identifier}
                          </p>
                        </div>
                        <button
                          type="button"
                          onClick={() => void restoreBlacklistedItem(item.id)}
                          className="shrink-0 rounded-none border border-[#06C8C8]/40 bg-[#06C8C8]/12 px-2.5 py-1 text-[12px] font-medium text-[#2DD4BF] hover:bg-[#06C8C8]/20"
                        >
                          Remove from Blacklist
                        </button>
                      </div>
                    ))
                  )}
                </div>
              </section>
            </>
          )}
          </div>
        </main>
      </div>
      </div>
    </div>
  );
}
