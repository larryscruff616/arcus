import {
  CalendarRange, Cpu, Database, HardDrive, Layers, Palette, Sparkles, Store,
} from 'lucide-react';
import type { SettingsTab } from '../../store/ArcusStore';
import type {
  ArtworkProviderId, CollectionVisibilitySettings, Emulator, EmulatorPlatform,
  EmulatorPreset, GenerationRule, MetadataProviderId, MetadataRoutingKey,
  PlatformBannerEntry, RetroArchCoreInfo,
} from '../../types/arcus';
import { LAUNCHER_LABELS } from '../../lib/format';

export type CollectionVisibilityToggleKey = Exclude<keyof CollectionVisibilitySettings, 'min_games_for_collection'>;

export const COLLECTION_VISIBILITY_OPTIONS: { key: CollectionVisibilityToggleKey; label: string }[] = [
  { key: 'show_in_library', label: 'All Games Library' },
  { key: 'show_in_sources', label: 'Store / Source Filters' },
  { key: 'show_in_platform_filter', label: 'Platform Filter' },
  { key: 'show_in_controller_filter', label: 'Controller Filter' },
  { key: 'show_in_status_filter', label: 'Status Filter' },
  { key: 'show_in_generation_filter', label: 'Generation Filter' },
  { key: 'show_in_type_filter', label: 'Type (Remaster / Remake)' },
  { key: 'show_in_search', label: 'Search Results' },
];

export function parseJsonStringArray(raw: string | null | undefined, keepEmpty = false): string[] {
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

export function formatExtensionsDraft(rawJson: string | null | undefined): string {
  return parseJsonStringArray(rawJson)
    .map((ext) => ext.trim().replace(/^\.+/, '').toLowerCase())
    .filter(Boolean)
    .join(', ');
}

export function normalizeExtensionsInput(raw: string): string[] {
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

export function parseExcludePatternsInput(raw: string): string[] {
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

export function collectPlatformSuggestions(generations: GenerationRule[], presets: EmulatorPreset[]): string[] {
  const set = new Set<string>();
  for (const g of generations) for (const p of g.platforms) if (p.trim()) set.add(p.trim());
  for (const preset of presets) for (const p of preset.platforms) if (p.trim()) set.add(p.trim());
  return Array.from(set).sort((a, b) => a.localeCompare(b, undefined, { sensitivity: 'base' }));
}

export function cloneEmulatorDraft(emu: Emulator): Emulator {
  return { ...emu, platforms: (emu.platforms ?? []).map((p) => ({ ...p })) };
}

export function isRetroArchEmulator(emu: Pick<Emulator, 'preset_id' | 'name' | 'executable_path'>): boolean {
  return (
    emu.preset_id === 'retroarch' ||
    emu.name.toLowerCase().includes('retroarch') ||
    emu.executable_path.toLowerCase().endsWith('retroarch.exe')
  );
}

export function findMatchingRetroArchCore(plat: EmulatorPlatform, cores: RetroArchCoreInfo[]): RetroArchCoreInfo | null {
  if (plat.profile_name === null) return null;
  if (plat.profile_name) {
    const byName = cores.find((c) => c.name === plat.profile_name);
    if (byName) return byName;
  }
  const argsLower = (plat.launch_args_template ?? '').toLowerCase();
  if (argsLower) {
    const byFile = cores.find((c) => c.core_file && argsLower.includes(c.core_file.toLowerCase()));
    if (byFile) return byFile;
  }
  return null;
}

export interface NavTabDef {
  id: SettingsTab;
  label: string;
  icon: typeof HardDrive;
}

export const NAV_TABS: NavTabDef[] = [
  { id: 'general', label: 'General', icon: HardDrive },
  { id: 'appearance', label: 'Appearance', icon: Palette },
  { id: 'stores', label: 'Stores', icon: Store },
  { id: 'emulators', label: 'Emulators', icon: Cpu },
  { id: 'metadata', label: 'Metadata', icon: Sparkles },
  { id: 'collections', label: 'Collections', icon: Layers },
  { id: 'generations', label: 'Generations', icon: CalendarRange },
  { id: 'data', label: 'Data', icon: Database },
];

export const ROUTING_SOURCE_LABELS: Record<MetadataRoutingKey, string> = {
  gog: 'GOG', steam: 'Steam', epic: 'Epic Games', ea: 'EA App',
  xbox: 'Xbox', ubisoft: 'Ubisoft Connect', emulator: 'ROMs / Emulators', custom: 'Manual / Custom',
};

export const METADATA_PROVIDER_OPTIONS: { value: MetadataProviderId; label: string }[] = [
  { value: 'igdb', label: 'IGDB' },
  { value: 'gog', label: 'GOG' },
  { value: 'steam', label: 'Steam' },
  { value: 'launchbox', label: 'LaunchBox' },
];

export const ARTWORK_PROVIDER_OPTIONS: { value: ArtworkProviderId; label: string }[] = [
  { value: 'same', label: 'Same as Metadata' },
  ...METADATA_PROVIDER_OPTIONS,
  { value: 'steamgriddb', label: 'SteamGridDB' },
];

export const BANNER_GROUP_ORDER = [
  'PC Storefronts', 'Collections', 'Nintendo', 'PlayStation', 'Sega', 'Xbox', 'Classics & Arcade',
] as const;

export type BannerGroupName = (typeof BANNER_GROUP_ORDER)[number];

export const PC_STOREFRONT_BANNER_IDS = [
  'gog', 'steam', 'epic-games', 'ea-app', 'xbox-pc', 'ubisoft-connect', 'pc',
] as const;

export const PC_STOREFRONT_ORDER_MAP = new Map<string, number>(PC_STOREFRONT_BANNER_IDS.map((id, idx) => [id, idx]));

function getBannerGroup(plat: PlatformBannerEntry): BannerGroupName {
  const cat = (plat.category ?? '').toLowerCase();
  if (plat.id === 'multi-system' || cat === 'collections') return 'Collections';
  if (PC_STOREFRONT_ORDER_MAP.has(plat.id)) return 'PC Storefronts';
  if (cat === 'nintendo') return 'Nintendo';
  if (cat === 'playstation') return 'PlayStation';
  if (cat === 'sega') return 'Sega';
  if (cat === 'xbox') return 'Xbox';
  return 'Classics & Arcade';
}

export function groupBannerPlatforms(
  platforms: PlatformBannerEntry[]
): { group: BannerGroupName; platforms: PlatformBannerEntry[] }[] {
  const buckets = new Map<BannerGroupName, PlatformBannerEntry[]>();
  for (const name of BANNER_GROUP_ORDER) buckets.set(name, []);
  for (const plat of platforms) buckets.get(getBannerGroup(plat))!.push(plat);
  const result: { group: BannerGroupName; platforms: PlatformBannerEntry[] }[] = [];
  for (const group of BANNER_GROUP_ORDER) {
    const items = buckets.get(group)!;
    if (items.length === 0) continue;
    if (group === 'PC Storefronts') {
      items.sort((a, b) => (PC_STOREFRONT_ORDER_MAP.get(a.id) ?? 999) - (PC_STOREFRONT_ORDER_MAP.get(b.id) ?? 999));
    } else {
      items.sort((a, b) => a.name.localeCompare(b.name));
    }
    result.push({ group, platforms: items });
  }
  return result;
}

export function formatLauncherLabel(key: string): string {
  return (LAUNCHER_LABELS as Record<string, string>)[key] ?? key;
}

export function formatBackupSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

export interface EmulatorsTabProps {
  onRegisterFlush: (flush: () => Promise<void>) => void;
  onRegisterCancelTimer: (cancel: () => void) => void;
  onRegisterAfterRestore: (reset: () => void) => void;
}

export interface GenerationsTabProps {
  onRegisterAfterRestore: (reset: () => void) => void;
}

export interface DataTabProps {
  onBeforeRestore: () => void;
  onAfterRestore: () => void;
}
