import { convertFileSrc } from '@tauri-apps/api/core';
import type {
  BannerManifest,
  BannerVariant,
  Game,
  PlatformBannerEntry,
  StoreLauncherType,
} from '../types/arcus';

export const STORE_BANNER_IDS: Record<StoreLauncherType, string> = {
  gog: 'gog',
  steam: 'steam',
  epic: 'epic-games',
  ea: 'ea-app',
  xbox: 'xbox-pc',
  ubisoft: 'ubisoft-connect',
};

const STORE_BANNER_ID_SET = new Set<string>(Object.values(STORE_BANNER_IDS));

function isExternalOrAssetUrl(value: string): boolean {
  const lower = value.toLowerCase();
  return (
    lower.startsWith('http://') ||
    lower.startsWith('https://') ||
    lower.startsWith('asset://') ||
    lower.startsWith('tauri://') ||
    lower.startsWith('data:') ||
    lower.startsWith('blob:')
  );
}

/**
 * Convert a local disk path into a Tauri asset URL safe for WebView2 <img> tags.
 * Leaves HTTP(S) URLs and data/blob/asset/tauri URLs untouched.
 */
export function toAssetUrl(path: string | null | undefined): string | undefined {
  if (!path) return undefined;
  const trimmed = path.trim();
  if (!trimmed) return undefined;
  if (isExternalOrAssetUrl(trimmed)) {
    return trimmed;
  }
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

/**
 * Derive the cached thumbnail path from a full artwork cache path
 * (`.../artwork/full/...` or `...\artwork\full\...`).
 * Returns `undefined` if `path` is empty, a URL, or does not match that pattern.
 */
export function deriveThumbPath(path: string | null | undefined): string | undefined {
  if (!path) return undefined;
  const trimmed = path.trim();
  if (!trimmed || isExternalOrAssetUrl(trimmed)) return undefined;

  const regex = /([/\\])artwork([/\\])full([/\\])/gi;
  let lastMatch: RegExpExecArray | null = null;
  let match: RegExpExecArray | null;
  while ((match = regex.exec(trimmed)) !== null) {
    lastMatch = match;
  }
  if (!lastMatch) return undefined;

  const [, sep1, sep2, sep3] = lastMatch;
  const replacement = `${sep1}artwork${sep2}thumb${sep3}`;
  return (
    trimmed.slice(0, lastMatch.index) +
    replacement +
    trimmed.slice(lastMatch.index + lastMatch[0].length)
  );
}

/**
 * Convert a local artwork path to a Tauri asset URL, preferring the cached
 * thumbnail path when `path` points under `artwork/full/`.
 */
export function toThumbAssetUrl(path: string | null | undefined): string | undefined {
  return toAssetUrl(deriveThumbPath(path) ?? path);
}

function escapeRegExp(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

function matchesWithWordBoundary(haystack: string, candidate: string): boolean {
  if (!candidate) return false;
  if (haystack === candidate) return true;
  const pattern = new RegExp(`(?:^|[^a-z0-9])${escapeRegExp(candidate)}(?:$|[^a-z0-9])`, 'i');
  return pattern.test(haystack);
}

function isAbsoluteOrUrl(value: string): boolean {
  if (isExternalOrAssetUrl(value)) return true;
  if (value.startsWith('/')) return true;
  if (/^[a-zA-Z]:[/\\]/.test(value)) return true;
  if (value.startsWith('\\\\')) return true;
  return false;
}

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

const SORTED_BANNER_SYNONYMS: Array<{ key: string; term: string; list: string[] }> = Object.entries(
  BANNER_SYNONYMS
)
  .flatMap(([key, list]) => list.map((term) => ({ key, term, list })))
  .sort((a, b) => b.term.length - a.term.length);

/**
 * Case-insensitive lookup for a platform's Banner Depot entry by id, name, or alias.
 */
export function findBannerEntry(
  manifest: BannerManifest | null,
  platformLabel: string | null | undefined
): PlatformBannerEntry | null {
  if (!manifest || !platformLabel) return null;
  const needle = platformLabel.trim().toLowerCase();
  if (!needle) return null;

  // Exact match on id, name, or alias first
  for (const entry of manifest.platforms) {
    if (entry.id.toLowerCase() === needle) return entry;
    if (entry.name.toLowerCase() === needle) return entry;
    if (entry.aliases.some((a) => a.toLowerCase() === needle)) return entry;
  }

  // Soft alias/common synonym normalization sorted longest/most-specific first
  for (const { key, term, list } of SORTED_BANNER_SYNONYMS) {
    if (!matchesWithWordBoundary(needle, term)) continue;
    const found =
      manifest.platforms.find((e) => e.id.toLowerCase() === key) ??
      manifest.platforms.find((e) => e.name.toLowerCase() === key) ??
      manifest.platforms.find((e) => e.aliases.some((a) => list.includes(a.toLowerCase()))) ??
      manifest.platforms.find((e) => matchesWithWordBoundary(e.id.toLowerCase(), key));
    if (found) return found;
  }

  // Longest word-boundary fallback on name/id
  let bestFallback: { entry: PlatformBannerEntry; len: number } | null = null;
  for (const entry of manifest.platforms) {
    const nameLower = entry.name.toLowerCase();
    const idLower = entry.id.toLowerCase();
    if (nameLower.length >= 3 && matchesWithWordBoundary(needle, nameLower)) {
      if (!bestFallback || nameLower.length > bestFallback.len) {
        bestFallback = { entry, len: nameLower.length };
      }
    }
    if (idLower.length >= 3 && matchesWithWordBoundary(needle, idLower)) {
      if (!bestFallback || idLower.length > bestFallback.len) {
        bestFallback = { entry, len: idLower.length };
      }
    }
  }
  return bestFallback?.entry ?? null;
}

/**
 * For PC storefront banner entries (gog, steam, epic-games, ea-app, xbox-pc, ubisoft-connect),
 * merge in the generic PC entry's variants (deduplicated by `file`) so Settings shows both
 * store-specific and PC banners under every storefront.
 */
export function getStorefrontBannerVariants(
  manifest: BannerManifest | null,
  entry: PlatformBannerEntry
): BannerVariant[] {
  if (!STORE_BANNER_ID_SET.has(entry.id.toLowerCase())) {
    return entry.variants;
  }
  const pcEntry = findBannerEntry(manifest, 'pc');
  if (!pcEntry || pcEntry.id === entry.id) {
    return entry.variants;
  }
  const seen = new Set<string>();
  const merged: BannerVariant[] = [];
  for (const variant of [...entry.variants, ...pcEntry.variants]) {
    if (!seen.has(variant.file)) {
      seen.add(variant.file);
      merged.push(variant);
    }
  }
  return merged;
}

/**
 * Resolve the active banner URL (custom upload, selected variant, or EU default) for a platform label.
 */
export function resolvePlatformBannerUrl(
  manifest: BannerManifest | null,
  platformLabel: string | null | undefined,
  selectedMap: Record<string, string>,
  customMap: Record<string, string> = {}
): string | undefined {
  const entry = findBannerEntry(manifest, platformLabel);
  if (!entry) return undefined;

  const customPath = customMap[entry.id]?.trim();
  if (customPath) return toAssetUrl(customPath);

  const selectedFile = selectedMap[entry.id]?.trim();
  if (selectedFile) {
    const variant = entry.variants.find((v) => v.file === selectedFile);
    if (variant?.resolved_file_path) return toAssetUrl(variant.resolved_file_path);
    if (isAbsoluteOrUrl(selectedFile)) return toAssetUrl(selectedFile);
  }

  if (entry.resolved_default_path) return toAssetUrl(entry.resolved_default_path);
  const defVariant = entry.variants.find((v) => v.file === entry.default_banner) ?? entry.variants[0];
  if (defVariant?.resolved_file_path) return toAssetUrl(defVariant.resolved_file_path);
  if (defVariant?.file && isAbsoluteOrUrl(defVariant.file)) return toAssetUrl(defVariant.file);
  return undefined;
}

/**
 * Resolve the active banner URL for a specific game, respecting per-storefront banner selections
 * (including PC banner variants assigned to a storefront).
 */
export function resolveGameBannerUrl(
  manifest: BannerManifest | null,
  game: Game,
  selectedMap: Record<string, string>,
  customMap: Record<string, string> = {}
): string | undefined {
  const src = game.sources?.find((s) => s.is_default) ?? game.sources?.[0];
  const platformLabel = src?.platform_label?.trim();
  if (!src || src.launcher_type === 'custom') {
    if (platformLabel && platformLabel.toLowerCase() !== 'pc') {
      const specific = resolvePlatformBannerUrl(manifest, platformLabel, selectedMap, customMap);
      if (specific) return specific;
    }
    return resolvePlatformBannerUrl(manifest, 'pc', selectedMap, customMap);
  }
  if (src.launcher_type === 'emulator') {
    return resolvePlatformBannerUrl(manifest, platformLabel, selectedMap, customMap);
  }

  const storeBannerId = STORE_BANNER_IDS[src.launcher_type];
  const storeEntry = findBannerEntry(manifest, storeBannerId);
  const pcEntry = findBannerEntry(manifest, 'pc');

  if (storeEntry) {
    const customPath = customMap[storeEntry.id]?.trim();
    if (customPath) return toAssetUrl(customPath);

    const selectedFile = selectedMap[storeEntry.id]?.trim();
    if (selectedFile) {
      const storeVariant = storeEntry.variants.find((v) => v.file === selectedFile);
      if (storeVariant?.resolved_file_path) return toAssetUrl(storeVariant.resolved_file_path);
      const pcVariant = pcEntry?.variants.find((v) => v.file === selectedFile);
      if (pcVariant?.resolved_file_path) return toAssetUrl(pcVariant.resolved_file_path);
      if (isAbsoluteOrUrl(selectedFile)) return toAssetUrl(selectedFile);
    }

    if (storeEntry.resolved_default_path) return toAssetUrl(storeEntry.resolved_default_path);
    const defVariant =
      storeEntry.variants.find((v) => v.file === storeEntry.default_banner) ??
      storeEntry.variants[0];
    if (defVariant?.resolved_file_path) return toAssetUrl(defVariant.resolved_file_path);
    if (defVariant?.file && isAbsoluteOrUrl(defVariant.file)) return toAssetUrl(defVariant.file);
  }

  if (platformLabel && platformLabel.toLowerCase() !== 'pc') {
    const specific = resolvePlatformBannerUrl(manifest, platformLabel, selectedMap, customMap);
    if (specific) return specific;
  }

  return resolvePlatformBannerUrl(manifest, 'pc', selectedMap, customMap);
}

/**
 * Resolve the banner URL for a collection based on its member games.
 * Returns the shared platform/storefront banner when all resolved games match,
 * or the `multi-system` banner when 2+ distinct banners are represented.
 */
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

  if (uniqueUrls.size === 1) {
    return uniqueUrls.values().next().value;
  }
  if (uniqueUrls.size >= 2) {
    return resolvePlatformBannerUrl(manifest, 'multi-system', selectedMap, customMap);
  }
  return undefined;
}
