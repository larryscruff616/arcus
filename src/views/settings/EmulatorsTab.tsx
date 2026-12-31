import { type ReactNode, useEffect, useMemo, useRef, useState } from 'react';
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
import { InlineConfirmActions, SectionCard } from '../../components/ui/SettingsPrimitives';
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
  CLS_BTN,
  CLS_BTN_PRIMARY,
  CLS_INPUT,
  CLS_INPUT_CARD,
  CLS_INPUT_CARD_MONO,
  CLS_INPUT_MONO,
  CLS_LABEL,
  TabHeader,
} from './shared';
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

interface DraftSnapshot {
  draft: Emulator;
  extsDraft: string;
  exclsDraft: Record<string, string>;
  profExtDrafts: Record<string, string>;
}

function buildDraftMaps(emu: Emulator) {
  const cloned = cloneEmulatorDraft(emu);
  const nextExts = formatExtensionsDraft(emu.file_extensions_json);
  const nextExcludes: Record<string, string> = {};
  const nextProfExts: Record<string, string> = {};
  for (const p of emu.platforms ?? []) {
    nextExcludes[p.id] = parseJsonStringArray(p.exclude_patterns_json).join(', ');
    nextProfExts[p.id] = formatExtensionsDraft(p.file_extensions_json);
  }
  return { cloned, nextExts, nextExcludes, nextProfExts };
}

function makeDefaultPlatform(
  emulatorId: string,
  platformName: string,
  overrides?: Partial<EmulatorPlatform>
): EmulatorPlatform {
  return {
    id: overrides?.id ?? `plat-${emulatorId}-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
    emulator_id: emulatorId,
    platform_name: platformName,
    rom_folders_json: '[]',
    scan_subfolders: false,
    group_multi_disc: true,
    exclude_patterns_json: '[]',
    ...overrides,
  };
}

function omitKey<T>(map: Record<string, T>, key: string): Record<string, T> {
  if (!(key in map)) return map;
  const copy = { ...map };
  delete copy[key];
  return copy;
}

function Field({
  label,
  hint,
  meta,
  children,
}: {
  label: string;
  hint?: ReactNode;
  meta?: ReactNode;
  children: ReactNode;
}) {
  return (
    <div>
      {meta ? (
        <div className="mb-1 flex items-center justify-between gap-2">
          <span className="text-[10px] font-semibold tracking-wider text-slate-500 uppercase">{label}</span>
          <span className="text-[10px] text-slate-500">{meta}</span>
        </div>
      ) : (
        <span className={CLS_LABEL}>{label}</span>
      )}
      {children}
      {hint && <p className="mt-1 text-[10px] text-slate-500">{hint}</p>}
    </div>
  );
}

function PathField({
  label,
  meta,
  value,
  placeholder,
  onChange,
  onBrowse,
}: {
  label: string;
  meta?: string;
  value: string;
  placeholder: string;
  onChange: (val: string) => void;
  onBrowse: () => void;
}) {
  return (
    <Field label={label} meta={meta}>
      <div className="flex gap-2">
        <input
          value={value}
          onChange={(e) => onChange(e.target.value)}
          placeholder={placeholder}
          className={`${CLS_INPUT_MONO} min-w-0 flex-1`}
        />
        <button type="button" onClick={onBrowse} className={`${CLS_BTN} shrink-0`}>
          Browse
        </button>
      </div>
    </Field>
  );
}

function RomFoldersEditor({
  plat,
  romFolders,
  onUpdate,
  onBrowse,
  onAdd,
  onRemove,
}: {
  plat: EmulatorPlatform;
  romFolders: string[];
  onUpdate: (idx: number, value: string) => void;
  onBrowse: (idx: number) => void;
  onAdd: () => void;
  onRemove: (idx: number) => void;
}) {
  const rows = romFolders.length === 0 ? [''] : romFolders;
  return (
    <div className="space-y-1.5">
      <span className={CLS_LABEL}>ROM Folders ({romFolders.length})</span>
      <div className="space-y-1.5">
        {rows.map((folder, idx) => (
          <div key={`${plat.id}-folder-${idx}`} className="flex gap-2">
            <input
              value={folder}
              onChange={(e) => onUpdate(idx, e.target.value)}
              placeholder="Paste or browse ROM folder path..."
              className={`${CLS_INPUT_CARD_MONO} min-w-0 flex-1`}
            />
            <button type="button" onClick={() => onBrowse(idx)} className={`${CLS_BTN} shrink-0`}>
              Browse
            </button>
            {romFolders.length >= 1 && (
              <button
                type="button"
                onClick={() => onRemove(idx)}
                className="shrink-0 rounded-none border border-white/10 bg-[#161B26] px-1.5 text-slate-400 hover:border-rose-500/40 hover:text-rose-300"
                title="Remove folder"
              >
                <X className="h-3.5 w-3.5" />
              </button>
            )}
          </div>
        ))}
      </div>
      {romFolders.length >= 1 && (
        <button
          type="button"
          onClick={onAdd}
          className="inline-flex items-center gap-1 rounded-none border border-white/12 bg-[#161B26] px-2 py-0.5 text-[10px] font-medium text-slate-200 hover:border-[#06C8C8]/50"
        >
          <FolderOpen className="h-3 w-3 text-[#06C8C8]" />
          + Add Another Folder
        </button>
      )}
    </div>
  );
}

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

  const [presets, setPresets] = useState<EmulatorPreset[]>([]);
  const [presetSearch, setPresetSearch] = useState('');
  const [presetDropdownOpen, setPresetDropdownOpen] = useState(false);
  const [detectingEmus, setDetectingEmus] = useState(false);
  const [detectedResults, setDetectedResults] = useState<DetectedEmulator[] | null>(null);
  const [addingDetectedPaths, setAddingDetectedPaths] = useState<Record<string, boolean>>({});
  const [refreshingDefs, setRefreshingDefs] = useState(false);
  const [scanningEmuId, setScanningEmuId] = useState<string | null>(null);

  const [selectedEmuId, setSelectedEmuId] = useState<string | null>(null);
  const [emuDraft, setEmuDraft] = useState<Emulator | null>(null);
  const [extensionsDraft, setExtensionsDraft] = useState('');
  const [excludeDrafts, setExcludeDrafts] = useState<Record<string, string>>({});
  const [profileExtDrafts, setProfileExtDrafts] = useState<Record<string, string>>({});
  const [emuDirty, setEmuDirty] = useState(false);
  const [savingEmu, setSavingEmu] = useState(false);
  const [retroArchCores, setRetroArchCores] = useState<RetroArchCoreInfo[]>([]);
  const [loadingRetroArchCores, setLoadingRetroArchCores] = useState(false);
  const [corePickerOpen, setCorePickerOpen] = useState(false);
  const [corePickerSearch, setCorePickerSearch] = useState('');
  const [expandedRetroArchProfiles, setExpandedRetroArchProfiles] = useState<Record<string, boolean>>({});

  const presetPickerRef = useRef<HTMLDivElement>(null);
  const inFlightSavePromiseRef = useRef<Promise<Emulator | null> | null>(null);
  const lastSyncedEmuRef = useRef<{ id: string | null; snapshot: string }>({ id: null, snapshot: '' });
  const emuDraftRef = useRef<Emulator | null>(null);
  const extensionsDraftRef = useRef('');
  const excludeDraftsRef = useRef<Record<string, string>>({});
  const profileExtDraftsRef = useRef<Record<string, string>>({});
  const emuDirtyRef = useRef(false);
  const savingEmuRef = useRef(false);
  const queuedAutoSaveRef = useRef<Map<string, DraftSnapshot>>(new Map());
  const autoSaveTimerRef = useRef<number | null>(null);
  const draftVersionRef = useRef(0);
  const saveEmulatorRef = useRef(saveEmulator);
  const flushAutoSaveRef = useRef<() => Promise<void>>(async () => {});

  const currentSnapshot = (): DraftSnapshot | null =>
    emuDraftRef.current
      ? {
          draft: emuDraftRef.current,
          extsDraft: extensionsDraftRef.current,
          exclsDraft: excludeDraftsRef.current,
          profExtDrafts: profileExtDraftsRef.current,
        }
      : null;

  const applyDraftMaps = (emu: Emulator) => {
    const { cloned, nextExts, nextExcludes, nextProfExts } = buildDraftMaps(emu);
    emuDraftRef.current = cloned;
    extensionsDraftRef.current = nextExts;
    excludeDraftsRef.current = nextExcludes;
    profileExtDraftsRef.current = nextProfExts;
    setEmuDraft(cloned);
    setExtensionsDraft(nextExts);
    setExcludeDrafts(nextExcludes);
    setProfileExtDrafts(nextProfExts);
  };

  useEffect(() => {
    saveEmulatorRef.current = saveEmulator;
  }, [saveEmulator]);

  useEffect(() => {
    void arcusApi
      .listEmulatorPresets()
      .then((db) => setPresets(db.emulators ?? []))
      .catch(() => {});
  }, []);

  useEffect(() => {
    if (emulators.length === 0) setSelectedEmuId(null);
    else if (!selectedEmuId || !emulators.some((e) => e.id === selectedEmuId)) setSelectedEmuId(emulators[0].id);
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
    if (!idChanged && (lastSyncedEmuRef.current.snapshot === snapshot || emuDirtyRef.current || savingEmuRef.current)) {
      return;
    }
    applyDraftMaps(target);
    emuDirtyRef.current = false;
    setEmuDirty(false);
    if (idChanged) {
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
      .then((cores) => !cancelled && setRetroArchCores(Array.isArray(cores) ? cores : []))
      .catch(() => !cancelled && setRetroArchCores([]))
      .finally(() => !cancelled && setLoadingRetroArchCores(false));
    return () => {
      cancelled = true;
    };
  }, [emuDraft?.id, emuDraft?.executable_path, selectedIsRetroArch]);

  const clearAutoSaveTimer = () => {
    if (autoSaveTimerRef.current !== null) {
      window.clearTimeout(autoSaveTimerRef.current);
      autoSaveTimerRef.current = null;
    }
  };

  useEffect(() => {
    onRegisterFlush(() => flushAutoSaveRef.current());
    onRegisterCancelTimer(clearAutoSaveTimer);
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
      ? presets.filter((p) => p.name.toLowerCase().includes(q) || p.platforms.some((pl) => pl.toLowerCase().includes(q)))
      : presets;
    return [...list].sort((a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: 'base' }));
  }, [presets, presetSearch]);

  const platformSuggestions = useMemo(() => {
    const set = new Set<string>();
    for (const g of settings.generations) for (const p of g.platforms) if (p.trim()) set.add(p.trim());
    for (const preset of presets) for (const p of preset.platforms) if (p.trim()) set.add(p.trim());
    return Array.from(set).sort((a, b) => a.localeCompare(b, undefined, { sensitivity: 'base' }));
  }, [settings.generations, presets]);

  const matchedEmuPreset = useMemo(
    () => (emuDraft?.preset_id ? (presets.find((p) => p.id === emuDraft.preset_id) ?? null) : null),
    [emuDraft?.preset_id, presets]
  );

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
    return [...list].sort((a, b) =>
      a.installed !== b.installed ? (a.installed ? -1 : 1) : a.name.localeCompare(b.name, undefined, { sensitivity: 'base' })
    );
  }, [retroArchCores, corePickerSearch]);

  const buildFinalEmulator = ({ draft, extsDraft, exclsDraft, profExtDrafts }: DraftSnapshot): Emulator => {
    const isRa = isRetroArchEmulator(draft);
    const platforms = (draft.platforms ?? []).map((p) => {
      const cleanedFolders = parseJsonStringArray(p.rom_folders_json).map((f) => f.trim()).filter(Boolean);
      const hasExtDraft = p.id in profExtDrafts;
      const profileExtJson = isRa
        ? JSON.stringify(normalizeExtensionsInput(hasExtDraft ? profExtDrafts[p.id] : formatExtensionsDraft(p.file_extensions_json)))
        : hasExtDraft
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
        exclude_patterns_json: JSON.stringify(parseExcludePatternsInput(exclsDraft[p.id] ?? '')),
        profile_name: p.profile_name?.trim() || null,
        launch_args_template: p.launch_args_template != null ? p.launch_args_template : null,
        file_extensions_json: profileExtJson,
      };
    });
    return {
      ...draft,
      name: draft.name.trim() || 'Custom Emulator',
      executable_path: draft.executable_path.trim(),
      working_dir: draft.working_dir?.trim() || null,
      launch_args_template: draft.launch_args_template || '"{rom_path}"',
      file_extensions_json: JSON.stringify(normalizeExtensionsInput(extsDraft)),
      platforms,
    };
  };

  const saveDraftDirect = async (snap: DraftSnapshot | null): Promise<Emulator | null> => {
    if (!snap) return null;
    if (savingEmuRef.current) {
      queuedAutoSaveRef.current.set(snap.draft.id, {
        draft: cloneEmulatorDraft(snap.draft),
        extsDraft: snap.extsDraft,
        exclsDraft: { ...snap.exclsDraft },
        profExtDrafts: { ...snap.profExtDrafts },
      });
      return null;
    }
    const versionAtStart = draftVersionRef.current;
    const finalEmu = buildFinalEmulator(snap);
    savingEmuRef.current = true;
    setSavingEmu(true);
    let savePromise: Promise<Emulator | null> | null = null;
    savePromise = (async () => {
      try {
        await saveEmulatorRef.current(finalEmu);
        if (lastSyncedEmuRef.current.id === finalEmu.id) {
          lastSyncedEmuRef.current = { id: finalEmu.id, snapshot: JSON.stringify(finalEmu) };
        }
        if (emuDraftRef.current?.id === finalEmu.id && draftVersionRef.current === versionAtStart) {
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
        if (savePromise && inFlightSavePromiseRef.current === savePromise) inFlightSavePromiseRef.current = null;
        const nextEntry = queuedAutoSaveRef.current.entries().next();
        if (!nextEntry.done) {
          const [nextId, queued] = nextEntry.value;
          queuedAutoSaveRef.current.delete(nextId);
          void saveDraftDirect(queued);
        }
      }
    })();
    inFlightSavePromiseRef.current = savePromise;
    return savePromise;
  };

  const flushAutoSave = async () => {
    clearAutoSaveTimer();
    if (emuDirtyRef.current) await saveDraftDirect(currentSnapshot());
    for (let guard = 0; guard < 10 && (inFlightSavePromiseRef.current || queuedAutoSaveRef.current.size > 0); guard++) {
      if (inFlightSavePromiseRef.current) await inFlightSavePromiseRef.current;
      else {
        const nextEntry = queuedAutoSaveRef.current.entries().next();
        if (!nextEntry.done) {
          const [nextId, queued] = nextEntry.value;
          queuedAutoSaveRef.current.delete(nextId);
          await saveDraftDirect(queued);
        }
      }
    }
  };
  flushAutoSaveRef.current = flushAutoSave;

  const markEmuDirty = (immediate = false) => {
    draftVersionRef.current += 1;
    emuDirtyRef.current = true;
    setEmuDirty(true);
    clearAutoSaveTimer();
    if (immediate) void saveDraftDirect(currentSnapshot());
    else {
      autoSaveTimerRef.current = window.setTimeout(() => {
        autoSaveTimerRef.current = null;
        if (emuDirtyRef.current) void saveDraftDirect(currentSnapshot());
      }, 650);
    }
  };

  const createAndSaveEmulator = async (emu: Omit<Emulator, 'platforms'>, initialPlatformName: string | null) => {
    await flushAutoSave();
    const isRa = isRetroArchEmulator(emu);
    await saveEmulator({
      ...emu,
      launch_args_template: isRa ? '"{rom_path}"' : emu.launch_args_template || '"{rom_path}"',
      platforms: isRa || initialPlatformName === null ? [] : [makeDefaultPlatform(emu.id, initialPlatformName, { id: `plat-${emu.id}` })],
    });
    setSelectedEmuId(emu.id);
  };

  const handleAddPresetEmulator = async (preset: EmulatorPreset) => {
    setPresetDropdownOpen(false);
    setPresetSearch('');
    await createAndSaveEmulator(
      {
        id: `emu-${preset.id}-${Date.now()}`,
        name: preset.name,
        executable_path: '',
        working_dir: null,
        launch_args_template: preset.default_args || '"{rom_path}"',
        file_extensions_json: JSON.stringify(preset.file_extensions ?? []),
        preset_id: preset.id,
        auto_update_enabled: Boolean(preset.update_repo),
        installed_version: null,
      },
      preset.platforms[0] ?? preset.name
    );
  };

  const handleAddCustomEmulator = () =>
    createAndSaveEmulator(
      {
        id: `emu-custom-${Date.now()}`,
        name: 'Custom Emulator',
        executable_path: '',
        working_dir: null,
        launch_args_template: '"{rom_path}"',
        file_extensions_json: '[]',
        preset_id: null,
        auto_update_enabled: false,
        installed_version: null,
      },
      ''
    );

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
      pushToast(
        found.length === 0
          ? 'No emulators found in the scanned directories.'
          : `Detected ${found.length} emulator${found.length === 1 ? '' : 's'}!`,
        found.length === 0 ? 'info' : 'success'
      );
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
      await createAndSaveEmulator(
        {
          id: `emu-${det.preset_id}-${Date.now()}`,
          name: det.name,
          executable_path: det.executable_path,
          working_dir: det.working_dir || null,
          launch_args_template: det.launch_args_template || '"{rom_path}"',
          file_extensions_json: JSON.stringify(det.file_extensions ?? []),
          preset_id: det.preset_id,
          auto_update_enabled: Boolean(det.update_repo),
          installed_version: det.installed_version,
        },
        det.platforms[0] ?? det.name
      );
      setDetectedResults((prev) => (prev ? prev.filter((x) => x.executable_path !== key) : null));
    } finally {
      setAddingDetectedPaths((prev) => omitKey(prev, key));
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

  const updatePlatformDraft = (platId: string, patch: Partial<EmulatorPlatform>, immediate = false) => {
    if (!emuDraftRef.current) return;
    const next = {
      ...emuDraftRef.current,
      platforms: (emuDraftRef.current.platforms ?? []).map((p) => (p.id === platId ? { ...p, ...patch } : p)),
    };
    emuDraftRef.current = next;
    setEmuDraft(next);
    markEmuDirty(immediate);
  };

  const pickDraftPath = async (kind: 'exe' | 'dir') => {
    if (!emuDraftRef.current) return;
    const targetEmuId = emuDraftRef.current.id;
    const name = emuDraftRef.current.name || 'Emulator';
    try {
      const picked =
        kind === 'exe'
          ? await arcusApi.pickFile(`Select ${name} Executable`, ['exe'])
          : await arcusApi.pickFolder(`Select Working Directory for ${name}`);
      if (!picked || emuDraftRef.current?.id !== targetEmuId) return;
      updateEmuDraft(kind === 'exe' ? { executable_path: picked } : { working_dir: picked }, true);
    } catch (err) {
      pushToast(`${kind === 'exe' ? 'File' : 'Folder'} picker failed: ${String(err)}`, 'error');
    }
  };

  const handleResetEmuToPreset = () => {
    if (!emuDraftRef.current || !matchedEmuPreset) return;
    const nextExts = (matchedEmuPreset.file_extensions ?? [])
      .map((ext) => ext.trim().replace(/^\.+/, '').toLowerCase())
      .filter(Boolean)
      .join(', ');
    extensionsDraftRef.current = nextExts;
    setExtensionsDraft(nextExts);
    updateEmuDraft(
      {
        launch_args_template: isRetroArchEmulator(emuDraftRef.current)
          ? '"{rom_path}"'
          : matchedEmuPreset.default_args || '"{rom_path}"',
      },
      true
    );
    pushToast(`Restored ${matchedEmuPreset.name} defaults`, 'info');
  };

  const appendPlatformRow = (newPlat: EmulatorPlatform, extDraft: string, expand: boolean) => {
    if (!emuDraftRef.current) return;
    const next = { ...emuDraftRef.current, platforms: [...(emuDraftRef.current.platforms ?? []), newPlat] };
    const nextExcludes = { ...excludeDraftsRef.current, [newPlat.id]: '' };
    const nextProfExts = { ...profileExtDraftsRef.current, [newPlat.id]: extDraft };
    emuDraftRef.current = next;
    excludeDraftsRef.current = nextExcludes;
    profileExtDraftsRef.current = nextProfExts;
    setEmuDraft(next);
    setExcludeDrafts(nextExcludes);
    setProfileExtDrafts(nextProfExts);
    if (expand) setExpandedRetroArchProfiles((prev) => ({ ...prev, [newPlat.id]: true }));
    markEmuDirty(true);
  };

  const handleAddPlatformRow = () => {
    if (!emuDraftRef.current) return;
    const isRa = isRetroArchEmulator(emuDraftRef.current);
    appendPlatformRow(
      makeDefaultPlatform(
        emuDraftRef.current.id,
        '',
        isRa ? { profile_name: null, launch_args_template: '', file_extensions_json: '[]' } : undefined
      ),
      '',
      isRa
    );
  };

  const handleAddRetroArchCoreProfile = (core: RetroArchCoreInfo) => {
    if (!emuDraftRef.current) return;
    const extJson = JSON.stringify(core.file_extensions ?? []);
    appendPlatformRow(
      makeDefaultPlatform(emuDraftRef.current.id, core.platforms[0] ?? '', {
        profile_name: core.name,
        launch_args_template: core.default_args,
        file_extensions_json: extJson,
      }),
      formatExtensionsDraft(extJson),
      true
    );
    setCorePickerOpen(false);
    setCorePickerSearch('');
  };

  const handleChangePlatformCore = (plat: EmulatorPlatform, coreId: string) => {
    if (!emuDraftRef.current || coreId === 'saved-missing') return;
    if (coreId === 'custom') {
      updatePlatformDraft(plat.id, { profile_name: null }, true);
      return;
    }
    const core = retroArchCores.find((c) => c.id === coreId);
    if (!core) return;
    const extJson = JSON.stringify(core.file_extensions ?? []);
    const nextProfExts = { ...profileExtDraftsRef.current, [plat.id]: formatExtensionsDraft(extJson) };
    profileExtDraftsRef.current = nextProfExts;
    setProfileExtDrafts(nextProfExts);
    const curLower = plat.platform_name.trim().toLowerCase();
    const matches = curLower.length > 0 && core.platforms.some((p) => p.toLowerCase() === curLower);
    updatePlatformDraft(
      plat.id,
      {
        profile_name: core.name,
        launch_args_template: core.default_args,
        file_extensions_json: extJson,
        platform_name: matches ? plat.platform_name : (core.platforms[0] ?? plat.platform_name),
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
    excludeDraftsRef.current = omitKey(excludeDraftsRef.current, platId);
    profileExtDraftsRef.current = omitKey(profileExtDraftsRef.current, platId);
    setExcludeDrafts(excludeDraftsRef.current);
    setProfileExtDrafts(profileExtDraftsRef.current);
    setExpandedRetroArchProfiles((prev) => omitKey(prev, platId));
    markEmuDirty(true);
  };

  const pickRomFolderForPlatform = async (plat: EmulatorPlatform, mode: 'replace' | 'add', index = 0) => {
    if (!emuDraftRef.current) return;
    const targetEmuId = emuDraftRef.current.id;
    try {
      const label = plat.platform_name.trim() || plat.profile_name?.trim() || emuDraftRef.current.name || 'Emulator';
      const folder = await arcusApi.pickFolder(`Select ROM Folder for ${label}`);
      if (!folder || emuDraftRef.current?.id !== targetEmuId) return;
      const latestPlat = (emuDraftRef.current.platforms ?? []).find((p) => p.id === plat.id);
      if (!latestPlat) return;
      const current = parseJsonStringArray(latestPlat.rom_folders_json, true);
      if (mode === 'add') {
        if (current.some((f) => f.toLowerCase() === folder.toLowerCase())) return;
        updatePlatformDraft(plat.id, { rom_folders_json: JSON.stringify([...current, folder]) }, true);
      } else {
        const next = [...current];
        if (index < next.length) next[index] = folder;
        else next.push(folder);
        updatePlatformDraft(plat.id, { rom_folders_json: JSON.stringify(next) }, true);
      }
    } catch (err) {
      pushToast(`Folder picker failed: ${String(err)}`, 'error');
    }
  };

  const handleUpdateRomFolder = (plat: EmulatorPlatform, index: number, value: string) => {
    const latest = (emuDraftRef.current?.platforms ?? []).find((p) => p.id === plat.id) ?? plat;
    const next = [...parseJsonStringArray(latest.rom_folders_json, true)];
    next[index] = value;
    updatePlatformDraft(plat.id, { rom_folders_json: JSON.stringify(next) }, false);
  };

  const handleRemoveRomFolder = (plat: EmulatorPlatform, index: number) => {
    const latest = (emuDraftRef.current?.platforms ?? []).find((p) => p.id === plat.id) ?? plat;
    const next = parseJsonStringArray(latest.rom_folders_json, true).filter((_, i) => i !== index);
    updatePlatformDraft(plat.id, { rom_folders_json: JSON.stringify(next) }, true);
  };

  const handleSaveEmuDraft = async () => {
    clearAutoSaveTimer();
    const saved = await saveDraftDirect(currentSnapshot());
    if (saved && emuDraftRef.current?.id === saved.id && !emuDirtyRef.current) {
      applyDraftMaps(saved);
    }
  };

  const handleScanEmu = async () => {
    if (!emuDraftRef.current || isAnySyncRunning) return;
    setScanningEmuId(emuDraftRef.current.id);
    try {
      clearAutoSaveTimer();
      if (emuDirtyRef.current || inFlightSavePromiseRef.current !== null || queuedAutoSaveRef.current.size > 0) {
        await flushAutoSave();
        if (emuDirtyRef.current) return;
      }
      if (emuDraftRef.current?.id) await scanEmulatorRoms(emuDraftRef.current.id);
    } finally {
      setScanningEmuId(null);
    }
  };

  const handleDeleteEmu = async (emuId: string) => {
    if (savingEmuRef.current) return;
    queuedAutoSaveRef.current.delete(emuId);
    if (selectedEmuId === emuId) {
      clearAutoSaveTimer();
      emuDirtyRef.current = false;
      setEmuDirty(false);
    }
    await deleteEmulator(emuId);
    if (selectedEmuId === emuId) {
      const remaining = emulators.filter((e) => e.id !== emuId);
      setSelectedEmuId(remaining[0]?.id ?? null);
    }
  };

  useEffect(() => {
    if (activeSettingsTab !== 'emulators') return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || activeModal.type !== 'none' || removeConfirm !== null) return;
      if (corePickerOpen) {
        e.preventDefault();
        e.stopPropagation();
        setCorePickerOpen(false);
      } else if (presetDropdownOpen) {
        e.preventDefault();
        e.stopPropagation();
        setPresetDropdownOpen(false);
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [activeSettingsTab, activeModal.type, removeConfirm, corePickerOpen, presetDropdownOpen]);

  return (
    <>
      <TabHeader
        title="Emulators"
        description={`Powered by Playnite's emulator database (${presets.length || '100+'} presets). Pick a folder to scan for installed emulators, add from presets, or configure a custom emulator.`}
        actions={
          <>
            <button type="button" disabled={refreshingDefs} onClick={() => void handleRefreshEmulatorDefs()} className={CLS_BTN}>
              <RefreshCw className={`h-3.5 w-3.5 ${refreshingDefs ? 'animate-spin' : ''}`} />
              Refresh Emulator Database
            </button>
            <button type="button" onClick={() => void handleAddCustomEmulator()} className={CLS_BTN}>
              <Plus className="h-3.5 w-3.5 text-[#06C8C8]" />
              Add Custom Emulator
            </button>
          </>
        }
      />

      {detectedResults && detectedResults.length > 0 && (
        <section className="space-y-2 rounded-none border border-[#06C8C8]/40 bg-[#06C8C8]/10 p-3">
          <div className="flex items-center justify-between">
            <h3 className="text-[12px] font-semibold text-[#2DD4BF]">
              Detected Emulators ({detectedResults.length})
            </h3>
            <button type="button" onClick={() => setDetectedResults(null)} className="text-[11px] text-slate-400 hover:text-white">
              Dismiss
            </button>
          </div>
          {detectedResults.map((det) => (
            <div key={det.executable_path} className="flex items-center justify-between gap-3 rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1">
              <div className="min-w-0">
                <p className="text-[12px] font-semibold text-slate-100">
                  {det.name}{' '}
                  {det.installed_version && <span className="text-[10px] font-normal text-slate-400">v{det.installed_version}</span>}
                </p>
                <p className="truncate font-mono text-[10px] text-slate-500">{det.executable_path}</p>
              </div>
              <button
                type="button"
                disabled={Boolean(addingDetectedPaths[det.executable_path])}
                onClick={() => void handleAddDetectedEmulator(det)}
                className={`${CLS_BTN_PRIMARY} shrink-0 px-3`}
              >
                {addingDetectedPaths[det.executable_path] && <Loader2 className="h-3 w-3 animate-spin" />}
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
          className={`${CLS_BTN} bg-[#161B26] font-medium`}
        >
          <Plus className="h-3.5 w-3.5 text-[#06C8C8]" />
          Add Emulator from Playnite Presets ({presets.length})
          <ChevronRight className={`h-3.5 w-3.5 transition-transform ${presetDropdownOpen ? 'rotate-90' : ''}`} />
        </button>
        {presetDropdownOpen && (
          <div className="arcus-animate-in mt-2 rounded-none border border-white/12 bg-[#161B26] p-3 shadow-2xl">
            <input
              autoFocus
              value={presetSearch}
              onChange={(e) => setPresetSearch(e.target.value)}
              placeholder="Search emulators or platforms (e.g. PCSX2, Dolphin, SNES, RetroArch)..."
              className={`${CLS_INPUT} mb-2.5 w-full`}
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
                  <span className="truncate pl-4 text-[10px] text-slate-500">{p.platforms.slice(0, 3).join(', ')}</span>
                </button>
              ))}
              {filteredPresets.length === 0 && (
                <p className="py-4 text-center text-[12px] text-slate-500">No matching presets found.</p>
              )}
            </div>
          </div>
        )}
      </div>

      <datalist id="arcus-platform-suggestions">
        {platformSuggestions.map((plat) => (
          <option key={plat} value={plat} />
        ))}
      </datalist>

      {/* Master-Detail Emulator Editor */}
      <div className="grid grid-cols-1 gap-3 md:grid-cols-[232px_1fr]">
        {/* Left pane: emulator list + Auto-Detect underneath */}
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
                  window.setTimeout(() => presetPickerRef.current?.scrollIntoView({ behavior: 'smooth', block: 'start' }), 0);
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
                <div className="px-2 py-5 text-center text-[11px] text-slate-500">No emulators yet.</div>
              ) : (
                emulators.map((emu) => {
                  const isSelected = selectedEmuId === emu.id;
                  const platCount = emu.platforms?.length ?? 0;
                  const noun = isRetroArchEmulator(emu)
                    ? platCount === 1 ? 'profile' : 'profiles'
                    : platCount === 1 ? 'platform' : 'platforms';
                  return (
                    <button
                      key={emu.id}
                      type="button"
                      onClick={() => {
                        if (emu.id === selectedEmuId) return;
                        void flushAutoSave();
                        setSelectedEmuId(emu.id);
                      }}
                      className={`relative flex w-full flex-col gap-0.5 rounded-none px-2.5 py-2 text-left transition-colors ${
                        isSelected ? 'bg-[#06C8C8]/14 text-slate-100' : 'text-slate-300 hover:bg-white/[0.04] hover:text-white'
                      }`}
                    >
                      {isSelected && <span className="absolute top-1 bottom-1 left-0 w-[3px] rounded-none bg-[#06C8C8]" />}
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
                        <span>{platCount} {noun}</span>
                        {isSelected && emuDirty && <span className="font-medium text-[#2DD4BF]">• Unsaved</span>}
                      </div>
                    </button>
                  );
                })
              )}
            </div>
          </div>

          <button
            type="button"
            disabled={detectingEmus}
            onClick={() => void handleAutoDetectEmulators(true)}
            className={`${CLS_BTN_PRIMARY} w-full justify-center px-3 py-1.5`}
          >
            {detectingEmus ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Search className="h-3.5 w-3.5" />}
            Auto-Detect
          </button>
        </div>

        {/* Right pane: emulator configuration editor */}
        {emulators.length === 0 ? (
          <div className="self-start rounded-none border border-dashed border-white/10 p-6 text-center text-[12px] text-slate-500">
            No emulators configured yet. Click <span className="font-medium text-slate-300">+ Add</span> inside the list header, <span className="font-medium text-slate-300">Auto-Detect</span> underneath it, or <span className="font-medium text-slate-300">Add Custom Emulator</span> above.
          </div>
        ) : emuDraft ? (
          <SectionCard className="space-y-3.5">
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
                <button type="button" onClick={handleResetEmuToPreset} className={`${CLS_BTN} px-2 text-[11px]`}>
                  <RotateCcw className="h-3 w-3 text-[#06C8C8]" />
                  Reset to Preset Defaults
                </button>
              )}
            </div>

            <div className="space-y-2.5">
              <Field label="Name">
                <input
                  value={emuDraft.name}
                  onChange={(e) => updateEmuDraft({ name: e.target.value })}
                  placeholder="Emulator name"
                  className={`${CLS_INPUT} w-full`}
                />
              </Field>
              <PathField
                label="Executable"
                value={emuDraft.executable_path}
                placeholder="Path to emulator executable (.exe)"
                onChange={(v) => updateEmuDraft({ executable_path: v })}
                onBrowse={() => void pickDraftPath('exe')}
              />
              <PathField
                label="Working Directory"
                meta="defaults to executable folder"
                value={emuDraft.working_dir ?? ''}
                placeholder="Leave blank to use executable folder"
                onChange={(v) => updateEmuDraft({ working_dir: v || null })}
                onBrowse={() => void pickDraftPath('dir')}
              />
              <Field
                label="Arguments"
                hint={
                  selectedIsRetroArch ? (
                    'Fallback default — per-profile Core Arguments below override this when configured.'
                  ) : (
                    <>
                      Placeholders: <code className="text-slate-400">{'{rom_path}'}</code> /{' '}
                      <code className="text-slate-400">{'{ImagePath}'}</code>,{' '}
                      <code className="text-slate-400">{'{rom_dir}'}</code>,{' '}
                      <code className="text-slate-400">{'{rom_name}'}</code> /{' '}
                      <code className="text-slate-400">{'{ImageNameNoExt}'}</code>,{' '}
                      <code className="text-slate-400">{'{EmulatorDir}'}</code>
                    </>
                  )
                }
              >
                <input
                  value={emuDraft.launch_args_template}
                  onChange={(e) => updateEmuDraft({ launch_args_template: e.target.value })}
                  placeholder='"{rom_path}"'
                  className={`${CLS_INPUT_MONO} w-full`}
                />
              </Field>
              <Field
                label="Supported File Types"
                hint={
                  selectedIsRetroArch ? (
                    'Fallback default — per-profile File Types below override this when configured.'
                  ) : (
                    <>
                      Comma-separated extensions (saved normalized as dotted lowercase list, e.g. <code>.iso</code>, <code>.chd</code>).
                    </>
                  )
                }
              >
                <input
                  value={extensionsDraft}
                  onChange={(e) => {
                    extensionsDraftRef.current = e.target.value;
                    setExtensionsDraft(e.target.value);
                    markEmuDirty(false);
                  }}
                  placeholder="iso, chd, zso, bin, cue"
                  className={`${CLS_INPUT_MONO} w-full`}
                />
              </Field>
            </div>

            {/* Platforms / RetroArch Core Profiles & ROM Folders */}
            <div className="space-y-2.5 border-t border-white/[0.06] pt-3">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div>
                  <h3 className="text-[12px] font-semibold text-slate-100">
                    {selectedIsRetroArch ? 'RetroArch Core Profiles & ROM Folders' : 'Platforms & ROM Folders'}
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
                        className={`${CLS_BTN} px-2 text-[11px] font-medium`}
                      >
                        Expand All
                      </button>
                      <button
                        type="button"
                        onClick={() => setExpandedRetroArchProfiles({})}
                        className={`${CLS_BTN} px-2 text-[11px] font-medium`}
                      >
                        Collapse All
                      </button>
                    </>
                  )}
                  {selectedIsRetroArch && (
                    <button
                      type="button"
                      onClick={() => setCorePickerOpen((o) => !o)}
                      className={`${CLS_BTN_PRIMARY} text-[11px]`}
                    >
                      <Plus className="h-3 w-3" />
                      Add Core Profile
                    </button>
                  )}
                  <button type="button" onClick={handleAddPlatformRow} className={`${CLS_BTN} px-2 text-[11px] font-medium`}>
                    <Plus className="h-3 w-3 text-[#06C8C8]" />
                    {selectedIsRetroArch ? 'Custom Profile' : 'Add Platform'}
                  </button>
                </div>
              </div>

              {!selectedIsRetroArch &&
                /rpcs3|vita3k|shadps4/i.test(`${emuDraft.preset_id ?? ''} ${emuDraft.name} ${emuDraft.executable_path}`) && (
                  <div className="rounded-none border border-[#06C8C8]/30 bg-[#06C8C8]/10 px-3 py-2 text-[11px] leading-relaxed text-[#2DD4BF]">
                    <strong>Digital Game Scanning:</strong> For RPCS3, Vita3K, and shadPS4, Arcus scans digital games strictly via <code className="font-mono">PARAM.SFO</code> playable categories, automatically skipping updates, DLC, and stray <code className="font-mono">.bin</code> files.
                  </div>
                )}

              {selectedIsRetroArch && corePickerOpen && (
                <div className="arcus-animate-in space-y-2 rounded-none border border-[#06C8C8]/30 bg-[#0E1015] p-2.5">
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
                              <span className="truncate text-[12px] font-medium text-slate-100">{core.name}</span>
                              {core.installed && (
                                <span className="shrink-0 rounded-none border border-[#06C8C8]/40 bg-[#06C8C8]/14 px-1.5 py-0.5 text-[9px] font-semibold text-[#2DD4BF]">
                                  Installed
                                </span>
                              )}
                            </div>
                            <p className="truncate text-[10px] text-slate-400">{core.platforms.join(', ')}</p>
                          </div>
                          <span className="shrink-0 font-mono text-[10px] text-slate-500">{core.core_file}</span>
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
                    const validCount = romFolders.filter((f) => f.trim().length > 0).length;
                    const matchedCore = selectedIsRetroArch ? findMatchingRetroArchCore(plat, retroArchCores) : null;
                    const coreSelectValue = matchedCore ? matchedCore.id : plat.profile_name ? 'saved-missing' : 'custom';
                    const listId = `arcus-core-platforms-${plat.id}`;
                    const corePlatformOptions = matchedCore
                      ? [...matchedCore.platforms, ...platformSuggestions.filter((s) => !matchedCore.platforms.some((cp) => cp.toLowerCase() === s.toLowerCase()))]
                      : platformSuggestions;
                    const isExpanded = !selectedIsRetroArch || Boolean(expandedRetroArchProfiles[plat.id]);

                    return (
                      <div key={plat.id} className="rounded-none border border-white/[0.08] bg-[#0E1015]">
                        {selectedIsRetroArch && (
                          <div className="flex items-center justify-between gap-2 px-2.5 py-2 hover:bg-white/[0.03]">
                            <button
                              type="button"
                              onClick={() => setExpandedRetroArchProfiles((prev) => ({ ...prev, [plat.id]: !prev[plat.id] }))}
                              className="flex min-w-0 flex-1 items-center gap-2 text-left"
                            >
                              {isExpanded ? (
                                <ChevronDown className="h-3.5 w-3.5 shrink-0 text-[#06C8C8]" />
                              ) : (
                                <ChevronRight className="h-3.5 w-3.5 shrink-0 text-slate-400" />
                              )}
                              <span className="truncate text-[12px] font-semibold text-slate-100">
                                {matchedCore?.name || plat.profile_name || plat.platform_name || 'Core Profile'}
                              </span>
                              {plat.platform_name && (
                                <span className="shrink-0 rounded-none border border-white/10 bg-[#161B26] px-1.5 py-0.5 text-[10px] text-slate-300">
                                  {plat.platform_name}
                                </span>
                              )}
                              <span className="truncate text-[10px] text-slate-500">
                                {validCount} {validCount === 1 ? 'folder' : 'folders'}
                              </span>
                            </button>
                            <InlineConfirmActions
                              label={<Trash2 className="h-3.5 w-3.5" />}
                              buttonClassName="border-rose-500/30 bg-rose-500/10 p-1 text-rose-300 hover:bg-rose-500/20"
                              onConfirm={() => handleRemovePlatformRow(plat.id)}
                            />
                          </div>
                        )}

                        {isExpanded && (
                          <div className={`space-y-2.5 p-2.5 ${selectedIsRetroArch ? 'border-t border-white/[0.06]' : ''}`}>
                            {selectedIsRetroArch ? (
                              <>
                                <Field label="Core / Profile">
                                  <select
                                    value={coreSelectValue}
                                    onChange={(e) => handleChangePlatformCore(plat, e.target.value)}
                                    className={`${CLS_INPUT_CARD} w-full`}
                                  >
                                    {plat.profile_name && !matchedCore && (
                                      <option value="saved-missing">{plat.profile_name} (not detected)</option>
                                    )}
                                    {retroArchCores.map((core) => (
                                      <option key={core.id} value={core.id}>
                                        {core.name}{core.installed ? ' (Installed)' : ''}
                                      </option>
                                    ))}
                                    <option value="custom">Custom</option>
                                  </select>
                                </Field>

                                <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                                  <Field label="Platform Name">
                                    <input
                                      list={listId}
                                      value={plat.platform_name}
                                      onChange={(e) => updatePlatformDraft(plat.id, { platform_name: e.target.value })}
                                      placeholder={matchedCore?.platforms[0] ?? 'e.g. Sega Genesis, Game Boy Advance'}
                                      className={`${CLS_INPUT_CARD} w-full`}
                                    />
                                    <datalist id={listId}>
                                      {corePlatformOptions.map((opt) => (
                                        <option key={opt} value={opt} />
                                      ))}
                                    </datalist>
                                  </Field>
                                  <Field label="File Types (Profile)">
                                    <input
                                      value={profileExtDrafts[plat.id] ?? formatExtensionsDraft(plat.file_extensions_json)}
                                      onChange={(e) => {
                                        const next = { ...profileExtDraftsRef.current, [plat.id]: e.target.value };
                                        profileExtDraftsRef.current = next;
                                        setProfileExtDrafts(next);
                                        markEmuDirty(false);
                                      }}
                                      placeholder="gba, zip, 7z"
                                      className={`${CLS_INPUT_CARD_MONO} w-full`}
                                    />
                                  </Field>
                                </div>

                                <Field label="Core Arguments">
                                  <input
                                    value={plat.launch_args_template ?? ''}
                                    onChange={(e) => updatePlatformDraft(plat.id, { launch_args_template: e.target.value })}
                                    placeholder='-L ".\cores\mgba_libretro.dll" "{rom_path}"'
                                    className={`${CLS_INPUT_CARD_MONO} w-full`}
                                  />
                                </Field>
                              </>
                            ) : (
                              <div className="flex items-end gap-2">
                                <label className="min-w-0 flex-1">
                                  <span className={CLS_LABEL}>Platform Name</span>
                                  <input
                                    list="arcus-platform-suggestions"
                                    value={plat.platform_name}
                                    onChange={(e) => updatePlatformDraft(plat.id, { platform_name: e.target.value })}
                                    placeholder="e.g. PlayStation 2, GameCube, SNES"
                                    className={`${CLS_INPUT_CARD} w-full`}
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

                            <RomFoldersEditor
                              plat={plat}
                              romFolders={romFolders}
                              onUpdate={(idx, val) => handleUpdateRomFolder(plat, idx, val)}
                              onBrowse={(idx) => void pickRomFolderForPlatform(plat, 'replace', idx)}
                              onAdd={() => void pickRomFolderForPlatform(plat, 'add')}
                              onRemove={(idx) => handleRemoveRomFolder(plat, idx)}
                            />

                            <div className="flex flex-wrap items-center gap-x-4 gap-y-1.5 pt-0.5">
                              {(
                                [
                                  ['scan_subfolders', 'Scan Subfolders'],
                                  ['group_multi_disc', 'Group Multi-Disc Games'],
                                ] as const
                              ).map(([field, label]) => (
                                <label key={field} className="inline-flex cursor-pointer items-center gap-2 text-[11px] text-slate-200">
                                  <input
                                    type="checkbox"
                                    checked={plat[field]}
                                    onChange={(e) => updatePlatformDraft(plat.id, { [field]: e.target.checked }, true)}
                                    className="h-3.5 w-3.5 accent-[#06C8C8]"
                                  />
                                  {label}
                                </label>
                              ))}
                            </div>

                            <Field label="Exclude Patterns">
                              <input
                                value={excludeDrafts[plat.id] ?? ''}
                                onChange={(e) => {
                                  const next = { ...excludeDraftsRef.current, [plat.id]: e.target.value };
                                  excludeDraftsRef.current = next;
                                  setExcludeDrafts(next);
                                  markEmuDirty(false);
                                }}
                                placeholder="*BIOS*, *.sav"
                                className={`${CLS_INPUT_CARD_MONO} w-full`}
                              />
                            </Field>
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
                      : 'cursor-default border border-white/10 bg-white/[0.04] text-slate-400'
                  }`}
                >
                  {savingEmu ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Check className="h-3.5 w-3.5" />}
                  {savingEmu ? 'Saving…' : emuDirty ? 'Save Changes' : 'Saved'}
                </button>
                <button
                  type="button"
                  disabled={scanningEmuId === emuDraft.id || savingEmu || isAnySyncRunning}
                  onClick={() => void handleScanEmu()}
                  className="inline-flex items-center gap-1.5 rounded-none border border-[#06C8C8]/40 bg-[#06C8C8]/12 px-3 py-1 text-[12px] font-medium text-[#2DD4BF] hover:bg-[#06C8C8]/20 disabled:opacity-50"
                >
                  <RefreshCw className={`h-3.5 w-3.5 ${scanningEmuId === emuDraft.id ? 'animate-spin' : ''}`} />
                  Scan ROMs Now
                </button>
              </div>

              <InlineConfirmActions
                label="Delete Emulator"
                confirmLabel="Confirm Delete"
                icon={<Trash2 className="h-3.5 w-3.5" />}
                disabled={savingEmu}
                onConfirm={() => handleDeleteEmu(emuDraft.id)}
              />
            </div>
          </SectionCard>
        ) : (
          <div className="rounded-none border border-dashed border-white/10 p-6 text-center text-[12px] text-slate-500">
            Select an emulator from the list to edit its configuration.
          </div>
        )}
      </div>
    </>
  );
}
