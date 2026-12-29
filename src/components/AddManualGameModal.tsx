import { useCallback, useEffect, useState } from 'react';
import { FileUp, FolderOpen, FolderSearch, Loader2, Plus, X } from 'lucide-react';
import { useArcus } from '../store/ArcusStore';
import { arcusApi } from '../lib/api';
import { toSmartTitleCase } from '../lib/format';

export function AddManualGameModal({ onClose }: { onClose: () => void }) {
  const { addManualGame, setActiveModal, pushToast } = useArcus();
  const [title, setTitle] = useState('');
  const [executablePath, setExecutablePath] = useState('');
  const [launchArgs, setLaunchArgs] = useState('');
  const [platform, setPlatform] = useState('PC');
  const [saving, setSaving] = useState(false);
  const [importingShortcuts, setImportingShortcuts] = useState(false);
  const [scanningFolder, setScanningFolder] = useState(false);

  const handleBrowse = async () => {
    try {
      const picked = await arcusApi.pickFile('Select Game Executable', ['exe', 'bat', 'cmd', 'lnk']);
      if (picked) {
        setExecutablePath(picked);
        if (!title.trim()) {
          const base = picked.split(/[\\/]/).pop()?.replace(/\.[^.]+$/, '') ?? '';
          if (base) setTitle(toSmartTitleCase(base));
        }
      }
    } catch (err) {
      pushToast(`File picker failed: ${String(err)}`, 'error');
    }
  };

  const handleImportShortcut = async () => {
    if (importingShortcuts || scanningFolder) return;
    try {
      const picked = await arcusApi.pickFiles('Import Game Shortcut(s)', ['lnk', 'url', 'exe', 'bat', 'cmd']);
      if (picked.length === 0) return;
      setImportingShortcuts(true);
      const parsed = await arcusApi.parseShortcuts(picked);
      if (!parsed || parsed.length === 0) {
        pushToast('No importable shortcuts were found in that selection.', 'warning');
        return;
      }
      setActiveModal({ type: 'shortcut_import', items: parsed });
    } catch (err) {
      pushToast(`Shortcut import failed: ${String(err)}`, 'error');
    } finally {
      setImportingShortcuts(false);
    }
  };

  const handleScanFolder = async () => {
    if (importingShortcuts || scanningFolder) return;
    try {
      const folder = await arcusApi.pickFolder('Select Folder to Scan for PC Games');
      if (!folder) return;
      setScanningFolder(true);
      const parsed = await arcusApi.scanCustomGamesFolder(folder);
      if (!parsed || parsed.length === 0) {
        pushToast('No PC game executables or shortcuts were found in that folder.', 'info');
        return;
      }
      setActiveModal({ type: 'shortcut_import', items: parsed });
    } catch (err) {
      pushToast(`Folder scan failed: ${String(err)}`, 'error');
    } finally {
      setScanningFolder(false);
    }
  };

  const submitManualGame = useCallback(async () => {
    if (saving) return;
    const formattedTitle = toSmartTitleCase(title);
    if (!formattedTitle) return;
    if (!executablePath.trim()) {
      pushToast('Please select or enter an executable path.', 'warning');
      return;
    }
    const formattedPlatform = toSmartTitleCase(platform) || 'PC';
    setSaving(true);
    try {
      await addManualGame({
        title: formattedTitle,
        executablePath: executablePath.trim(),
        launchArgs: launchArgs.trim(),
        platform: formattedPlatform,
      });
      onClose();
    } catch {
      setSaving(false);
    }
  }, [addManualGame, executablePath, launchArgs, onClose, platform, pushToast, saving, title]);

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    void submitManualGame();
  };

  const busy = saving || importingShortcuts || scanningFolder;

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        if (!busy) {
          onClose();
        }
        return;
      }
      if (e.key === 'Enter' && !e.shiftKey && !busy && title.trim()) {
        const active = document.activeElement;
        if (active && (active.tagName === 'TEXTAREA' || active.tagName === 'BUTTON')) {
          return;
        }
        e.preventDefault();
        void submitManualGame();
      }
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [busy, onClose, submitManualGame, title]);

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm"
      onContextMenu={(e) => e.preventDefault()}
      onWheel={(e) => e.stopPropagation()}
    >
      <form
        onSubmit={handleSubmit}
        className="arcus-animate-in w-full max-w-lg overflow-hidden rounded-none border border-white/12 bg-[#161B26] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between border-b border-white/[0.07] px-4 py-2.5">
          <h2 className="text-[13px] font-semibold text-slate-100">Add Manual Game</h2>
          <button
            type="button"
            disabled={busy}
            onClick={onClose}
            className="rounded-none p-1 text-slate-400 hover:bg-white/6 hover:text-white disabled:opacity-40"
            aria-label="Close"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="space-y-3 p-4">
          {/* Quick import actions */}
          <div className="grid grid-cols-2 gap-2 border-b border-white/[0.07] pb-3">
            <button
              type="button"
              disabled={busy}
              onClick={() => void handleImportShortcut()}
              className="flex items-center justify-center gap-1.5 rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-2 text-[12px] font-medium text-slate-200 transition-colors hover:border-[#06C8C8]/50 hover:text-white disabled:opacity-50"
            >
              {importingShortcuts ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin text-[#06C8C8]" />
              ) : (
                <FileUp className="h-3.5 w-3.5 text-[#06C8C8]" />
              )}
              Import Shortcut(s)
            </button>
            <button
              type="button"
              disabled={busy}
              onClick={() => void handleScanFolder()}
              className="flex items-center justify-center gap-1.5 rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-2 text-[12px] font-medium text-slate-200 transition-colors hover:border-[#06C8C8]/50 hover:text-white disabled:opacity-50"
            >
              {scanningFolder ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin text-[#06C8C8]" />
              ) : (
                <FolderSearch className="h-3.5 w-3.5 text-[#06C8C8]" />
              )}
              Scan Folder for PC Games
            </button>
          </div>

          <label className="block">
            <span className="mb-1 block text-[11px] font-medium text-slate-400">
              Executable (.exe)
            </span>
            <div className="flex gap-2">
              <input
                required
                disabled={busy}
                value={executablePath}
                onChange={(e) => setExecutablePath(e.target.value)}
                placeholder="C:\Games\MyGame\MyGame.exe"
                className="flex-1 rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 font-mono text-[12px] text-slate-200 outline-none focus:border-[#06C8C8]/60 disabled:opacity-50"
              />
              <button
                type="button"
                disabled={busy}
                onClick={() => void handleBrowse()}
                className="flex items-center gap-1.5 rounded-none border border-white/10 bg-[#1A202E] px-2.5 py-1 text-[12px] text-slate-200 hover:border-[#06C8C8]/50 disabled:opacity-50"
              >
                <FolderOpen className="h-3.5 w-3.5 text-[#06C8C8]" />
                Browse
              </button>
            </div>
          </label>

          <label className="block">
            <span className="mb-1 block text-[11px] font-medium text-slate-400">
              Game Title
            </span>
            <input
              required
              disabled={busy}
              value={title}
              onChange={(e) => setTitle(e.target.value)}
              onBlur={() => setTitle((prev) => toSmartTitleCase(prev))}
              placeholder="Enter game title"
              className="w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60 disabled:opacity-50"
            />
          </label>

          <div className="grid grid-cols-2 gap-3">
            <label className="block">
              <span className="mb-1 block text-[11px] font-medium text-slate-400">
                Platform
              </span>
              <input
                disabled={busy}
                value={platform}
                onChange={(e) => setPlatform(e.target.value)}
                onBlur={() => setPlatform((prev) => toSmartTitleCase(prev))}
                className="w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60 disabled:opacity-50"
              />
            </label>
            <label className="block">
              <span className="mb-1 block text-[11px] font-medium text-slate-400">
                Launch Args (Optional)
              </span>
              <input
                disabled={busy}
                value={launchArgs}
                onChange={(e) => setLaunchArgs(e.target.value)}
                placeholder="-fullscreen"
                className="w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 font-mono text-[12px] text-slate-200 outline-none focus:border-[#06C8C8]/60 disabled:opacity-50"
              />
            </label>
          </div>
        </div>

        <div className="flex items-center justify-end gap-2 border-t border-white/[0.07] bg-[#131722]/70 px-4 py-2.5">
          <button
            type="button"
            disabled={busy}
            onClick={onClose}
            className="rounded-none border border-white/10 bg-[#1A202E] px-3 py-1 text-[12px] font-medium text-slate-200 hover:bg-[#232B3D] disabled:opacity-40"
          >
            Cancel
          </button>
          <button
            type="submit"
            disabled={busy}
            className="flex items-center gap-1.5 rounded-none bg-[#06C8C8] px-3 py-1 text-[12px] font-semibold text-[#081214] hover:bg-[#1ADADA] disabled:opacity-50"
          >
            <Plus className="h-3.5 w-3.5" />
            {saving ? 'Adding...' : 'Add to Library'}
          </button>
        </div>
      </form>
    </div>
  );
}
