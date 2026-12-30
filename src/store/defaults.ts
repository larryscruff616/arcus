import type {
  AppSettings,
  CompletionStatus,
  ControllerFilterMode,
  EditionTag,
  Game,
  LauncherType,
  LibraryFilterState,
  LibrarySortField,
  LibraryViewMode,
  Series,
  SidebarLayoutSettings,
  SyncStatus,
  VisibilityFilterMode,
} from '../types/arcus';
import { isTauriRuntime } from '../lib/api';
import {
  DEFAULT_COLLECTION_VISIBILITY,
  DEFAULT_GENERATIONS,
  DEFAULT_METADATA_SOURCES,
  DEFAULT_SIDEBAR_LAYOUT,
  DEFAULT_SOURCE_METADATA_ROUTES,
  METADATA_ROUTING_KEYS,
  normalizeControllerSupport,
  STORE_LAUNCHERS,
} from '../lib/format';
import type { PersistedLibraryFiltersPayload, StartupCacheSnapshot } from './types';

export function makeEmptyStores(): AppSettings['stores'] {
  return {
    steam: { enabled: false, connected: false, last_synced_at: null, last_game_count: 0 },
    epic: { enabled: false, connected: false, last_synced_at: null, last_game_count: 0 },
    gog: { enabled: false, connected: false, last_synced_at: null, last_game_count: 0 },
    ea: { enabled: false, connected: false, last_synced_at: null, last_game_count: 0 },
    xbox: { enabled: false, connected: false, last_synced_at: null, last_game_count: 0 },
    ubisoft: { enabled: false, connected: false, last_synced_at: null, last_game_count: 0 },
  };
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
  cover_aspect_ratio: 'igdb',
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
  sidebar_layout: DEFAULT_SIDEBAR_LAYOUT,
  collection_visibility: DEFAULT_COLLECTION_VISIBILITY,
  stores: makeEmptyStores(),
  has_igdb_credentials: false,
  has_steamgriddb_key: false,
};

export const EMPTY_SYNC_STATUS: SyncStatus = {
  is_syncing: false,
  active_store: null,
  stores: {},
};

export const DEFAULT_FILTERS: LibraryFilterState = {
  search_query: '',
  show_installed: true,
  show_uninstalled: true,
  controller_mode: 'both',
  sources: [],
  platforms: [],
  generation_ids: [],
  completion_statuses: [],
  edition_tags: [],
  favorites_only: false,
  show_hidden: false,
  visibility_mode: 'visible',
  metadata_filter: 'all',
  category_id: null,
  sort_by: 'title',
  view_mode: 'series_merged',
};

export const EMPTY_BANNER_MAP: Record<string, string> = {};

export const STARTUP_CACHE_KEY = 'arcus_startup_cache_v1';

const VALID_VISIBILITY_MODES = new Set<VisibilityFilterMode>(['visible', 'hidden', 'both']);
const VALID_CONTROLLER_MODES = new Set<ControllerFilterMode>(['both', 'controller', 'km_only']);
const VALID_COMPLETION_STATUSES = new Set<CompletionStatus>(['unplayed', 'playing', 'completed']);
const VALID_EDITION_TAGS = new Set<EditionTag>(['remaster', 'remake']);
const VALID_SORT_FIELDS = new Set<LibrarySortField>([
  'title',
  'release_date_desc',
  'release_date_asc',
  'recently_added',
  'recently_played',
]);
const VALID_VIEW_MODES = new Set<LibraryViewMode>(['series_merged', 'flat']);
const VALID_LAUNCHER_TYPES = new Set<LauncherType>([
  'steam',
  'epic',
  'gog',
  'ea',
  'xbox',
  'ubisoft',
  'emulator',
  'custom',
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
      completion_statuses: Array.isArray(f.completion_statuses)
        ? f.completion_statuses.filter((s) => VALID_COMPLETION_STATUSES.has(s))
        : [],
      sources: Array.isArray(f.sources) ? f.sources : [],
    },
    sort_by: VALID_SORT_FIELDS.has(f.sort_by) ? f.sort_by : 'title',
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

  const visMode: VisibilityFilterMode =
    rawF?.visibility_mode && VALID_VISIBILITY_MODES.has(rawF.visibility_mode)
      ? rawF.visibility_mode
      : 'visible';
  const controllerMode: ControllerFilterMode =
    rawF?.controller_mode && VALID_CONTROLLER_MODES.has(rawF.controller_mode)
      ? rawF.controller_mode
      : 'both';
  const platforms = Array.isArray(rawF?.platforms)
    ? rawF.platforms.filter((p): p is string => typeof p === 'string' && p.length > 0)
    : [];
  const generation_ids = Array.isArray(rawF?.generation_ids)
    ? rawF.generation_ids.filter(
        (id): id is string => typeof id === 'string' && validGenerationIds.has(id)
      )
    : [];
  const edition_tags = Array.isArray(rawF?.edition_tags)
    ? rawF.edition_tags.filter(
        (t): t is EditionTag => typeof t === 'string' && VALID_EDITION_TAGS.has(t as EditionTag)
      )
    : [];
  const completion_statuses = Array.isArray(rawF?.completion_statuses)
    ? rawF.completion_statuses.filter(
        (s): s is CompletionStatus =>
          typeof s === 'string' && VALID_COMPLETION_STATUSES.has(s as CompletionStatus)
      )
    : [];
  const sources = Array.isArray(rawF?.sources)
    ? rawF.sources.filter(
        (s): s is LauncherType => typeof s === 'string' && VALID_LAUNCHER_TYPES.has(s as LauncherType)
      )
    : [];
  const sort_by: LibrarySortField =
    obj.sort_by && VALID_SORT_FIELDS.has(obj.sort_by) ? obj.sort_by : 'title';
  const view_mode: LibraryViewMode =
    obj.view_mode && VALID_VIEW_MODES.has(obj.view_mode) ? obj.view_mode : fallbackViewMode;

  return {
    visibility_mode: visMode,
    show_hidden: visMode === 'hidden' || visMode === 'both',
    platforms,
    generation_ids,
    edition_tags,
    controller_mode: controllerMode,
    completion_statuses,
    sources,
    sort_by,
    view_mode,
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
  const metadataSources =
    Array.isArray(incoming.metadata_sources) && incoming.metadata_sources.length > 0
      ? incoming.metadata_sources
      : DEFAULT_METADATA_SOURCES;

  const sourceMetadataRoutes = { ...DEFAULT_SOURCE_METADATA_ROUTES };
  if (incoming.source_metadata_routes) {
    for (const key of METADATA_ROUTING_KEYS) {
      if (incoming.source_metadata_routes[key]) {
        const merged = {
          ...DEFAULT_SOURCE_METADATA_ROUTES[key],
          ...incoming.source_metadata_routes[key],
        };
        if (!merged.logo_artwork) {
          merged.logo_artwork = 'steamgriddb';
        }
        sourceMetadataRoutes[key] = merged;
      }
    }
  }

  const generations =
    Array.isArray(incoming.generations) && incoming.generations.length > 0
      ? incoming.generations
      : DEFAULT_GENERATIONS;

  const rawLayout = incoming.sidebar_layout;
  const sidebarLayout: SidebarLayoutSettings = rawLayout
    ? {
        nav_order:
          Array.isArray(rawLayout.nav_order) && rawLayout.nav_order.length > 0
            ? rawLayout.nav_order
            : [...DEFAULT_SIDEBAR_LAYOUT.nav_order],
        hidden_nav: Array.isArray(rawLayout.hidden_nav) ? rawLayout.hidden_nav : [],
        categories_order: Array.isArray(rawLayout.categories_order)
          ? rawLayout.categories_order
          : [],
        hidden_categories: Array.isArray(rawLayout.hidden_categories)
          ? rawLayout.hidden_categories
          : [],
        show_categories_section:
          typeof rawLayout.show_categories_section === 'boolean'
            ? rawLayout.show_categories_section
            : true,
        sources_order:
          Array.isArray(rawLayout.sources_order) && rawLayout.sources_order.length > 0
            ? rawLayout.sources_order
            : [...DEFAULT_SIDEBAR_LAYOUT.sources_order],
        hidden_sources: Array.isArray(rawLayout.hidden_sources) ? rawLayout.hidden_sources : [],
        show_sources_section:
          typeof rawLayout.show_sources_section === 'boolean'
            ? rawLayout.show_sources_section
            : true,
      }
    : DEFAULT_SIDEBAR_LAYOUT;

  return {
    ...DEFAULT_SETTINGS,
    ...incoming,
    start_minimized: Boolean(incoming.start_minimized),
    auto_daily_backup: Boolean(incoming.auto_daily_backup),
    saved_library_filters_json:
      typeof incoming.saved_library_filters_json === 'string'
        ? incoming.saved_library_filters_json
        : null,
    metadata_sources: metadataSources,
    source_metadata_routes: sourceMetadataRoutes,
    generations,
    sidebar_layout: sidebarLayout,
    collection_visibility: {
      ...DEFAULT_COLLECTION_VISIBILITY,
      ...(incoming.collection_visibility ?? {}),
      min_games_for_collection: Math.max(
        2,
        Number(incoming.collection_visibility?.min_games_for_collection) || 2
      ),
      category_overrides: {
        ...(incoming.collection_visibility?.category_overrides ?? {}),
      },
    },
    stores,
    enabled_banner_platforms: Array.isArray(incoming.enabled_banner_platforms)
      ? incoming.enabled_banner_platforms
      : [],
    gog_launch_via_galaxy: Boolean(incoming.gog_launch_via_galaxy),
    skip_game_launchers:
      typeof incoming.skip_game_launchers === 'boolean' ? incoming.skip_game_launchers : true,
    restore_after_game_exit:
      typeof incoming.restore_after_game_exit === 'boolean'
        ? incoming.restore_after_game_exit
        : true,
    cover_aspect_ratio: 'igdb',
    cover_fit_mode:
      incoming.cover_fit_mode === 'auto' ||
      incoming.cover_fit_mode === 'cover' ||
      incoming.cover_fit_mode === 'contain' ||
      incoming.cover_fit_mode === 'fill'
        ? incoming.cover_fit_mode
        : 'auto',
    dim_uninstalled_games:
      typeof incoming.dim_uninstalled_games === 'boolean'
        ? incoming.dim_uninstalled_games
        : true,
    show_collection_stack_edge:
      typeof incoming.show_collection_stack_edge === 'boolean'
        ? incoming.show_collection_stack_edge
        : true,
    show_collection_game_count:
      typeof incoming.show_collection_game_count === 'boolean'
        ? incoming.show_collection_game_count
        : true,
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
    if (!parsed || typeof parsed !== 'object' || !Array.isArray(parsed.games)) {
      return null;
    }
    return {
      games: parsed.games.map(normalizeGame),
      series: Array.isArray(parsed.series) ? parsed.series : [],
      categories: Array.isArray(parsed.categories) ? parsed.categories : [],
      category_items: Array.isArray(parsed.category_items) ? parsed.category_items : [],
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
    if (isQuotaError) {
      try {
        const compact: StartupCacheSnapshot = {
          ...snapshot,
          games: snapshot.games.map((g) => ({
            ...g,
            description: null,
            metadata_json: null,
          })),
        };
        window.localStorage.setItem(STARTUP_CACHE_KEY, JSON.stringify(compact));
      } catch {
        try {
          window.localStorage.removeItem(STARTUP_CACHE_KEY);
        } catch {
          // Ignore storage removal errors
        }
      }
    }
  }
}

/** Cycle-safe BFS collecting rootId and all descendant series IDs (FE2-03). */
export function collectSeriesSubtreeIds(rootId: string, allSeries: Series[]): Set<string> {
  const childrenByParent = new Map<string, string[]>();
  for (const s of allSeries) {
    if (s.parent_series_id) {
      const list = childrenByParent.get(s.parent_series_id);
      if (list) list.push(s.id);
      else childrenByParent.set(s.parent_series_id, [s.id]);
    }
  }
  const visited = new Set<string>([rootId]);
  const queue: string[] = [rootId];
  while (queue.length > 0) {
    const current = queue.shift()!;
    const kids = childrenByParent.get(current);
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

/** Shallowly merge settings patches, preserving sibling store keys (CONF-01). */
export function mergeSettingsPatch(
  base: Partial<AppSettings>,
  incoming: Partial<AppSettings>
): Partial<AppSettings> {
  const merged: Partial<AppSettings> = { ...base, ...incoming };
  if (base.stores && incoming.stores) {
    const stores = { ...base.stores } as Record<string, Record<string, unknown>>;
    for (const [k, v] of Object.entries(incoming.stores)) {
      stores[k] = {
        ...(stores[k] ?? {}),
        ...(v as unknown as Record<string, unknown>),
      };
    }
    merged.stores = stores as unknown as AppSettings['stores'];
  }
  return merged;
}

/** Apply a partial settings patch onto a full AppSettings snapshot safely (CONF-01). */
export function applySettingsPatch(
  current: AppSettings,
  patch: Partial<AppSettings>
): AppSettings {
  const next: AppSettings = { ...current, ...patch };
  if (patch.stores) {
    const stores = { ...current.stores } as Record<string, Record<string, unknown>>;
    for (const [k, v] of Object.entries(patch.stores)) {
      stores[k] = {
        ...(stores[k] ?? {}),
        ...(v as unknown as Record<string, unknown>),
      };
    }
    next.stores = stores as unknown as AppSettings['stores'];
  }
  return next;
}

export function errMessage(err: unknown): string {
  if (typeof err === 'string') return err;
  if (err && typeof err === 'object' && 'message' in err) {
    return String((err as { message: unknown }).message);
  }
  return String(err);
}
