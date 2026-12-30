import { invoke } from '@tauri-apps/api/core';
import type {
  AppSettings,
  ApplyMetadataResult,
  AppUpdateInfo,
  ArtworkCandidates,
  ArtworkKind,
  ArtworkPaths,
  AutoBackupEntry,
  BackupResult,
  BannerManifest,
  BannerUpdateStatus,
  BlacklistedItem,
  BlacklistGameEntry,
  BulkSelectedMetadataField,
  BulkSelectedMetadataRequest,
  BulkUpdateGamesRequest,
  Category,
  CompletionStatus,
  DetectedEmulator,
  Emulator,
  EmulatorPresetDatabase,
  EmulatorUpdateInfo,
  FetchedMetadata,
  Game,
  GameSource,
  GameSourcePatch,
  LauncherType,
  LibraryPayload,
  MetadataSearchResult,
  MissingFileEntry,
  ParsedShortcutItem,
  RetroArchCoreInfo,
  Series,
  StoreSyncStatus,
} from '../types/arcus';

export function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

async function callIpc<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!isTauriRuntime()) {
    throw new Error(`Tauri desktop runtime is required for "${cmd}".`);
  }
  return invoke<T>(cmd, args);
}

export const arcusApi = {
  // Library & Settings hydration
  loadLibrary: () => callIpc<LibraryPayload>('load_library'),
  loadBannerManifest: () => callIpc<BannerManifest>('load_banner_manifest'),
  getAppSettings: () => callIpc<AppSettings>('get_app_settings'),
  saveSettings: (settings: AppSettings) =>
    callIpc<void>('save_app_settings', { settings }),
  patchAppSettings: (patch: Partial<AppSettings>) =>
    callIpc<AppSettings>('patch_app_settings', { patch }),

  // Native dialogs
  pickFile: (title: string, extensions: string[]) =>
    callIpc<string | null>('pick_file', { title, extensions }),
  pickFiles: (title: string, extensions: string[]) =>
    callIpc<string[]>('pick_files', { title, extensions }),
  pickFolder: (title: string) =>
    callIpc<string | null>('pick_folder', { title }),

  // Games
  createManualGame: (input: {
    title: string;
    executablePath: string;
    launchArgs: string;
    platform: string;
    workingDir?: string | null;
    launcherType?: string | null;
    externalAppId?: string | null;
  }) =>
    callIpc<Game>('create_manual_game', {
      request: {
        title: input.title,
        executable_path: input.executablePath,
        launch_args: input.launchArgs || null,
        working_dir: input.workingDir?.trim() || null,
        platform_label: input.platform || 'PC',
        series_id: null,
        launcher_type: input.launcherType?.trim() || null,
        external_app_id: input.externalAppId?.trim() || null,
      },
    }),
  updateGame: (game: Game) =>
    callIpc<void>('update_game', { game }),
  updateGameSource: (source: GameSource) =>
    callIpc<void>('update_game_source', { source }),
  patchGameSource: (sourceId: string, patch: GameSourcePatch) =>
    callIpc<GameSource>('patch_game_source', { sourceId, patch }),
  bulkUpdateGames: (request: BulkUpdateGamesRequest) =>
    callIpc<void>('bulk_update_games', { request }),
  setGameCategories: (gameId: string, categoryIds: string[]) =>
    callIpc<void>('set_game_categories', { gameId, categoryIds }),
  setGamesCompletionStatus: (gameIds: string[], completionStatus: CompletionStatus) =>
    callIpc<void>('set_games_completion_status', { gameIds, status: completionStatus }),
  removeGame: (gameId: string) =>
    callIpc<void>('remove_game', { gameId }),
  removeGamesBatch: (gameIds: string[]) =>
    callIpc<void>('remove_games_batch', { gameIds }),
  blacklistGame: (input: {
    gameId: string;
    sourceType: string;
    identifier: string;
    title: string;
  }) =>
    callIpc<BlacklistedItem>('blacklist_game', {
      gameId: input.gameId,
      sourceType: input.sourceType,
      identifier: input.identifier,
      title: input.title,
    }),
  blacklistGamesBatch: (items: BlacklistGameEntry[]) =>
    callIpc<BlacklistedItem[]>('blacklist_games_batch', { items }),
  setGamesHidden: (gameIds: string[], isHidden: boolean) =>
    callIpc<void>('set_games_hidden', { gameIds, isHidden }),
  mergeGames: (
    primaryGameId: string,
    secondaryGameIds: string[],
    sourceLabels?: Record<string, string>
  ) =>
    callIpc<void>('merge_games', {
      primaryGameId,
      secondaryGameIds,
      sourceLabels: sourceLabels ?? null,
    }),
  splitGameSource: (sourceId: string) =>
    callIpc<string>('split_game_source', { sourceId }),
  unlinkGameSource: (sourceId: string) =>
    callIpc<void>('unlink_game_source', { sourceId }),
  listBlacklistedItems: () =>
    callIpc<BlacklistedItem[]>('list_blacklisted_items'),
  removeBlacklistedItem: (id: string) =>
    callIpc<void>('remove_blacklisted_item', { id }),
  clearBlacklist: () =>
    callIpc<number>('clear_blacklist'),
  launchGame: (gameId: string, sourceId?: string) =>
    callIpc<number | null>('launch_game', { gameId, sourceId: sourceId ?? null }),
  installGame: (gameId: string, sourceId?: string) =>
    callIpc<void>('install_game', { gameId, sourceId: sourceId ?? null }),
  uninstallGame: (gameId: string, sourceId?: string) =>
    callIpc<void>('uninstall_game', { gameId, sourceId: sourceId ?? null }),
  openInstallFolder: (path: string) =>
    callIpc<void>('open_install_folder', { path }),

  // Collections & Sub-Collections (Series IPC)
  createSeries: (name: string, parentSeriesId: string | null = null) =>
    callIpc<Series>('create_series', {
      name,
      parentSeriesId,
      displayMode: 'cards',
      sortMode: 'release_date',
    }),
  updateSeries: (series: Series) =>
    callIpc<void>('update_series', { series }),
  setSeriesPoster: (seriesId: string, posterPath: string | null, manualOverride?: boolean) =>
    callIpc<void>('set_series_poster', { seriesId, posterPath, manualOverride }),
  deleteSeries: (seriesId: string) =>
    callIpc<void>('delete_series', { seriesId }),
  deleteUnusedSeries: () =>
    callIpc<number>('delete_unused_series'),
  unmergeSubSeries: (seriesId: string) =>
    callIpc<void>('unmerge_sub_series', { seriesId }),
  moveGameToSeries: (gameId: string, seriesId: string | null, lockManualOverride = true) =>
    callIpc<void>('move_game_to_series', {
      gameId,
      seriesId,
      position: null,
      lockManualOverride,
    }),
  moveGamesToSeriesBatch: (
    gameIds: string[],
    seriesId: string | null,
    lockManualOverride = true
  ) =>
    callIpc<void>('move_games_to_series_batch', {
      gameIds,
      seriesId,
      lockManualOverride,
    }),
  reorderGamesInSeries: (orderedGameIds: string[]) =>
    callIpc<void>('reorder_games_in_series', { orderedGameIds }),
  reorderSubSeries: (orderedSeriesIds: string[]) =>
    callIpc<void>('reorder_sub_series', { orderedSeriesIds }),

  // Categories
  listCategories: () => callIpc<Category[]>('list_categories'),
  createCategory: (name: string, pinToHome = false) =>
    callIpc<Category>('create_category', {
      name,
      isSmartFilter: false,
      filterRulesJson: null,
      pinToHome,
    }),
  updateCategory: (category: Category) =>
    callIpc<void>('update_category', { category }),
  deleteCategory: (categoryId: string) =>
    callIpc<void>('delete_category', { categoryId }),
  addGamesToCategory: (gameIds: string[], categoryId: string) =>
    callIpc<void>('add_games_to_category', { categoryId, gameIds }),

  // Store Auth & Real Sync
  openStoreLogin: (store: string) =>
    callIpc<void>('open_store_login', { store }),
  disconnectStore: (store: string) =>
    callIpc<void>('disconnect_store', { store }),
  saveStoreConnection: (
    store: string,
    connected: boolean,
    token?: string | null,
    accountId?: string | null
  ) =>
    callIpc<void>('save_store_connection', {
      store,
      connected,
      token: token ?? null,
      accountId: accountId ?? null,
    }),
  syncStore: (store: LauncherType | 'all', includeOwned = true) =>
    store === 'all'
      ? callIpc<StoreSyncStatus[]>('sync_all_stores', { includeOwned })
      : callIpc<StoreSyncStatus>('sync_store', { store, includeOwned }),
  cancelSync: () =>
    callIpc<void>('cancel_sync'),

  // Metadata & Artwork
  saveCredential: (key: string, value: string) =>
    callIpc<void>('save_credential', { key, value }),
  testIgdbConnection: () =>
    callIpc<boolean>('test_igdb_connection'),
  testSteamGridDbConnection: () =>
    callIpc<boolean>('test_steamgriddb_connection'),
  fetchArtworkBySource: (
    title: string,
    source: string,
    steamAppId?: string | null,
    releaseYear?: number | null,
    isRom?: boolean
  ) =>
    callIpc<ArtworkCandidates>('fetch_artwork_by_source', {
      title,
      source,
      steamAppId: steamAppId ?? null,
      releaseYear: releaseYear ?? null,
      isRom: isRom ?? false,
    }),
  importArtworkUrl: (entityId: string, kind: ArtworkKind, url: string) =>
    callIpc<ArtworkPaths>('import_artwork_url', { url, kind, entityId }),
  importArtworkLocal: (entityId: string, kind: ArtworkKind, sourcePath: string) =>
    callIpc<ArtworkPaths>('import_artwork_local', { sourcePath, kind, entityId }),
  generateSeriesCollage: (seriesId: string, previewOnly?: boolean) =>
    callIpc<string>('generate_series_collage', { seriesId, previewOnly }),
  refetchGameMetadata: (gameId: string) =>
    callIpc<FetchedMetadata>('refetch_game_metadata', { gameId }),
  searchMetadataBySource: (query: string, source: string) =>
    callIpc<MetadataSearchResult[]>('search_metadata_by_source', { query, source }),
  fetchSteamGridDbGameArtwork: (steamgriddbGameId: string) =>
    callIpc<ArtworkCandidates>('fetch_steamgriddb_game_artwork', { steamgriddbGameId }),
  enrichMetadataSearchResult: (result: MetadataSearchResult) =>
    callIpc<MetadataSearchResult>('enrich_metadata_search_result', { result }),
  applyMetadataSearchResult: (
    gameId: string,
    result: MetadataSearchResult,
    selectedFields?: BulkSelectedMetadataField[],
    skipEnrich?: boolean
  ) => {
    const fieldKeys = selectedFields ?? [];
    const applyFields = selectedFields
      ? fieldKeys.some((k) => k !== 'poster' && k !== 'hero' && k !== 'logo')
      : true;
    const applyMedia = selectedFields
      ? fieldKeys.some((k) => k === 'poster' || k === 'hero' || k === 'logo')
      : true;
    return callIpc<ApplyMetadataResult>('apply_metadata_search_result', {
      gameId,
      result,
      applyFields,
      applyMedia,
      selectedFields,
      skipEnrich,
    });
  },
  bulkUpdateMetadata: (
    targetKind: 'store' | 'platform',
    targetValue: string,
    overwriteArtwork: boolean
  ) =>
    callIpc<StoreSyncStatus>('bulk_update_metadata', {
      targetKind,
      targetValue,
      overwriteArtwork,
    }),
  bulkUpdateSelectedMetadata: (request: BulkSelectedMetadataRequest) =>
    callIpc<StoreSyncStatus>('bulk_update_selected_metadata', { request }),
  reconcileStoreInstalls: () =>
    callIpc<number>('reconcile_store_installs'),
  uploadCustomBanner: (platformId: string, sourcePath: string) =>
    callIpc<ArtworkPaths>('upload_custom_banner', { platformId, sourcePath }),
  checkBannerUpdates: () =>
    callIpc<BannerUpdateStatus>('check_banner_updates'),

  // Emulators (Playnite 96+ database)
  listEmulators: () => callIpc<Emulator[]>('list_emulators'),
  listEmulatorPresets: () => callIpc<EmulatorPresetDatabase>('list_emulator_presets'),
  refreshEmulatorDefinitions: () => callIpc<number>('refresh_emulator_definitions'),
  saveEmulator: (emulator: Emulator) =>
    callIpc<Emulator>('save_emulator', { emulator }),
  deleteEmulator: (emulatorId: string) =>
    callIpc<void>('delete_emulator', { emulatorId }),
  detectEmulators: (searchDirs: string[]) =>
    callIpc<DetectedEmulator[]>('detect_emulators', { searchDirs }),
  scanEmulatorRoms: (emulatorId: string) =>
    callIpc<number>('scan_emulator_roms', { emulatorId }),
  checkEmulatorUpdate: (updateRepo: string, installedVersion?: string | null) =>
    callIpc<EmulatorUpdateInfo>('check_emulator_update', {
      updateRepo,
      installedVersion: installedVersion ?? null,
    }),
  listRetroArchCores: (executablePath?: string | null): Promise<RetroArchCoreInfo[]> => {
    if (!isTauriRuntime()) {
      return Promise.resolve([]);
    }
    return callIpc<RetroArchCoreInfo[]>('list_retroarch_cores', {
      executablePath: executablePath ?? null,
    });
  },

  // Backup / Restore
  backupLibrary: (destPath: string, includeArtwork = false) =>
    callIpc<BackupResult>('backup_library', { destPath, includeArtwork }),
  restoreLibrary: (srcPath: string) =>
    callIpc<number>('restore_library', { srcPath }),
  listAutoBackups: () =>
    callIpc<AutoBackupEntry[]>('list_auto_backups'),
  runAutoBackupNow: () =>
    callIpc<AutoBackupEntry | null>('run_auto_backup_now'),

  // Diagnostics & Custom Game Import
  checkMissingFiles: () =>
    callIpc<MissingFileEntry[]>('check_missing_files'),
  parseShortcuts: (paths: string[]) =>
    callIpc<ParsedShortcutItem[]>('parse_shortcuts', { paths }),
  scanCustomGamesFolder: (folderPath: string) =>
    callIpc<ParsedShortcutItem[]>('scan_custom_games_folder', { folderPath }),
  openPcgamingwiki: (params: {
    title: string;
    releaseYear?: number | null;
    steamAppId?: string | null;
    gogProductId?: string | null;
  }) =>
    callIpc<string | null>('open_pcgamingwiki', {
      title: params.title,
      releaseYear: params.releaseYear ?? null,
      steamAppId: params.steamAppId ?? null,
      gogProductId: params.gogProductId ?? null,
    }),

  // Generations & App Updates
  recomputeGenerations: () =>
    callIpc<number>('recompute_generations'),
  checkAppUpdate: () =>
    callIpc<AppUpdateInfo>('check_app_update'),
  installAppUpdate: (downloadUrl: string) =>
    callIpc<void>('install_app_update', { downloadUrl }),
  ackShutdownFlush: () =>
    callIpc<void>('ack_shutdown_flush'),
};
