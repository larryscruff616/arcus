import { useEffect, useState } from 'react';
import { ExternalLink, FolderOpen, Loader2, Plus, RefreshCw, X } from 'lucide-react';
import { useArcus } from '../../store/ArcusStore';
import { arcusApi } from '../../lib/api';
import type { StoreLauncherType } from '../../types/arcus';
import { formatRelativeDate, LAUNCHER_LABELS, STORE_LAUNCHERS } from '../../lib/format';
import { StoreIcon } from '../../components/StoreIcons';
import { formatLauncherLabel } from './types';

export function StoresTab() {
  const {
    settings,
    toggleStoreEnabled,
    connectStore,
    disconnectStore,
    triggerSync,
    cancelSync,
    syncStatus,
    activeSettingsTab,
    setActiveModal,
    activeModal,
    removeConfirm,
    pushToast,
  } = useArcus();

  const isAnySyncRunning =
    syncStatus.is_syncing || Object.values(syncStatus.stores).some((s) => s.is_running);

  // Stores auth state
  const [confirmSignOutStore, setConfirmSignOutStore] = useState<StoreLauncherType | null>(null);
  const [storeAuthBusy, setStoreAuthBusy] = useState<StoreLauncherType | null>(null);

  // Custom PC games import state
  const [scanningCustomFolder, setScanningCustomFolder] = useState(false);
  const [importingShortcuts, setImportingShortcuts] = useState(false);

  const handleScanCustomGamesFolder = async () => {
    if (scanningCustomFolder || importingShortcuts) return;
    setScanningCustomFolder(true);
    try {
      const folder = await arcusApi.pickFolder('Select Folder to Scan for PC Games');
      if (!folder) return;
      const items = await arcusApi.scanCustomGamesFolder(folder);
      if (!items || items.length === 0) {
        pushToast('No PC games found in that folder', 'info');
        return;
      }
      setActiveModal({ type: 'shortcut_import', items });
    } catch (err) {
      pushToast(`Folder scan failed: ${String(err)}`, 'error');
    } finally {
      setScanningCustomFolder(false);
    }
  };

  const handleImportShortcuts = async () => {
    if (scanningCustomFolder || importingShortcuts) return;
    setImportingShortcuts(true);
    try {
      const files = await arcusApi.pickFiles('Select Shortcut(s) or Executable(s)', ['lnk', 'url', 'exe']);
      if (files.length === 0) return;
      const items = await arcusApi.parseShortcuts(files);
      if (!items || items.length === 0) {
        pushToast('Could not parse the selected shortcut or executable', 'warning');
        return;
      }
      setActiveModal({ type: 'shortcut_import', items });
    } catch (err) {
      pushToast(`Shortcut import failed: ${String(err)}`, 'error');
    } finally {
      setImportingShortcuts(false);
    }
  };

  useEffect(() => {
    if (activeSettingsTab !== 'stores') return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      if (activeModal.type !== 'none' || removeConfirm !== null) return;
      if (confirmSignOutStore) {
        e.preventDefault();
        e.stopPropagation();
        setConfirmSignOutStore(null);
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [activeSettingsTab, activeModal.type, removeConfirm, confirmSignOutStore]);

  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-[15px] font-bold text-slate-100">Stores</h1>
          <p className="mt-0.5 text-[11px] text-slate-400">
            All stores start disabled until you connect them. Sync pulls installed &amp; owned games directly into SQLite.
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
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
            className="flex items-center gap-1.5 rounded-none bg-[#06C8C8] px-3 py-1 text-[12px] font-semibold text-[#081214] hover:bg-[#1ADADA] disabled:cursor-not-allowed disabled:opacity-50"
          >
            <RefreshCw className={`h-3.5 w-3.5 ${syncStatus.is_syncing ? 'animate-spin' : ''}`} />
            Sync All Enabled Stores
          </button>
        </div>
      </div>

      {syncStatus.is_syncing && (() => {
        const activeStoreEntry = Object.values(syncStatus.stores).find((s) => s.is_running);
        const msg =
          activeStoreEntry?.detail_message ||
          (syncStatus.active_store === 'all'
            ? 'Syncing enabled stores…'
            : syncStatus.active_store
              ? `Syncing ${formatLauncherLabel(syncStatus.active_store)}…`
              : 'Syncing library…');
        const cur = activeStoreEntry?.progress_current ?? 0;
        const tot = activeStoreEntry?.progress_total ?? 0;
        const pct = tot > 0 ? Math.min(100, Math.round((cur / tot) * 100)) : 0;
        return (
          <div className="space-y-2 rounded-none border border-[#06C8C8]/30 bg-[#06C8C8]/10 p-3">
            <div className="flex items-center justify-between gap-3 text-[12px]">
              <span className="flex items-center gap-2 font-medium text-[#2DD4BF]">
                <Loader2 className="h-3.5 w-3.5 animate-spin shrink-0" />
                <span className="truncate">{msg}</span>
              </span>
              {tot > 0 && (
                <span className="shrink-0 font-mono text-[11px] text-slate-300 tabular-nums">
                  {cur} / {tot}
                </span>
              )}
            </div>
            {tot > 0 && (
              <div className="h-1.5 w-full overflow-hidden rounded-none bg-white/10">
                <div
                  className="h-full rounded-none bg-[#06C8C8] transition-all duration-200"
                  style={{ width: `${pct}%` }}
                />
              </div>
            )}
          </div>
        );
      })()}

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
          const storeControlsDisabled = isAnySyncRunning || storeAuthBusy !== null;
          return (
            <div
              key={store}
              className="rounded-none border border-white/[0.08] bg-[#161B26] p-3"
            >
              <div className="flex flex-wrap items-center justify-between gap-3">
                <div className="flex items-center gap-3">
                  <div className="flex h-8 w-8 items-center justify-center rounded-none bg-[#0E1015]">
                    <StoreIcon store={store} className="h-4 w-4 text-[#06C8C8]" />
                  </div>
                  <div>
                    <div className="flex items-center gap-2">
                      <h3 className="text-[13px] font-semibold text-slate-100">
                        {LAUNCHER_LABELS[store]}
                      </h3>
                      <span
                        className={`rounded-none px-2 py-0.5 text-[10px] font-semibold ${
                          store === 'ubisoft'
                            ? 'border border-[#06C8C8]/30 bg-[#06C8C8]/10 text-[#2DD4BF]'
                            : cfg.connected
                              ? 'border border-[#06C8C8]/40 bg-[#06C8C8]/14 text-[#2DD4BF]'
                              : 'border border-white/10 bg-white/5 text-slate-400'
                        }`}
                      >
                        {store === 'ubisoft'
                          ? 'Local Client'
                          : cfg.connected
                            ? 'Connected'
                            : 'Not Connected'}
                      </span>
                    </div>
                    <p className="text-[11px] text-slate-400">
                      {cfg.last_game_count} games • Last synced:{' '}
                      {formatRelativeDate(cfg.last_synced_at)}
                    </p>
                  </div>
                </div>

                <div className="flex flex-wrap items-center gap-2">
                  <label
                    className={`mr-1 flex items-center gap-1.5 text-[12px] ${
                      storeControlsDisabled
                        ? 'cursor-not-allowed text-slate-500 opacity-60'
                        : 'cursor-pointer text-slate-300'
                    }`}
                  >
                    <input
                      type="checkbox"
                      disabled={storeControlsDisabled}
                      checked={cfg.enabled}
                      onChange={(e) => void toggleStoreEnabled(store, e.target.checked)}
                      className="h-3.5 w-3.5 accent-[#06C8C8] disabled:cursor-not-allowed"
                    />
                    Enable
                  </label>

                  {store === 'ubisoft' ? null : !cfg.connected ? (
                    <button
                      type="button"
                      disabled={storeControlsDisabled}
                      onClick={async () => {
                        setStoreAuthBusy(store);
                        try {
                          await connectStore(store);
                        } finally {
                          setStoreAuthBusy(null);
                        }
                      }}
                      className="flex items-center gap-1.5 rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[12px] text-slate-200 hover:border-[#06C8C8]/50 disabled:cursor-not-allowed disabled:opacity-50"
                    >
                      {authBusy ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <ExternalLink className="h-3.5 w-3.5" />
                      )}
                      {authBusy ? 'Signing In…' : 'Sign In'}
                    </button>
                  ) : confirmSignOutStore === store ? (
                    <div className="flex items-center gap-1.5">
                      <button
                        type="button"
                        disabled={storeControlsDisabled}
                        onClick={async () => {
                          setStoreAuthBusy(store);
                          try {
                            await disconnectStore(store);
                            setConfirmSignOutStore(null);
                          } finally {
                            setStoreAuthBusy(null);
                          }
                        }}
                        className="inline-flex items-center gap-1 rounded-none border border-rose-500/40 bg-rose-500/20 px-2.5 py-1 text-[12px] font-semibold text-rose-200 hover:bg-rose-500/30 disabled:cursor-not-allowed disabled:opacity-50"
                      >
                        {authBusy && <Loader2 className="h-3 w-3 animate-spin" />}
                        Confirm
                      </button>
                      <button
                        type="button"
                        disabled={authBusy}
                        onClick={() => setConfirmSignOutStore(null)}
                        className="rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[12px] text-slate-300 hover:text-white disabled:opacity-50"
                      >
                        Cancel
                      </button>
                    </div>
                  ) : (
                    <button
                      type="button"
                      disabled={storeControlsDisabled}
                      onClick={() => setConfirmSignOutStore(store)}
                      className="rounded-none border border-rose-500/30 bg-rose-500/10 px-2.5 py-1 text-[12px] text-rose-300 hover:bg-rose-500/20 disabled:cursor-not-allowed disabled:opacity-50"
                    >
                      Sign Out
                    </button>
                  )}

                  <button
                    type="button"
                    disabled={running || storeControlsDisabled}
                    onClick={() => void triggerSync(store, true)}
                    className="flex items-center gap-1.5 rounded-none bg-[#06C8C8] px-2.5 py-1 text-[12px] font-semibold text-[#081214] hover:bg-[#1ADADA] disabled:cursor-not-allowed disabled:opacity-50"
                  >
                    <RefreshCw className={`h-3.5 w-3.5 ${running ? 'animate-spin' : ''}`} />
                    Sync Now
                  </button>
                </div>
              </div>

              {running && (storeStatus?.detail_message || storeStatus.progress_total > 0) && (
                <div className="mt-3 flex items-center justify-between gap-2 rounded-none border border-[#06C8C8]/20 bg-[#0E1015] px-2.5 py-1 text-[11px]">
                  <span className="truncate text-[#2DD4BF]">
                    {storeStatus.detail_message || 'Syncing…'}
                  </span>
                  {storeStatus.progress_total > 0 && (
                    <span className="shrink-0 font-mono text-slate-400 tabular-nums">
                      {storeStatus.progress_current} / {storeStatus.progress_total}
                    </span>
                  )}
                </div>
              )}

              {store === 'xbox' && (
                <p className="mt-2.5 text-[11px] text-slate-500">
                  Syncs owned PC games only — Xbox Game Pass subscription titles and console-only games are excluded.
                </p>
              )}
              {store === 'epic' && (
                <p className="mt-2.5 text-[11px] text-slate-500">
                  Signs in automatically — no link copying required.
                </p>
              )}
              {store === 'ea' && (
                <p className="mt-2.5 text-[11px] text-slate-500">
                  Syncs owned EA App PC games and local installs
                </p>
              )}
              {store === 'ubisoft' && (
                <p className="mt-2.5 text-[11px] text-slate-500">
                  Scans installed &amp; cached Ubisoft Connect games locally — no sign-in required (open Ubisoft Connect once to cache your library).
                </p>
              )}
            </div>
          );
        })}
      </div>

      {/* Custom PC Games */}
      <section className="space-y-3 rounded-none border border-white/[0.08] bg-[#161B26] p-4">
        <div>
          <h2 className="text-[13px] font-semibold text-slate-100">Custom PC Games</h2>
          <p className="mt-0.5 text-[11px] text-slate-400">
            Import non-storefront PC games, portable builds, or desktop shortcuts directly into Arcus.
          </p>
        </div>
        <div className="flex flex-wrap gap-2">
          <button
            type="button"
            disabled={scanningCustomFolder || importingShortcuts}
            onClick={() => void handleScanCustomGamesFolder()}
            className="flex items-center gap-2 rounded-none bg-[#06C8C8] px-3 py-1.5 text-[12px] font-semibold text-[#081214] hover:bg-[#1ADADA] disabled:opacity-50"
          >
            {scanningCustomFolder ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <FolderOpen className="h-3.5 w-3.5" />
            )}
            {scanningCustomFolder ? 'Scanning…' : 'Scan Folder for PC Games'}
          </button>
          <button
            type="button"
            disabled={scanningCustomFolder || importingShortcuts}
            onClick={() => void handleImportShortcuts()}
            className="flex items-center gap-2 rounded-none border border-white/12 bg-[#1A202E] px-3 py-1.5 text-[12px] font-medium text-slate-200 hover:border-[#06C8C8]/50 disabled:opacity-50"
          >
            {importingShortcuts ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <Plus className="h-3.5 w-3.5 text-[#06C8C8]" />
            )}
            {importingShortcuts ? 'Reading…' : 'Import Shortcuts'}
          </button>
        </div>
        <p className="text-[10px] text-slate-500">
          Supports <code className="font-mono">.lnk</code>, <code className="font-mono">.url</code>, and <code className="font-mono">.exe</code> files. Scanned candidates open in the review dialog before being added to your library.
        </p>
      </section>

    </>
  );
}
