import type {
  CompletionStatus,
  ControllerSupport,
  LauncherType,
} from '../types/arcus';

export function formatPlaytime(seconds: number): string {
  if (seconds <= 0) return '0m';
  const totalMinutes = Math.floor(seconds / 60);
  const hours = Math.floor(totalMinutes / 60);
  const minutes = totalMinutes % 60;
  if (hours === 0) return `${minutes}m`;
  if (minutes === 0) return `${hours}h`;
  return `${hours}h ${minutes}m`;
}

export function formatPlaytimeHours(seconds: number): string {
  const hours = Math.floor(seconds / 3600);
  return `${hours}h`;
}

export function formatBytes(bytes: number | null | undefined): string {
  if (!bytes || bytes <= 0) return 'Unknown size';
  const gb = bytes / (1024 * 1024 * 1024);
  if (gb >= 1) return `${gb.toFixed(1)} GB`;
  const mb = bytes / (1024 * 1024);
  return `${Math.round(mb)} MB`;
}

export function extractYear(releaseDate: string | null | undefined): string {
  if (!releaseDate) return '';
  const match = releaseDate.match(/^(\d{4})/);
  return match ? match[1] : '';
}

export function formatRelativeDate(iso: string | null | undefined): string {
  if (!iso) return 'Never';
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return 'Never';
  const diffMs = Date.now() - date.getTime();
  const diffMin = Math.floor(diffMs / 60000);
  if (diffMin < 1) return 'Just now';
  if (diffMin < 60) return `${diffMin}m ago`;
  const diffHours = Math.floor(diffMin / 60);
  if (diffHours < 24) return `${diffHours}h ago`;
  const diffDays = Math.floor(diffHours / 24);
  if (diffDays === 1) return 'Yesterday';
  if (diffDays < 30) return `${diffDays}d ago`;
  return date.toLocaleDateString('en-US', { month: 'short', day: 'numeric', year: 'numeric' });
}

export function formatSessionDate(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return iso;
  return date.toLocaleDateString('en-US', { month: 'short', day: 'numeric' });
}

export const LAUNCHER_LABELS: Record<LauncherType, string> = {
  steam: 'Steam',
  epic: 'Epic Games',
  gog: 'GOG',
  ea: 'EA App',
  xbox: 'Xbox / Game Pass',
  ubisoft: 'Ubisoft Connect',
  emulator: 'Emulators',
  custom: 'Manual',
};

export const STORE_LAUNCHERS: Exclude<LauncherType, 'emulator' | 'custom'>[] = [
  'steam',
  'epic',
  'gog',
  'ea',
  'xbox',
  'ubisoft',
];

export const CONTROLLER_LABELS: Record<ControllerSupport, string> = {
  full: 'Full Controller Support',
  partial: 'Partial Controller',
  km_only: 'K&M Only',
};

export const CONTROLLER_SHORT_LABELS: Record<ControllerSupport, string> = {
  full: 'Full',
  partial: 'Partial',
  km_only: 'K&M Only',
};

export const STATUS_LABELS: Record<CompletionStatus, string> = {
  unplayed: 'Unplayed',
  playing: 'Playing',
  completed: 'Completed',
  dropped: 'Dropped',
};

export const EMULATOR_PRESETS = [
  {
    id: 'pcsx2',
    name: 'PCSX2',
    defaultArgs: '-batch -fullscreen "{rom_path}"',
    platforms: ['PS2'],
    extensions: ['.iso', '.chd', '.cso', '.gz'],
  },
  {
    id: 'dolphin',
    name: 'Dolphin',
    defaultArgs: '-b -e "{rom_path}"',
    platforms: ['GameCube', 'Wii'],
    extensions: ['.rvz', '.iso', '.gcz', '.wbfs'],
  },
  {
    id: 'duckstation',
    name: 'DuckStation',
    defaultArgs: '-batch -fullscreen "{rom_path}"',
    platforms: ['PS1'],
    extensions: ['.chd', '.cue', '.pbp', '.m3u'],
  },
  {
    id: 'rpcs3',
    name: 'RPCS3',
    defaultArgs: '--no-gui "{rom_path}"',
    platforms: ['PS3'],
    extensions: ['.bin', '.iso'],
  },
  {
    id: 'cemu',
    name: 'Cemu',
    defaultArgs: '-f -g "{rom_path}"',
    platforms: ['Wii U'],
    extensions: ['.wua', '.wux', '.wud', '.rpx'],
  },
  {
    id: 'retroarch',
    name: 'RetroArch',
    defaultArgs: '-f -L cores/core.dll "{rom_path}"',
    platforms: ['SNES', 'GBA', 'Mega Drive', 'N64'],
    extensions: ['.sfc', '.smc', '.gba', '.md', '.z64', '.zip'],
  },
  {
    id: 'ppsspp',
    name: 'PPSSPP',
    defaultArgs: '--fullscreen "{rom_path}"',
    platforms: ['PSP'],
    extensions: ['.iso', '.cso', '.chd'],
  },
];

export function platformKeyFromLabel(label: string): string {
  const norm = label.trim().toLowerCase();
  if (norm === 'pc' || norm === 'windows') return 'pc';
  if (norm.includes('ps2') || norm.includes('playstation 2')) return 'ps2';
  if (norm.includes('ps1') || norm.includes('playstation')) return 'ps1';
  if (norm.includes('gamecube')) return 'gamecube';
  if (norm.includes('wii')) return 'wii';
  if (norm.includes('snes')) return 'snes';
  return norm.replace(/\s+/g, '_');
}
