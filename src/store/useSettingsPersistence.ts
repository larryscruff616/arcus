import { useCallback, useEffect, useRef } from 'react';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import type React from 'react';
import type { AppSettings, LibraryFilterState } from '../types/arcus';
import { arcusApi, isTauriRuntime } from '../lib/api';
import {
  applySettingsPatch,
  buildPersistedFiltersJson,
  DEFAULT_FILTERS,
  errMessage,
  mergeSettingsPatch,
  normalizeSettings,
  parsePersistedFilters,
} from './defaults';
import type { ToastMessage } from './types';

interface UseSettingsPersistenceOptions {
  settings: AppSettings;
  setSettings: React.Dispatch<React.SetStateAction<AppSettings>>;
  settingsRef: React.MutableRefObject<AppSettings>;
  settingsLoadedFromBackend: boolean;
  filters: LibraryFilterState;
  setFilters: React.Dispatch<React.SetStateAction<LibraryFilterState>>;
  filtersRef: React.MutableRefObject<LibraryFilterState>;
  hasHydratedFiltersRef: React.MutableRefObject<boolean>;
  userMutatedFiltersRef: React.MutableRefObject<boolean>;
  lastSavedFiltersJsonRef: React.MutableRefObject<string | null>;
  pushToast: (message: string, tone?: ToastMessage['tone'], options?: { silent?: boolean }) => void;
}

export function useSettingsPersistence({
  settings,
  setSettings,
  settingsRef,
  settingsLoadedFromBackend,
  filters,
  setFilters,
  filtersRef,
  hasHydratedFiltersRef,
  userMutatedFiltersRef,
  lastSavedFiltersJsonRef,
  pushToast,
}: UseSettingsPersistenceOptions) {
  const filterSaveTimerRef = useRef<number | null>(null);
  const settingsSaveTimerRef = useRef<number | null>(null);
  const pendingSettingsPatchRef = useRef<Partial<AppSettings> | null>(null);
  const settingsSaveInFlightRef = useRef<Promise<void> | null>(null);
  const settingsEpochRef = useRef<number>(0);
  const beforeExitCallbacksRef = useRef<Set<() => Promise<void>>>(new Set());

  const clearTimer = (ref: React.MutableRefObject<number | null>) => {
    if (ref.current !== null) {
      window.clearTimeout(ref.current);
      ref.current = null;
    }
  };

  const commitAuthoritativeSettings = useCallback(
    (saved: AppSettings) => {
      const norm = normalizeSettings(saved);
      const next = pendingSettingsPatchRef.current
        ? applySettingsPatch(norm, pendingSettingsPatchRef.current)
        : norm;
      settingsRef.current = next;
      setSettings(next);
    },
    [setSettings, settingsRef]
  );

  const persistPatchOnce = useCallback(
    async (patch: Partial<AppSettings>, epoch: number, rethrow: boolean) => {
      try {
        const saved = await arcusApi.patchAppSettings(patch);
        if (settingsEpochRef.current === epoch) commitAuthoritativeSettings(saved);
      } catch (err) {
        if (settingsEpochRef.current !== epoch) return;
        pushToast(`Failed to save settings: ${errMessage(err)}`, 'error');
        // Refresh authoritative settings so optimistic state does not stay drifted (FE-04)
        try {
          const fresh = await arcusApi.loadLibrary();
          if (settingsEpochRef.current === epoch && fresh?.settings) {
            commitAuthoritativeSettings(fresh.settings);
          }
        } catch { /* best-effort rollback refresh */ }
        if (rethrow) throw err;
      }
    },
    [commitAuthoritativeSettings, pushToast]
  );

  const mergePendingPatch = (patch: Partial<AppSettings>) => {
    pendingSettingsPatchRef.current = pendingSettingsPatchRef.current
      ? mergeSettingsPatch(pendingSettingsPatchRef.current, patch)
      : { ...patch };
  };

  const applyOptimisticSettings = useCallback(
    (patch: Partial<AppSettings>) => {
      if (patch.saved_library_filters_json !== undefined) {
        lastSavedFiltersJsonRef.current = patch.saved_library_filters_json;
      }
      const next = applySettingsPatch(settingsRef.current, patch);
      settingsRef.current = next;
      setSettings(next);
      if (patch.library_view_mode) {
        setFilters((f) => ({ ...f, view_mode: patch.library_view_mode! }));
      }
    },
    [lastSavedFiltersJsonRef, setFilters, setSettings, settingsRef]
  );

  const enqueueSettingsSave = useCallback(
    (patch: Partial<AppSettings>): Promise<void> => {
      mergePendingPatch(patch);
      if (!isTauriRuntime()) return Promise.resolve();
      if (settingsSaveInFlightRef.current) return settingsSaveInFlightRef.current;
      const drain = async () => {
        try {
          while (pendingSettingsPatchRef.current !== null) {
            const epoch = settingsEpochRef.current;
            const nextPatch = pendingSettingsPatchRef.current;
            pendingSettingsPatchRef.current = null;
            await persistPatchOnce(nextPatch, epoch, false);
          }
        } finally {
          settingsSaveInFlightRef.current = null;
        }
      };
      const promise = drain();
      settingsSaveInFlightRef.current = promise;
      return promise;
    },
    [persistPatchOnce]
  );

  const scheduleSettingsSave = useCallback(
    (patch: Partial<AppSettings>) => {
      mergePendingPatch(patch);
      if (!isTauriRuntime()) return;
      clearTimer(settingsSaveTimerRef);
      settingsSaveTimerRef.current = window.setTimeout(() => {
        settingsSaveTimerRef.current = null;
        if (pendingSettingsPatchRef.current !== null) {
          const toFlush = pendingSettingsPatchRef.current;
          pendingSettingsPatchRef.current = null;
          void enqueueSettingsSave(toFlush);
        }
      }, 120);
    },
    [enqueueSettingsSave]
  );

  const flushPendingSettingsSave = useCallback(() => {
    clearTimer(settingsSaveTimerRef);
    if (pendingSettingsPatchRef.current !== null) {
      const toFlush = pendingSettingsPatchRef.current;
      pendingSettingsPatchRef.current = null;
      void enqueueSettingsSave(toFlush);
    }
  }, [enqueueSettingsSave]);

  const flushPendingSettingsSaveAsync = useCallback(async () => {
    clearTimer(settingsSaveTimerRef);
    while (pendingSettingsPatchRef.current !== null || settingsSaveInFlightRef.current !== null) {
      if (pendingSettingsPatchRef.current !== null) {
        const toFlush = pendingSettingsPatchRef.current;
        pendingSettingsPatchRef.current = null;
        await enqueueSettingsSave(toFlush).catch(() => {});
      } else if (settingsSaveInFlightRef.current) {
        await settingsSaveInFlightRef.current.catch(() => {});
      }
    }
  }, [enqueueSettingsSave]);

  const cancelPendingSaves = useCallback(async (): Promise<void> => {
    settingsEpochRef.current += 1;
    clearTimer(settingsSaveTimerRef);
    clearTimer(filterSaveTimerRef);
    pendingSettingsPatchRef.current = null;
    lastSavedFiltersJsonRef.current = buildPersistedFiltersJson(filtersRef.current);
    if (settingsSaveInFlightRef.current) {
      await settingsSaveInFlightRef.current.catch(() => {});
    }
  }, [filtersRef, lastSavedFiltersJsonRef]);

  const registerBeforeExitFlush = useCallback((fn: () => Promise<void>) => {
    beforeExitCallbacksRef.current.add(fn);
    return () => { beforeExitCallbacksRef.current.delete(fn); };
  }, []);

  const flushPendingFilterSave = useCallback(() => {
    clearTimer(filterSaveTimerRef);
    if (!hasHydratedFiltersRef.current) return;
    const latestJson = buildPersistedFiltersJson(filtersRef.current);
    if (latestJson === lastSavedFiltersJsonRef.current) return;
    lastSavedFiltersJsonRef.current = latestJson;
    settingsRef.current = { ...settingsRef.current, saved_library_filters_json: latestJson };
    setSettings((prev) =>
      prev.saved_library_filters_json === latestJson
        ? prev
        : { ...prev, saved_library_filters_json: latestJson }
    );
    void enqueueSettingsSave({ saved_library_filters_json: latestJson });
  }, [enqueueSettingsSave, filtersRef, hasHydratedFiltersRef, lastSavedFiltersJsonRef, setSettings, settingsRef]);

  // Hydrate persisted library filters ONCE after settings & generations have loaded
  useEffect(() => {
    if (hasHydratedFiltersRef.current || !settingsLoadedFromBackend) return;
    const validGenIds = new Set(settings.generations.map((g) => g.id));
    const restored = parsePersistedFilters(
      settings.saved_library_filters_json,
      validGenIds,
      settings.library_view_mode
    );
    hasHydratedFiltersRef.current = true;
    if (userMutatedFiltersRef.current) {
      lastSavedFiltersJsonRef.current = null;
      return;
    }
    if (restored) {
      const merged: LibraryFilterState = { ...filtersRef.current, ...restored };
      lastSavedFiltersJsonRef.current = buildPersistedFiltersJson(merged);
      setFilters(merged);
    } else if (settings.saved_library_filters_json === null) {
      const resetState: LibraryFilterState = { ...DEFAULT_FILTERS, view_mode: settings.library_view_mode };
      lastSavedFiltersJsonRef.current = buildPersistedFiltersJson(resetState);
      setFilters(resetState);
    } else {
      lastSavedFiltersJsonRef.current = buildPersistedFiltersJson(filtersRef.current);
    }
  }, [
    settingsLoadedFromBackend,
    settings.saved_library_filters_json,
    settings.generations,
    settings.library_view_mode,
    filtersRef,
    hasHydratedFiltersRef,
    lastSavedFiltersJsonRef,
    setFilters,
    userMutatedFiltersRef,
  ]);

  // Persist library filters with 500ms debounce and flush on beforeunload / close
  useEffect(() => {
    if (!hasHydratedFiltersRef.current) return;
    if (buildPersistedFiltersJson(filters) === lastSavedFiltersJsonRef.current) return;
    clearTimer(filterSaveTimerRef);
    filterSaveTimerRef.current = window.setTimeout(() => {
      filterSaveTimerRef.current = null;
      flushPendingFilterSave();
    }, 500);
    return () => clearTimer(filterSaveTimerRef);
  }, [
    flushPendingFilterSave,
    hasHydratedFiltersRef,
    lastSavedFiltersJsonRef,
    filters.visibility_mode,
    filters.show_hidden,
    filters.platforms,
    filters.generation_ids,
    filters.edition_tags,
    filters.controller_mode,
    filters.completion_statuses,
    filters.sources,
    filters.sort_by,
  ]);

  useEffect(() => {
    const flushAllPending = () => {
      flushPendingFilterSave();
      flushPendingSettingsSave();
      for (const fn of beforeExitCallbacksRef.current) void fn().catch(() => {});
    };
    window.addEventListener('beforeunload', flushAllPending);

    const runAsyncFlush = async () => {
      flushPendingFilterSave();
      await Promise.allSettled([
        flushPendingSettingsSaveAsync(),
        ...Array.from(beforeExitCallbacksRef.current, (fn) => fn()),
      ]);
    };

    let cancelled = false;
    let unlistenClose: (() => void) | undefined;
    let unlistenFlush: (() => void) | undefined;
    if (isTauriRuntime()) {
      void getCurrentWindow()
        .onCloseRequested((event) => {
          if (settingsRef.current.close_to_tray) event.preventDefault();
          void runAsyncFlush();
        })
        .then((fn) => { if (cancelled) fn(); else unlistenClose = fn; })
        .catch(() => {});

      void listen('arcus-flush-before-exit', async () => {
        try { await runAsyncFlush(); }
        finally { await arcusApi.ackShutdownFlush().catch(() => {}); }
      })
        .then((fn) => { if (cancelled) fn(); else unlistenFlush = fn; })
        .catch(() => {});
    }

    return () => {
      cancelled = true;
      window.removeEventListener('beforeunload', flushAllPending);
      unlistenClose?.();
      unlistenFlush?.();
    };
  }, [flushPendingFilterSave, flushPendingSettingsSave, flushPendingSettingsSaveAsync, settingsRef]);

  const updateSettings = useCallback(
    async (patch: Partial<AppSettings>) => {
      applyOptimisticSettings(patch);
      scheduleSettingsSave(patch);
    },
    [applyOptimisticSettings, scheduleSettingsSave]
  );

  const updateSettingsNow = useCallback(
    async (patch: Partial<AppSettings>): Promise<AppSettings> => {
      applyOptimisticSettings(patch);
      clearTimer(settingsSaveTimerRef);
      mergePendingPatch(patch);
      if (!isTauriRuntime()) {
        pendingSettingsPatchRef.current = null;
        return settingsRef.current;
      }
      const callerEpoch = settingsEpochRef.current;
      while (pendingSettingsPatchRef.current !== null || settingsSaveInFlightRef.current !== null) {
        if (settingsEpochRef.current !== callerEpoch) break;
        if (settingsSaveInFlightRef.current) await settingsSaveInFlightRef.current.catch(() => {});
        if (settingsEpochRef.current !== callerEpoch) break;
        const mergedPatch = pendingSettingsPatchRef.current;
        if (!mergedPatch) continue;
        pendingSettingsPatchRef.current = null;
        const epoch = settingsEpochRef.current;
        let savePromise: Promise<void> | null = null;
        savePromise = persistPatchOnce(mergedPatch, epoch, true).finally(() => {
          if (settingsSaveInFlightRef.current === savePromise) settingsSaveInFlightRef.current = null;
        });
        settingsSaveInFlightRef.current = savePromise;
        try {
          await savePromise;
        } catch (err) {
          if (pendingSettingsPatchRef.current !== null && settingsEpochRef.current === callerEpoch) {
            void enqueueSettingsSave({});
          }
          throw err;
        }
      }
      return settingsRef.current;
    },
    [applyOptimisticSettings, enqueueSettingsSave, persistPatchOnce, settingsRef]
  );

  return {
    settingsSaveTimerRef,
    pendingSettingsPatchRef,
    settingsSaveInFlightRef,
    settingsEpochRef,
    enqueueSettingsSave,
    scheduleSettingsSave,
    flushPendingSettingsSave,
    flushPendingSettingsSaveAsync,
    cancelPendingSaves,
    registerBeforeExitFlush,
    flushPendingFilterSave,
    updateSettings,
    updateSettingsNow,
  };
}
