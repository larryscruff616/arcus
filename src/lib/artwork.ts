import { convertFileSrc } from '@tauri-apps/api/core';
import type { BannerManifest, BannerVariant, Game, PlatformBannerEntry, StoreLauncherType } from '../types/arcus';

const STORE_BANNER_IDS: Record<StoreLauncherType, string> = {
  gog: 'gog',
  steam: 'steam',
  epic: 'epic-games',
  ea: 'ea-app',
  xbox: 'xbox-pc',
  ubisoft: 'ubisoft-connect',
};

const STORE_BANNER_ID_SET = new Set<string>(Object.values(STORE_BANNER_IDS));
const EXTERNAL_URL_RE = /^(?:https?:\/\/|asset:\/\/|tauri:\/\/|data:|blob:)/i;
const isExternalOrAssetUrl = (value: string): boolean => EXTERNAL_URL_RE.test(value);
const isAbsoluteOrUrl = (value: string): boolean =>
  isExternalOrAssetUrl(value) || value.startsWith('/') || value.startsWith('\\\\') || /^[a-zA-Z]:[/\\]/.test(value);
const escapeRegExp = (value: string): string => value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

function matchesWithWordBoundary(haystack: string, candidate: string): boolean {
  if (!candidate) return false;
  return haystack === candidate || new RegExp(`(?:^|[^a-z0-9])${escapeRegExp(candidate)}(?:$|[^a-z0-9])`, 'i').test(haystack);
}

/** Convert a local disk path into a Tauri asset URL safe for WebView2 <img> tags. */
export function toAssetUrl(path: string | null | undefined): string | undefined {
  const trimmed = path?.trim();
  if (!trimmed) return undefined;
  if (isExternalOrAssetUrl(trimmed)) return trimmed;
  let normalized = trimmed;
  if (/^(?:\\\\\?\\UNC\\|\/\/\?\/UNC\/)/i.test(normalized)) {
    normalized = '//' + normalized.slice(8).replace(/\\/g, '/');
  } else if (normalized.startsWith('\\\\?\\') || normalized.startsWith('//?/')) {
    normalized = normalized.slice(4);
  }
  try {
    return convertFileSrc(normalized);
  } catch {
    return undefined;
  }
}

/** Derive the cached thumbnail path from a full artwork cache path (`.../artwork/full/...`). */
function deriveThumbPath(path: string | null | undefined): string | undefined {
  const trimmed = path?.trim();
  if (!trimmed || isExternalOrAssetUrl(trimmed)) return undefined;
  const regex = /([/\\])artwork([/\\])full([/\\])/gi;
  let lastMatch: RegExpExecArray | null = null;
  for (let m = regex.exec(trimmed); m !== null; m = regex.exec(trimmed)) lastMatch = m;
  if (!lastMatch) return undefined;
  const [, sep1, sep2, sep3] = lastMatch;
  return `${trimmed.slice(0, lastMatch.index)}${sep1}artwork${sep2}thumb${sep3}${trimmed.slice(lastMatch.index + lastMatch[0].length)}`;
}

/** Convert a local artwork path to a Tauri asset URL, preferring the cached thumbnail when available. */
export const toThumbAssetUrl = (path: string | null | undefined): string | undefined =>
  toAssetUrl(deriveThumbPath(path) ?? path);

const BANNER_SYNONYMS: Record<string, string[]> = {
  pc: ['windows', 'pc', 'steam', 'microsoft windows'],
  ps1: ['playstation 1', 'playstation', 'psx', 'sony playstation', 'ps1'],
  ps2: ['playstation 2', 'sony playstation 2', 'ps2'],
  ps3: ['playstation 3', 'sony playstation 3', 'ps3'],
  ps4: ['playstation 4', 'sony playstation 4', 'ps4'],
  ps5: ['playstation 5', 'sony playstation 5', 'ps5'],
  psp: ['playstation portable', 'sony psp', 'psp'],
  'ps-vita': ['playstation vita', 'ps vita', 'vita'],
  'mega-drive': ['sega genesis', 'sega mega drive', 'mega drive', 'genesis'],
  snes: ['super nintendo entertainment system', 'super nintendo', 'super famicom', 'super nes', 'snes'],
  nes: ['nintendo entertainment system', 'famicom', 'nes'],
  'pc-engine': ['pc engine cd', 'pc-engine cd', 'pc engine', 'pc-engine', 'turbografx-16', 'turbografx', 'tg-16', 'tg16'],
  gamecube: ['nintendo gamecube', 'gamecube', 'ngc', 'gc'],
  n64: ['nintendo 64', 'n64'],
  gba: ['nintendo game boy advance', 'game boy advance', 'gba'],
  gbc: ['nintendo game boy color', 'game boy color', 'gbc'],
  gb: ['nintendo game boy', 'game boy'],
  nds: ['nintendo ds', 'nds', 'ds'],
  '3ds': ['nintendo 3ds', '3ds'],
  'wii-u': ['nintendo wii u', 'wii u', 'wiiu'],
  wii: ['nintendo wii', 'wii'],
  'nintendo-switch-2': ['nintendo switch 2', 'switch 2', 'nintendo-switch-2'],
  switch: ['nintendo switch', 'switch'],
  'neo-geo-cd': ['snk neo geo cd', 'neo geo cd', 'neogeo cd', 'neo-geo cd'],
  'xbox-series': ['xbox series x|s', 'xbox series x', 'xbox series s', 'xbox series'],
  'xbox-one': ['xbox one'],
  'xbox-360': ['xbox 360', 'x360'],
  'wonderswan-color': ['wonderswan color', 'wsc'],
};

const SORTED_BANNER_SYNONYMS = Object.entries(BANNER_SYNONYMS)
  .flatMap(([key, list]) => list.map((term) => ({ key, term, list })))
  .sort((a, b) => b.term.length - a.term.length);

/** Case-insensitive lookup for a platform's Banner Depot entry by id, name, or alias. */
function findBannerEntry(manifest: BannerManifest | null, platformLabel: string | null | undefined): PlatformBannerEntry | null {
  const needle = platformLabel?.trim().toLowerCase();
  if (!manifest || !needle) return null;

  for (const e of manifest.platforms) {
    if (e.id.toLowerCase() === needle || e.name.toLowerCase() === needle || e.aliases.some((a) => a.toLowerCase() === needle)) {
      return e;
    }
  }
  for (const { key, term, list } of SORTED_BANNER_SYNONYMS) {
    if (!matchesWithWordBoundary(needle, term)) continue;
    const found =
      manifest.platforms.find((e) => e.id.toLowerCase() === key) ??
      manifest.platforms.find((e) => e.name.toLowerCase() === key) ??
      manifest.platforms.find((e) => e.aliases.some((a) => list.includes(a.toLowerCase()))) ??
      manifest.platforms.find((e) => matchesWithWordBoundary(e.id.toLowerCase(), key));
    if (found) return found;
  }
  let best: { entry: PlatformBannerEntry; len: number } | null = null;
  for (const entry of manifest.platforms) {
    for (const field of [entry.name.toLowerCase(), entry.id.toLowerCase()]) {
      if (field.length >= 3 && matchesWithWordBoundary(needle, field) && (!best || field.length > best.len)) {
        best = { entry, len: field.length };
      }
    }
  }
  return best?.entry ?? null;
}

/** Merge generic PC variants into PC storefront banner entries (deduplicated by `file`). */
export function getStorefrontBannerVariants(manifest: BannerManifest | null, entry: PlatformBannerEntry): BannerVariant[] {
  if (!STORE_BANNER_ID_SET.has(entry.id.toLowerCase())) return entry.variants;
  const pcEntry = findBannerEntry(manifest, 'pc');
  if (!pcEntry || pcEntry.id === entry.id) return entry.variants;
  const seen = new Set<string>();
  return [...entry.variants, ...pcEntry.variants].filter((v) => !seen.has(v.file) && Boolean(seen.add(v.file)));
}

function resolveEntryBannerUrl(
  entry: PlatformBannerEntry,
  selectedMap: Record<string, string>,
  customMap: Record<string, string>,
  extraVariants?: BannerVariant[]
): string | undefined {
  const customPath = customMap[entry.id]?.trim();
  if (customPath) return toAssetUrl(customPath);

  const selectedFile = selectedMap[entry.id]?.trim();
  if (selectedFile) {
    const variant =
      entry.variants.find((v) => v.file === selectedFile) ??
      extraVariants?.find((v) => v.file === selectedFile);
    if (variant?.resolved_file_path) return toAssetUrl(variant.resolved_file_path);
    if (isAbsoluteOrUrl(selectedFile)) return toAssetUrl(selectedFile);
  }

  if (entry.resolved_default_path) return toAssetUrl(entry.resolved_default_path);
  const def = entry.variants.find((v) => v.file === entry.default_banner) ?? entry.variants[0];
  if (def?.resolved_file_path) return toAssetUrl(def.resolved_file_path);
  return def?.file && isAbsoluteOrUrl(def.file) ? toAssetUrl(def.file) : undefined;
}

/** Resolve the active banner URL (custom upload, selected variant, or EU default) for a platform label. */
function resolvePlatformBannerUrl(
  manifest: BannerManifest | null,
  platformLabel: string | null | undefined,
  selectedMap: Record<string, string>,
  customMap: Record<string, string> = {}
): string | undefined {
  const entry = findBannerEntry(manifest, platformLabel);
  return entry ? resolveEntryBannerUrl(entry, selectedMap, customMap) : undefined;
}

function resolvePlatformOrPcBanner(
  manifest: BannerManifest | null,
  platformLabel: string | undefined,
  selectedMap: Record<string, string>,
  customMap: Record<string, string>
): string | undefined {
  if (platformLabel && platformLabel.toLowerCase() !== 'pc') {
    const specific = resolvePlatformBannerUrl(manifest, platformLabel, selectedMap, customMap);
    if (specific) return specific;
  }
  return resolvePlatformBannerUrl(manifest, 'pc', selectedMap, customMap);
}

/** Resolve the active banner URL for a specific game, respecting per-storefront selections. */
export function resolveGameBannerUrl(
  manifest: BannerManifest | null,
  game: Game,
  selectedMap: Record<string, string>,
  customMap: Record<string, string> = {}
): string | undefined {
  const src = game.sources?.find((s) => s.is_default) ?? game.sources?.[0];
  const platformLabel = src?.platform_label?.trim();
  if (!src || src.launcher_type === 'custom') {
    return resolvePlatformOrPcBanner(manifest, platformLabel, selectedMap, customMap);
  }
  if (src.launcher_type === 'emulator') {
    return resolvePlatformBannerUrl(manifest, platformLabel, selectedMap, customMap);
  }
  const storeEntry = findBannerEntry(manifest, STORE_BANNER_IDS[src.launcher_type]);
  if (storeEntry) {
    const pcEntry = findBannerEntry(manifest, 'pc');
    const url = resolveEntryBannerUrl(storeEntry, selectedMap, customMap, pcEntry?.variants);
    if (url) return url;
  }
  return resolvePlatformOrPcBanner(manifest, platformLabel, selectedMap, customMap);
}

/** Resolve the banner URL for a collection: shared banner if uniform, or `multi-system` when 2+ differ. */
export function resolveCollectionBannerUrl(
  manifest: BannerManifest | null,
  memberGames: Game[],
  selectedMap: Record<string, string>,
  customMap: Record<string, string> = {}
): string | undefined {
  if (!manifest || memberGames.length === 0) return undefined;
  const uniqueUrls = new Set<string>();
  for (const game of memberGames) {
    const url = resolveGameBannerUrl(manifest, game, selectedMap, customMap);
    if (url) uniqueUrls.add(url);
  }
  if (uniqueUrls.size === 1) return uniqueUrls.values().next().value;
  return uniqueUrls.size >= 2
    ? resolvePlatformBannerUrl(manifest, 'multi-system', selectedMap, customMap)
    : undefined;
}

