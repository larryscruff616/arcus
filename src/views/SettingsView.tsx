import { useCallback, useEffect, useRef } from 'react';
import { X } from 'lucide-react';
import { ModalShell } from '../components/ui/ModalShell';
import { useArcus } from '../store/ArcusStore';
import { NAV_TABS } from './settings/types';
import { GeneralTab } from './settings/GeneralTab';
import { AppearanceTab } from './settings/AppearanceTab';
import { StoresTab } from './settings/StoresTab';
import { MetadataTab } from './settings/MetadataTab';
import { EmulatorsTab } from './settings/EmulatorsTab';
import { GenerationsTab } from './settings/GenerationsTab';
import { CollectionsTab } from './settings/CollectionsTab';
import { DataTab } from './settings/DataTab';

export function SettingsView() {
  const {
    activeSettingsTab, setActiveSettingsTab, closeSettingsModal,
    registerBeforeExitFlush, blacklist, appUpdate,
  } = useArcus();

  const flushAutoSaveRef = useRef<() => Promise<void>>(async () => {});
  const cancelTimerRef = useRef<() => void>(() => {});
  const emuAfterRestoreRef = useRef<() => void>(() => {});
  const genAfterRestoreRef = useRef<() => void>(() => {});

  const handleRegisterFlush = useCallback((fn: () => Promise<void>) => { flushAutoSaveRef.current = fn; }, []);
  const handleRegisterCancelTimer = useCallback((fn: () => void) => { cancelTimerRef.current = fn; }, []);
  const handleRegisterEmuAfterRestore = useCallback((fn: () => void) => { emuAfterRestoreRef.current = fn; }, []);
  const handleRegisterGenAfterRestore = useCallback((fn: () => void) => { genAfterRestoreRef.current = fn; }, []);
  const handleBeforeRestore = useCallback(() => { cancelTimerRef.current(); }, []);
  const handleAfterRestore = useCallback(() => {
    emuAfterRestoreRef.current();
    genAfterRestoreRef.current();
  }, []);

  useEffect(() => registerBeforeExitFlush(() => flushAutoSaveRef.current()), [registerBeforeExitFlush]);

  const version = appUpdate?.current_version ?? '0.14.6';
  const paneCls = (id: string) => (activeSettingsTab === id ? 'min-w-0 space-y-4' : 'hidden');

  return (
    <ModalShell
      onClose={closeSettingsModal}
      ariaLabel="Settings"
      zIndexClass="z-40"
      overlayClassName="p-6 backdrop-blur-none"
      maxWidthClass="max-w-5xl"
      heightClass="h-[82vh]"
      maxHeightClass="max-h-[820px]"
      panelClassName="border-white/10 bg-[#131722] outline-none"
      bodyClassName="flex overflow-hidden"
      customHeader={
        <header className="flex shrink-0 items-center justify-between border-b border-white/10 bg-[#0E1015] px-5 py-3">
          <div className="flex items-center gap-2.5">
            <h1 id="arcus-settings-title" className="text-[14px] font-semibold tracking-wide text-slate-100">Settings</h1>
            <span className="rounded-none border border-white/10 bg-white/[0.04] px-1.5 py-0.5 font-mono text-[10px] text-slate-400 tabular-nums">
              v{version}
            </span>
          </div>
          <button
            type="button"
            onClick={closeSettingsModal}
            aria-label="Close Settings"
            title="Close Settings (Esc)"
            className="flex h-7 w-7 items-center justify-center rounded-none border border-white/10 bg-[#161B26] text-slate-400 transition-colors hover:border-[#06C8C8]/50 hover:text-white"
          >
            <X className="h-4 w-4" />
          </button>
        </header>
      }
    >
      {/* Left Vertical Tab Rail */}
      <aside className="flex w-48 shrink-0 flex-col border-r border-white/10 bg-[#0E1015] p-2">
        <nav className="space-y-0.5">
          {NAV_TABS.map(({ id, label, icon: Icon }) => {
            const active = activeSettingsTab === id;
            return (
              <button
                key={id}
                type="button"
                onClick={() => setActiveSettingsTab(id)}
                className={`relative flex w-full items-center gap-2.5 rounded-none px-3 py-2 text-[12px] font-medium transition-colors ${
                  active ? 'bg-[#06C8C8]/14 text-[#2DD4BF]' : 'text-slate-300 hover:bg-white/[0.04] hover:text-white'
                }`}
              >
                {active && <span className="absolute top-0 bottom-0 left-0 w-[3px] rounded-none bg-[#06C8C8]" />}
                <Icon className="h-3.5 w-3.5" />
                <span className="flex-1 truncate text-left">{label}</span>
                {id === 'data' && blacklist.length > 0 && (
                  <span className="rounded-none border border-white/10 bg-white/[0.06] px-1.5 py-0.5 text-[10px] font-semibold text-slate-300 tabular-nums">
                    {blacklist.length}
                  </span>
                )}
              </button>
            );
          })}
        </nav>
        <div className="mt-auto border-t border-white/[0.06] px-2.5 pt-2.5 text-[10px] text-slate-500">
          Arcus v{version} • Local SQLite
        </div>
      </aside>

      {/* Main Content — keep all 8 tabs mounted via hidden to preserve drafts and refs */}
      <main className="min-w-0 flex-1 overflow-x-hidden overflow-y-auto bg-[#131722] p-5">
        <div className="mx-auto min-w-0 max-w-4xl space-y-4">
          <div className={paneCls('general')}><GeneralTab /></div>
          <div className={paneCls('appearance')}><AppearanceTab /></div>
          <div className={paneCls('stores')}><StoresTab /></div>
          <div className={paneCls('metadata')}><MetadataTab /></div>
          <div className={paneCls('emulators')}>
            <EmulatorsTab
              onRegisterFlush={handleRegisterFlush}
              onRegisterCancelTimer={handleRegisterCancelTimer}
              onRegisterAfterRestore={handleRegisterEmuAfterRestore}
            />
          </div>
          <div className={paneCls('generations')}>
            <GenerationsTab onRegisterAfterRestore={handleRegisterGenAfterRestore} />
          </div>
          <div className={paneCls('collections')}><CollectionsTab /></div>
          <div className={paneCls('data')}>
            <DataTab onBeforeRestore={handleBeforeRestore} onAfterRestore={handleAfterRestore} />
          </div>
        </div>
      </main>
    </ModalShell>
  );
}
