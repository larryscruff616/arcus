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

/**
 * Convert a local disk path into a Tauri asset URL safe for WebView2 <img> tags.
 * Leaves HTTP(S) URLs and data/asset URLs untouched.
 */
export function toAssetUrl(path: string | null | undefined): string | undefined {
  if (!path) return undefined;
  const trimmed = path.trim();
  if (!trimmed) return undefined;
  if (
    trimmed.startsWith('http://') ||
    trimmed.startsWith('https://') ||
    trimmed.startsWith('asset://') ||
    trimmed.startsWith('tauri://') ||
    trimmed.startsWith('https://asset.localhost') ||
    trimmed.startsWith('http://asset.localhost') ||
    trimmed.startsWith('data:')
  ) {
    return trimmed;
  }
  let normalized = trimmed;
  if (normalized.startsWith('\\\\?\\UNC\\') || normalized.startsWith('//?/UNC/')) {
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
 * Returns `undefined` if `path` is empty or does not match that pattern.
 */
export function deriveThumbPath(path: string | null | undefined): string | undefined {
  if (!path) return undefined;
  const trimmed = path.trim();
  if (!trimmed) return undefined;
  if (trimmed.includes('/artwork/full/')) {
    return trimmed.replace('/artwork/full/', '/artwork/thumb/');
  }
  if (trimmed.includes('\\artwork\\full\\')) {
    return trimmed.replace('\\artwork\\full\\', '\\artwork\\thumb\\');
  }
  return undefined;
}

/**
 * Convert a local artwork path to a Tauri asset URL, preferring the cached
 * thumbnail path when `path` points under `artwork/full/`.
 */
export function toThumbAssetUrl(path: string | null | undefined): string | undefined {
  return toAssetUrl(deriveThumbPath(path) ?? path);
}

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

  // Soft alias/common synonym normalization
  const synonyms: Record<string, string[]> = {
    pc: ['windows', 'pc', 'steam', 'microsoft windows'],
    ps1: ['playstation', 'psx', 'sony playstation'],
    ps2: ['playstation 2', 'sony playstation 2'],
    ps3: ['playstation 3', 'sony playstation 3'],
    ps4: ['playstation 4', 'sony playstation 4'],
    ps5: ['playstation 5', 'sony playstation 5'],
    psp: ['playstation portable', 'sony psp'],
    'ps-vita': ['playstation vita', 'ps vita', 'vita'],
    'mega-drive': ['sega genesis', 'genesis', 'mega drive', 'sega mega drive'],
    snes: ['super nintendo', 'super famicom', 'snes'],
    nes: ['nintendo entertainment system', 'famicom', 'nes'],
    gamecube: ['nintendo gamecube', 'ngc', 'gc'],
    n64: ['nintendo 64', 'n64'],
    gba: ['game boy advance', 'nintendo game boy advance'],
    gbc: ['game boy color', 'nintendo game boy color'],
    gb: ['game boy', 'nintendo game boy'],
    nds: ['nintendo ds', 'ds'],
    '3ds': ['nintendo 3ds', '3ds'],
    wii: ['nintendo wii', 'wii'],
    'wii-u': ['nintendo wii u', 'wii u', 'wiiu'],
    switch: ['nintendo switch', 'switch'],
    'neo-geo-cd': ['neo geo cd', 'snk neo geo cd', 'neogeo cd', 'neo-geo cd'],
  };

  for (const [key, list] of Object.entries(synonyms)) {
    if (list.some((s) => needle === s || needle.includes(s))) {
      const found = manifest.platforms.find(
        (e) =>
          e.id.toLowerCase() === key ||
          e.id.toLowerCase().includes(key) ||
          e.name.toLowerCase() === key ||
          e.aliases.some((a) => list.includes(a.toLowerCase()))
      );
      if (found) return found;
    }
  }

  // Substring fallback on name/id
  return (
    manifest.platforms.find(
      (e) =>
        (e.name.length >= 3 && needle.includes(e.name.toLowerCase())) ||
        (e.id.length >= 3 && needle.includes(e.id.toLowerCase()))
    ) ?? null
  );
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

  const customPath = customMap[entry.id];
  if (customPath) return toAssetUrl(customPath);

  const selectedFile = selectedMap[entry.id];
  if (selectedFile) {
    const variant = entry.variants.find((v) => v.file === selectedFile);
    if (variant?.resolved_file_path) return toAssetUrl(variant.resolved_file_path);
    return toAssetUrl(selectedFile);
  }

  if (entry.resolved_default_path) return toAssetUrl(entry.resolved_default_path);
  const defVariant = entry.variants.find((v) => v.file === entry.default_banner) ?? entry.variants[0];
  return toAssetUrl(defVariant?.resolved_file_path ?? defVariant?.file);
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
  if (!src || src.launcher_type === 'custom') {
    return resolvePlatformBannerUrl(manifest, 'pc', selectedMap, customMap);
  }
  if (src.launcher_type === 'emulator') {
    return resolvePlatformBannerUrl(manifest, src.platform_label, selectedMap, customMap);
  }

  const storeBannerId = STORE_BANNER_IDS[src.launcher_type];
  const storeEntry = findBannerEntry(manifest, storeBannerId);
  const pcEntry = findBannerEntry(manifest, 'pc');

  if (storeEntry) {
    const customPath = customMap[storeEntry.id];
    if (customPath) return toAssetUrl(customPath);

    const selectedFile = selectedMap[storeEntry.id];
    if (selectedFile) {
      const storeVariant = storeEntry.variants.find((v) => v.file === selectedFile);
      if (storeVariant?.resolved_file_path) return toAssetUrl(storeVariant.resolved_file_path);
      const pcVariant = pcEntry?.variants.find((v) => v.file === selectedFile);
      if (pcVariant?.resolved_file_path) return toAssetUrl(pcVariant.resolved_file_path);
      return toAssetUrl(selectedFile);
    }

    if (storeEntry.resolved_default_path) return toAssetUrl(storeEntry.resolved_default_path);
    const defVariant =
      storeEntry.variants.find((v) => v.file === storeEntry.default_banner) ??
      storeEntry.variants[0];
    if (defVariant?.resolved_file_path ?? defVariant?.file) {
      return toAssetUrl(defVariant?.resolved_file_path ?? defVariant?.file);
    }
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
