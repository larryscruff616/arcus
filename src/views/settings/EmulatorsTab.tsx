import { type ReactNode, useEffect, useMemo, useRef, useState } from 'react';
import {
  Check, ChevronDown, ChevronRight, Cpu, FolderOpen, Loader2,
  Plus, RefreshCw, RotateCcw, Search, Trash2, X,
} from 'lucide-react';
import { InlineConfirmActions, SectionCard } from '../../components/ui/SettingsPrimitives';
import { useArcus } from '../../store/ArcusStore';
import { arcusApi } from '../../lib/api';
import type { DetectedEmulator, Emulator, EmulatorPlatform, EmulatorPreset, RetroArchCoreInfo } from '../../types/arcus';
import {
  CLS_BTN, CLS_BTN_ACCENT, CLS_BTN_PRIMARY, CLS_INPUT, CLS_INPUT_CARD, CLS_INPUT_CARD_MONO,
  CLS_INPUT_MONO, CLS_LABEL, isSyncActive, omitKey, SearchInput, TabHeader, useTabEscape,
} from './shared';
import {
  cloneEmulatorDraft, collectPlatformSuggestions, findMatchingRetroArchCore, formatExtensionsDraft,
  isRetroArchEmulator, normalizeExtensionsInput, parseExcludePatternsInput, parseJsonStringArray,
  type EmulatorsTabProps,
} from './types';

interface DraftSnapshot {
  draft: Emulator;
  extsDraft: string;
  exclsDraft: Record<string, string>;
  profExtDrafts: Record<string, string>;
}

const byName = <T extends { name: string }>(a: T, b: T) => a.name.localeCompare(b.name, undefined, { sensitivity: 'base' });
const RA_DIGITAL_RE = /rpcs3|vita3k|shadps4/i;
const EMPTY_SNAP: DraftSnapshot = { draft: null as unknown as Emulator, extsDraft: '', exclsDraft: {}, profExtDrafts: {} };
const stripExts = (exts?: string[] | null) => (exts ?? []).map((e) => e.trim().replace(/^\.+/, '').toLowerCase()).filter(Boolean).join(', ');

function buildDraftSnapshot(emu: Emulator): DraftSnapshot {
  const exclsDraft: Record<string, string> = {};
  const profExtDrafts: Record<string, string> = {};
  for (const p of emu.platforms ?? []) {
    exclsDraft[p.id] = parseJsonStringArray(p.exclude_patterns_json).join(', ');
    profExtDrafts[p.id] = formatExtensionsDraft(p.file_extensions_json);
  }
  return { draft: cloneEmulatorDraft(emu), extsDraft: formatExtensionsDraft(emu.file_extensions_json), exclsDraft, profExtDrafts };
}

function makeDefaultPlatform(emulatorId: string, platformName: string, overrides?: Partial<EmulatorPlatform>): EmulatorPlatform {
  return {
    id: overrides?.id ?? `plat-${emulatorId}-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
    emulator_id: emulatorId, platform_name: platformName, rom_folders_json: '[]',
    scan_subfolders: false, group_multi_disc: true, exclude_patterns_json: '[]', ...overrides,
  };
}

function buildFinalEmulator({ draft, extsDraft, exclsDraft, profExtDrafts }: DraftSnapshot): Emulator {
  const isRa = isRetroArchEmulator(draft);
  const platforms = (draft.platforms ?? []).map((p) => {
    const cleanedFolders = parseJsonStringArray(p.rom_folders_json).map((f) => f.trim()).filter(Boolean);
    const hasExtDraft = p.id in profExtDrafts;
    const normExt = normalizeExtensionsInput(hasExtDraft ? profExtDrafts[p.id] : formatExtensionsDraft(p.file_extensions_json));
    return {
      ...p, emulator_id: draft.id, platform_name: p.platform_name.trim(),
      rom_folders_json: JSON.stringify(cleanedFolders),
      exclude_patterns_json: JSON.stringify(parseExcludePatternsInput(exclsDraft[p.id] ?? '')),
      profile_name: p.profile_name?.trim() || null,
      launch_args_template: p.launch_args_template != null ? p.launch_args_template : null,
      file_extensions_json: isRa ? JSON.stringify(normExt) : hasExtDraft ? (normExt.length ? JSON.stringify(normExt) : null) : (p.file_extensions_json ?? null),
    };
  });
  return {
    ...draft, name: draft.name.trim() || 'Custom Emulator', executable_path: draft.executable_path.trim(),
    working_dir: draft.working_dir?.trim() || null, launch_args_template: draft.launch_args_template || '"{rom_path}"',
    file_extensions_json: JSON.stringify(normalizeExtensionsInput(extsDraft)), platforms,
  };
}

function Field({ label, hint, meta, children }: { label: string; hint?: ReactNode; meta?: ReactNode; children: ReactNode }) {
  return (
    <div className="min-w-0">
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
  label, meta, value, placeholder, onChange, onBrowse,
}: {
  label: string; meta?: string; value: string; placeholder: string; onChange: (v: string) => void; onBrowse: () => void;
}) {
  return (
    <Field label={label} meta={meta}>
      <div className="flex min-w-0 gap-2">
        <input value={value} onChange={(e) => onChange(e.target.value)} placeholder={placeholder} className={`${CLS_INPUT_MONO} min-w-0 flex-1`} />
        <button type="button" onClick={onBrowse} className={`${CLS_BTN} shrink-0`}>Browse</button>
      </div>
    </Field>
  );
}

function RomFoldersEditor({
  platId, romFolders, onUpdate, onBrowse, onAdd, onRemove,
}: {
  platId: string; romFolders: string[]; onUpdate: (idx: number, v: string) => void;
  onBrowse: (idx: number) => void; onAdd: () => void; onRemove: (idx: number) => void;
}) {
  const rows = romFolders.length === 0 ? [''] : romFolders;
  return (
    <div className="min-w-0 space-y-1.5">
      <span className={CLS_LABEL}>ROM Folders ({romFolders.length})</span>
      <div className="space-y-1.5">
        {rows.map((folder, idx) => (
          <div key={`${platId}-folder-${idx}`} className="flex min-w-0 gap-2">
            <input value={folder} onChange={(e) => onUpdate(idx, e.target.value)} placeholder="Paste or browse ROM folder path..." className={`${CLS_INPUT_CARD_MONO} min-w-0 flex-1`} />
            <button type="button" onClick={() => onBrowse(idx)} className={`${CLS_BTN} shrink-0`}>Browse</button>
            {romFolders.length >= 1 && (
              <button type="button" onClick={() => onRemove(idx)} className="shrink-0 rounded-none border border-white/10 bg-[#161B26] px-1.5 text-slate-400 hover:border-rose-500/40 hover:text-rose-300" title="Remove folder">
                <X className="h-3.5 w-3.5" />
              </button>
            )}
          </div>
        ))}
      </div>
      {romFolders.length >= 1 && (
        <button type="button" onClick={onAdd} className="inline-flex items-center gap-1 rounded-none border border-white/12 bg-[#161B26] px-2 py-0.5 text-[10px] font-medium text-slate-200 hover:border-[#06C8C8]/50">
          <FolderOpen className="h-3 w-3 text-[#06C8C8]" />+ Add Another Folder
        </button>
      )}
    </div>
  );
}

function DetectedEmulatorsBanner({
  results, addingPaths, onDismiss, onAdd,
}: {
  results: DetectedEmulator[]; addingPaths: Record<string, boolean>; onDismiss: () => void; onAdd: (d: DetectedEmulator) => void;
}) {
  return (
    <section className="space-y-2 rounded-none border border-[#06C8C8]/40 bg-[#06C8C8]/10 p-3">
      <div className="flex items-center justify-between">
        <h3 className="text-[12px] font-semibold text-[#2DD4BF]">Detected Emulators ({results.length})</h3>
        <button type="button" onClick={onDismiss} className="text-[11px] text-slate-400 hover:text-white">Dismiss</button>
      </div>
      {results.map((det) => (
        <div key={det.executable_path} className="flex items-center justify-between gap-3 rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1">
          <div className="min-w-0">
            <p className="text-[12px] font-semibold text-slate-100">
              {det.name} {det.installed_version && <span className="text-[10px] font-normal text-slate-400">v{det.installed_version}</span>}
            </p>
            <p className="truncate font-mono text-[10px] text-slate-500">{det.executable_path}</p>
          </div>
          <button type="button" disabled={Boolean(addingPaths[det.executable_path])} onClick={() => onAdd(det)} className={`${CLS_BTN_PRIMARY} shrink-0 px-3`}>
            {addingPaths[det.executable_path] && <Loader2 className="h-3 w-3 animate-spin" />}
            {addingPaths[det.executable_path] ? 'Adding…' : 'Add'}
          </button>
        </div>
      ))}
    </section>
  );
}

function EmulatorListPane({
  emulators, selectedEmuId, emuDraftName, emuDirty, detectingEmus, onOpenPresetPicker, onSelect, onAutoDetect,
}: {
  emulators: Emulator[]; selectedEmuId: string | null; emuDraftName: string | null;
  emuDirty: boolean; detectingEmus: boolean; onOpenPresetPicker: () => void;
  onSelect: (id: string) => void; onAutoDetect: () => void;
}) {
  return (
    <div className="flex flex-col gap-2 self-start">
      <div className="flex flex-col rounded-none border border-white/[0.08] bg-[#161B26]">
        <div className="flex items-center justify-between border-b border-white/[0.06] px-2.5 py-2">
          <span className="text-[10px] font-semibold tracking-wider text-slate-400 uppercase">Configured ({emulators.length})</span>
          <button type="button" onClick={onOpenPresetPicker} className="inline-flex items-center gap-1 rounded-none border border-[#06C8C8]/40 bg-[#06C8C8]/12 px-2 py-0.5 text-[11px] font-semibold text-[#2DD4BF] hover:bg-[#06C8C8]/20" title="Add emulator from Playnite presets">
            <Plus className="h-3 w-3" />Add
          </button>
        </div>
        <div className="max-h-[min(36rem,60vh)] space-y-0.5 overflow-y-auto p-1.5">
          {emulators.length === 0 ? (
            <div className="px-2 py-5 text-center text-[11px] text-slate-500">No emulators yet.</div>
          ) : emulators.map((emu) => {
            const isSelected = selectedEmuId === emu.id;
            const n = emu.platforms?.length ?? 0;
            const noun = isRetroArchEmulator(emu) ? (n === 1 ? 'profile' : 'profiles') : (n === 1 ? 'platform' : 'platforms');
            return (
              <button
                key={emu.id}
                type="button"
                onClick={() => onSelect(emu.id)}
                className={`relative flex w-full flex-col gap-0.5 rounded-none px-2.5 py-2 text-left transition-colors ${isSelected ? 'bg-[#06C8C8]/14 text-slate-100' : 'text-slate-300 hover:bg-white/[0.04] hover:text-white'}`}
              >
                {isSelected && <span className="absolute top-1 bottom-1 left-0 w-[3px] rounded-none bg-[#06C8C8]" />}
                <div className="flex items-center justify-between gap-1.5">
                  <span className="truncate text-[12px] font-semibold">{isSelected && emuDraftName ? emuDraftName : emu.name}</span>
                  {emu.installed_version && <span className="shrink-0 rounded-none bg-white/[0.06] px-1.5 py-0.5 text-[9px] text-slate-400">v{emu.installed_version}</span>}
                </div>
                <div className="flex items-center gap-1.5 text-[10px] text-slate-500">
                  <span>{n} {noun}</span>
                  {isSelected && emuDirty && <span className="font-medium text-[#2DD4BF]">• Unsaved</span>}
                </div>
              </button>
            );
          })}
        </div>
      </div>

      {/* Auto-Detect stays directly underneath the emulator list box */}
      <button type="button" disabled={detectingEmus} onClick={onAutoDetect} className={`${CLS_BTN_PRIMARY} w-full justify-center px-3 py-1.5`}>
        {detectingEmus ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Search className="h-3.5 w-3.5" />}
        Auto-Detect
      </button>
    </div>
  );
}

function RetroArchCorePicker({
  search, onSearch, loading, hasExePath, totalCores, filteredCores, onPick, onClose,
}: {
  search: string; onSearch: (v: string) => void; loading: boolean; hasExePath: boolean; totalCores: number;
  filteredCores: RetroArchCoreInfo[]; onPick: (core: RetroArchCoreInfo) => void; onClose: () => void;
}) {
  const emptyMsg = !hasExePath
    ? 'Set the RetroArch executable path above to detect your installed cores.'
    : totalCores === 0
      ? "No installed RetroArch cores found in the cores folder. Download cores in RetroArch's Online Updater or add a Custom Profile."
      : 'No matching installed cores found.';

  return (
    <div className="arcus-animate-in min-w-0 space-y-2 overflow-hidden rounded-none border border-[#06C8C8]/30 bg-[#0E1015] p-2.5">
      <div className="flex min-w-0 items-center gap-2">
        <SearchInput
          autoFocus
          value={search}
          onChange={onSearch}
          placeholder="Search installed cores or platforms (e.g. mGBA, Genesis, SNES, PS1)..."
          className="min-w-0 flex-1 bg-[#161B26]"
          inputClassName="text-[11px]"
        />
        <button type="button" onClick={onClose} className="shrink-0 rounded-none border border-white/10 bg-[#161B26] p-1 text-slate-400 hover:text-white" title="Close core picker">
          <X className="h-3.5 w-3.5" />
        </button>
      </div>
      <div className="max-h-56 min-w-0 space-y-1 overflow-x-hidden overflow-y-auto pr-0.5">
        {loading ? (
          <div className="flex items-center justify-center gap-2 py-4 text-[11px] text-slate-400">
            <Loader2 className="h-3.5 w-3.5 animate-spin text-[#06C8C8]" />Loading RetroArch cores…
          </div>
        ) : filteredCores.length === 0 ? (
          <p className="py-4 text-center text-[11px] text-slate-500">{emptyMsg}</p>
        ) : filteredCores.map((core) => (
          <button
            key={core.id}
            type="button"
            onClick={() => onPick(core)}
            className="flex w-full min-w-0 items-center justify-between gap-2 rounded-none border border-transparent px-2.5 py-1.5 text-left transition-colors hover:border-[#06C8C8]/30 hover:bg-white/[0.05]"
          >
            <div className="min-w-0 flex-1">
              <div className="truncate text-[12px] font-medium text-slate-100">{core.name}</div>
              <p className="truncate text-[10px] text-slate-400">{core.platforms.join(', ')}</p>
            </div>
            <span className="max-w-[45%] shrink-0 truncate font-mono text-[10px] text-slate-500">{core.core_file}</span>
          </button>
        ))}
      </div>
    </div>
  );
}

function PlatformProfileCard({
  plat, isRa, isExpanded, installedCores, allCores, loadingCores, platformSuggestions, extDraft, excludeDraft,
  onToggleExpand, onChangeCore, onUpdatePlat, onChangeExt, onChangeExclude,
  onUpdateFolder, onBrowseFolder, onAddFolder, onRemoveFolder, onRemove,
}: {
  plat: EmulatorPlatform; isRa: boolean; isExpanded: boolean;
  installedCores: RetroArchCoreInfo[]; allCores: RetroArchCoreInfo[]; loadingCores: boolean;
  platformSuggestions: string[]; extDraft: string; excludeDraft: string;
  onToggleExpand: () => void; onChangeCore: (coreId: string) => void;
  onUpdatePlat: (patch: Partial<EmulatorPlatform>, immediate?: boolean) => void;
  onChangeExt: (v: string) => void; onChangeExclude: (v: string) => void;
  onUpdateFolder: (idx: number, v: string) => void; onBrowseFolder: (idx: number) => void;
  onAddFolder: () => void; onRemoveFolder: (idx: number) => void; onRemove: () => void;
}) {
  const romFolders = parseJsonStringArray(plat.rom_folders_json, true);
  const validCount = romFolders.filter((f) => f.trim().length > 0).length;
  const matchedInstalled = isRa ? findMatchingRetroArchCore(plat, installedCores) : null;
  const matchedKnown = matchedInstalled ?? (isRa ? findMatchingRetroArchCore(plat, allCores) : null);
  const coreSelectValue = matchedInstalled ? matchedInstalled.id : plat.profile_name || matchedKnown ? 'saved-missing' : 'custom';
  const listId = `arcus-core-platforms-${plat.id}`;
  const corePlatformOptions = matchedKnown
    ? [...matchedKnown.platforms, ...platformSuggestions.filter((s) => !matchedKnown.platforms.some((cp) => cp.toLowerCase() === s.toLowerCase()))]
    : platformSuggestions;

  return (
    <div className="min-w-0 rounded-none border border-white/[0.08] bg-[#0E1015]">
      {isRa && (
        <div className="flex min-w-0 items-center justify-between gap-2 px-2.5 py-2 hover:bg-white/[0.03]">
          <button type="button" onClick={onToggleExpand} className="flex min-w-0 flex-1 items-center gap-2 text-left">
            {isExpanded ? <ChevronDown className="h-3.5 w-3.5 shrink-0 text-[#06C8C8]" /> : <ChevronRight className="h-3.5 w-3.5 shrink-0 text-slate-400" />}
            <span className="truncate text-[12px] font-semibold text-slate-100">{matchedKnown?.name || plat.profile_name || plat.platform_name || 'Core Profile'}</span>
            {plat.platform_name && <span className="max-w-[40%] shrink-0 truncate rounded-none border border-white/10 bg-[#161B26] px-1.5 py-0.5 text-[10px] text-slate-300">{plat.platform_name}</span>}
            <span className="truncate text-[10px] text-slate-500">{validCount} {validCount === 1 ? 'folder' : 'folders'}</span>
          </button>
          <InlineConfirmActions label={<Trash2 className="h-3.5 w-3.5" />} buttonClassName="border-rose-500/30 bg-rose-500/10 p-1 text-rose-300 hover:bg-rose-500/20" onConfirm={onRemove} />
        </div>
      )}

      {isExpanded && (
        <div className={`min-w-0 space-y-2.5 p-2.5 ${isRa ? 'border-t border-white/[0.06]' : ''}`}>
          {isRa ? (
            <>
              <Field label="Core / Profile">
                <select value={coreSelectValue} onChange={(e) => onChangeCore(e.target.value)} className={`${CLS_INPUT_CARD} w-full`}>
                  {!matchedInstalled && (plat.profile_name || matchedKnown) && (
                    <option value="saved-missing">{plat.profile_name || matchedKnown?.name} {loadingCores ? '(loading…)' : '(not installed)'}</option>
                  )}
                  {installedCores.map((core) => <option key={core.id} value={core.id}>{core.name}</option>)}
                  <option value="custom">Custom</option>
                </select>
              </Field>
              <div className="grid min-w-0 grid-cols-1 gap-2 sm:grid-cols-2">
                <Field label="Platform Name">
                  <input list={listId} value={plat.platform_name} onChange={(e) => onUpdatePlat({ platform_name: e.target.value })} placeholder={matchedKnown?.platforms[0] ?? 'e.g. Sega Genesis, Game Boy Advance'} className={`${CLS_INPUT_CARD} w-full`} />
                  <datalist id={listId}>{corePlatformOptions.map((opt) => <option key={opt} value={opt} />)}</datalist>
                </Field>
                <Field label="File Types (Profile)">
                  <input value={extDraft} onChange={(e) => onChangeExt(e.target.value)} placeholder="gba, zip, 7z" className={`${CLS_INPUT_CARD_MONO} w-full`} />
                </Field>
              </div>
              <Field label="Core Arguments">
                <input value={plat.launch_args_template ?? ''} onChange={(e) => onUpdatePlat({ launch_args_template: e.target.value })} placeholder='-L ".\cores\mgba_libretro.dll" "{rom_path}"' className={`${CLS_INPUT_CARD_MONO} w-full`} />
              </Field>
            </>
          ) : (
            <div className="flex items-end gap-2">
              <label className="min-w-0 flex-1">
                <span className={CLS_LABEL}>Platform Name</span>
                <input list="arcus-platform-suggestions" value={plat.platform_name} onChange={(e) => onUpdatePlat({ platform_name: e.target.value })} placeholder="e.g. PlayStation 2, GameCube, SNES" className={`${CLS_INPUT_CARD} w-full`} />
              </label>
              <button type="button" onClick={onRemove} className="shrink-0 rounded-none border border-rose-500/30 bg-rose-500/10 p-1.5 text-rose-300 hover:bg-rose-500/20" title="Remove platform">
                <Trash2 className="h-3.5 w-3.5" />
              </button>
            </div>
          )}

          <RomFoldersEditor platId={plat.id} romFolders={romFolders} onUpdate={onUpdateFolder} onBrowse={onBrowseFolder} onAdd={onAddFolder} onRemove={onRemoveFolder} />

          <div className="flex flex-wrap items-center gap-x-4 gap-y-1.5 pt-0.5">
            {([['scan_subfolders', 'Scan Subfolders'], ['group_multi_disc', 'Group Multi-Disc Games']] as const).map(([field, label]) => (
              <label key={field} className="inline-flex cursor-pointer items-center gap-2 text-[11px] text-slate-200">
                <input type="checkbox" checked={plat[field]} onChange={(e) => onUpdatePlat({ [field]: e.target.checked }, true)} className="h-3.5 w-3.5 accent-[#06C8C8]" />
                {label}
              </label>
            ))}
          </div>

          <Field label="Exclude Patterns">
            <input value={excludeDraft} onChange={(e) => onChangeExclude(e.target.value)} placeholder="*BIOS*, *.sav" className={`${CLS_INPUT_CARD_MONO} w-full`} />
          </Field>
        </div>
      )}
    </div>
  );
}

export function EmulatorsTab({ onRegisterFlush, onRegisterCancelTimer, onRegisterAfterRestore }: EmulatorsTabProps) {
  const {
    settings, syncStatus, emulators, saveEmulator, deleteEmulator,
    scanEmulatorRoms, activeSettingsTab, activeModal, removeConfirm, pushToast,
  } = useArcus();

  const isAnySyncRunning = isSyncActive(syncStatus);
  const [presets, setPresets] = useState<EmulatorPreset[]>([]);
  const [presetSearch, setPresetSearch] = useState('');
  const [presetDropdownOpen, setPresetDropdownOpen] = useState(false);
  const [detectingEmus, setDetectingEmus] = useState(false);
  const [detectedResults, setDetectedResults] = useState<DetectedEmulator[] | null>(null);
  const [addingDetectedPaths, setAddingDetectedPaths] = useState<Record<string, boolean>>({});
  const [refreshingDefs, setRefreshingDefs] = useState(false);
  const [scanningEmuId, setScanningEmuId] = useState<string | null>(null);

  const [selectedEmuId, setSelectedEmuId] = useState<string | null>(null);
  const [snap, setSnap] = useState<DraftSnapshot>(EMPTY_SNAP);
  const [emuDirty, setEmuDirty] = useState(false);
  const [savingEmu, setSavingEmu] = useState(false);
  const [retroArchCores, setRetroArchCores] = useState<RetroArchCoreInfo[]>([]);
  const [loadingRetroArchCores, setLoadingRetroArchCores] = useState(false);
  const [corePickerOpen, setCorePickerOpen] = useState(false);
  const [corePickerSearch, setCorePickerSearch] = useState('');
  const [expandedRetroArchProfiles, setExpandedRetroArchProfiles] = useState<Record<string, boolean>>({});

  const presetPickerRef = useRef<HTMLDivElement>(null);
  const inFlightSaveRef = useRef<Promise<Emulator | null> | null>(null);
  const lastSyncedEmuRef = useRef<{ id: string | null; snapshot: string }>({ id: null, snapshot: '' });
  const snapRef = useRef<DraftSnapshot | null>(null);
  const emuDirtyRef = useRef(false);
  const savingEmuRef = useRef(false);
  const queuedAutoSaveRef = useRef<Map<string, DraftSnapshot>>(new Map());
  const autoSaveTimerRef = useRef<number | null>(null);
  const draftVersionRef = useRef(0);
  const saveEmulatorRef = useRef(saveEmulator);
  const flushAutoSaveRef = useRef<() => Promise<void>>(async () => {});

  const emuDraft = snap.draft;
  const commitSnap = (next: DraftSnapshot | null) => {
    snapRef.current = next;
    setSnap(next ?? EMPTY_SNAP);
  };
  const applyDraftFromEmu = (emu: Emulator) => commitSnap(buildDraftSnapshot(emu));
  const resetCorePicker = () => { setExpandedRetroArchProfiles({}); setCorePickerOpen(false); setCorePickerSearch(''); };

  useEffect(() => { saveEmulatorRef.current = saveEmulator; }, [saveEmulator]);
  useEffect(() => { void arcusApi.listEmulatorPresets().then((db) => setPresets(db.emulators ?? [])).catch(() => {}); }, []);

  useEffect(() => {
    if (emulators.length === 0) setSelectedEmuId(null);
    else if (!selectedEmuId || !emulators.some((e) => e.id === selectedEmuId)) setSelectedEmuId(emulators[0].id);
  }, [emulators, selectedEmuId]);

  useEffect(() => {
    if (!selectedEmuId) {
      commitSnap(null);
      emuDirtyRef.current = false;
      setEmuDirty(false);
      resetCorePicker();
      lastSyncedEmuRef.current = { id: null, snapshot: '' };
      return;
    }
    const target = emulators.find((e) => e.id === selectedEmuId);
    if (!target) return;
    const serialized = JSON.stringify(target);
    const idChanged = lastSyncedEmuRef.current.id !== selectedEmuId;
    if (!idChanged && (lastSyncedEmuRef.current.snapshot === serialized || emuDirtyRef.current || savingEmuRef.current)) return;
    applyDraftFromEmu(target);
    emuDirtyRef.current = false;
    setEmuDirty(false);
    if (idChanged) resetCorePicker();
    lastSyncedEmuRef.current = { id: selectedEmuId, snapshot: serialized };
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
    void arcusApi.listRetroArchCores(emuDraft.executable_path)
      .then((cores) => !cancelled && setRetroArchCores(Array.isArray(cores) ? cores : []))
      .catch(() => !cancelled && setRetroArchCores([]))
      .finally(() => !cancelled && setLoadingRetroArchCores(false));
    return () => { cancelled = true; };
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
    return () => { void flushAutoSaveRef.current(); };
  }, [onRegisterFlush, onRegisterCancelTimer, onRegisterAfterRestore]);

  const filteredPresets = useMemo(() => {
    const q = presetSearch.trim().toLowerCase();
    const list = q ? presets.filter((p) => p.name.toLowerCase().includes(q) || p.platforms.some((pl) => pl.toLowerCase().includes(q))) : presets;
    return [...list].sort(byName);
  }, [presets, presetSearch]);

  const platformSuggestions = useMemo(() => collectPlatformSuggestions(settings.generations, presets), [settings.generations, presets]);
  const matchedEmuPreset = useMemo(() => (emuDraft?.preset_id ? (presets.find((p) => p.id === emuDraft.preset_id) ?? null) : null), [emuDraft?.preset_id, presets]);

  const installedRetroArchCores = useMemo(
    () => retroArchCores.filter((c) => c.installed),
    [retroArchCores]
  );

  const filteredRetroArchCores = useMemo(() => {
    const q = corePickerSearch.trim().toLowerCase();
    const list = q
      ? installedRetroArchCores.filter((c) => c.name.toLowerCase().includes(q) || c.core_file.toLowerCase().includes(q) || c.platforms.some((pl) => pl.toLowerCase().includes(q)))
      : installedRetroArchCores;
    return [...list].sort(byName);
  }, [installedRetroArchCores, corePickerSearch]);

  const saveDraftDirect = async (target: DraftSnapshot | null): Promise<Emulator | null> => {
    if (!target) return null;
    if (savingEmuRef.current) {
      queuedAutoSaveRef.current.set(target.draft.id, {
        draft: cloneEmulatorDraft(target.draft), extsDraft: target.extsDraft,
        exclsDraft: { ...target.exclsDraft }, profExtDrafts: { ...target.profExtDrafts },
      });
      return null;
    }
    const versionAtStart = draftVersionRef.current;
    const finalEmu = buildFinalEmulator(target);
    savingEmuRef.current = true;
    setSavingEmu(true);
    let savePromise: Promise<Emulator | null> | null = null;
    savePromise = (async () => {
      try {
        await saveEmulatorRef.current(finalEmu);
        if (lastSyncedEmuRef.current.id === finalEmu.id) lastSyncedEmuRef.current = { id: finalEmu.id, snapshot: JSON.stringify(finalEmu) };
        if (snapRef.current?.draft.id === finalEmu.id && draftVersionRef.current === versionAtStart) {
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
        if (savePromise && inFlightSaveRef.current === savePromise) inFlightSaveRef.current = null;
        const nextEntry = queuedAutoSaveRef.current.entries().next();
        if (!nextEntry.done) {
          const [nextId, queued] = nextEntry.value;
          queuedAutoSaveRef.current.delete(nextId);
          void saveDraftDirect(queued);
        }
      }
    })();
    inFlightSaveRef.current = savePromise;
    return savePromise;
  };

  const flushAutoSave = async () => {
    clearAutoSaveTimer();
    if (emuDirtyRef.current) await saveDraftDirect(snapRef.current);
    for (let guard = 0; guard < 10 && (inFlightSaveRef.current || queuedAutoSaveRef.current.size > 0); guard++) {
      if (inFlightSaveRef.current) await inFlightSaveRef.current;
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
    if (immediate) void saveDraftDirect(snapRef.current);
    else {
      autoSaveTimerRef.current = window.setTimeout(() => {
        autoSaveTimerRef.current = null;
        if (emuDirtyRef.current) void saveDraftDirect(snapRef.current);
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
    await createAndSaveEmulator({
      id: `emu-${preset.id}-${Date.now()}`, name: preset.name, executable_path: '', working_dir: null,
      launch_args_template: preset.default_args || '"{rom_path}"', file_extensions_json: JSON.stringify(preset.file_extensions ?? []),
      preset_id: preset.id, auto_update_enabled: Boolean(preset.update_repo), installed_version: null,
    }, preset.platforms[0] ?? preset.name);
  };

  const handleAddCustomEmulator = () => createAndSaveEmulator({
    id: `emu-custom-${Date.now()}`, name: 'Custom Emulator', executable_path: '', working_dir: null,
    launch_args_template: '"{rom_path}"', file_extensions_json: '[]', preset_id: null, auto_update_enabled: false, installed_version: null,
  }, '');

  const handleAutoDetectEmulators = async () => {
    let picked: string | null = null;
    try {
      picked = await arcusApi.pickFolder('Select Folder to Scan for Emulators');
      if (!picked) return;
    } catch (err) {
      pushToast(`Folder picker failed: ${String(err)}`, 'error');
      return;
    }
    setDetectingEmus(true);
    try {
      const found = await arcusApi.detectEmulators([picked]);
      setDetectedResults(found);
      pushToast(
        found.length === 0 ? 'No emulators found in the scanned directories.' : `Detected ${found.length} emulator${found.length === 1 ? '' : 's'}!`,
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
      await createAndSaveEmulator({
        id: `emu-${det.preset_id}-${Date.now()}`, name: det.name, executable_path: det.executable_path,
        working_dir: det.working_dir || null, launch_args_template: det.launch_args_template || '"{rom_path}"',
        file_extensions_json: JSON.stringify(det.file_extensions ?? []), preset_id: det.preset_id,
        auto_update_enabled: Boolean(det.update_repo), installed_version: det.installed_version,
      }, det.platforms[0] ?? det.name);
      setDetectedResults((prev) => (prev ? prev.filter((x) => x.executable_path !== key) : null));
    } finally {
      setAddingDetectedPaths((prev) => omitKey(prev, key));
    }
  };

  const handleRefreshEmulatorDefs = async () => {
    setRefreshingDefs(true);
    try {
      const count = await arcusApi.refreshEmulatorDefinitions();
      setPresets((await arcusApi.listEmulatorPresets()).emulators ?? []);
      pushToast(`Refreshed ${count} Playnite emulator definitions`, 'success');
    } catch (err) {
      pushToast(`Refresh failed: ${String(err)}`, 'error');
    } finally {
      setRefreshingDefs(false);
    }
  };

  const patchSnap = (updater: (cur: DraftSnapshot) => DraftSnapshot, immediate = false) => {
    if (!snapRef.current) return;
    commitSnap(updater(snapRef.current));
    markEmuDirty(immediate);
  };

  const updateEmuDraft = (patch: Partial<Emulator>, immediate = false) =>
    patchSnap((cur) => ({ ...cur, draft: { ...cur.draft, ...patch } }), immediate);

  const updatePlatformDraft = (platId: string, patch: Partial<EmulatorPlatform>, immediate = false) =>
    patchSnap((cur) => ({ ...cur, draft: { ...cur.draft, platforms: (cur.draft.platforms ?? []).map((p) => (p.id === platId ? { ...p, ...patch } : p)) } }), immediate);

  const updateMapDraft = (key: 'exclsDraft' | 'profExtDrafts', platId: string, val: string) =>
    patchSnap((cur) => ({ ...cur, [key]: { ...cur[key], [platId]: val } }), false);

  const pickDraftPath = async (kind: 'exe' | 'dir') => {
    const cur = snapRef.current?.draft;
    if (!cur) return;
    const name = cur.name || 'Emulator';
    try {
      const picked = kind === 'exe'
        ? await arcusApi.pickFile(`Select ${name} Executable`, ['exe'])
        : await arcusApi.pickFolder(`Select Working Directory for ${name}`);
      if (!picked || snapRef.current?.draft.id !== cur.id) return;
      updateEmuDraft(kind === 'exe' ? { executable_path: picked } : { working_dir: picked }, true);
    } catch (err) {
      pushToast(`${kind === 'exe' ? 'File' : 'Folder'} picker failed: ${String(err)}`, 'error');
    }
  };

  const handleResetEmuToPreset = () => {
    if (!snapRef.current || !matchedEmuPreset) return;
    patchSnap((cur) => ({
      ...cur,
      extsDraft: stripExts(matchedEmuPreset.file_extensions),
      draft: { ...cur.draft, launch_args_template: isRetroArchEmulator(cur.draft) ? '"{rom_path}"' : matchedEmuPreset.default_args || '"{rom_path}"' },
    }), true);
    pushToast(`Restored ${matchedEmuPreset.name} defaults`, 'info');
  };

  const appendPlatformRow = (newPlat: EmulatorPlatform, extDraft: string, expand: boolean) => {
    patchSnap((cur) => ({
      ...cur,
      draft: { ...cur.draft, platforms: [...(cur.draft.platforms ?? []), newPlat] },
      exclsDraft: { ...cur.exclsDraft, [newPlat.id]: '' },
      profExtDrafts: { ...cur.profExtDrafts, [newPlat.id]: extDraft },
    }), true);
    if (expand) setExpandedRetroArchProfiles((prev) => ({ ...prev, [newPlat.id]: true }));
  };

  const handleAddPlatformRow = () => {
    const cur = snapRef.current?.draft;
    if (!cur) return;
    const isRa = isRetroArchEmulator(cur);
    appendPlatformRow(
      makeDefaultPlatform(cur.id, '', isRa ? { profile_name: null, launch_args_template: '', file_extensions_json: '[]' } : undefined),
      '', isRa
    );
  };

  const handleAddRetroArchCoreProfile = (core: RetroArchCoreInfo) => {
    const cur = snapRef.current?.draft;
    if (!cur) return;
    const extJson = JSON.stringify(core.file_extensions ?? []);
    appendPlatformRow(
      makeDefaultPlatform(cur.id, core.platforms[0] ?? '', { profile_name: core.name, launch_args_template: core.default_args, file_extensions_json: extJson }),
      formatExtensionsDraft(extJson), true
    );
    setCorePickerOpen(false);
    setCorePickerSearch('');
  };

  const handleChangePlatformCore = (plat: EmulatorPlatform, coreId: string) => {
    if (!snapRef.current || coreId === 'saved-missing') return;
    if (coreId === 'custom') return updatePlatformDraft(plat.id, { profile_name: null }, true);
    const core = installedRetroArchCores.find((c) => c.id === coreId);
    if (!core) return;
    const extJson = JSON.stringify(core.file_extensions ?? []);
    const curLower = plat.platform_name.trim().toLowerCase();
    const matches = curLower.length > 0 && core.platforms.some((p) => p.toLowerCase() === curLower);
    patchSnap((cur) => ({
      ...cur,
      profExtDrafts: { ...cur.profExtDrafts, [plat.id]: formatExtensionsDraft(extJson) },
      draft: {
        ...cur.draft,
        platforms: (cur.draft.platforms ?? []).map((p) => p.id === plat.id ? {
          ...p, profile_name: core.name, launch_args_template: core.default_args, file_extensions_json: extJson,
          platform_name: matches ? plat.platform_name : (core.platforms[0] ?? plat.platform_name),
        } : p),
      },
    }), true);
  };

  const handleRemovePlatformRow = (platId: string) => {
    patchSnap((cur) => ({
      ...cur,
      draft: { ...cur.draft, platforms: (cur.draft.platforms ?? []).filter((p) => p.id !== platId) },
      exclsDraft: omitKey(cur.exclsDraft, platId),
      profExtDrafts: omitKey(cur.profExtDrafts, platId),
    }), true);
    setExpandedRetroArchProfiles((prev) => omitKey(prev, platId));
  };

  const pickRomFolderForPlatform = async (plat: EmulatorPlatform, mode: 'replace' | 'add', index = 0) => {
    const cur = snapRef.current?.draft;
    if (!cur) return;
    try {
      const label = plat.platform_name.trim() || plat.profile_name?.trim() || cur.name || 'Emulator';
      const folder = await arcusApi.pickFolder(`Select ROM Folder for ${label}`);
      if (!folder || snapRef.current?.draft.id !== cur.id) return;
      const latestPlat = (snapRef.current.draft.platforms ?? []).find((p) => p.id === plat.id);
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

  const mutateRomFolder = (plat: EmulatorPlatform, fn: (folders: string[]) => string[], immediate: boolean) => {
    const latest = (snapRef.current?.draft.platforms ?? []).find((p) => p.id === plat.id) ?? plat;
    updatePlatformDraft(plat.id, { rom_folders_json: JSON.stringify(fn(parseJsonStringArray(latest.rom_folders_json, true))) }, immediate);
  };

  const handleSaveEmuDraft = async () => {
    clearAutoSaveTimer();
    const saved = await saveDraftDirect(snapRef.current);
    if (saved && snapRef.current?.draft.id === saved.id && !emuDirtyRef.current) applyDraftFromEmu(saved);
  };

  const handleScanEmu = async () => {
    if (!snapRef.current || isAnySyncRunning) return;
    setScanningEmuId(snapRef.current.draft.id);
    try {
      clearAutoSaveTimer();
      if (emuDirtyRef.current || inFlightSaveRef.current !== null || queuedAutoSaveRef.current.size > 0) {
        await flushAutoSave();
        if (emuDirtyRef.current) return;
      }
      if (snapRef.current?.draft.id) await scanEmulatorRoms(snapRef.current.draft.id);
    } finally {
      setScanningEmuId(null);
    }
  };

  const handleDeleteEmu = async (emuId: string) => {
    if (savingEmuRef.current) return;
    queuedAutoSaveRef.current.delete(emuId);
    if (selectedEmuId === emuId) { clearAutoSaveTimer(); emuDirtyRef.current = false; setEmuDirty(false); }
    await deleteEmulator(emuId);
    if (selectedEmuId === emuId) setSelectedEmuId(emulators.filter((e) => e.id !== emuId)[0]?.id ?? null);
  };

  useTabEscape(
    activeSettingsTab === 'emulators' && activeModal.type === 'none' && removeConfirm === null,
    () => {
      if (corePickerOpen) { setCorePickerOpen(false); return true; }
      if (presetDropdownOpen) { setPresetDropdownOpen(false); return true; }
      return false;
    }
  );

  return (
    <>
      <TabHeader
        title="Emulators"
        description={`Powered by Playnite's emulator database (${presets.length || '100+'} presets). Pick a folder to scan for installed emulators, add from presets, or configure a custom emulator.`}
        actions={
          <>
            <button type="button" disabled={refreshingDefs} onClick={() => void handleRefreshEmulatorDefs()} className={CLS_BTN}>
              <RefreshCw className={`h-3.5 w-3.5 ${refreshingDefs ? 'animate-spin' : ''}`} />Refresh Emulator Database
            </button>
            <button type="button" onClick={() => void handleAddCustomEmulator()} className={CLS_BTN}>
              <Plus className="h-3.5 w-3.5 text-[#06C8C8]" />Add Custom Emulator
            </button>
          </>
        }
      />

      {detectedResults && detectedResults.length > 0 && (
        <DetectedEmulatorsBanner results={detectedResults} addingPaths={addingDetectedPaths} onDismiss={() => setDetectedResults(null)} onAdd={(d) => void handleAddDetectedEmulator(d)} />
      )}

      <div ref={presetPickerRef} className="relative">
        <button type="button" onClick={() => setPresetDropdownOpen((o) => !o)} className={`${CLS_BTN} bg-[#161B26] font-medium`}>
          <Plus className="h-3.5 w-3.5 text-[#06C8C8]" />
          Add Emulator from Playnite Presets ({presets.length})
          <ChevronRight className={`h-3.5 w-3.5 transition-transform ${presetDropdownOpen ? 'rotate-90' : ''}`} />
        </button>
        {presetDropdownOpen && (
          <div className="arcus-animate-in mt-2 min-w-0 overflow-hidden rounded-none border border-white/12 bg-[#161B26] p-3 shadow-2xl">
            <input autoFocus value={presetSearch} onChange={(e) => setPresetSearch(e.target.value)} placeholder="Search emulators or platforms (e.g. PCSX2, Dolphin, SNES, RetroArch)..." className={`${CLS_INPUT} mb-2.5 w-full`} />
            <div className="max-h-[min(28rem,55vh)] min-w-0 space-y-1 overflow-x-hidden overflow-y-auto">
              {filteredPresets.map((p) => (
                <button key={p.id} type="button" onClick={() => void handleAddPresetEmulator(p)} className="flex w-full min-w-0 items-center justify-between gap-4 rounded-none px-2.5 py-1 text-left text-[12px] text-slate-200 hover:bg-white/6">
                  <span className="shrink-0 font-medium">{p.name}</span>
                  <span className="min-w-0 truncate text-[10px] text-slate-500">{p.platforms.slice(0, 3).join(', ')}</span>
                </button>
              ))}
              {filteredPresets.length === 0 && <p className="py-4 text-center text-[12px] text-slate-500">No matching presets found.</p>}
            </div>
          </div>
        )}
      </div>

      <datalist id="arcus-platform-suggestions">{platformSuggestions.map((p) => <option key={p} value={p} />)}</datalist>

      <div className="grid min-w-0 grid-cols-1 gap-3 md:grid-cols-[232px_minmax(0,1fr)]">
        <EmulatorListPane
          emulators={emulators}
          selectedEmuId={selectedEmuId}
          emuDraftName={emuDraft?.name || null}
          emuDirty={emuDirty}
          detectingEmus={detectingEmus}
          onOpenPresetPicker={() => {
            setPresetDropdownOpen(true);
            window.setTimeout(() => presetPickerRef.current?.scrollIntoView({ behavior: 'smooth', block: 'start' }), 0);
          }}
          onSelect={(id) => { if (id !== selectedEmuId) { void flushAutoSave(); setSelectedEmuId(id); } }}
          onAutoDetect={() => void handleAutoDetectEmulators()}
        />

        {emulators.length === 0 ? (
          <div className="self-start rounded-none border border-dashed border-white/10 p-6 text-center text-[12px] text-slate-500">
            No emulators configured yet. Click <span className="font-medium text-slate-300">+ Add</span> inside the list header, <span className="font-medium text-slate-300">Auto-Detect</span> underneath it, or <span className="font-medium text-slate-300">Add Custom Emulator</span> above.
          </div>
        ) : emuDraft ? (
          <SectionCard className="min-w-0 space-y-3.5">
            <div className="flex flex-wrap items-center justify-between gap-2 border-b border-white/[0.06] pb-2.5">
              <div className="flex min-w-0 items-center gap-2">
                <Cpu className="h-4 w-4 shrink-0 text-[#06C8C8]" />
                <h2 className="truncate text-[13px] font-semibold text-slate-100">{emuDraft.name || 'Custom Emulator'}</h2>
                {emuDraft.installed_version && <span className="rounded-none bg-white/[0.06] px-1.5 py-0.5 text-[10px] text-slate-400">v{emuDraft.installed_version}</span>}
                {savingEmu ? (
                  <span className="inline-flex items-center gap-1 rounded-none border border-[#06C8C8]/30 bg-[#06C8C8]/10 px-2 py-0.5 text-[10px] font-medium text-[#2DD4BF]">
                    <Loader2 className="h-2.5 w-2.5 animate-spin" />Saving…
                  </span>
                ) : emuDirty ? (
                  <span className="rounded-none border border-amber-400/30 bg-amber-400/10 px-2 py-0.5 text-[10px] font-medium text-amber-300">Unsaved changes</span>
                ) : null}
              </div>
              {matchedEmuPreset && (
                <button type="button" onClick={handleResetEmuToPreset} className={`${CLS_BTN} px-2 text-[11px]`}>
                  <RotateCcw className="h-3 w-3 text-[#06C8C8]" />Reset to Preset Defaults
                </button>
              )}
            </div>

            <div className="space-y-2.5">
              <Field label="Name">
                <input value={emuDraft.name} onChange={(e) => updateEmuDraft({ name: e.target.value })} placeholder="Emulator name" className={`${CLS_INPUT} w-full`} />
              </Field>
              <PathField label="Executable" value={emuDraft.executable_path} placeholder="Path to emulator executable (.exe)" onChange={(v) => updateEmuDraft({ executable_path: v })} onBrowse={() => void pickDraftPath('exe')} />
              <PathField label="Working Directory" meta="defaults to executable folder" value={emuDraft.working_dir ?? ''} placeholder="Leave blank to use executable folder" onChange={(v) => updateEmuDraft({ working_dir: v || null })} onBrowse={() => void pickDraftPath('dir')} />
              <Field
                label="Arguments"
                hint={selectedIsRetroArch
                  ? 'Fallback default — per-profile Core Arguments below override this when configured.'
                  : <>Placeholders: <code className="text-slate-400">{'{rom_path}'}</code> / <code className="text-slate-400">{'{ImagePath}'}</code>, <code className="text-slate-400">{'{rom_dir}'}</code>, <code className="text-slate-400">{'{rom_name}'}</code> / <code className="text-slate-400">{'{ImageNameNoExt}'}</code>, <code className="text-slate-400">{'{EmulatorDir}'}</code></>}
              >
                <input value={emuDraft.launch_args_template} onChange={(e) => updateEmuDraft({ launch_args_template: e.target.value })} placeholder='"{rom_path}"' className={`${CLS_INPUT_MONO} w-full`} />
              </Field>
              <Field
                label="Supported File Types"
                hint={selectedIsRetroArch
                  ? 'Fallback default — per-profile File Types below override this when configured.'
                  : <>Comma-separated extensions (saved normalized as dotted lowercase list, e.g. <code>.iso</code>, <code>.chd</code>).</>}
              >
                <input value={snap.extsDraft} onChange={(e) => patchSnap((cur) => ({ ...cur, extsDraft: e.target.value }), false)} placeholder="iso, chd, zso, bin, cue" className={`${CLS_INPUT_MONO} w-full`} />
              </Field>
            </div>

            <div className="min-w-0 space-y-2.5 border-t border-white/[0.06] pt-3">
              <div className="flex min-w-0 flex-wrap items-center justify-between gap-2">
                <div className="min-w-0">
                  <h3 className="text-[12px] font-semibold text-slate-100">{selectedIsRetroArch ? 'RetroArch Core Profiles & ROM Folders' : 'Platforms & ROM Folders'}</h3>
                  <p className="text-[10px] text-slate-500">
                    {selectedIsRetroArch
                      ? 'Add one profile per RetroArch core/system to configure its core DLL, launch arguments, file types, and ROM folder.'
                      : 'Configure auto-scan folders, subfolder recursion, multi-disc grouping, and exclude globs per platform.'}
                  </p>
                </div>
                <div className="flex flex-wrap items-center gap-1.5">
                  {selectedIsRetroArch && (emuDraft.platforms ?? []).length > 0 && (
                    <>
                      <button type="button" onClick={() => setExpandedRetroArchProfiles(Object.fromEntries((emuDraft.platforms ?? []).map((p) => [p.id, true])))} className={`${CLS_BTN} px-2 text-[11px] font-medium`}>Expand All</button>
                      <button type="button" onClick={() => setExpandedRetroArchProfiles({})} className={`${CLS_BTN} px-2 text-[11px] font-medium`}>Collapse All</button>
                    </>
                  )}
                  {selectedIsRetroArch && (
                    <button type="button" onClick={() => setCorePickerOpen((o) => !o)} className={`${CLS_BTN_PRIMARY} text-[11px]`}>
                      <Plus className="h-3 w-3" />Add Core Profile
                    </button>
                  )}
                  <button type="button" onClick={handleAddPlatformRow} className={`${CLS_BTN} px-2 text-[11px] font-medium`}>
                    <Plus className="h-3 w-3 text-[#06C8C8]" />{selectedIsRetroArch ? 'Custom Profile' : 'Add Platform'}
                  </button>
                </div>
              </div>

              {!selectedIsRetroArch && RA_DIGITAL_RE.test(`${emuDraft.preset_id ?? ''} ${emuDraft.name} ${emuDraft.executable_path}`) && (
                <div className="rounded-none border border-[#06C8C8]/30 bg-[#06C8C8]/10 px-3 py-2 text-[11px] leading-relaxed text-[#2DD4BF]">
                  <strong>Digital Game Scanning:</strong> For RPCS3, Vita3K, and shadPS4, Arcus scans digital games strictly via <code className="font-mono">PARAM.SFO</code> playable categories, automatically skipping updates, DLC, and stray <code className="font-mono">.bin</code> files.
                </div>
              )}

              {selectedIsRetroArch && corePickerOpen && (
                <RetroArchCorePicker
                  search={corePickerSearch}
                  onSearch={setCorePickerSearch}
                  loading={loadingRetroArchCores}
                  hasExePath={Boolean(emuDraft.executable_path?.trim())}
                  totalCores={installedRetroArchCores.length}
                  filteredCores={filteredRetroArchCores}
                  onPick={handleAddRetroArchCoreProfile}
                  onClose={() => setCorePickerOpen(false)}
                />
              )}

              {(emuDraft.platforms ?? []).length === 0 ? (
                <div className="rounded-none border border-dashed border-white/10 px-3 py-4 text-center text-[11px] text-slate-500">
                  {selectedIsRetroArch
                    ? 'No core profiles configured yet. Click "+ Add Core Profile" to pick an installed RetroArch core and ROM folder.'
                    : 'No platforms configured yet. Click "+ Add Platform" to add a ROM scan folder.'}
                </div>
              ) : (
                <div className="min-w-0 space-y-2.5">
                  {(emuDraft.platforms ?? []).map((plat) => (
                    <PlatformProfileCard
                      key={plat.id}
                      plat={plat}
                      isRa={selectedIsRetroArch}
                      isExpanded={!selectedIsRetroArch || Boolean(expandedRetroArchProfiles[plat.id])}
                      installedCores={installedRetroArchCores}
                      allCores={retroArchCores}
                      loadingCores={loadingRetroArchCores}
                      platformSuggestions={platformSuggestions}
                      extDraft={snap.profExtDrafts[plat.id] ?? formatExtensionsDraft(plat.file_extensions_json)}
                      excludeDraft={snap.exclsDraft[plat.id] ?? ''}
                      onToggleExpand={() => setExpandedRetroArchProfiles((prev) => ({ ...prev, [plat.id]: !prev[plat.id] }))}
                      onChangeCore={(coreId) => handleChangePlatformCore(plat, coreId)}
                      onUpdatePlat={(patch, immediate) => updatePlatformDraft(plat.id, patch, immediate)}
                      onChangeExt={(v) => updateMapDraft('profExtDrafts', plat.id, v)}
                      onChangeExclude={(v) => updateMapDraft('exclsDraft', plat.id, v)}
                      onUpdateFolder={(idx, v) => mutateRomFolder(plat, (f) => { const next = [...f]; next[idx] = v; return next; }, false)}
                      onBrowseFolder={(idx) => void pickRomFolderForPlatform(plat, 'replace', idx)}
                      onAddFolder={() => void pickRomFolderForPlatform(plat, 'add')}
                      onRemoveFolder={(idx) => mutateRomFolder(plat, (f) => f.filter((_, i) => i !== idx), true)}
                      onRemove={() => handleRemovePlatformRow(plat.id)}
                    />
                  ))}
                </div>
              )}
            </div>

            <div className="flex flex-wrap items-center justify-between gap-2 border-t border-white/[0.06] pt-3">
              <div className="flex flex-wrap items-center gap-2">
                <button
                  type="button"
                  disabled={savingEmu || !emuDirty}
                  onClick={() => void handleSaveEmuDraft()}
                  className={`inline-flex items-center gap-1.5 rounded-none px-3 py-1 text-[12px] font-semibold transition-colors ${
                    emuDirty || savingEmu ? 'bg-[#06C8C8] text-[#081214] hover:bg-[#1ADADA] disabled:opacity-60' : 'cursor-default border border-white/10 bg-white/[0.04] text-slate-400'
                  }`}
                >
                  {savingEmu ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Check className="h-3.5 w-3.5" />}
                  {savingEmu ? 'Saving…' : emuDirty ? 'Save Changes' : 'Saved'}
                </button>
                <button
                  type="button"
                  disabled={scanningEmuId === emuDraft.id || savingEmu || isAnySyncRunning}
                  onClick={() => void handleScanEmu()}
                  className={`${CLS_BTN_ACCENT} px-3 py-1 text-[12px]`}
                >
                  <RefreshCw className={`h-3.5 w-3.5 ${scanningEmuId === emuDraft.id ? 'animate-spin' : ''}`} />
                  Scan ROMs Now
                </button>
              </div>
              <InlineConfirmActions label="Delete Emulator" confirmLabel="Confirm Delete" icon={<Trash2 className="h-3.5 w-3.5" />} disabled={savingEmu} onConfirm={() => handleDeleteEmu(emuDraft.id)} />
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
