import { useState } from 'react';
import { ExternalLink, FolderOpen, Loader2, Plus, RefreshCw, X } from 'lucide-react';
import { InlineConfirmActions, SectionCard, ToggleSwitch } from '../../components/ui/SettingsPrimitives';
import { useArcus } from '../../store/ArcusStore';
import { arcusApi } from '../../lib/api';
import type { StoreLauncherType } from '../../types/arcus';
import { formatRelativeDate, LAUNCHER_LABELS, STORE_LAUNCHERS } from '../../lib/format';
import { StoreIcon } from '../../components/StoreIcons';
import { CLS_BTN, CLS_BTN_PRIMARY, SyncProgressBanner, TabHeader } from './shared';

const STORE_NOTES: Partial<Record<StoreLauncherType, string>> = {
  xbox: 'Syncs owned PC games only — Xbox Game Pass subscription titles and console-only games are excluded.',
  epic: 'Signs in automatically — no link copying required.',
  ea: 'Syncs owned EA App PC games and local installs',
  ubisoft: 'Scans installed & cached Ubisoft Connect games locally — no sign-in required (open Ubisoft Connect once to cache your library).',
};

export function StoresTab() {
  const {
    settings,
    toggleStoreEnabled,
    connectStore,
    disconnectStore,
    triggerSync,
    cancelSync,
    syncStatus,
    setActiveModal,
    pushToast,
  } = useArcus();

  const isAnySyncRunning =
    syncStatus.is_syncing || Object.values(syncStatus.stores).some((s) => s.is_running);

  const [storeAuthBusy, setStoreAuthBusy] = useState<StoreLauncherType | null>(null);
  const [importBusy, setImportBusy] = useState<'none' | 'folder' | 'shortcuts'>('none');

  const runCustomImport = async (mode: 'folder' | 'shortcuts') => {
    if (importBusy !== 'none') return;
    setImportBusy(mode);
    try {
      const items =
        mode === 'folder'
          ? await (async () => {
              const folder = await arcusApi.pickFolder('Select Folder to Scan for PC Games');
              return folder ? arcusApi.scanCustomGamesFolder(folder) : null;
            })()
          : await (async () => {
              const files = await arcusApi.pickFiles('Select Shortcut(s) or Executable(s)', ['lnk', 'url', 'exe']);
              return files.length > 0 ? arcusApi.parseShortcuts(files) : null;
            })();
      if (items === null) return;
      if (!items || items.length === 0) {
        pushToast(
          mode === 'folder' ? 'No PC games found in that folder' : 'Could not parse the selected shortcut or executable',
          mode === 'folder' ? 'info' : 'warning'
        );
        return;
      }
      setActiveModal({ type: 'shortcut_import', items });
    } catch (err) {
      pushToast(`${mode === 'folder' ? 'Folder scan' : 'Shortcut import'} failed: ${String(err)}`, 'error');
    } finally {
      setImportBusy('none');
    }
  };

  const withStoreAuth = async (store: StoreLauncherType, fn: () => Promise<void>) => {
    setStoreAuthBusy(store);
    try {
      await fn();
    } finally {
      setStoreAuthBusy(null);
    }
  };

  return (
    <>
      <TabHeader
        title="Stores"
        description="All stores start disabled until you connect them. Sync pulls installed & owned games directly into SQLite."
        actions={
          <>
            {syncStatus.is_syncing && (
              <button
                type="button"
                onClick={() => void cancelSync()}
                className="flex items-center gap-1.5 rounded-none border border-rose-500/35 bg-rose-500/12 px-2.5 py-1 text-[12px] font-medium text-rose-300 hover:bg-rose-500/20"
              >
                <X className="h-3.5 w-3.5" />
                Cancel Sync
              </button>
            )}
            <button
              type="button"
              disabled={isAnySyncRunning || storeAuthBusy !== null}
              onClick={() => void triggerSync('all', true)}
              className={`${CLS_BTN_PRIMARY} px-3`}
            >
              <RefreshCw className={`h-3.5 w-3.5 ${syncStatus.is_syncing ? 'animate-spin' : ''}`} />
              Sync All Enabled Stores
            </button>
          </>
        }
      />

      <SyncProgressBanner syncStatus={syncStatus} fallbackMessage="Syncing library…" />

      <div className="space-y-3">
        {STORE_LAUNCHERS.map((store: StoreLauncherType) => {
          const cfg = settings.stores[store] ?? {
            enabled: false,
            connected: false,
            last_synced_at: null,
            last_game_count: 0,
          };
          const storeStatus = syncStatus.stores[store];
          const running = storeStatus?.is_running;
          const authBusy = storeAuthBusy === store;
          const disabled = isAnySyncRunning || storeAuthBusy !== null;
          const note = STORE_NOTES[store];
          const isUbisoft = store === 'ubisoft';
          return (
            <SectionCard key={store} className="space-y-2.5 p-3">
              <div className="flex flex-wrap items-center justify-between gap-3">
                <div className="flex items-center gap-3">
                  <div className="flex h-8 w-8 items-center justify-center rounded-none bg-[#0E1015]">
                    <StoreIcon store={store} className="h-4 w-4 text-[#06C8C8]" />
                  </div>
                  <div>
                    <div className="flex items-center gap-2">
                      <h3 className="text-[13px] font-semibold text-slate-100">{LAUNCHER_LABELS[store]}</h3>
                      <span
                        className={`rounded-none border px-2 py-0.5 text-[10px] font-semibold ${
                          isUbisoft
                            ? 'border-[#06C8C8]/30 bg-[#06C8C8]/10 text-[#2DD4BF]'
                            : cfg.connected
                              ? 'border-[#06C8C8]/40 bg-[#06C8C8]/14 text-[#2DD4BF]'
                              : 'border-white/10 bg-white/5 text-slate-400'
                        }`}
                      >
                        {isUbisoft ? 'Local Client' : cfg.connected ? 'Connected' : 'Not Connected'}
                      </span>
                    </div>
                    <p className="text-[11px] text-slate-400">
                      {cfg.last_game_count} games • Last synced: {formatRelativeDate(cfg.last_synced_at)}
                    </p>
                  </div>
                </div>

                <div className="flex flex-wrap items-center gap-2">
                  <div className="mr-1 flex items-center gap-1.5 text-[12px] text-slate-300">
                    <ToggleSwitch
                      ariaLabel={`Enable ${LAUNCHER_LABELS[store]}`}
                      disabled={disabled}
                      checked={cfg.enabled}
                      onChange={(checked) => void toggleStoreEnabled(store, checked)}
                    />
                    <span>Enable</span>
                  </div>

                  {!isUbisoft &&
                    (!cfg.connected ? (
                      <button type="button" disabled={disabled} onClick={() => void withStoreAuth(store, () => connectStore(store))} className={CLS_BTN}>
                        {authBusy ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <ExternalLink className="h-3.5 w-3.5" />}
                        {authBusy ? 'Signing In…' : 'Sign In'}
                      </button>
                    ) : (
                      <InlineConfirmActions
                        label="Sign Out"
                        disabled={disabled}
                        busy={authBusy}
                        onConfirm={() => withStoreAuth(store, () => disconnectStore(store))}
                      />
                    ))}

                  <button type="button" disabled={running || disabled} onClick={() => void triggerSync(store, true)} className={CLS_BTN_PRIMARY}>
                    <RefreshCw className={`h-3.5 w-3.5 ${running ? 'animate-spin' : ''}`} />
                    Sync Now
                  </button>
                </div>
              </div>

              {running && (storeStatus?.detail_message || storeStatus.progress_total > 0) && (
                <div className="flex items-center justify-between gap-2 rounded-none border border-[#06C8C8]/20 bg-[#0E1015] px-2.5 py-1 text-[11px]">
                  <span className="truncate text-[#2DD4BF]">{storeStatus.detail_message || 'Syncing…'}</span>
                  {storeStatus.progress_total > 0 && (
                    <span className="shrink-0 font-mono text-slate-400 tabular-nums">
                      {storeStatus.progress_current} / {storeStatus.progress_total}
                    </span>
                  )}
                </div>
              )}

              {note && <p className="text-[11px] text-slate-500">{note}</p>}
            </SectionCard>
          );
        })}
      </div>

      <SectionCard
        title="Custom PC Games"
        description="Import non-storefront PC games, portable builds, or desktop shortcuts directly into Arcus."
        className="space-y-3 p-4"
      >
        <div className="flex flex-wrap gap-2">
          <button type="button" disabled={importBusy !== 'none'} onClick={() => void runCustomImport('folder')} className={`${CLS_BTN_PRIMARY} px-3 py-1.5`}>
            {importBusy === 'folder' ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <FolderOpen className="h-3.5 w-3.5" />}
            {importBusy === 'folder' ? 'Scanning…' : 'Scan Folder for PC Games'}
          </button>
          <button type="button" disabled={importBusy !== 'none'} onClick={() => void runCustomImport('shortcuts')} className={`${CLS_BTN} px-3 py-1.5 font-medium`}>
            {importBusy === 'shortcuts' ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Plus className="h-3.5 w-3.5 text-[#06C8C8]" />}
            {importBusy === 'shortcuts' ? 'Reading…' : 'Import Shortcuts'}
          </button>
        </div>
        <p className="text-[10px] text-slate-500">
          Supports <code className="font-mono">.lnk</code>, <code className="font-mono">.url</code>, and <code className="font-mono">.exe</code> files. Scanned candidates open in the review dialog before being added to your library.
        </p>
      </SectionCard>
    </>
  );
}
