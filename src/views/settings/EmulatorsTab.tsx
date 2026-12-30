import { useEffect, useMemo, useRef, useState } from 'react';
import {
  Check,
  ChevronDown,
  ChevronRight,
  Cpu,
  FolderOpen,
  Loader2,
  Plus,
  RefreshCw,
  RotateCcw,
  Search,
  Trash2,
  X,
} from 'lucide-react';
import { useArcus } from '../../store/ArcusStore';
import { arcusApi } from '../../lib/api';
import type {
  DetectedEmulator,
  Emulator,
  EmulatorPlatform,
  EmulatorPreset,
  RetroArchCoreInfo,
} from '../../types/arcus';
import {
  cloneEmulatorDraft,
  findMatchingRetroArchCore,
  formatExtensionsDraft,
  isRetroArchEmulator,
  normalizeExtensionsInput,
  parseExcludePatternsInput,
  parseJsonStringArray,
  type EmulatorsTabProps,
} from './types';

export function EmulatorsTab({
  onRegisterFlush,
  onRegisterCancelTimer,
  onRegisterAfterRestore,
}: EmulatorsTabProps) {
  const {
    settings,
    syncStatus,
    emulators,
    saveEmulator,
    deleteEmulator,
    scanEmulatorRoms,
    activeSettingsTab,
    activeModal,
    removeConfirm,
    pushToast,
  } = useArcus();

  const isAnySyncRunning =
    syncStatus.is_syncing || Object.values(syncStatus.stores).some((s) => s.is_running);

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
    void arcusApi
      .listEmulatorPresets()
      .then((db) => {
        setPresets(db.emulators ?? []);
      })
      .catch(() => {});
  }, []);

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
    onRegisterFlush(() => flushAutoSaveRef.current());
    onRegisterCancelTimer(() => {
      if (autoSaveTimerRef.current !== null) {
        window.clearTimeout(autoSaveTimerRef.current);
        autoSaveTimerRef.current = null;
      }
    });
    onRegisterAfterRestore(() => {
      queuedAutoSaveRef.current.clear();
      emuDirtyRef.current = false;
      setEmuDirty(false);
    });
    return () => {
      void flushAutoSaveRef.current();
    };
  }, [onRegisterFlush, onRegisterCancelTimer, onRegisterAfterRestore]);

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

  useEffect(() => {
    if (activeSettingsTab !== 'emulators') return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      if (activeModal.type !== 'none' || removeConfirm !== null) return;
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
  ]);

  return (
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
  );
}
