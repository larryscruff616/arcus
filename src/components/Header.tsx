import { useEffect, useMemo, useRef, useState } from 'react';
import { getCurrentWindow } from '@tauri-apps/api/window';
import {
  ChevronDown,
  Copy,
  Layers,
  Minus,
  PanelLeftClose,
  PanelLeftOpen,
  Plus,
  RefreshCw,
  Search,
  Settings,
  Square,
  X,
} from 'lucide-react';
import { useArcusCore, useArcusSync } from '../store/ArcusStore';
import { isTauriRuntime } from '../lib/api';
import { toAssetUrl } from '../lib/artwork';
import { formatRelativeDate, LAUNCHER_LABELS, STORE_LAUNCHERS } from '../lib/format';
import { ArcusLogo } from './ArcusLogo';
import { StoreIcon } from './StoreIcons';

export function Header() {
  const {
    activeView,
    games,
    series,
    filters,
    settings,
    appUpdate,
    sidebarCollapsed,
    toggleSidebarCollapsed,
    updateFilters,
    navigateLibrary,
    navigateGameDetail,
    navigateSeriesHub,
    navigateSettings,
    setActiveModal,
    isGameInstalled,
  } = useArcusCore();
  const { syncStatus, triggerSync, cancelSync } = useArcusSync();

  const [syncOpen, setSyncOpen] = useState(false);
  const [searchFocused, setSearchFocused] = useState(false);
  const [isMaximized, setIsMaximized] = useState(false);
  const syncRef = useRef<HTMLDivElement>(null);
  const searchRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const onClickOutside = (e: MouseEvent) => {
      if (syncRef.current && !syncRef.current.contains(e.target as Node)) {
        setSyncOpen(false);
      }
      if (searchRef.current && !searchRef.current.contains(e.target as Node)) {
        setSearchFocused(false);
      }
    };
    window.addEventListener('mousedown', onClickOutside);
    return () => window.removeEventListener('mousedown', onClickOutside);
  }, []);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    const win = getCurrentWindow();
    let unlisten: (() => void) | undefined;
    void win.isMaximized().then(setIsMaximized).catch(() => {});
    void win
      .onResized(() => {
        void win.isMaximized().then(setIsMaximized).catch(() => {});
      })
      .then((fn) => {
        unlisten = fn;
      })
      .catch(() => {});
    return () => {
      if (unlisten) unlisten();
    };
  }, []);

  const handleMinimize = () => {
    if (!isTauriRuntime()) return;
    void getCurrentWindow().minimize();
  };

  const handleToggleMaximize = () => {
    if (!isTauriRuntime()) return;
    void getCurrentWindow().toggleMaximize();
  };

  const handleClose = () => {
    if (!isTauriRuntime()) return;
    void getCurrentWindow().close();
  };

  const handleHeaderDoubleClick = (e: React.MouseEvent<HTMLElement>) => {
    const target = e.target as HTMLElement;
    if (target.closest('button, input, select, a, [data-no-drag]')) return;
    handleToggleMaximize();
  };

  const searchResults = useMemo(() => {
    const q = filters.search_query.trim().toLowerCase();
    if (!q) return { matchedSeries: [], matchedGames: [] };
    const matchedSeries = series
      .filter((s) => s.name.toLowerCase().includes(q))
      .slice(0, 4);
    const matchedGames = games
      .filter(
        (g) =>
          g.title.toLowerCase().includes(q) ||
          (g.sources ?? []).some((s) => s.platform_label.toLowerCase().includes(q))
      )
      .slice(0, 6);
    return { matchedSeries, matchedGames };
  }, [filters.search_query, games, series]);

  const showSearchDropdown =
    searchFocused &&
    filters.search_query.trim().length > 0 &&
    (searchResults.matchedSeries.length > 0 || searchResults.matchedGames.length > 0);

  const activeStoreStatus = useMemo(() => {
    if (!syncStatus.is_syncing) return null;
    if (syncStatus.active_store && syncStatus.active_store !== 'all') {
      return syncStatus.stores[syncStatus.active_store] ?? null;
    }
    return Object.values(syncStatus.stores).find((s) => s.is_running) ?? null;
  }, [syncStatus]);

  const activeSyncTitle = (() => {
    const store = activeStoreStatus?.store ?? syncStatus.active_store;
    if (!store || store === 'all') return 'Syncing Library';
    if (store === 'emulator') return 'Scanning ROMs';
    return `Syncing ${LAUNCHER_LABELS[store] ?? store}`;
  })();

  const activePhaseLabel = (() => {
    switch (activeStoreStatus?.phase) {
      case 'scanning_installed':
        return 'Scanning installed';
      case 'syncing_owned':
        return 'Syncing owned games';
      case 'fetching_metadata':
        return 'Fetching metadata';
      case 'complete':
        return 'Complete';
      case 'cancelled':
        return 'Cancelled';
      case 'error':
        return 'Error';
      default:
        return 'Working';
    }
  })();

  const syncCurrent = activeStoreStatus?.progress_current ?? 0;
  const syncTotal = activeStoreStatus?.progress_total ?? 0;
  const syncPercent =
    syncTotal > 0 ? Math.min(100, Math.round((syncCurrent / syncTotal) * 100)) : null;

  return (
    <>
    <header
      data-tauri-drag-region
      onDoubleClick={handleHeaderDoubleClick}
      className="arcus-header relative z-30 flex h-12 shrink-0 items-center justify-between gap-3 pl-4 pr-0 select-none"
    >
      {/* Brand mark + sidebar toggle */}
      <div className="flex shrink-0 items-center gap-2">
        {activeView !== 'settings' && (
          <button
            type="button"
            data-no-drag
            onClick={() => toggleSidebarCollapsed()}
            title={sidebarCollapsed ? 'Show side panel' : 'Hide side panel'}
            aria-label={sidebarCollapsed ? 'Show side panel' : 'Hide side panel'}
            className="flex h-7 w-7 items-center justify-center rounded-lg border border-white/10 bg-[#161B26] text-slate-300 transition-colors hover:border-[#06C8C8]/45 hover:text-white"
          >
            {sidebarCollapsed ? (
              <PanelLeftOpen className="h-3.5 w-3.5" />
            ) : (
              <PanelLeftClose className="h-3.5 w-3.5" />
            )}
          </button>
        )}
        <button
          type="button"
          data-no-drag
          onClick={() => navigateLibrary({ resetSource: true, resetCategory: true, favoritesOnly: false })}
          className="flex shrink-0 items-center gap-2.5 pr-4 text-left transition-opacity hover:opacity-90"
        >
          <ArcusLogo className="h-6 w-6 shrink-0" />
          <span className="text-[16px] font-semibold tracking-tight text-slate-100">Arcus</span>
        </button>
      </div>

      {/* Drag spacer */}
      <div data-tauri-drag-region className="hidden h-full min-w-4 flex-1 md:block" />

      {/* Clean global search bar — NO Ctrl+K hint */}
      <div ref={searchRef} data-no-drag className="relative flex w-full max-w-md flex-1 items-center">
        <div className="flex w-full items-center gap-2.5 rounded-lg border border-white/10 bg-[#161B26] px-3 py-1.5 transition-colors focus-within:border-[#06C8C8]/60 focus-within:bg-[#1A202E]">
          <Search className="h-3.5 w-3.5 shrink-0 text-slate-400" />
          <input
            type="text"
            value={filters.search_query}
            onFocus={() => setSearchFocused(true)}
            onChange={(e) => updateFilters({ search_query: e.target.value })}
            placeholder="Search games, collections..."
            className="w-full bg-transparent text-xs text-slate-100 placeholder-slate-400 outline-none"
          />
          {filters.search_query && (
            <button
              type="button"
              onClick={() => updateFilters({ search_query: '' })}
              className="rounded p-0.5 text-slate-500 hover:text-slate-200"
              aria-label="Clear search"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          )}
        </div>

        {showSearchDropdown && (
          <div className="arcus-animate-in absolute top-full right-0 left-0 mt-1.5 overflow-hidden rounded-xl border border-white/10 bg-[#161B26] shadow-2xl">
            {searchResults.matchedSeries.length > 0 && (
              <div className="border-b border-white/5 p-1.5">
                <div className="px-2 py-1 text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                  Collections
                </div>
                {searchResults.matchedSeries.map((s) => (
                  <button
                    key={s.id}
                    type="button"
                    onClick={() => {
                      navigateSeriesHub(s.id);
                      setSearchFocused(false);
                    }}
                    className="flex w-full items-center gap-2.5 rounded-lg px-2.5 py-2 text-left text-xs text-slate-200 transition-colors hover:bg-white/5"
                  >
                    <Layers className="h-3.5 w-3.5 text-[#06C8C8]" />
                    <span className="truncate font-medium">{s.name}</span>
                    {s.parent_series_id && (
                      <span className="ml-auto rounded bg-white/5 px-1.5 py-0.5 text-[10px] text-slate-400">
                        Sub-Collection
                      </span>
                    )}
                  </button>
                ))}
              </div>
            )}
            {searchResults.matchedGames.length > 0 && (
              <div className="p-1.5">
                <div className="px-2 py-1 text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                  Games
                </div>
                {searchResults.matchedGames.map((g) => (
                  <button
                    key={g.id}
                    type="button"
                    onClick={() => {
                      navigateGameDetail(g.id);
                      setSearchFocused(false);
                    }}
                    className="flex w-full items-center gap-2.5 rounded-lg px-2.5 py-1.5 text-left text-xs text-slate-200 transition-colors hover:bg-white/5"
                  >
                    <div className="h-8 w-5.5 shrink-0 overflow-hidden rounded bg-[#0E1015]">
                      {g.poster_path && (
                        <img
                          src={toAssetUrl(g.poster_path)}
                          alt=""
                          className="h-full w-full object-cover"
                        />
                      )}
                    </div>
                    <div className="min-w-0 flex-1">
                      <p className="truncate font-medium">{g.title}</p>
                      <p className="truncate text-[10px] text-slate-400">
                        {g.release_date?.slice(0, 4) ?? '—'} • {g.sources?.[0]?.platform_label ?? 'PC'}
                      </p>
                    </div>
                    <span
                      className={`h-1.5 w-1.5 rounded-full ${
                        isGameInstalled(g) ? 'bg-[#06C8C8]' : 'bg-slate-600'
                      }`}
                    />
                  </button>
                ))}
              </div>
            )}
          </div>
        )}
      </div>

      {/* Drag spacer */}
      <div data-tauri-drag-region className="hidden h-full min-w-4 flex-1 md:block" />

      {/* Right actions + native window controls */}
      <div className="flex h-full shrink-0 items-center">
        <div className="flex items-center gap-1.5 pr-2">
          <button
            type="button"
            onClick={() => setActiveModal({ type: 'add_manual_game' })}
            className="flex items-center gap-1.5 rounded-lg border border-white/10 bg-[#161B26] px-2.5 py-1.5 text-xs font-medium text-slate-200 transition-colors hover:border-white/20 hover:bg-[#1E2534] hover:text-white"
          >
            <Plus className="h-3.5 w-3.5 text-slate-300" />
            Add Game
          </button>

          {/* Quick Sync Menu */}
          <div ref={syncRef} className="relative">
            <button
              type="button"
              onClick={() => setSyncOpen((o) => !o)}
              className="flex items-center gap-1.5 rounded-lg bg-[#06C8C8] px-2.5 py-1.5 text-xs font-semibold text-[#081214] shadow-[0_0_14px_rgba(6,200,200,0.28)] transition-colors hover:bg-[#1ADADA]"
            >
              <RefreshCw className={`h-3.5 w-3.5 ${syncStatus.is_syncing ? 'animate-spin' : ''}`} />
              {syncStatus.is_syncing ? 'Syncing...' : 'Sync'}
              <ChevronDown className="h-3.5 w-3.5 opacity-80" />
            </button>

            {syncOpen && (
              <div className="arcus-animate-in absolute top-full right-0 mt-2 w-72 overflow-hidden rounded-xl border border-white/10 bg-[#161B26] p-1.5 shadow-2xl">
                <button
                  type="button"
                  onClick={() => {
                    void triggerSync('all');
                    setSyncOpen(false);
                  }}
                  className="flex w-full items-center justify-between rounded-lg bg-[#06C8C8]/12 px-3 py-2 text-left text-xs font-semibold text-[#2DD4BF] transition-colors hover:bg-[#06C8C8]/20"
                >
                  <span className="flex items-center gap-2">
                    <RefreshCw className={`h-3.5 w-3.5 ${syncStatus.is_syncing ? 'animate-spin' : ''}`} />
                    Sync All Enabled Stores
                  </span>
                </button>

                {syncStatus.is_syncing && (
                  <button
                    type="button"
                    onClick={() => {
                      void cancelSync();
                      setSyncOpen(false);
                    }}
                    className="mt-1 flex w-full items-center justify-center gap-1.5 rounded-lg border border-rose-500/30 bg-rose-500/12 px-3 py-1.5 text-xs font-semibold text-rose-300 transition-colors hover:bg-rose-500/20 hover:text-rose-200"
                  >
                    <X className="h-3.5 w-3.5" />
                    Cancel Sync
                  </button>
                )}

                <div className="my-1.5 h-px bg-white/6" />

                <div className="space-y-0.5">
                  {STORE_LAUNCHERS.map((store) => {
                    const cfg = settings.stores[store];
                    const st = syncStatus.stores[store];
                    return (
                      <button
                        key={store}
                        type="button"
                        onClick={() => {
                          void triggerSync(store);
                          setSyncOpen(false);
                        }}
                        className="flex w-full items-center justify-between rounded-lg px-2.5 py-2 text-left transition-colors hover:bg-white/5"
                      >
                        <div className="flex min-w-0 items-center gap-2.5">
                          <StoreIcon store={store} className="h-3.5 w-3.5 shrink-0 text-slate-400" />
                          <div className="min-w-0">
                            <p className="truncate text-xs font-medium text-slate-200">
                              {LAUNCHER_LABELS[store]}
                            </p>
                            <p className="truncate text-[10px] text-slate-500">
                              {cfg.connected
                                ? `${cfg.last_game_count} games • ${formatRelativeDate(cfg.last_synced_at)}`
                                : cfg.enabled
                                ? 'Enabled • local scan'
                                : 'Not connected'}
                            </p>
                          </div>
                        </div>
                        <RefreshCw
                          className={`h-3 w-3 shrink-0 text-slate-500 ${
                            st?.is_running ? 'animate-spin text-[#06C8C8]' : ''
                          }`}
                        />
                      </button>
                    );
                  })}
                  <button
                    type="button"
                    onClick={() => {
                      void triggerSync('emulator');
                      setSyncOpen(false);
                    }}
                    className="flex w-full items-center justify-between rounded-lg px-2.5 py-2 text-left transition-colors hover:bg-white/5"
                  >
                    <div className="flex min-w-0 items-center gap-2.5">
                      <StoreIcon store="emulator" className="h-3.5 w-3.5 shrink-0 text-[#06C8C8]" />
                      <div className="min-w-0">
                        <p className="truncate text-xs font-medium text-slate-200">Emulators & ROMs</p>
                        <p className="truncate text-[10px] text-slate-500">
                          {syncStatus.stores.emulator?.game_count ?? 0} ROMs •{' '}
                          {formatRelativeDate(syncStatus.stores.emulator?.last_synced_at)}
                        </p>
                      </div>
                    </div>
                    <RefreshCw
                      className={`h-3 w-3 shrink-0 text-slate-500 ${
                        syncStatus.stores.emulator?.is_running ? 'animate-spin text-[#06C8C8]' : ''
                      }`}
                    />
                  </button>
                </div>
              </div>
            )}
          </div>

          {appUpdate?.update_available && (
            <button
              type="button"
              onClick={() => navigateSettings('general')}
              title={`Update available${appUpdate.latest_version ? `: v${appUpdate.latest_version}` : ''}`}
              className="flex items-center gap-1.5 rounded-full border border-[#06C8C8]/40 bg-[#06C8C8]/12 px-2.5 py-1 text-[11px] font-semibold text-[#2DD4BF] transition-colors hover:bg-[#06C8C8]/22"
            >
              <span className="h-1.5 w-1.5 rounded-full bg-[#06C8C8] shadow-[0_0_8px_#06C8C8]" />
              Update
            </button>
          )}

          <button
            type="button"
            onClick={() => navigateSettings()}
            aria-label="Settings"
            title="Settings"
            className={`relative flex h-7 w-7 items-center justify-center rounded-lg border transition-colors ${
              activeView === 'settings'
                ? 'border-[#06C8C8]/60 bg-[#06C8C8]/15 text-[#06C8C8]'
                : 'border-white/10 bg-[#161B26] text-slate-300 hover:border-[#06C8C8]/45 hover:text-white'
            }`}
          >
            <Settings className="h-3.5 w-3.5" />
            {appUpdate?.update_available && (
              <span className="absolute -top-0.5 -right-0.5 h-2 w-2 rounded-full bg-[#06C8C8] shadow-[0_0_6px_#06C8C8]" />
            )}
          </button>
        </div>

        {/* Native frameless window controls (Windows style) */}
        <div className="flex h-full items-center border-l border-white/[0.06]">
          <button
            type="button"
            onClick={handleMinimize}
            title="Minimize"
            aria-label="Minimize window"
            className="flex h-full w-11 items-center justify-center text-slate-400 transition-colors hover:bg-white/[0.08] hover:text-white"
          >
            <Minus className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            onClick={handleToggleMaximize}
            title={isMaximized ? 'Restore' : 'Maximize'}
            aria-label={isMaximized ? 'Restore window' : 'Maximize window'}
            className="flex h-full w-11 items-center justify-center text-slate-400 transition-colors hover:bg-white/[0.08] hover:text-white"
          >
            {isMaximized ? (
              <Copy className="h-3 w-3 rotate-90" />
            ) : (
              <Square className="h-3 w-3" />
            )}
          </button>
          <button
            type="button"
            onClick={handleClose}
            title="Close"
            aria-label="Close window"
            className="flex h-full w-11 items-center justify-center text-slate-400 transition-colors hover:bg-rose-600 hover:text-white"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
      </div>
    </header>

    {syncStatus.is_syncing && (
      <div className="relative z-20 flex h-8 shrink-0 items-center gap-3 border-b border-[#06C8C8]/25 bg-[#101622] px-4 text-xs">
        <RefreshCw className="h-3.5 w-3.5 shrink-0 animate-spin text-[#06C8C8]" />
        <span className="shrink-0 font-semibold text-[#2DD4BF]">{activeSyncTitle}</span>
        <span className="shrink-0 text-slate-400">• {activePhaseLabel}</span>
        {activeStoreStatus?.detail_message && (
          <span className="min-w-0 truncate text-slate-300">
            {activeStoreStatus.detail_message}
          </span>
        )}
        <div className="flex-1" />
        {syncTotal > 0 && (
          <span className="shrink-0 font-mono text-[11px] text-slate-400">
            {syncCurrent} / {syncTotal}
          </span>
        )}
        <div className="h-1.5 w-32 shrink-0 overflow-hidden rounded-full bg-white/10">
          {syncPercent !== null ? (
            <div
              className="h-full rounded-full bg-[#06C8C8] shadow-[0_0_8px_rgba(6,200,200,0.65)] transition-all duration-200"
              style={{ width: `${syncPercent}%` }}
            />
          ) : (
            <div className="h-full w-1/2 animate-pulse rounded-full bg-[#06C8C8]/80" />
          )}
        </div>
        <button
          type="button"
          onClick={() => void cancelSync()}
          className="shrink-0 rounded-md border border-white/12 bg-white/5 px-2 py-0.5 text-[11px] font-medium text-slate-200 transition-colors hover:border-rose-500/40 hover:bg-rose-500/15 hover:text-rose-200"
        >
          Cancel
        </button>
      </div>
    )}
    </>
  );
}
