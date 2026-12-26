import { invoke } from '@tauri-apps/api/core';
import type {
  AppSettings,
  BannerManifest,
  BlacklistedItem,
  Category,
  Emulator,
  Game,
  LauncherType,
  Series,
} from '../types/arcus';

export interface LibraryPayload {
  series: Series[];
  games: Game[];
}

export interface BannerUpdateStatus {
  current_commit: string | null;
  latest_commit: string | null;
  update_available: boolean;
  checked_at: string;
  error: string | null;
}

/**
 * Detect whether the app is running inside the native Tauri v2 WebView2 runtime.
 * When opened in a standalone browser (vite dev / preview), Arcus uses the local mock bridge.
 */
export function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

async function tryInvoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T | null> {
  if (!isTauriRuntime()) return null;
  try {
    return await invoke<T>(cmd, args);
  } catch (err) {
    console.warn(`[Arcus IPC] "${cmd}" unavailable or failed; falling back to local state.`, err);
    return null;
  }
}

export const arcusApi = {
  loadLibrary: () => tryInvoke<LibraryPayload>('load_library'),
  listCategories: () => tryInvoke<Category[]>('list_categories'),
  listEmulators: () => tryInvoke<Emulator[]>('list_emulators'),
  listBlacklistedItems: () => tryInvoke<BlacklistedItem[]>('list_blacklisted_items'),
  getAppSettings: () => tryInvoke<AppSettings>('get_app_settings'),
  loadBannerManifest: () => tryInvoke<BannerManifest>('load_banner_manifest'),

  launchGame: (gameId: string, sourceId?: string) =>
    tryInvoke<void>('launch_game', { gameId, sourceId }),

  installGame: (gameId: string, sourceId?: string) =>
    tryInvoke<void>('install_game', { gameId, sourceId }),

  openInstallFolder: (path: string) =>
    tryInvoke<void>('open_install_folder', { path }),

  syncStore: (store: LauncherType | 'all', includeOwned = false) =>
    store === 'all'
      ? tryInvoke<void>('sync_all_stores', { includeOwned })
      : tryInvoke<void>('sync_store', { store, includeOwned }),

  saveGame: (game: Game) =>
    tryInvoke<void>('update_game', { game }),

  saveSeries: (series: Series) =>
    tryInvoke<void>('update_series', { series }),

  unmergeSubSeries: (seriesId: string) =>
    tryInvoke<void>('unmerge_sub_series', { seriesId }),

  saveSettings: (settings: AppSettings) =>
    tryInvoke<void>('save_app_settings', { settings }),

  saveCredential: (key: string, value: string) =>
    tryInvoke<void>('save_credential', { key, value }),

  testIgdbConnection: () =>
    tryInvoke<boolean>('test_igdb_connection'),

  testSteamGridDbConnection: () =>
    tryInvoke<boolean>('test_steamgriddb_connection'),

  checkBannerUpdates: () =>
    tryInvoke<BannerUpdateStatus>('check_banner_updates'),
};
