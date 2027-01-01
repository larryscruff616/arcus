import type {
  AppSettings, CollectionVisibilitySettings, CompletionStatus, ControllerSupport, CoverFitMode,
  EditionTag, Game, GenerationRule, LauncherType, LibraryFilterState, MetadataProviderId,
  MetadataRoutingKey, MetadataSourceConfig, Series, SourceMetadataRoute, StoreLauncherType,
} from '../types/arcus';

export const stripTrademarkSymbols = (raw: string): string =>
  raw.replace(/[®™©℠]/g, '').replace(/\((?:r|tm|c)\)/gi, '').replace(/\s+/g, ' ').trim();

const TITLE_CASE_PREPOSITIONS = new Set(
  'of in on at to for by with from into onto upon over under about as per via between through without against during before after above below among near past off out up down'.split(' ')
);
const HYPHEN_LOWERCASE_WORDS = new Set([...TITLE_CASE_PREPOSITIONS, 'a', 'an', 'the', 'and', 'or', 'but', 'nor']);
const ORDINAL_RE = /^\d+(?:st|nd|rd|th)$/i;
const WORD_CORE_RE = /^([^\p{L}\d]*)([\p{L}\d]+)([^\p{L}\d]*)$/u;
const TITLE_CASE_ACRONYMS = new Set(
  'pc ps ps1 ps2 ps3 ps4 ps5 psp psx nes snes n64 gba gbc gb nds ds 3ds ngc vr ar ai rpg jrpg fps tps rts mmo mmorpg dlc hd uhd 4k 2d 3d dx dx11 dx12 cpu gpu usb dvd cd tv uk us usa eu jp goty ui ux api os dos xp'.split(' ')
);
const TITLE_CASE_ROMAN_NUMERALS = new Set('ii iii iv vi vii viii ix xi xii xiii xiv xv xvi xvii xviii xix xx'.split(' '));

export const foldDiacritics = (s: string): string =>
  s.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase();

function formatTitleWord(token: string, keepLower: (coreLower: string) => boolean): string {
  const m = token.match(WORD_CORE_RE);
  const core = m ? m[2] : token.replace(/[^\p{L}\d]/gu, '');
  if (ORDINAL_RE.test(core)) return m ? `${m[1]}${core.toLowerCase()}${m[3]}` : token.toLowerCase();
  const coreLower = core.toLowerCase();
  if (TITLE_CASE_ACRONYMS.has(coreLower) || TITLE_CASE_ROMAN_NUMERALS.has(coreLower)) {
    return m ? `${m[1]}${core.toUpperCase()}${m[3]}` : token.toUpperCase();
  }
  return keepLower(coreLower) ? token : token.replace(/\p{Ll}/u, (ch) => ch.toLocaleUpperCase());
}

export function toSmartTitleCase(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) return '';
  const parts = trimmed.split(/(\s+)/);
  const wordIndices = parts.reduce<number[]>((acc, p, i) => (p && !/^\s+$/.test(p) ? (acc.push(i), acc) : acc), []);
  const firstWordIdx = wordIndices[0];
  const lastWordIdx = wordIndices[wordIndices.length - 1];
  let afterColonOrDash = false;

  for (const idx of wordIndices) {
    const token = parts[idx];
    if (token.includes('-')) {
      const segs = token.split(/(-)/);
      const segIndices = segs.reduce<number[]>((acc, s, i) => (s && s !== '-' ? (acc.push(i), acc) : acc), []);
      const [firstSeg, lastSeg] = [segIndices[0], segIndices[segIndices.length - 1]];
      parts[idx] = segs
        .map((seg, segIdx) => {
          if (seg === '-' || !seg || /\p{Lu}/u.test(seg)) return seg;
          const isInternal = segIdx !== firstSeg && segIdx !== lastSeg;
          return formatTitleWord(seg, (c) => isInternal && HYPHEN_LOWERCASE_WORDS.has(c));
        })
        .join('');
    } else if (!/\p{Lu}/u.test(token)) {
      const isEdge = idx === firstWordIdx || idx === lastWordIdx || afterColonOrDash;
      parts[idx] = formatTitleWord(token, (c) => !isEdge && TITLE_CASE_PREPOSITIONS.has(c));
    }
    afterColonOrDash = token.endsWith(':') || token.endsWith('—') || token.endsWith('–') || token === '-';
  }
  return parts.join('');
}

export function ensureCollectionSuffix(name: string): string {
  const trimmed = name.trim();
  return !trimmed ? '' : /\bcollection$/i.test(trimmed) ? trimmed : `${trimmed} Collection`;
}

export function formatBytes(bytes: number | null | undefined): string {
  if (bytes == null || !Number.isFinite(bytes) || bytes <= 0) return 'Unknown size';
  const gb = bytes / (1024 * 1024 * 1024);
  if (gb >= 1) return `${gb.toFixed(1)} GB`;
  const mb = bytes / (1024 * 1024);
  if (mb >= 1) return Math.round(mb) >= 1024 ? '1.0 GB' : `${Math.round(mb)} MB`;
  const kb = bytes / 1024;
  if (kb >= 1) return Math.round(kb) >= 1024 ? '1 MB' : `${Math.round(kb)} KB`;
  return `${Math.round(bytes)} B`;
}

const MONTH_NAME_TO_NUMBER: Record<string, number> = {
  jan: 1, january: 1, feb: 2, february: 2, mar: 3, march: 3, apr: 4, april: 4,
  may: 5, jun: 6, june: 6, jul: 7, july: 7, aug: 8, august: 8, sep: 9, sept: 9,
  september: 9, oct: 10, october: 10, nov: 11, november: 11, dec: 12, december: 12,
};

type Ymd = { year: number; month: number; day: number };
const pad2 = (n: number) => String(n).padStart(2, '0');
const pad4 = (n: number) => String(n).padStart(4, '0');

function validateYmd(year: number, month: number, day: number): Ymd | null {
  if (month < 1 || month > 12 || day < 1 || day > 31) return null;
  const probe = new Date(0);
  probe.setUTCFullYear(year, month - 1, day);
  return probe.getUTCFullYear() === year && probe.getUTCMonth() === month - 1 && probe.getUTCDate() === day
    ? { year, month, day }
    : null;
}

function parseLooseDateToYmd(raw: string): Ymd | null {
  const t = raw.trim();
  if (!t) return null;
  let m = t.match(/^(\d{4})([./-])(\d{1,2})\2(\d{1,2})(?:[T\s]\d{1,2}:\d{2}(?::\d{2}(?:\.\d+)?)?(?:\s*(?:Z|[+-]\d{2}:?\d{2}))?)?$/i);
  if (m) return validateYmd(Number(m[1]), Number(m[3]), Number(m[4]));
  m = t.match(/^(\d{1,2})([./-])(\d{1,2})\2(\d{4})$/);
  if (m) return validateYmd(Number(m[4]), Number(m[3]), Number(m[1]));
  m = t.match(/^(\d{1,2})\s+([A-Za-z]+)\.?,?\s+(\d{4})$/);
  if (m) { const mo = MONTH_NAME_TO_NUMBER[m[2].toLowerCase()]; return mo ? validateYmd(Number(m[3]), mo, Number(m[1])) : null; }
  m = t.match(/^([A-Za-z]+)\.?\s+(\d{1,2}),?\s+(\d{4})$/);
  if (m) { const mo = MONTH_NAME_TO_NUMBER[m[1].toLowerCase()]; return mo ? validateYmd(Number(m[3]), mo, Number(m[2])) : null; }
  return null;
}

export function extractYear(releaseDate: string | null | undefined): string {
  const trimmed = releaseDate?.trim();
  if (!trimmed) return '';
  const match = trimmed.match(/^(\d{4})(?:$|[-./T\s])/);
  if (match) return match[1];
  const parsed = parseLooseDateToYmd(trimmed);
  return parsed ? String(parsed.year) : '';
}

export function formatRelativeDate(iso: string | null | undefined): string {
  if (!iso) return 'Never';
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return 'Never';
  const diffMin = Math.floor((Date.now() - date.getTime()) / 60000);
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
  const trimmed = iso?.trim();
  if (!trimmed) return '';
  const parsed = parseLooseDateToYmd(trimmed);
  if (parsed) return `${pad2(parsed.day)}/${pad2(parsed.month)}/${pad4(parsed.year)}`;
  return /^\d{4}$/.test(trimmed) ? `01/01/${trimmed}` : '';
}

export function parseDDMMYYYYToIso(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  const parsed = parseLooseDateToYmd(trimmed);
  if (parsed) return `${pad4(parsed.year)}-${pad2(parsed.month)}-${pad2(parsed.day)}`;
  return /^\d{4}$/.test(trimmed) ? `${trimmed}-01-01` : null;
}

export const LAUNCHER_LABELS: Record<LauncherType, string> = {
  gog: 'GOG', steam: 'Steam', epic: 'Epic Games', ea: 'EA App',
  xbox: 'Xbox', ubisoft: 'Ubisoft Connect', emulator: 'Emulators', custom: 'Manual',
};
export const STORE_LAUNCHERS: StoreLauncherType[] = ['gog', 'steam', 'epic', 'ea', 'xbox', 'ubisoft'];
export const METADATA_ROUTING_KEYS: MetadataRoutingKey[] = [...STORE_LAUNCHERS, 'emulator', 'custom'];

export function normalizeControllerSupport(raw: string | null | undefined): ControllerSupport {
  const norm = raw?.trim().toLowerCase();
  return norm === 'controller' || norm === 'full' || norm === 'partial' ? 'controller' : 'km_only';
}

export const CONTROLLER_LABELS: Record<ControllerSupport, string> = {
  controller: 'Controller Support', km_only: 'Keyboard & Mouse',
};
export const STATUS_LABELS: Record<CompletionStatus, string> = {
  unplayed: 'Unplayed', playing: 'Playing', completed: 'Completed',
};
export const EDITION_TAG_LABELS: Record<EditionTag, string> = {
  remaster: 'Remaster', remake: 'Remake',
};

export const DEFAULT_METADATA_SOURCES: MetadataSourceConfig[] = (
  ['igdb', 'gog', 'steam', 'launchbox', 'steamgriddb'] as const
).map((id) => ({ id, enabled: true }));

const makeRoute = (primary: MetadataProviderId, fallback: MetadataProviderId): SourceMetadataRoute => ({
  primary, fallback, artwork: 'same', cover_artwork: null, hero_artwork: null, logo_artwork: 'steamgriddb',
});

export const DEFAULT_SOURCE_METADATA_ROUTES: Record<MetadataRoutingKey, SourceMetadataRoute> = {
  gog: makeRoute('gog', 'steam'),
  steam: makeRoute('steam', 'igdb'),
  epic: makeRoute('steam', 'launchbox'),
  ea: makeRoute('steam', 'launchbox'),
  xbox: makeRoute('steam', 'launchbox'),
  ubisoft: makeRoute('steam', 'launchbox'),
  emulator: makeRoute('igdb', 'launchbox'),
  custom: makeRoute('steam', 'launchbox'),
};

export const DEFAULT_COLLECTION_VISIBILITY: CollectionVisibilitySettings = {
  show_in_library: true, show_in_sources: true, show_in_platform_filter: true,
  show_in_controller_filter: true, show_in_status_filter: true, show_in_generation_filter: false,
  show_in_type_filter: false, show_in_search: true, min_games_for_collection: 2,
};

export const DEFAULT_GENERATIONS: GenerationRule[] = [
  { id: 'gen-1', name: 'Generation 1', start_date: '1972-09-01', is_custom: false, platforms: ['Magnavox Odyssey', 'Odyssey', 'Atari Home Pong', 'Pong'] },
  { id: 'gen-2', name: 'Generation 2', start_date: '1976-11-01', is_custom: false, platforms: ['Atari 2600', 'Atari 5200', 'Fairchild Channel F', 'Intellivision', 'ColecoVision', 'Magnavox Odyssey 2', 'Odyssey 2', 'Vectrex'] },
  { id: 'gen-3', name: 'Generation 3', start_date: '1985-10-18', is_custom: false, platforms: ['Nintendo Entertainment System', 'NES', 'Famicom', 'Sega Master System', 'Master System', 'Sega Mark III', 'Atari 7800'] },
  { id: 'gen-4', name: 'Generation 4', start_date: '1989-08-14', is_custom: false, platforms: ['Sega Genesis', 'Genesis', 'Mega Drive', 'Sega Mega Drive', 'Super Nintendo Entertainment System', 'Super Nintendo', 'SNES', 'Super Famicom', 'Sega CD', 'Mega CD', 'Sega 32X', 'PC Engine', 'TurboGrafx-16', 'Neo Geo', 'Neo Geo CD', 'SNK Neo Geo CD', 'Game Boy', 'Nintendo Game Boy', 'Game Gear', 'Sega Game Gear', 'Atari Lynx'] },
  { id: 'gen-5', name: 'Generation 5', start_date: '1995-05-11', is_custom: false, platforms: ['Sega Saturn', 'Saturn', 'PlayStation', 'PlayStation 1', 'PS1', 'PSX', 'Nintendo 64', 'N64', '3DO', 'Atari Jaguar', 'Game Boy Color', 'GBC', 'Virtual Boy', 'Neo Geo Pocket', 'Neo Geo Pocket Color'] },
  { id: 'gen-6', name: 'Generation 6', start_date: '2000-10-26', is_custom: false, platforms: ['PlayStation 2', 'PS2', 'Nintendo GameCube', 'GameCube', 'NGC', 'Xbox', 'Dreamcast', 'Sega Dreamcast', 'Game Boy Advance', 'GBA', 'N-Gage', 'WonderSwan', 'WonderSwan Color'] },
  { id: 'gen-7', name: 'Generation 7', start_date: '2005-11-22', is_custom: false, platforms: ['Xbox 360', 'PlayStation 3', 'PS3', 'Nintendo Wii', 'Wii', 'Nintendo DS', 'NDS', 'PSP', 'PlayStation Portable'] },
  { id: 'gen-8', name: 'Generation 8', start_date: '2013-11-15', is_custom: false, platforms: ['PlayStation 4', 'PS4', 'Xbox One', 'Wii U', 'Nintendo Wii U', 'Nintendo Switch', 'Switch', 'Nintendo 3DS', '3DS', 'PlayStation Vita', 'PS Vita'] },
  { id: 'gen-9', name: 'Generation 9', start_date: '2020-11-10', is_custom: false, platforms: ['PlayStation 5', 'PS5', 'Xbox Series X|S', 'Xbox Series X', 'Xbox Series S', 'Nintendo Switch 2', 'Switch 2'] },
];

export function computeGameGeneration(game: Game, rules: GenerationRule[]): string | null {
  if (game.is_generation_manual_override && game.generation_id) return game.generation_id;
  const activeRules = rules.length > 0 ? rules : DEFAULT_GENERATIONS;
  const sources = game.sources ?? [];
  const primary = sources.find((s) => s.is_default) ?? sources[0];

  if (primary?.launcher_type === 'emulator') {
    const target = (primary.platform_label ?? '').trim().toLowerCase();
    if (!target) return null;
    let bestMatch: { len: number; id: string } | null = null;
    for (const rule of activeRules) {
      for (const p of rule.platforms) {
        const pl = p.trim().toLowerCase();
        if (pl === target) return rule.id;
        if (pl.length >= 3 && (target.includes(pl) || (target.length >= 3 && pl.includes(target)))) {
          if (!bestMatch || pl.length > bestMatch.len) bestMatch = { len: pl.length, id: rule.id };
        }
      }
    }
    return bestMatch?.id ?? null;
  }

  const dateKey = game.release_date ? parseDDMMYYYYToIso(game.release_date) : null;
  if (!dateKey) return null;
  let best: GenerationRule | null = null;
  let bestDate = '';
  for (const rule of activeRules) {
    const startKey = rule.start_date ? parseDDMMYYYYToIso(rule.start_date) : null;
    if (startKey && startKey <= dateKey && startKey >= bestDate) {
      best = rule;
      bestDate = startKey;
    }
  }
  return best?.id ?? null;
}

export function getGenerationRangeLabel(rule: GenerationRule, allRules: GenerationRule[]): string {
  const startIso = rule.start_date ? parseDDMMYYYYToIso(rule.start_date) : null;
  const startLabel = formatIsoToDDMMYYYY(rule.start_date);
  if (!startLabel || !startIso) return rule.name;

  const nextEntry = allRules
    .map((r) => ({ iso: r.start_date ? parseDDMMYYYYToIso(r.start_date) : null }))
    .filter((e): e is { iso: string } => e.iso !== null)
    .sort((a, b) => a.iso.localeCompare(b.iso))
    .find((e) => e.iso > startIso);

  if (!nextEntry) return `${startLabel} – Present`;
  const nextDate = new Date(`${nextEntry.iso}T00:00:00Z`);
  nextDate.setUTCDate(nextDate.getUTCDate() - 1);
  const endIso = nextDate.toISOString().slice(0, 10);
  return endIso < startIso ? startLabel : `${startLabel} – ${formatIsoToDDMMYYYY(endIso)}`;
}

export function getGameGenerations(game: Game, generations: GenerationRule[]): string[] {
  const result: string[] = [];
  const seen = new Set<string>();
  const activeIds = generations.length > 0 ? new Set(generations.map((g) => g.id)) : null;
  const add = (raw: string | null | undefined) => {
    const t = raw?.trim();
    if (!t || seen.has(t) || (activeIds && !activeIds.has(t))) return false;
    seen.add(t);
    result.push(t);
    return true;
  };
  if (!add(game.generation_id)) add(computeGameGeneration(game, generations));
  for (const extra of game.extra_generation_ids ?? []) add(extra);
  return result;
}

export const compareNamesAZ = (a: string, b: string): number =>
  a.localeCompare(b, undefined, { sensitivity: 'base', numeric: true });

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
  const byName = (a: Series, b: Series) => compareNamesAZ(a.name, b.name);
  for (const list of childrenByParent.values()) list.sort(byName);
  roots.sort(byName);

  const visited = new Set<string>();
  const result: Series[] = [];
  const visit = (node: Series) => {
    if (visited.has(node.id)) return;
    visited.add(node.id);
    result.push(node);
    for (const child of childrenByParent.get(node.id) ?? []) visit(child);
  };
  for (const root of roots) visit(root);
  if (visited.size < series.length) {
    for (const node of series.filter((s) => !visited.has(s.id)).sort(byName)) visit(node);
  }
  return result;
}

const resolveVisMode = (f: LibraryFilterState) =>
  f.visibility_mode ?? (f.show_hidden ? 'both' : 'visible');

export const hasActiveLibraryFilters = (filters: LibraryFilterState): boolean =>
  filters.controller_mode !== 'both' ||
  resolveVisMode(filters) !== 'visible' ||
  (filters.metadata_filter !== undefined && filters.metadata_filter !== 'all') ||
  filters.sources.length > 0 ||
  filters.platforms.length > 0 ||
  filters.completion_statuses.length > 0 ||
  filters.generation_ids.length > 0 ||
  filters.edition_tags.length > 0 ||
  filters.search_query.trim().length > 0;

interface LibraryFilterMatchContext {
  isGameInstalled: (g: Game) => boolean;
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
    const visMode = resolveVisMode(filters);
    if ((visMode === 'visible' && game.is_hidden) || (visMode === 'hidden' && !game.is_hidden)) return false;
  }
  if (filters.metadata_filter === 'missing_cover' && Boolean(game.poster_path?.trim())) return false;
  if (
    filters.metadata_filter === 'missing_metadata' &&
    Boolean(game.description?.trim()) &&
    Boolean(game.release_date?.trim()) &&
    Boolean(game.developer?.trim())
  ) return false;
  if (filters.controller_mode !== 'both' && game.controller_support !== filters.controller_mode) return false;
  const sources = game.sources ?? [];
  if (filters.sources.length > 0 && !sources.some((s) => filters.sources.includes(s.launcher_type))) return false;
  if (filters.platforms.length > 0) {
    const allowed = new Set(filters.platforms.map((p) => p.trim().toLowerCase()));
    if (!sources.some((s) => allowed.has((s.platform_label ?? '').trim().toLowerCase()))) return false;
  }
  if (filters.completion_statuses.length > 0 && !filters.completion_statuses.includes(game.completion_status)) return false;
  if (filters.generation_ids.length > 0 && !getGameGenerations(game, ctx.availableGenerations).some((id) => filters.generation_ids.includes(id))) return false;
  if (filters.edition_tags.length > 0 && (!game.edition_tag || !filters.edition_tags.includes(game.edition_tag))) return false;
  const q = foldDiacritics(filters.search_query.trim());
  if (q) {
    const parentSeries = game.series_id ? ctx.seriesById.get(game.series_id) : undefined;
    const matched =
      foldDiacritics(game.title).includes(q) ||
      (parentSeries ? foldDiacritics(parentSeries.name).includes(q) : false) ||
      sources.some((s) => foldDiacritics(s.platform_label).includes(q));
    if (!matched) return false;
  }
  return true;
}

export function describeActiveLibraryFilters(filters: LibraryFilterState, generations: GenerationRule[]): string[] {
  const labels: string[] = [];
  const visMode = resolveVisMode(filters);
  if (visMode === 'hidden') labels.push('Hidden only');
  else if (visMode === 'both') labels.push('Visible + Hidden');
  if (filters.metadata_filter === 'missing_cover') labels.push('Missing cover');
  else if (filters.metadata_filter === 'missing_metadata') labels.push('Missing metadata');
  if (filters.controller_mode !== 'both') labels.push(CONTROLLER_LABELS[filters.controller_mode]);
  for (const src of filters.sources) labels.push(LAUNCHER_LABELS[src] ?? src);
  labels.push(...filters.platforms);
  for (const status of filters.completion_statuses) labels.push(STATUS_LABELS[status] ?? status);
  const genList = generations.length > 0 ? generations : DEFAULT_GENERATIONS;
  for (const genId of filters.generation_ids) labels.push(genList.find((g) => g.id === genId)?.name ?? genId);
  for (const tag of filters.edition_tags) labels.push(EDITION_TAG_LABELS[tag] ?? tag);
  const q = filters.search_query.trim();
  if (q) labels.push(`"${q}"`);
  return labels;
}

export function shouldShowCollectionsInView(settings: AppSettings, filters: LibraryFilterState): boolean {
  if (settings.library_view_mode !== 'series_merged') return false;
  const vis: CollectionVisibilitySettings = { ...DEFAULT_COLLECTION_VISIBILITY, ...(settings.collection_visibility ?? {}) };
  const checks: Array<[boolean, boolean]> = [
    [filters.sources.length > 0, vis.show_in_sources],
    [filters.platforms.length > 0, vis.show_in_platform_filter],
    [filters.controller_mode !== 'both', vis.show_in_controller_filter],
    [filters.completion_statuses.length > 0, vis.show_in_status_filter],
    [filters.generation_ids.length > 0, vis.show_in_generation_filter],
    [filters.edition_tags.length > 0, vis.show_in_type_filter],
    [filters.search_query.trim().length > 0, vis.show_in_search],
  ];
  let hasScoped = false;
  for (const [active, allowed] of checks) {
    if (!active) continue;
    hasScoped = true;
    if (!allowed) return false;
  }
  return hasScoped ? true : vis.show_in_library;
}

export const COVER_ASPECT_CLASS = 'aspect-[264/374]';
export const COVER_NUMERIC_RATIO = 264 / 374;
export const COVER_HEIGHT_MULTIPLIER = 374 / 264;

export function resolveSmartCoverFitClass(
  mode: CoverFitMode,
  naturalWidth: number,
  naturalHeight: number
): 'object-cover' | 'object-contain' | 'object-fill' {
  if (mode !== 'auto') return `object-${mode}`;
  if (naturalWidth <= 0 || naturalHeight <= 0) return 'object-cover';
  return Math.abs(naturalWidth / naturalHeight - COVER_NUMERIC_RATIO) / COVER_NUMERIC_RATIO <= 0.16
    ? 'object-fill'
    : 'object-cover';
}

