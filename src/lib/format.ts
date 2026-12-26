import type {
  CompletionStatus,
  ControllerSupport,
  LauncherType,
  MetadataSourceConfig,
  MetadataSourceId,
  StoreLauncherType,
} from '../types/arcus';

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

export const STORE_LAUNCHERS: StoreLauncherType[] = [
  'steam',
  'epic',
  'gog',
  'ea',
  'xbox',
  'ubisoft',
];

export const STORE_LOGIN_URLS: Record<StoreLauncherType, string> = {
  steam: 'https://store.steampowered.com/login/',
  epic: 'https://www.epicgames.com/id/login',
  gog: 'https://login.gog.com/',
  ea: 'https://signin.ea.com/',
  xbox: 'https://login.live.com/',
  ubisoft: 'https://connect.ubisoft.com/',
};

export function normalizeControllerSupport(raw: string | null | undefined): ControllerSupport {
  if (!raw) return 'km_only';
  const norm = raw.trim().toLowerCase();
  if (norm === 'controller' || norm === 'full' || norm === 'partial') {
    return 'controller';
  }
  return 'km_only';
}

export const CONTROLLER_LABELS: Record<ControllerSupport, string> = {
  controller: 'Controller Support',
  km_only: 'Keyboard & Mouse',
};

export const STATUS_LABELS: Record<CompletionStatus, string> = {
  unplayed: 'Unplayed',
  playing: 'Playing',
  completed: 'Completed',
  dropped: 'Dropped',
};

export const METADATA_SOURCE_META: Record<
  MetadataSourceId,
  { name: string; requiresKey: boolean; description: string }
> = {
  steam: {
    name: 'Steam',
    requiresKey: false,
    description: 'Keyless — ready out of the box (metadata, controller support & official CDN art)',
  },
  igdb: {
    name: 'IGDB',
    requiresKey: true,
    description: 'Requires Twitch Client ID & Client Secret (franchise series, metadata & artwork)',
  },
  launchbox: {
    name: 'LaunchBox',
    requiresKey: false,
    description: 'Keyless — ready out of the box (retro & PC box art, fanart & clear logos)',
  },
  gog: {
    name: 'GOG',
    requiresKey: false,
    description: 'Keyless — ready out of the box (catalog metadata, covers & backgrounds)',
  },
  steamgriddb: {
    name: 'SteamGridDB',
    requiresKey: true,
    description: 'Requires SteamGridDB API Key (community 2:3 grids, heroes & transparent logos)',
  },
};

export const DEFAULT_METADATA_SOURCES: MetadataSourceConfig[] = [
  { id: 'steam', enabled: true },
  { id: 'igdb', enabled: true },
  { id: 'launchbox', enabled: true },
  { id: 'gog', enabled: true },
  { id: 'steamgriddb', enabled: true },
];
