import { convertFileSrc } from '@tauri-apps/api/core';
import type { BannerManifest, PlatformBannerEntry } from '../types/arcus';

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
