import type {
  AppSettings,
  CompletionStatus,
  ControllerFilterMode,
  CoverFitMode,
  EditionTag,
  Game,
  LauncherType,
  LibraryFilterState,
  LibrarySortField,
  LibraryViewMode,
  Series,
  SyncStatus,
  VisibilityFilterMode,
} from '../types/arcus';
import { isTauriRuntime } from '../lib/api';
import {
  DEFAULT_COLLECTION_VISIBILITY,
  DEFAULT_GENERATIONS,
  DEFAULT_METADATA_SOURCES,
  DEFAULT_SOURCE_METADATA_ROUTES,
  METADATA_ROUTING_KEYS,
  normalizeControllerSupport,
  STORE_LAUNCHERS,
} from '../lib/format';
import type { PersistedLibraryFiltersPayload, StartupCacheSnapshot } from './types';

const boolOr = (val: unknown, fallback: boolean): boolean =>
  typeof val === 'boolean' ? val : fallback;
const strOr = (val: unknown, fallback: string | null): string | null =>
  typeof val === 'string' ? val : fallback;
const numOr = (val: unknown, fallback: number, min?: number): number => {
  if (typeof val === 'boolean' || val === '' || val === null || val === undefined) return min !== undefined ? Math.max(min, fallback) : fallback;
  const n = Number(val);
  const resolved = Number.isFinite(n) ? n : fallback;
  return min !== undefined ? Math.max(min, resolved) : resolved;
};
const pickEnum = <T extends string>(val: unknown, valid: Set<T>, fallback: T): T =>
  typeof val === 'string' && valid.has(val as T) ? (val as T) : fallback;
const filterInSet = <T extends string>(val: unknown, valid: Set<T>): T[] =>
  Array.isArray(val) ? val.filter((x): x is T => typeof x === 'string' && valid.has(x as T)) : [];

const EMPTY_STORE_ENTRY = { enabled: false, connected: false, last_synced_at: null, last_game_count: 0 };

export function makeEmptyStores(): AppSettings['stores'] {
  return Object.fromEntries(STORE_LAUNCHERS.map((k) => [k, { ...EMPTY_STORE_ENTRY }])) as AppSettings['stores'];
}

export const DEFAULT_SETTINGS: AppSettings = {
  library_view_mode: 'series_merged',
  close_to_tray: true,
  start_with_windows: false,
  start_minimized: false,
  auto_daily_backup: false,
  saved_library_filters_json: null,
  on_game_launch: 'minimize_to_tray',
  restore_after_game_exit: true,
  gog_launch_via_galaxy: false,
  skip_game_launchers: true,
  cover_fit_mode: 'auto',
  dim_uninstalled_games: true,
  show_collection_stack_edge: true,
  show_collection_game_count: true,
  show_platform_banners: true,
  enabled_banner_platforms: [],
  sidebar_collapsed: false,
  selected_platform_banners: {},
  custom_platform_banners: {},
  poster_zoom: 165,
  metadata_sources: DEFAULT_METADATA_SOURCES,
  source_metadata_routes: DEFAULT_SOURCE_METADATA_ROUTES,
  generations: DEFAULT_GENERATIONS,
  collection_visibility: DEFAULT_COLLECTION_VISIBILITY,
  stores: makeEmptyStores(),
  has_igdb_credentials: false,
  has_steamgriddb_key: false,
};

export const EMPTY_SYNC_STATUS: SyncStatus = { is_syncing: false, active_store: null, stores: {} };

export const DEFAULT_FILTERS: LibraryFilterState = {
  search_query: '',
  controller_mode: 'both',
  sources: [],
  platforms: [],
  generation_ids: [],
  completion_statuses: [],
  edition_tags: [],
  show_hidden: false,
  visibility_mode: 'visible',
  metadata_filter: 'all',
  sort_by: 'title',
  view_mode: 'series_merged',
};

export const EMPTY_BANNER_MAP: Record<string, string> = {};
export const STARTUP_CACHE_KEY = 'arcus_startup_cache_v1';

const VALID_VISIBILITY_MODES = new Set<VisibilityFilterMode>(['visible', 'hidden', 'both']);
const VALID_CONTROLLER_MODES = new Set<ControllerFilterMode>(['both', 'controller', 'km_only']);
const VALID_COMPLETION_STATUSES = new Set<CompletionStatus>(['unplayed', 'playing', 'completed']);
const VALID_EDITION_TAGS = new Set<EditionTag>(['remaster', 'remake']);
const VALID_COVER_FIT_MODES = new Set<CoverFitMode>(['auto', 'cover', 'contain', 'fill']);
const VALID_VIEW_MODES = new Set<LibraryViewMode>(['series_merged', 'flat']);
const VALID_SORT_FIELDS = new Set<LibrarySortField>([
  'title',
  'release_date_desc',
  'release_date_asc',
  'recently_added',
  'recently_played',
]);
const VALID_LAUNCHER_TYPES = new Set<LauncherType>([
  'steam', 'epic', 'gog', 'ea', 'xbox', 'ubisoft', 'emulator', 'custom',
]);

export function buildPersistedFiltersJson(f: LibraryFilterState): string {
  const visMode: VisibilityFilterMode =
    f.visibility_mode && VALID_VISIBILITY_MODES.has(f.visibility_mode)
      ? f.visibility_mode
      : f.show_hidden
        ? 'both'
        : 'visible';
  const payload: PersistedLibraryFiltersPayload = {
    filters: {
      visibility_mode: visMode,
      platforms: Array.isArray(f.platforms) ? f.platforms : [],
      generation_ids: Array.isArray(f.generation_ids) ? f.generation_ids : [],
      edition_tags: Array.isArray(f.edition_tags) ? f.edition_tags : [],
      controller_mode: f.controller_mode,
      completion_statuses: filterInSet(f.completion_statuses, VALID_COMPLETION_STATUSES),
      sources: Array.isArray(f.sources) ? f.sources : [],
    },
    sort_by: pickEnum(f.sort_by, VALID_SORT_FIELDS, 'title'),
  };
  return JSON.stringify(payload);
}

export function parsePersistedFilters(
  rawJson: string | null | undefined,
  validGenerationIds: Set<string>,
  fallbackViewMode: LibraryViewMode
): Partial<LibraryFilterState> | null {
  if (!rawJson || typeof rawJson !== 'string') return null;
  let parsed: unknown;
  try {
    parsed = JSON.parse(rawJson);
  } catch {
    return null;
  }
  if (!parsed || typeof parsed !== 'object') return null;
  const obj = parsed as Partial<PersistedLibraryFiltersPayload>;
  const rawF = obj.filters && typeof obj.filters === 'object' ? obj.filters : undefined;
  const visMode = pickEnum(rawF?.visibility_mode, VALID_VISIBILITY_MODES, 'visible');

  return {
    visibility_mode: visMode,
    show_hidden: visMode === 'hidden' || visMode === 'both',
    platforms: Array.isArray(rawF?.platforms)
      ? rawF.platforms.filter((p): p is string => typeof p === 'string' && p.length > 0)
      : [],
    generation_ids: Array.isArray(rawF?.generation_ids)
      ? rawF.generation_ids.filter((id): id is string => typeof id === 'string' && validGenerationIds.has(id))
      : [],
    edition_tags: filterInSet(rawF?.edition_tags, VALID_EDITION_TAGS),
    controller_mode: pickEnum(rawF?.controller_mode, VALID_CONTROLLER_MODES, 'both'),
    completion_statuses: filterInSet(rawF?.completion_statuses, VALID_COMPLETION_STATUSES),
    sources: filterInSet(rawF?.sources, VALID_LAUNCHER_TYPES),
    sort_by: pickEnum(obj.sort_by, VALID_SORT_FIELDS, 'title'),
    view_mode: pickEnum(obj.view_mode, VALID_VIEW_MODES, fallbackViewMode),
    search_query: '',
    metadata_filter: 'all',
  };
}

export function normalizeGame(g: Game): Game {
  const rawStatus = g.completion_status as string;
  const completion_status: CompletionStatus =
    rawStatus === 'dropped' || !VALID_COMPLETION_STATUSES.has(rawStatus as CompletionStatus)
      ? 'unplayed'
      : g.completion_status;
  return {
    ...g,
    completion_status,
    controller_support: normalizeControllerSupport(g.controller_support),
    sources: g.sources ?? [],
  };
}

export function normalizeSettings(incoming: AppSettings | undefined): AppSettings {
  if (!incoming) return DEFAULT_SETTINGS;
  const stores = makeEmptyStores();
  for (const key of STORE_LAUNCHERS) {
    if (incoming.stores?.[key]) {
      stores[key] = { ...stores[key], ...incoming.stores[key] };
    }
  }
  const sourceMetadataRoutes = { ...DEFAULT_SOURCE_METADATA_ROUTES };
  if (incoming.source_metadata_routes) {
    for (const key of METADATA_ROUTING_KEYS) {
      if (incoming.source_metadata_routes[key]) {
        const merged = { ...DEFAULT_SOURCE_METADATA_ROUTES[key], ...incoming.source_metadata_routes[key] };
        if (!merged.logo_artwork) merged.logo_artwork = 'steamgriddb';
        sourceMetadataRoutes[key] = merged;
      }
    }
  }
  return {
    ...DEFAULT_SETTINGS,
    ...incoming,
    start_minimized: Boolean(incoming.start_minimized),
    auto_daily_backup: Boolean(incoming.auto_daily_backup),
    saved_library_filters_json: strOr(incoming.saved_library_filters_json, null),
    metadata_sources:
      Array.isArray(incoming.metadata_sources) && incoming.metadata_sources.length > 0
        ? incoming.metadata_sources
        : DEFAULT_METADATA_SOURCES,
    source_metadata_routes: sourceMetadataRoutes,
    generations:
      Array.isArray(incoming.generations) && incoming.generations.length > 0
        ? incoming.generations
        : DEFAULT_GENERATIONS,
    collection_visibility: {
      ...DEFAULT_COLLECTION_VISIBILITY,
      ...(incoming.collection_visibility ?? {}),
      min_games_for_collection: numOr(incoming.collection_visibility?.min_games_for_collection, 2, 2),
    },
    stores,
    enabled_banner_platforms: Array.isArray(incoming.enabled_banner_platforms)
      ? incoming.enabled_banner_platforms
      : [],
    gog_launch_via_galaxy: Boolean(incoming.gog_launch_via_galaxy),
    skip_game_launchers: boolOr(incoming.skip_game_launchers, true),
    restore_after_game_exit: boolOr(incoming.restore_after_game_exit, true),
    cover_fit_mode: pickEnum(incoming.cover_fit_mode, VALID_COVER_FIT_MODES, 'auto'),
    dim_uninstalled_games: boolOr(incoming.dim_uninstalled_games, true),
    show_collection_stack_edge: boolOr(incoming.show_collection_stack_edge, true),
    show_collection_game_count: boolOr(incoming.show_collection_game_count, true),
    sidebar_collapsed: Boolean(incoming.sidebar_collapsed),
    selected_platform_banners: incoming.selected_platform_banners ?? {},
    custom_platform_banners: incoming.custom_platform_banners ?? {},
  };
}

export function readStartupCache(): StartupCacheSnapshot | null {
  if (!isTauriRuntime()) return null;
  try {
    const raw = window.localStorage.getItem(STARTUP_CACHE_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as Partial<StartupCacheSnapshot>;
    if (!parsed || typeof parsed !== 'object' || !Array.isArray(parsed.games)) return null;
    return {
      games: parsed.games.map(normalizeGame),
      series: Array.isArray(parsed.series) ? parsed.series : [],
      settings: normalizeSettings(parsed.settings),
      bannerManifest: parsed.bannerManifest ?? null,
    };
  } catch {
    return null;
  }
}

export function writeStartupCache(snapshot: StartupCacheSnapshot): void {
  if (!isTauriRuntime()) return;
  try {
    window.localStorage.setItem(STARTUP_CACHE_KEY, JSON.stringify(snapshot));
  } catch (err) {
    const isQuotaError =
      err instanceof DOMException &&
      (err.name === 'QuotaExceededError' ||
        err.name === 'NS_ERROR_DOM_QUOTA_REACHED' ||
        err.code === 22 ||
        err.code === 1014);
    if (!isQuotaError) return;
    try {
      const compact: StartupCacheSnapshot = {
        ...snapshot,
        games: snapshot.games.map((g) => ({ ...g, description: null, metadata_json: null })),
      };
      window.localStorage.setItem(STARTUP_CACHE_KEY, JSON.stringify(compact));
    } catch {
      try { window.localStorage.removeItem(STARTUP_CACHE_KEY); } catch { /* ignore */ }
    }
  }
}

/** Cycle-safe BFS collecting rootId and all descendant series IDs (FE2-03). */
export function collectSeriesSubtreeIds(rootId: string, allSeries: Series[]): Set<string> {
  const childrenByParent = new Map<string, string[]>();
  for (const s of allSeries) {
    if (!s.parent_series_id) continue;
    const list = childrenByParent.get(s.parent_series_id);
    if (list) list.push(s.id);
    else childrenByParent.set(s.parent_series_id, [s.id]);
  }
  const visited = new Set<string>([rootId]);
  const queue = [rootId];
  while (queue.length > 0) {
    const kids = childrenByParent.get(queue.shift()!);
    if (!kids) continue;
    for (const kid of kids) {
      if (!visited.has(kid)) {
        visited.add(kid);
        queue.push(kid);
      }
    }
  }
  return visited;
}

function mergeStoresMap(
  base: AppSettings['stores'] | undefined,
  incoming: AppSettings['stores'] | undefined
): AppSettings['stores'] | undefined {
  if (!incoming) return base;
  if (!base) return incoming;
  const stores = { ...base } as Record<string, Record<string, unknown>>;
  for (const [k, v] of Object.entries(incoming)) {
    stores[k] = { ...(stores[k] ?? {}), ...(v as unknown as Record<string, unknown>) };
  }
  return stores as unknown as AppSettings['stores'];
}

/** Shallowly merge settings patches, preserving sibling store keys (CONF-01). */
export function mergeSettingsPatch(
  base: Partial<AppSettings>,
  incoming: Partial<AppSettings>
): Partial<AppSettings> {
  return { ...base, ...incoming, ...(incoming.stores ? { stores: mergeStoresMap(base.stores, incoming.stores) } : {}) };
}

/** Apply a partial settings patch onto a full AppSettings snapshot safely (CONF-01). */
export function applySettingsPatch(
  current: AppSettings,
  patch: Partial<AppSettings>
): AppSettings {
  return { ...current, ...patch, ...(patch.stores ? { stores: mergeStoresMap(current.stores, patch.stores) ?? current.stores } : {}) };
}

export function errMessage(err: unknown): string {
  if (typeof err === 'string') return err;
  if (err && typeof err === 'object' && 'message' in err) {
    return String((err as { message: unknown }).message);
  }
  return String(err);
}
