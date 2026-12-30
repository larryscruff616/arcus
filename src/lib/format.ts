import type {
  AppSettings,
  Category,
  CollectionVisibilitySettings,
  CompletionStatus,
  ControllerSupport,
  CoverAspectRatio,
  CoverFitMode,
  EditionTag,
  Game,
  GenerationRule,
  LauncherType,
  LibraryFilterState,
  MetadataRoutingKey,
  MetadataSourceConfig,
  MetadataSourceId,
  Series,
  SidebarLayoutSettings,
  SmartCategoryRules,
  SourceMetadataRoute,
  StoreLauncherType,
} from '../types/arcus';

export function stripTrademarkSymbols(raw: string): string {
  return raw
    .replace(/[®™©℠]/g, '')
    .replace(/\((?:r|tm|c)\)/gi, '')
    .replace(/\s+/g, ' ')
    .trim();
}

const TITLE_CASE_PREPOSITIONS = new Set([
  'of',
  'in',
  'on',
  'at',
  'to',
  'for',
  'by',
  'with',
  'from',
  'into',
  'onto',
  'upon',
  'over',
  'under',
  'about',
  'as',
  'per',
  'via',
  'between',
  'through',
  'without',
  'against',
  'during',
  'before',
  'after',
  'above',
  'below',
  'among',
  'near',
  'past',
  'off',
  'out',
  'up',
  'down',
]);

const HYPHEN_LOWERCASE_WORDS = new Set([
  ...TITLE_CASE_PREPOSITIONS,
  'a',
  'an',
  'the',
  'and',
  'or',
  'but',
  'nor',
]);

const ORDINAL_RE = /^\d+(?:st|nd|rd|th)$/i;

const TITLE_CASE_ACRONYMS = new Set([
  'pc',
  'ps',
  'ps1',
  'ps2',
  'ps3',
  'ps4',
  'ps5',
  'psp',
  'psx',
  'nes',
  'snes',
  'n64',
  'gba',
  'gbc',
  'gb',
  'nds',
  'ds',
  '3ds',
  'ngc',
  'vr',
  'ar',
  'ai',
  'rpg',
  'jrpg',
  'fps',
  'tps',
  'rts',
  'mmo',
  'mmorpg',
  'dlc',
  'hd',
  'uhd',
  '4k',
  '2d',
  '3d',
  'dx',
  'dx11',
  'dx12',
  'cpu',
  'gpu',
  'usb',
  'dvd',
  'cd',
  'tv',
  'uk',
  'us',
  'usa',
  'eu',
  'jp',
  'goty',
  'ui',
  'ux',
  'api',
  'os',
  'dos',
  'xp',
]);

const TITLE_CASE_ROMAN_NUMERALS = new Set([
  'ii',
  'iii',
  'iv',
  'vi',
  'vii',
  'viii',
  'ix',
  'xi',
  'xii',
  'xiii',
  'xiv',
  'xv',
  'xvi',
  'xvii',
  'xviii',
  'xix',
  'xx',
]);

export function foldDiacritics(s: string): string {
  return s.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase();
}

export function toSmartTitleCase(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) return '';

  const parts = trimmed.split(/(\s+)/);
  const wordIndices: number[] = [];
  for (let i = 0; i < parts.length; i++) {
    if (parts[i] && !/^\s+$/.test(parts[i])) {
      wordIndices.push(i);
    }
  }
  const lastWordIdx = wordIndices[wordIndices.length - 1];
  const firstWordIdx = wordIndices[0];

  let afterColonOrDash = false;

  for (const idx of wordIndices) {
    const token = parts[idx];
    const isFirstWord = idx === firstWordIdx;
    const isLastWord = idx === lastWordIdx;

    if (token.includes('-')) {
      const segs = token.split(/(-)/);
      const wordSegIndices: number[] = [];
      for (let i = 0; i < segs.length; i++) {
        if (segs[i] && segs[i] !== '-') wordSegIndices.push(i);
      }
      const firstSegIdx = wordSegIndices[0];
      const lastSegIdx = wordSegIndices[wordSegIndices.length - 1];

      parts[idx] = segs
        .map((seg, segIdx) => {
          if (seg === '-' || !seg || /\p{Lu}/u.test(seg)) return seg;
          const m = seg.match(/^([^\p{L}\d]*)([\p{L}\d]+)([^\p{L}\d]*)$/u);
          const core = m ? m[2] : seg;
          if (ORDINAL_RE.test(core)) {
            return m ? `${m[1]}${core.toLowerCase()}${m[3]}` : seg.toLowerCase();
          }
          const coreLower = core.toLowerCase();
          if (
            TITLE_CASE_ACRONYMS.has(coreLower) ||
            TITLE_CASE_ROMAN_NUMERALS.has(coreLower)
          ) {
            return m ? `${m[1]}${core.toUpperCase()}${m[3]}` : seg.toUpperCase();
          }
          const isInternal = segIdx !== firstSegIdx && segIdx !== lastSegIdx;
          if (isInternal && HYPHEN_LOWERCASE_WORDS.has(coreLower)) {
            return seg;
          }
          return seg.replace(/\p{Ll}/u, (ch) => ch.toLocaleUpperCase());
        })
        .join('');
    } else if (!/\p{Lu}/u.test(token)) {
      const m = token.match(/^([^\p{L}\d]*)([\p{L}\d]+)([^\p{L}\d]*)$/u);
      const core = m ? m[2] : token.replace(/[^\p{L}\d]/gu, '');
      if (ORDINAL_RE.test(core)) {
        parts[idx] = m ? `${m[1]}${core.toLowerCase()}${m[3]}` : token.toLowerCase();
      } else {
        const coreLower = core.toLowerCase();
        if (
          TITLE_CASE_ACRONYMS.has(coreLower) ||
          TITLE_CASE_ROMAN_NUMERALS.has(coreLower)
        ) {
          parts[idx] = m ? `${m[1]}${core.toUpperCase()}${m[3]}` : token.toUpperCase();
        } else {
          const shouldKeepLower =
            !isFirstWord &&
            !isLastWord &&
            !afterColonOrDash &&
            TITLE_CASE_PREPOSITIONS.has(coreLower);
          if (!shouldKeepLower) {
            parts[idx] = token.replace(/\p{Ll}/u, (ch) => ch.toLocaleUpperCase());
          }
        }
      }
    }

    afterColonOrDash =
      token.endsWith(':') || token.endsWith('—') || token.endsWith('–') || token === '-';
  }

  return parts.join('');
}

export function ensureCollectionSuffix(name: string): string {
  const trimmed = name.trim();
  if (!trimmed) return '';
  if (/\bcollection$/i.test(trimmed)) return trimmed;
  return `${trimmed} Collection`;
}

export function formatBytes(bytes: number | null | undefined): string {
  if (bytes == null || !Number.isFinite(bytes) || bytes <= 0) return 'Unknown size';
  const gb = bytes / (1024 * 1024 * 1024);
  if (gb >= 1) return `${gb.toFixed(1)} GB`;
  const mb = bytes / (1024 * 1024);
  if (mb >= 1) {
    if (Math.round(mb) >= 1024) return '1.0 GB';
    return `${Math.round(mb)} MB`;
  }
  const kb = bytes / 1024;
  if (kb >= 1) {
    if (Math.round(kb) >= 1024) return '1 MB';
    return `${Math.round(kb)} KB`;
  }
  return `${Math.round(bytes)} B`;
}

const MONTH_NAME_TO_NUMBER: Record<string, number> = {
  jan: 1,
  january: 1,
  feb: 2,
  february: 2,
  mar: 3,
  march: 3,
  apr: 4,
  april: 4,
  may: 5,
  jun: 6,
  june: 6,
  jul: 7,
  july: 7,
  aug: 8,
  august: 8,
  sep: 9,
  sept: 9,
  september: 9,
  oct: 10,
  october: 10,
  nov: 11,
  november: 11,
  dec: 12,
  december: 12,
};

function validateYmd(
  year: number,
  month: number,
  day: number
): { year: number; month: number; day: number } | null {
  if (month < 1 || month > 12 || day < 1 || day > 31) return null;
  const probe = new Date(0);
  probe.setUTCFullYear(year, month - 1, day);
  if (
    probe.getUTCFullYear() !== year ||
    probe.getUTCMonth() !== month - 1 ||
    probe.getUTCDate() !== day
  ) {
    return null;
  }
  return { year, month, day };
}

function parseLooseDateToYmd(
  raw: string
): { year: number; month: number; day: number } | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;

  const isoMatch = trimmed.match(
    /^(\d{4})([./-])(\d{1,2})\2(\d{1,2})(?:[T\s]\d{1,2}:\d{2}(?::\d{2}(?:\.\d+)?)?(?:\s*(?:Z|[+-]\d{2}:?\d{2}))?)?$/i
  );
  if (isoMatch) {
    return validateYmd(Number(isoMatch[1]), Number(isoMatch[3]), Number(isoMatch[4]));
  }

  const dmyMatch = trimmed.match(/^(\d{1,2})([./-])(\d{1,2})\2(\d{4})$/);
  if (dmyMatch) {
    return validateYmd(Number(dmyMatch[4]), Number(dmyMatch[3]), Number(dmyMatch[1]));
  }

  const dayMonYearMatch = trimmed.match(/^(\d{1,2})\s+([A-Za-z]+)\.?,?\s+(\d{4})$/);
  if (dayMonYearMatch) {
    const month = MONTH_NAME_TO_NUMBER[dayMonYearMatch[2].toLowerCase()];
    if (!month) return null;
    return validateYmd(Number(dayMonYearMatch[3]), month, Number(dayMonYearMatch[1]));
  }

  const monDayYearMatch = trimmed.match(/^([A-Za-z]+)\.?\s+(\d{1,2}),?\s+(\d{4})$/);
  if (monDayYearMatch) {
    const month = MONTH_NAME_TO_NUMBER[monDayYearMatch[1].toLowerCase()];
    if (!month) return null;
    return validateYmd(Number(monDayYearMatch[3]), month, Number(monDayYearMatch[2]));
  }

  return null;
}

export function extractYear(releaseDate: string | null | undefined): string {
  if (!releaseDate) return '';
  const trimmed = releaseDate.trim();
  const match = trimmed.match(/^(\d{4})(?:$|[-./T\s])/);
  if (match) return match[1];
  const parsed = parseLooseDateToYmd(trimmed);
  return parsed ? String(parsed.year) : '';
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

export function formatIsoToDDMMYYYY(iso: string | null | undefined): string {
  if (!iso) return '';
  const trimmed = iso.trim();
  const parsed = parseLooseDateToYmd(trimmed);
  if (parsed) {
    return `${String(parsed.day).padStart(2, '0')}/${String(parsed.month).padStart(2, '0')}/${String(parsed.year).padStart(4, '0')}`;
  }
  if (/^\d{4}$/.test(trimmed)) {
    return `01/01/${trimmed}`;
  }
  return '';
}

export function parseDDMMYYYYToIso(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  const parsed = parseLooseDateToYmd(trimmed);
  if (parsed) {
    return `${String(parsed.year).padStart(4, '0')}-${String(parsed.month).padStart(2, '0')}-${String(parsed.day).padStart(2, '0')}`;
  }
  if (/^\d{4}$/.test(trimmed)) {
    return `${trimmed}-01-01`;
  }
  return null;
}

export const LAUNCHER_LABELS: Record<LauncherType, string> = {
  gog: 'GOG',
  steam: 'Steam',
  epic: 'Epic Games',
  ea: 'EA App',
  xbox: 'Xbox',
  ubisoft: 'Ubisoft Connect',
  emulator: 'Emulators',
  custom: 'Manual',
};

export const STORE_LAUNCHERS: StoreLauncherType[] = [
  'gog',
  'steam',
  'epic',
  'ea',
  'xbox',
  'ubisoft',
];

export const METADATA_ROUTING_KEYS: MetadataRoutingKey[] = [
  'gog',
  'steam',
  'epic',
  'ea',
  'xbox',
  'ubisoft',
  'emulator',
  'custom',
];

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
};

export const EDITION_TAG_LABELS: Record<EditionTag, string> = {
  remaster: 'Remaster',
  remake: 'Remake',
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
  { id: 'igdb', enabled: true },
  { id: 'gog', enabled: true },
  { id: 'steam', enabled: true },
  { id: 'launchbox', enabled: true },
  { id: 'steamgriddb', enabled: true },
];

export const DEFAULT_SOURCE_METADATA_ROUTES: Record<MetadataRoutingKey, SourceMetadataRoute> = {
  gog: { primary: 'gog', fallback: 'steam', artwork: 'same', cover_artwork: null, hero_artwork: null, logo_artwork: 'steamgriddb' },
  steam: { primary: 'steam', fallback: 'igdb', artwork: 'same', cover_artwork: null, hero_artwork: null, logo_artwork: 'steamgriddb' },
  epic: { primary: 'steam', fallback: 'launchbox', artwork: 'same', cover_artwork: null, hero_artwork: null, logo_artwork: 'steamgriddb' },
  ea: { primary: 'steam', fallback: 'launchbox', artwork: 'same', cover_artwork: null, hero_artwork: null, logo_artwork: 'steamgriddb' },
  xbox: { primary: 'steam', fallback: 'launchbox', artwork: 'same', cover_artwork: null, hero_artwork: null, logo_artwork: 'steamgriddb' },
  ubisoft: { primary: 'steam', fallback: 'launchbox', artwork: 'same', cover_artwork: null, hero_artwork: null, logo_artwork: 'steamgriddb' },
  emulator: { primary: 'igdb', fallback: 'launchbox', artwork: 'same', cover_artwork: null, hero_artwork: null, logo_artwork: 'steamgriddb' },
  custom: { primary: 'steam', fallback: 'launchbox', artwork: 'same', cover_artwork: null, hero_artwork: null, logo_artwork: 'steamgriddb' },
};

export const DEFAULT_COLLECTION_VISIBILITY: CollectionVisibilitySettings = {
  show_in_library: true,
  show_in_favorites: true,
  show_in_sources: true,
  show_in_platform_filter: true,
  show_in_controller_filter: true,
  show_in_status_filter: true,
  show_in_generation_filter: false,
  show_in_type_filter: false,
  show_in_search: true,
  min_games_for_collection: 2,
  category_overrides: {},
};

export const DEFAULT_SIDEBAR_LAYOUT: SidebarLayoutSettings = {
  nav_order: ['home', 'collections', 'favorites'],
  hidden_nav: [],
  categories_order: [],
  hidden_categories: [],
  show_categories_section: true,
  sources_order: ['gog', 'steam', 'epic', 'ea', 'xbox', 'ubisoft', 'emulator'],
  hidden_sources: [],
  show_sources_section: true,
};

export const DEFAULT_GENERATIONS: GenerationRule[] = [
  {
    id: 'gen-1',
    name: 'Generation 1',
    start_date: '1972-09-01',
    platforms: ['Magnavox Odyssey', 'Odyssey', 'Atari Home Pong', 'Pong'],
    is_custom: false,
  },
  {
    id: 'gen-2',
    name: 'Generation 2',
    start_date: '1976-11-01',
    platforms: [
      'Atari 2600',
      'Atari 5200',
      'Fairchild Channel F',
      'Intellivision',
      'ColecoVision',
      'Magnavox Odyssey 2',
      'Odyssey 2',
      'Vectrex',
    ],
    is_custom: false,
  },
  {
    id: 'gen-3',
    name: 'Generation 3',
    start_date: '1985-10-18',
    platforms: [
      'Nintendo Entertainment System',
      'NES',
      'Famicom',
      'Sega Master System',
      'Master System',
      'Sega Mark III',
      'Atari 7800',
    ],
    is_custom: false,
  },
  {
    id: 'gen-4',
    name: 'Generation 4',
    start_date: '1989-08-14',
    platforms: [
      'Sega Genesis',
      'Genesis',
      'Mega Drive',
      'Sega Mega Drive',
      'Super Nintendo Entertainment System',
      'Super Nintendo',
      'SNES',
      'Super Famicom',
      'Sega CD',
      'Mega CD',
      'Sega 32X',
      'PC Engine',
      'TurboGrafx-16',
      'Neo Geo',
      'Neo Geo CD',
      'SNK Neo Geo CD',
      'Game Boy',
      'Nintendo Game Boy',
      'Game Gear',
      'Sega Game Gear',
      'Atari Lynx',
    ],
    is_custom: false,
  },
  {
    id: 'gen-5',
    name: 'Generation 5',
    start_date: '1995-05-11',
    platforms: [
      'Sega Saturn',
      'Saturn',
      'PlayStation',
      'PlayStation 1',
      'PS1',
      'PSX',
      'Nintendo 64',
      'N64',
      '3DO',
      'Atari Jaguar',
      'Game Boy Color',
      'GBC',
      'Virtual Boy',
      'Neo Geo Pocket',
      'Neo Geo Pocket Color',
    ],
    is_custom: false,
  },
  {
    id: 'gen-6',
    name: 'Generation 6',
    start_date: '2000-10-26',
    platforms: [
      'PlayStation 2',
      'PS2',
      'Nintendo GameCube',
      'GameCube',
      'NGC',
      'Xbox',
      'Dreamcast',
      'Sega Dreamcast',
      'Game Boy Advance',
      'GBA',
      'N-Gage',
      'WonderSwan',
      'WonderSwan Color',
    ],
    is_custom: false,
  },
  {
    id: 'gen-7',
    name: 'Generation 7',
    start_date: '2005-11-22',
    platforms: [
      'Xbox 360',
      'PlayStation 3',
      'PS3',
      'Nintendo Wii',
      'Wii',
      'Nintendo DS',
      'NDS',
      'PSP',
      'PlayStation Portable',
    ],
    is_custom: false,
  },
  {
    id: 'gen-8',
    name: 'Generation 8',
    start_date: '2013-11-15',
    platforms: [
      'PlayStation 4',
      'PS4',
      'Xbox One',
      'Wii U',
      'Nintendo Wii U',
      'Nintendo Switch',
      'Switch',
      'Nintendo 3DS',
      '3DS',
      'PlayStation Vita',
      'PS Vita',
    ],
    is_custom: false,
  },
  {
    id: 'gen-9',
    name: 'Generation 9',
    start_date: '2020-11-10',
    platforms: [
      'PlayStation 5',
      'PS5',
      'Xbox Series X|S',
      'Xbox Series X',
      'Xbox Series S',
      'Nintendo Switch 2',
      'Switch 2',
    ],
    is_custom: false,
  },
];

function parseDateToYmdKey(raw: string | null | undefined): string | null {
  if (!raw) return null;
  const iso = parseDDMMYYYYToIso(raw);
  return iso;
}

export function computeGameGeneration(
  game: Game,
  rules: GenerationRule[]
): string | null {
  if (game.is_generation_manual_override && game.generation_id) {
    return game.generation_id;
  }
  const activeRules = rules.length > 0 ? rules : DEFAULT_GENERATIONS;
  const sources = game.sources ?? [];
  const primary = sources.find((s) => s.is_default) ?? sources[0];
  const isRom = primary?.launcher_type === 'emulator';

  if (isRom) {
    const target = (primary?.platform_label ?? '').trim().toLowerCase();
    if (!target) return null;
    for (const rule of activeRules) {
      for (const p of rule.platforms) {
        if (p.trim().toLowerCase() === target) {
          return rule.id;
        }
      }
    }
    let bestMatch: { len: number; id: string } | null = null;
    for (const rule of activeRules) {
      for (const p of rule.platforms) {
        const pl = p.trim().toLowerCase();
        if (pl.length >= 3 && (target.includes(pl) || (target.length >= 3 && pl.includes(target)))) {
          if (!bestMatch || pl.length > bestMatch.len) {
            bestMatch = { len: pl.length, id: rule.id };
          }
        }
      }
    }
    return bestMatch?.id ?? null;
  }

  const dateKey = parseDateToYmdKey(game.release_date);
  if (!dateKey) return null;
  let best: GenerationRule | null = null;
  let bestDate = '';
  for (const rule of activeRules) {
    const startKey = parseDateToYmdKey(rule.start_date);
    if (startKey && startKey <= dateKey && startKey >= bestDate) {
      best = rule;
      bestDate = startKey;
    }
  }
  return best?.id ?? null;
}

export function getGenerationRangeLabel(
  rule: GenerationRule,
  allRules: GenerationRule[]
): string {
  const startIso = parseDateToYmdKey(rule.start_date);
  const startLabel = formatIsoToDDMMYYYY(rule.start_date);
  if (!startLabel || !startIso) return rule.name;

  const sorted = [...allRules]
    .map((r) => ({ rule: r, iso: parseDateToYmdKey(r.start_date) }))
    .filter((entry): entry is { rule: GenerationRule; iso: string } => entry.iso !== null)
    .sort((a, b) => a.iso.localeCompare(b.iso));

  const nextEntry = sorted.find((entry) => entry.iso > startIso);
  if (!nextEntry) {
    return `${startLabel} – Present`;
  }
  const nextDate = new Date(`${nextEntry.iso}T00:00:00Z`);
  nextDate.setUTCDate(nextDate.getUTCDate() - 1);
  const endIso = nextDate.toISOString().slice(0, 10);
  if (endIso < startIso) {
    return startLabel;
  }
  return `${startLabel} – ${formatIsoToDDMMYYYY(endIso)}`;
}

export function getGameGenerations(
  game: Game,
  generations: GenerationRule[]
): string[] {
  const result: string[] = [];
  const seen = new Set<string>();
  const activeIds =
    generations.length > 0 ? new Set(generations.map((g) => g.id)) : null;

  const rawPrimary = game.generation_id?.trim() || null;
  const validPrimary =
    rawPrimary && (!activeIds || activeIds.has(rawPrimary)) ? rawPrimary : null;
  const computed = validPrimary ? null : computeGameGeneration(game, generations);
  const primary =
    validPrimary ??
    (computed && (!activeIds || activeIds.has(computed.trim())) ? computed.trim() : null);

  if (primary && !seen.has(primary)) {
    seen.add(primary);
    result.push(primary);
  }
  for (const extra of game.extra_generation_ids ?? []) {
    const trimmed = extra.trim();
    if (!trimmed || seen.has(trimmed)) continue;
    if (activeIds && !activeIds.has(trimmed)) continue;
    seen.add(trimmed);
    result.push(trimmed);
  }
  return result;
}

export function evaluateSmartCategory(
  game: Game,
  rulesJson: string | null | undefined,
  generations: GenerationRule[]
): boolean {
  if (!rulesJson) return false;
  let parsed: unknown;
  try {
    parsed = JSON.parse(rulesJson);
  } catch {
    return false;
  }
  if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
    return false;
  }
  const rules = parsed as SmartCategoryRules;

  if (typeof rules.controller_mode === 'string' && rules.controller_mode !== 'both') {
    if (game.controller_support !== rules.controller_mode) {
      return false;
    }
  }

  if (Array.isArray(rules.completion_statuses) && rules.completion_statuses.length > 0) {
    const validStatuses = rules.completion_statuses.filter(
      (status): status is CompletionStatus => typeof status === 'string'
    );
    if (validStatuses.length === 0 || !validStatuses.includes(game.completion_status)) {
      return false;
    }
  }

  if (Array.isArray(rules.platforms) && rules.platforms.length > 0) {
    const validPlatforms = rules.platforms.filter(
      (p): p is string => typeof p === 'string'
    );
    if (validPlatforms.length === 0) {
      return false;
    }
    const allowed = new Set(validPlatforms.map((p) => p.trim().toLowerCase()));
    const hasMatch = (game.sources ?? []).some((s) =>
      allowed.has((s.platform_label ?? '').trim().toLowerCase())
    );
    if (!hasMatch) {
      return false;
    }
  }

  if (Array.isArray(rules.generation_ids) && rules.generation_ids.length > 0) {
    const validGenIds = rules.generation_ids.filter(
      (id): id is string => typeof id === 'string'
    );
    if (validGenIds.length === 0) {
      return false;
    }
    const gameGens = getGameGenerations(game, generations);
    if (!gameGens.some((id) => validGenIds.includes(id))) {
      return false;
    }
  }

  if (Array.isArray(rules.edition_tags) && rules.edition_tags.length > 0) {
    const validTags = rules.edition_tags.filter(
      (tag): tag is EditionTag => typeof tag === 'string'
    );
    if (validTags.length === 0 || !game.edition_tag || !validTags.includes(game.edition_tag)) {
      return false;
    }
  }

  return true;
}

export function compareNamesAZ(a: string, b: string): number {
  return a.localeCompare(b, undefined, { sensitivity: 'base', numeric: true });
}

export function sortSeriesFlatAZ(series: Series[]): Series[] {
  const byId = new Set(series.map((s) => s.id));
  const childrenByParent = new Map<string, Series[]>();
  const roots: Series[] = [];

  for (const s of series) {
    if (s.parent_series_id !== null && byId.has(s.parent_series_id)) {
      const list = childrenByParent.get(s.parent_series_id) ?? [];
      list.push(s);
      childrenByParent.set(s.parent_series_id, list);
    } else {
      roots.push(s);
    }
  }

  for (const list of childrenByParent.values()) {
    list.sort((a, b) => compareNamesAZ(a.name, b.name));
  }
  roots.sort((a, b) => compareNamesAZ(a.name, b.name));

  const visited = new Set<string>();
  const result: Series[] = [];

  const visit = (node: Series) => {
    if (visited.has(node.id)) return;
    visited.add(node.id);
    result.push(node);
    const children = childrenByParent.get(node.id);
    if (children) {
      for (const child of children) {
        visit(child);
      }
    }
  };

  for (const root of roots) {
    visit(root);
  }

  // Include any remaining nodes trapped in pure cycles
  if (visited.size < series.length) {
    const remaining = series
      .filter((s) => !visited.has(s.id))
      .sort((a, b) => compareNamesAZ(a.name, b.name));
    for (const node of remaining) {
      visit(node);
    }
  }

  return result;
}

export function hasActiveLibraryFilters(filters: LibraryFilterState): boolean {
  const visMode = filters.visibility_mode ?? (filters.show_hidden ? 'both' : 'visible');
  return (
    Boolean(filters.category_id) ||
    filters.favorites_only ||
    !filters.show_installed ||
    !filters.show_uninstalled ||
    filters.controller_mode !== 'both' ||
    visMode !== 'visible' ||
    (filters.metadata_filter !== undefined && filters.metadata_filter !== 'all') ||
    filters.sources.length > 0 ||
    filters.platforms.length > 0 ||
    filters.completion_statuses.length > 0 ||
    filters.generation_ids.length > 0 ||
    filters.edition_tags.length > 0 ||
    filters.search_query.trim().length > 0
  );
}

export interface LibraryFilterMatchContext {
  isGameInstalled: (g: Game) => boolean;
  activeCategoryGameIds: Set<string> | null;
  availableGenerations: GenerationRule[];
  seriesById: Map<string, Series>;
  ignoreHidden?: boolean;
}

export function doesGameMatchLibraryFilters(
  game: Game,
  filters: LibraryFilterState,
  ctx: LibraryFilterMatchContext
): boolean {
  if (!ctx.ignoreHidden) {
    const visMode = filters.visibility_mode ?? (filters.show_hidden ? 'both' : 'visible');
    if (visMode === 'visible' && game.is_hidden) return false;
    if (visMode === 'hidden' && !game.is_hidden) return false;
  }
  if (filters.metadata_filter === 'missing_cover' && Boolean(game.poster_path?.trim())) {
    return false;
  }
  if (
    filters.metadata_filter === 'missing_metadata' &&
    Boolean(game.description?.trim()) &&
    Boolean(game.release_date?.trim()) &&
    Boolean(game.developer?.trim())
  ) {
    return false;
  }
  const installed = ctx.isGameInstalled(game);
  if (!filters.show_installed && installed) return false;
  if (!filters.show_uninstalled && !installed) return false;
  if (filters.favorites_only && !game.is_favorite) return false;
  if (ctx.activeCategoryGameIds && !ctx.activeCategoryGameIds.has(game.id)) return false;
  if (filters.controller_mode !== 'both' && game.controller_support !== filters.controller_mode) {
    return false;
  }
  if (
    filters.sources.length > 0 &&
    !(game.sources ?? []).some((s) => filters.sources.includes(s.launcher_type))
  ) {
    return false;
  }
  if (filters.platforms.length > 0) {
    const allowedPlatforms = new Set(filters.platforms.map((p) => p.trim().toLowerCase()));
    if (!(game.sources ?? []).some((s) => allowedPlatforms.has((s.platform_label ?? '').trim().toLowerCase()))) {
      return false;
    }
  }
  if (
    filters.completion_statuses.length > 0 &&
    !filters.completion_statuses.includes(game.completion_status)
  ) {
    return false;
  }
  if (filters.generation_ids.length > 0) {
    const gameGens = getGameGenerations(game, ctx.availableGenerations);
    if (!gameGens.some((id) => filters.generation_ids.includes(id))) {
      return false;
    }
  }
  if (filters.edition_tags.length > 0) {
    if (!game.edition_tag || !filters.edition_tags.includes(game.edition_tag)) {
      return false;
    }
  }
  const q = foldDiacritics(filters.search_query.trim());
  if (q) {
    const parentSeries = game.series_id ? ctx.seriesById.get(game.series_id) : undefined;
    const matchTitle = foldDiacritics(game.title).includes(q);
    const matchSeries = parentSeries ? foldDiacritics(parentSeries.name).includes(q) : false;
    const matchPlatform = (game.sources ?? []).some((s) => foldDiacritics(s.platform_label).includes(q));
    if (!matchTitle && !matchSeries && !matchPlatform) return false;
  }
  return true;
}

export function describeActiveLibraryFilters(
  filters: LibraryFilterState,
  categories: Category[],
  generations: GenerationRule[]
): string[] {
  const labels: string[] = [];

  if (filters.category_id) {
    const cat = categories.find((c) => c.id === filters.category_id);
    if (cat) labels.push(cat.name);
  }
  if (filters.favorites_only) {
    labels.push('Favorites');
  }
  if (!filters.show_installed && !filters.show_uninstalled) {
    labels.push('No install state');
  } else if (!filters.show_installed && filters.show_uninstalled) {
    labels.push('Uninstalled only');
  } else if (filters.show_installed && !filters.show_uninstalled) {
    labels.push('Installed only');
  }
  const visMode = filters.visibility_mode ?? (filters.show_hidden ? 'both' : 'visible');
  if (visMode === 'hidden') {
    labels.push('Hidden only');
  } else if (visMode === 'both') {
    labels.push('Visible + Hidden');
  }
  if (filters.metadata_filter === 'missing_cover') {
    labels.push('Missing cover');
  } else if (filters.metadata_filter === 'missing_metadata') {
    labels.push('Missing metadata');
  }
  if (filters.controller_mode !== 'both') {
    labels.push(CONTROLLER_LABELS[filters.controller_mode]);
  }
  for (const src of filters.sources) {
    labels.push(LAUNCHER_LABELS[src] ?? src);
  }
  for (const plat of filters.platforms) {
    labels.push(plat);
  }
  for (const status of filters.completion_statuses) {
    labels.push(STATUS_LABELS[status] ?? status);
  }
  const genList = generations.length > 0 ? generations : DEFAULT_GENERATIONS;
  for (const genId of filters.generation_ids) {
    const gen = genList.find((g) => g.id === genId);
    labels.push(gen ? gen.name : genId);
  }
  for (const tag of filters.edition_tags) {
    labels.push(EDITION_TAG_LABELS[tag] ?? tag);
  }
  const q = filters.search_query.trim();
  if (q) {
    labels.push(`"${q}"`);
  }

  return labels;
}

export function isDefaultFlatCategory(cat: Category): boolean {
  if (cat.is_smart_filter && cat.filter_rules_json) {
    try {
      const rules = JSON.parse(cat.filter_rules_json) as SmartCategoryRules;
      if (
        (Array.isArray(rules.generation_ids) && rules.generation_ids.length > 0) ||
        (Array.isArray(rules.edition_tags) && rules.edition_tags.length > 0)
      ) {
        return true;
      }
    } catch {
      // Fall through to name check
    }
  }
  const trimmed = cat.name.trim();
  return /^generation\s+\d+$/i.test(trimmed) || /^(remasters?|remakes?)$/i.test(trimmed);
}

export function getCategoryShowsCollections(
  cat: Category,
  vis?: CollectionVisibilitySettings
): boolean {
  const overrideVal = vis?.category_overrides?.[cat.id];
  if (typeof overrideVal === 'boolean') {
    return overrideVal;
  }
  return !isDefaultFlatCategory(cat);
}

export function shouldShowCollectionsInView(
  settings: AppSettings,
  filters: LibraryFilterState,
  categories: Category[]
): boolean {
  if (settings.library_view_mode !== 'series_merged') return false;
  const vis: CollectionVisibilitySettings = {
    ...DEFAULT_COLLECTION_VISIBILITY,
    ...(settings.collection_visibility ?? {}),
    category_overrides: {
      ...(settings.collection_visibility?.category_overrides ?? {}),
    },
  };

  let hasScopedContext = false;

  if (filters.category_id) {
    hasScopedContext = true;
    const cat = categories.find((c) => c.id === filters.category_id);
    if (cat && !getCategoryShowsCollections(cat, vis)) return false;
  }
  if (filters.favorites_only) {
    hasScopedContext = true;
    if (!vis.show_in_favorites) return false;
  }
  if (filters.sources.length > 0) {
    hasScopedContext = true;
    if (!vis.show_in_sources) return false;
  }
  if (filters.platforms.length > 0) {
    hasScopedContext = true;
    if (!vis.show_in_platform_filter) return false;
  }
  if (filters.controller_mode !== 'both') {
    hasScopedContext = true;
    if (!vis.show_in_controller_filter) return false;
  }
  if (filters.completion_statuses.length > 0) {
    hasScopedContext = true;
    if (!vis.show_in_status_filter) return false;
  }
  if (filters.generation_ids.length > 0) {
    hasScopedContext = true;
    if (!vis.show_in_generation_filter) return false;
  }
  if (filters.edition_tags.length > 0) {
    hasScopedContext = true;
    if (!vis.show_in_type_filter) return false;
  }
  if (filters.search_query.trim().length > 0) {
    hasScopedContext = true;
    if (!vis.show_in_search) return false;
  }

  if (!hasScopedContext) {
    return vis.show_in_library;
  }
  return true;
}

export function getCoverAspectClass(ratio: CoverAspectRatio): string {
  switch (ratio) {
    case 'igdb':
      return 'aspect-[264/374]';
    case '2:3':
      return 'aspect-[2/3]';
    case '1:1':
      return 'aspect-square';
    case '3:4':
      return 'aspect-[3/4]';
  }
}

export function getCoverNumericRatio(ratio: CoverAspectRatio): number {
  switch (ratio) {
    case 'igdb':
      return 264 / 374;
    case '2:3':
      return 2 / 3;
    case '1:1':
      return 1;
    case '3:4':
      return 3 / 4;
  }
}

export function getCoverHeightMultiplier(ratio: CoverAspectRatio): number {
  switch (ratio) {
    case 'igdb':
      return 374 / 264;
    case '2:3':
      return 1.5;
    case '1:1':
      return 1.0;
    case '3:4':
      return 4 / 3;
  }
}

export function resolveSmartCoverFitClass(
  mode: CoverFitMode,
  boxRatio: CoverAspectRatio,
  naturalWidth: number,
  naturalHeight: number
): 'object-cover' | 'object-contain' | 'object-fill' {
  if (mode === 'contain') return 'object-contain';
  if (mode === 'fill') return 'object-fill';
  if (mode === 'cover') return 'object-cover';
  if (naturalWidth <= 0 || naturalHeight <= 0) return 'object-cover';
  const imgRatio = naturalWidth / naturalHeight;
  const target = getCoverNumericRatio(boxRatio);
  const relDiff = Math.abs(imgRatio - target) / target;
  return relDiff <= 0.16 ? 'object-fill' : 'object-cover';
}
