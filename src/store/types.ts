import type React from 'react';
import type {
  AppSettings,
  AppUpdateInfo,
  BannerManifest,
  BlacklistedItem,
  BulkSelectedMetadataRequest,
  BulkUpdateGamesRequest,
  Category,
  CategoryItem,
  CompletionStatus,
  ControllerFilterMode,
  CoverAspectRatio,
  CoverFitMode,
  EditionTag,
  Emulator,
  Game,
  LauncherType,
  LibraryFilterState,
  LibrarySortField,
  LibraryViewMode,
  MetadataSourceId,
  ParsedShortcutItem,
  Series,
  StoreLauncherType,
  StoreSyncStatus,
  SyncStatus,
  VisibilityFilterMode,
} from '../types/arcus';

export type ActiveView =
  | 'library'
  | 'home'
  | 'series'
  | 'series_hub'
  | 'game_detail'
  | 'settings';

export type SettingsTab =
  | 'general'
  | 'appearance'
  | 'stores'
  | 'emulators'
  | 'metadata'
  | 'collections'
  | 'generations'
  | 'data';

export type ActiveModal =
  | { type: 'none' }
  | { type: 'edit_game'; gameId: string }
  | { type: 'bulk_edit_games'; gameIds: string[] }
  | { type: 'bulk_search_metadata'; gameIds: string[]; fromSeries?: boolean }
  | { type: 'merge_games'; gameIds: string[] }
  | { type: 'edit_series'; seriesId: string }
  | { type: 'add_manual_game' }
  | { type: 'create_sub_series'; parentSeriesId: string }
  | { type: 'search_metadata'; gameId: string; initialSource: MetadataSourceId }
  | { type: 'shortcut_import'; items: ParsedShortcutItem[] }
  | { type: 'missing_files' }
  | { type: 'duplicate_finder' };

export type ContextMenuState =
  | { kind: 'game'; x: number; y: number; gameId: string }
  | { kind: 'series'; x: number; y: number; seriesId: string }
  | { kind: 'category'; x: number; y: number; categoryId: string };

export interface ToastMessage {
  id: string;
  message: string;
  tone: 'info' | 'success' | 'warning' | 'error';
}

export interface PendingViewScrollRestore {
  view: ActiveView;
  seriesId: string | null;
  scrollTop: number;
}

export interface NavEntry {
  view: ActiveView;
  selectedGameId: string | null;
  selectedSeriesId: string | null;
  seriesHubCategoryId?: string | null;
  seriesHubFilters?: LibraryFilterState | null;
  seriesHubShowHidden?: boolean;
  activeSettingsTab: SettingsTab;
  libraryScrollTop: number;
  scrollTop?: number;
}

export interface NavState {
  entries: NavEntry[];
  index: number;
}

export interface PersistedLibraryFiltersPayload {
  filters: {
    visibility_mode: VisibilityFilterMode;
    platforms: string[];
    generation_ids: string[];
    edition_tags: EditionTag[];
    controller_mode: ControllerFilterMode;
    completion_statuses: CompletionStatus[];
    sources: LauncherType[];
  };
  sort_by: LibrarySortField;
  view_mode?: LibraryViewMode;
}

export interface StartupCacheSnapshot {
  games: Game[];
  series: Series[];
  categories: Category[];
  category_items: CategoryItem[];
  settings: AppSettings;
  bannerManifest: BannerManifest | null;
}

export interface SyncContextValue {
  syncStatus: SyncStatus;
  triggerSync: (target: LauncherType | 'all', includeOwned?: boolean) => Promise<void>;
  cancelSync: () => Promise<void>;
}

export interface ContextMenuContextValue {
  contextMenu: ContextMenuState | null;
  openContextMenu: (x: number, y: number, gameId: string) => void;
  openSeriesContextMenu: (x: number, y: number, seriesId: string) => void;
  closeContextMenu: () => void;
}

export interface BannerSettingsContextValue {
  showPlatformBanners: boolean;
  bannerManifest: BannerManifest | null;
  selectedPlatformBanners: Record<string, string>;
  customPlatformBanners: Record<string, string>;
  coverAspectRatio: CoverAspectRatio;
  coverFitMode: CoverFitMode;
  dimUninstalledGames: boolean;
  showCollectionStackEdge: boolean;
  showCollectionGameCount: boolean;
}

export interface ToastsContextValue {
  toasts: ToastMessage[];
  pushToast: (
    message: string,
    tone?: ToastMessage['tone'],
    options?: { silent?: boolean }
  ) => void;
  dismissToast: (id: string) => void;
}

export interface CollectionDropHoverContextValue {
  hoveredCollectionDropId: string | null;
  setHoveredCollectionDropId: (id: string | null) => void;
}

export interface ArcusCoreContextValue {
  // Hydration status
  isLoading: boolean;
  loadError: string | null;

  // Navigation & history
  activeView: ActiveView;
  selectedGameId: string | null;
  selectedSeriesId: string | null;
  seriesHubCategoryId: string | null;
  seriesHubFilters: LibraryFilterState | null;
  seriesHubShowHidden: boolean;
  setSeriesHubShowHidden: (show: boolean) => void;
  seriesListShowHidden: boolean;
  setSeriesListShowHidden: (show: boolean) => void;
  isPreviousViewSeriesHub: (seriesId: string, parentSeriesId?: string | null) => boolean;
  activeSettingsTab: SettingsTab;
  setActiveSettingsTab: (tab: SettingsTab) => void;
  settingsModalOpen: boolean;
  openSettingsModal: (tab?: SettingsTab) => void;
  closeSettingsModal: () => void;
  devMode: boolean;
  toggleDevMode: () => void;
  canGoBack: boolean;
  canGoForward: boolean;
  goBack: () => void;
  goForward: () => void;
  libraryScrollTopRef: React.MutableRefObject<number>;
  pendingLibraryScrollRestore: number | null;
  clearPendingLibraryScrollRestore: () => void;
  viewScrollTopRef: React.MutableRefObject<number>;
  pendingViewScrollRestore: PendingViewScrollRestore | null;
  clearPendingViewScrollRestore: () => void;

  navigateLibrary: (opts?: { resetSource?: boolean; resetCategory?: boolean; favoritesOnly?: boolean }) => void;
  navigateSeriesList: () => void;
  navigateSeriesHub: (
    seriesId: string,
    categoryId?: string | null,
    filterSnapshot?: LibraryFilterState | null,
    showHidden?: boolean
  ) => void;
  clearSeriesHubCategory: () => void;
  navigateGameDetail: (gameId: string) => void;
  navigateSettings: (tab?: SettingsTab) => void;

  // Data (100% SQLite-backed)
  games: Game[];
  series: Series[];
  categories: Category[];
  categoryItems: CategoryItem[];
  emulators: Emulator[];
  blacklist: BlacklistedItem[];
  settings: AppSettings;
  bannerManifest: BannerManifest | null;
  refreshLibrary: () => Promise<void>;
  reloadLibrary: () => Promise<void>;
  refreshBannerManifest: () => Promise<void>;

  // Filters & Selection
  filters: LibraryFilterState;
  updateFilters: (patch: Partial<LibraryFilterState>) => void;
  resetFilters: (opts?: { includeSearch?: boolean }) => void;
  selectedKeys: string[];
  selectedGameIds: string[];
  expandSelectedGameIds: (keys?: string[], scopedGameIds?: string[]) => string[];
  toggleSelectKey: (key: string, opts?: { ctrl?: boolean; shift?: boolean; visibleKeys?: string[] }) => void;
  selectAllKeys: (keys: string[]) => void;
  clearSelection: () => void;

  // Modals / Remove Confirm
  activeModal: ActiveModal;
  setActiveModal: (modal: ActiveModal) => void;
  removeConfirm: { gameIds: string[] } | null;
  requestRemoveGames: (gameIds: string[]) => void;
  closeRemoveConfirm: () => void;

  // App Updates
  appUpdate: AppUpdateInfo | null;
  checkingUpdate: boolean;
  installingUpdate: boolean;
  checkForUpdates: (silent?: boolean) => Promise<void>;
  installAppUpdate: () => Promise<void>;

  // Derived helpers
  getSeriesMembers: (seriesId: string, includeSubSeries?: boolean) => Game[];
  getSubSeries: (parentId: string) => Series[];
  getGameCategoryIds: (gameId: string) => string[];
  getCategoryGames: (categoryId: string, includeHidden?: boolean) => Game[];
  isGameInstalled: (game: Game) => boolean;

  // Real IPC Mutations
  addManualGame: (input: { title: string; executablePath: string; launchArgs: string; platform: string }) => Promise<void>;
  updateGame: (game: Game, categoryIds?: string[]) => Promise<void>;
  bulkUpdateGames: (req: BulkUpdateGamesRequest) => Promise<boolean>;
  mergeGames: (
    primaryGameId: string,
    secondaryGameIds: string[],
    sourceLabels?: Record<string, string>
  ) => Promise<boolean>;
  splitGameSource: (sourceId: string) => Promise<string | null>;
  bulkUpdateMetadata: (
    targetKind: 'store' | 'platform',
    targetValue: string,
    overwriteArtwork: boolean
  ) => Promise<void>;
  bulkUpdateSelectedMetadata: (
    request: BulkSelectedMetadataRequest
  ) => Promise<StoreSyncStatus | null>;
  setGameStatus: (gameId: string, status: CompletionStatus) => Promise<void>;
  toggleHideGame: (gameIds: string[], hidden: boolean) => Promise<void>;
  hideSeries: (seriesId: string, hidden: boolean) => Promise<void>;
  removeOrBlacklistGames: (gameIds: string[], blacklist: boolean) => Promise<void>;
  restoreBlacklistedItem: (itemId: string) => Promise<void>;
  clearBlacklist: () => Promise<void>;
  recomputeGenerations: () => Promise<number>;

  createSeries: (name: string, parentSeriesId?: string | null) => Promise<Series | null>;
  updateSeries: (seriesItem: Series, opts?: { markManualOverride?: boolean }) => Promise<void>;
  deleteSeries: (seriesId: string) => Promise<void>;
  deleteUnusedSeries: () => Promise<number>;
  unmergeSubSeries: (seriesId: string) => Promise<void>;
  moveGamesToSeries: (gameIds: string[], seriesId: string | null) => Promise<void>;
  reorderGameInSeries: (
    seriesId: string,
    draggedId: string,
    targetId: string,
    displayedOrderIds?: string[]
  ) => Promise<void>;
  reorderSubSeries: (parentSeriesId: string, orderedSubIds: string[]) => Promise<void>;

  updateSettings: (patch: Partial<AppSettings>) => Promise<void>;
  updateSettingsNow: (patch: Partial<AppSettings>) => Promise<AppSettings>;
  cancelPendingSaves: () => Promise<void>;
  registerBeforeExitFlush: (fn: () => Promise<void>) => () => void;
  toggleStoreEnabled: (store: StoreLauncherType, enabled: boolean) => Promise<void>;
  connectStore: (store: StoreLauncherType) => Promise<void>;
  disconnectStore: (store: StoreLauncherType) => Promise<void>;

  launchGame: (gameId: string, sourceId?: string) => Promise<void>;
  installGame: (gameId: string, sourceId?: string) => Promise<void>;
  uninstallGame: (gameId: string, sourceId?: string) => Promise<void>;
  openInstallFolder: (gameId: string, sourceId?: string) => Promise<void>;

  saveEmulator: (emu: Emulator) => Promise<void>;
  deleteEmulator: (emuId: string) => Promise<void>;
  scanEmulatorRoms: (emuId: string) => Promise<number>;
}

export interface ArcusContextValue
  extends ArcusCoreContextValue,
    SyncContextValue,
    ContextMenuContextValue,
    ToastsContextValue {}
