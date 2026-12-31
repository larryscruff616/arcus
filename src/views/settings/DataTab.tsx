import { useEffect, useMemo, useState } from 'react';
import { Ban, Clock, Database, FolderOpen, Loader2, RotateCcw, Search, Trash2, X } from 'lucide-react';
import {
  InlineConfirmActions,
  SectionCard,
  SettingRow,
  ToggleSwitch,
} from '../../components/ui/SettingsPrimitives';
import { useArcus } from '../../store/ArcusStore';
import { arcusApi } from '../../lib/api';
import type { AutoBackupEntry } from '../../types/arcus';
import { formatRelativeDate } from '../../lib/format';
import { CLS_BTN, CLS_BTN_PRIMARY, TabHeader } from './shared';
import { formatBackupSize, formatLauncherLabel, type DataTabProps } from './types';

export function DataTab({ onBeforeRestore, onAfterRestore }: DataTabProps) {
  const {
    settings,
    updateSettings,
    cancelPendingSaves,
    syncStatus,
    refreshLibrary,
    blacklist,
    clearBlacklist,
    restoreBlacklistedItem,
    activeSettingsTab,
    activeModal,
    removeConfirm,
    pushToast,
  } = useArcus();

  const isAnySyncRunning =
    syncStatus.is_syncing || Object.values(syncStatus.stores).some((s) => s.is_running);

  const [blacklistSearch, setBlacklistSearch] = useState('');
  const [clearingBlacklist, setClearingBlacklist] = useState(false);
  const [autoBackups, setAutoBackups] = useState<AutoBackupEntry[]>([]);
  const [loadingAutoBackups, setLoadingAutoBackups] = useState(false);
  const [runningAutoBackup, setRunningAutoBackup] = useState(false);
  const [pendingRestorePath, setPendingRestorePath] = useState<string | null>(null);
  const [backingUp, setBackingUp] = useState(false);
  const [restoringLibrary, setRestoringLibrary] = useState(false);

  const busyIo = isAnySyncRunning || restoringLibrary || backingUp;

  const filteredBlacklist = useMemo(() => {
    const q = blacklistSearch.trim().toLowerCase();
    if (!q) return blacklist;
    return blacklist.filter(
      (item) =>
        item.title.toLowerCase().includes(q) ||
        item.source_type.toLowerCase().includes(q) ||
        item.identifier.toLowerCase().includes(q)
    );
  }, [blacklist, blacklistSearch]);

  const handleBackup = async () => {
    if (busyIo) return;
    setBackingUp(true);
    try {
      const dir = await arcusApi.pickFolder('Select Backup Destination Folder');
      if (!dir) return;
      const cleanDir = dir.replace(/[\\/]+$/, '');
      const sep = cleanDir.includes('\\') ? '\\' : '/';
      const now = new Date();
      const datePart = now.toISOString().slice(0, 10);
      const timePart = `${String(now.getHours()).padStart(2, '0')}${String(now.getMinutes()).padStart(2, '0')}${String(now.getSeconds()).padStart(2, '0')}`;
      const result = await arcusApi.backupLibrary(
        `${cleanDir}${sep}arcus-backup-${datePart}-${timePart}.sqlite`,
        false
      );
      pushToast(`Backup saved to ${result.backup_path}`, 'success');
    } catch (err) {
      pushToast(`Backup failed: ${String(err)}`, 'error');
    } finally {
      setBackingUp(false);
    }
  };

  const handleRestore = async () => {
    if (busyIo) return;
    try {
      const file = await arcusApi.pickFile('Select Arcus Backup File', ['sqlite', 'db']);
      if (file) setPendingRestorePath(file);
    } catch (err) {
      pushToast(`Restore failed: ${String(err)}`, 'error');
    }
  };

  const handleConfirmRestore = async (file: string) => {
    if (busyIo) return;
    setRestoringLibrary(true);
    try {
      onBeforeRestore();
      await cancelPendingSaves();
      await arcusApi.restoreLibrary(file);
      onAfterRestore();
      setPendingRestorePath(null);
      await refreshLibrary();
      pushToast('Library restored from backup', 'success');
    } catch (err) {
      pushToast(`Restore failed: ${String(err)}`, 'error');
    } finally {
      setRestoringLibrary(false);
    }
  };

  useEffect(() => {
    if (activeSettingsTab !== 'data') return;
    let active = true;
    setLoadingAutoBackups(true);
    void arcusApi
      .listAutoBackups()
      .then((list) => {
        if (active) setAutoBackups(Array.isArray(list) ? list : []);
      })
      .catch(() => {
        if (active) setAutoBackups([]);
      })
      .finally(() => {
        if (active) setLoadingAutoBackups(false);
      });
    return () => {
      active = false;
    };
  }, [activeSettingsTab]);

  const handleRunAutoBackupNow = async () => {
    setRunningAutoBackup(true);
    try {
      const entry = await arcusApi.runAutoBackupNow();
      const updated = await arcusApi.listAutoBackups();
      setAutoBackups(Array.isArray(updated) ? updated : []);
      pushToast(
        entry
          ? `Automatic backup created: ${entry.file_name}`
          : "Today's automatic backup already exists",
        entry ? 'success' : 'info'
      );
    } catch (err) {
      pushToast(`Auto backup failed: ${String(err)}`, 'error');
    } finally {
      setRunningAutoBackup(false);
    }
  };

  useEffect(() => {
    if (activeSettingsTab !== 'data') return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || activeModal.type !== 'none' || removeConfirm !== null) return;
      if (pendingRestorePath && !restoringLibrary) {
        e.preventDefault();
        e.stopPropagation();
        setPendingRestorePath(null);
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [activeSettingsTab, activeModal.type, removeConfirm, pendingRestorePath, restoringLibrary]);

  return (
    <>
      <TabHeader
        title="Data"
        description="Manage manual and automatic SQLite library backups, plus games excluded from future syncs."
      />

      <SectionCard
        title="Backup & Restore"
        description="Export or restore your complete SQLite library (games, collections, settings)."
        className="space-y-3 p-4"
      >
        <div className="flex flex-wrap gap-2">
          <button
            type="button"
            disabled={busyIo}
            onClick={() => void handleBackup()}
            className={`${CLS_BTN_PRIMARY} px-3 py-1.5`}
          >
            {backingUp ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Database className="h-3.5 w-3.5" />}
            {backingUp ? 'Exporting…' : 'Export Backup (.sqlite)'}
          </button>
          <button
            type="button"
            disabled={busyIo}
            onClick={() => void handleRestore()}
            className={`${CLS_BTN} px-3 py-1.5 font-medium`}
          >
            <RotateCcw className="h-3.5 w-3.5 text-[#06C8C8]" />
            Restore from Backup
          </button>
        </div>

        {pendingRestorePath && (
          <div className="flex flex-wrap items-center justify-between gap-3 rounded-none border border-amber-500/40 bg-amber-500/10 px-3 py-2">
            <div className="min-w-0 text-[12px] text-amber-100">
              <span className="font-semibold">Confirm Restore:</span> Replace your current library with{' '}
              <code className="font-mono text-[11px] text-amber-200">
                {pendingRestorePath.split(/[\\/]/).pop() || pendingRestorePath}
              </code>
              ? This overwrites the live database.
            </div>
            <div className="flex shrink-0 items-center gap-2">
              <button
                type="button"
                disabled={restoringLibrary || isAnySyncRunning}
                onClick={() => void handleConfirmRestore(pendingRestorePath)}
                className="inline-flex items-center gap-1.5 rounded-none border border-amber-500/50 bg-amber-500/20 px-2.5 py-1 text-[11px] font-semibold text-amber-100 hover:bg-amber-500/30 disabled:cursor-not-allowed disabled:opacity-50"
              >
                {restoringLibrary && <Loader2 className="h-3 w-3 animate-spin" />}
                {restoringLibrary ? 'Restoring…' : 'Confirm Restore'}
              </button>
              <button
                type="button"
                disabled={restoringLibrary}
                onClick={() => setPendingRestorePath(null)}
                className={`${CLS_BTN} text-[11px]`}
              >
                Cancel
              </button>
            </div>
          </div>
        )}

        <div className="space-y-2.5 border-t border-white/[0.06] pt-3">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <SettingRow
              label={<span className="font-medium">Automatic daily backups (keep last 5)</span>}
              description="Creates a rotating daily SQLite snapshot inside Arcus's app data folder."
              className="flex-1"
            >
              <ToggleSwitch
                ariaLabel="Automatic daily backups"
                checked={settings.auto_daily_backup ?? false}
                onChange={(checked) => void updateSettings({ auto_daily_backup: checked })}
              />
            </SettingRow>
            <button
              type="button"
              disabled={runningAutoBackup || busyIo}
              onClick={() => void handleRunAutoBackupNow()}
              className="flex shrink-0 items-center gap-1.5 rounded-none border border-[#06C8C8]/40 bg-[#06C8C8]/12 px-3 py-1.5 text-[12px] font-medium text-[#2DD4BF] hover:bg-[#06C8C8]/20 disabled:cursor-not-allowed disabled:opacity-50"
            >
              {runningAutoBackup ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Clock className="h-3.5 w-3.5" />}
              {runningAutoBackup ? 'Backing Up…' : 'Back Up Now'}
            </button>
          </div>

          <div className="space-y-1.5">
            <div className="text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
              Recent Automatic Snapshots ({autoBackups.length})
            </div>
            {loadingAutoBackups ? (
              <div className="flex items-center gap-2 rounded-none border border-white/[0.06] bg-[#0E1015] px-3 py-2.5 text-[11px] text-slate-400">
                <Loader2 className="h-3.5 w-3.5 animate-spin text-[#06C8C8]" />
                Loading snapshots…
              </div>
            ) : autoBackups.length === 0 ? (
              <div className="rounded-none border border-dashed border-white/10 bg-[#0E1015] px-3 py-3 text-center text-[11px] text-slate-500">
                No automatic backup snapshots yet. Click &ldquo;Back Up Now&rdquo; to create one.
              </div>
            ) : (
              <div className="divide-y divide-white/[0.06] border border-white/[0.08] bg-[#0E1015]">
                {autoBackups.map((snap) => (
                  <div key={snap.path} className="flex flex-wrap items-center justify-between gap-2 px-3 py-2">
                    <div className="min-w-0">
                      <p className="truncate font-mono text-[11px] font-medium text-slate-200">{snap.file_name}</p>
                      <p className="text-[10px] text-slate-500">{formatRelativeDate(snap.created_at)}</p>
                    </div>
                    <div className="flex shrink-0 items-center gap-1.5">
                      <span className="rounded-none border border-white/10 bg-white/[0.04] px-2 py-0.5 font-mono text-[10px] text-slate-300 tabular-nums">
                        {formatBackupSize(snap.size_bytes)}
                      </span>
                      <button
                        type="button"
                        onClick={() =>
                          void arcusApi
                            .openInstallFolder(snap.path)
                            .catch((err) => pushToast(`Could not open folder: ${String(err)}`, 'error'))
                        }
                        className="inline-flex items-center gap-1 rounded-none border border-white/12 bg-[#1A202E] px-2 py-0.5 text-[10px] text-slate-300 hover:border-[#06C8C8]/50 hover:text-white"
                        title="Open snapshot folder"
                      >
                        <FolderOpen className="h-3 w-3" />
                        Open Folder
                      </button>
                      <button
                        type="button"
                        disabled={busyIo}
                        onClick={() => setPendingRestorePath(snap.path)}
                        className="inline-flex items-center gap-1 rounded-none border border-[#06C8C8]/35 bg-[#06C8C8]/10 px-2 py-0.5 text-[10px] font-medium text-[#2DD4BF] hover:bg-[#06C8C8]/20 disabled:cursor-not-allowed disabled:opacity-50"
                      >
                        <RotateCcw className="h-3 w-3" />
                        Restore
                      </button>
                    </div>
                  </div>
                ))}
              </div>
            )}
          </div>
        </div>
      </SectionCard>

      <SectionCard
        icon={<Ban className="h-3.5 w-3.5" />}
        title={
          <span className="flex items-center gap-2">
            <span>Blacklist</span>
            <span className="rounded-none border border-white/10 bg-white/[0.06] px-2 py-0.5 text-[10px] font-semibold text-slate-300 tabular-nums">
              {blacklistSearch.trim() ? `${filteredBlacklist.length} / ${blacklist.length}` : blacklist.length}
            </span>
          </span>
        }
        description="Games removed & blacklisted from Arcus will be skipped during future syncs. Removing from blacklist never touches disk files."
        headerAction={
          blacklist.length > 0 && (
            <InlineConfirmActions
              label="Clear All"
              confirmLabel="Confirm Clear All"
              icon={<Trash2 className="h-3.5 w-3.5" />}
              busy={clearingBlacklist}
              onConfirm={async () => {
                setClearingBlacklist(true);
                try {
                  await clearBlacklist();
                } finally {
                  setClearingBlacklist(false);
                }
              }}
            />
          )
        }
        className="space-y-3 p-4"
      >
        {blacklist.length > 0 && (
          <div className="flex items-center gap-2 rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1.5">
            <Search className="h-3.5 w-3.5 text-slate-400" />
            <input
              value={blacklistSearch}
              onChange={(e) => setBlacklistSearch(e.target.value)}
              placeholder="Search blacklisted titles or sources..."
              className="w-full bg-transparent text-[12px] text-slate-100 placeholder-slate-500 outline-none"
            />
            {blacklistSearch && (
              <button type="button" onClick={() => setBlacklistSearch('')} className="text-slate-500 hover:text-slate-200">
                <X className="h-3.5 w-3.5" />
              </button>
            )}
          </div>
        )}

        <div className="space-y-2">
          {blacklist.length === 0 ? (
            <div className="rounded-none border border-dashed border-white/10 bg-[#0E1015] p-5 text-center text-[12px] text-slate-500">
              Blacklist is empty.
            </div>
          ) : filteredBlacklist.length === 0 ? (
            <div className="rounded-none border border-dashed border-white/10 bg-[#0E1015] p-5 text-center text-[12px] text-slate-500">
              No blacklisted items match &ldquo;{blacklistSearch}&rdquo;.
            </div>
          ) : (
            filteredBlacklist.map((item) => (
              <div
                key={item.id}
                className="flex flex-wrap items-center justify-between gap-3 rounded-none border border-white/[0.08] bg-[#0E1015] px-3 py-2"
              >
                <div className="min-w-0">
                  <p className="truncate text-[12px] font-semibold text-slate-100">{item.title}</p>
                  <p className="truncate text-[10px] text-slate-500">
                    {formatLauncherLabel(item.source_type)} • {item.identifier}
                  </p>
                </div>
                <button
                  type="button"
                  onClick={() => void restoreBlacklistedItem(item.id)}
                  className="shrink-0 rounded-none border border-[#06C8C8]/40 bg-[#06C8C8]/12 px-2.5 py-1 text-[12px] font-medium text-[#2DD4BF] hover:bg-[#06C8C8]/20"
                >
                  Remove from Blacklist
                </button>
              </div>
            ))
          )}
        </div>
      </SectionCard>
    </>
  );
}
