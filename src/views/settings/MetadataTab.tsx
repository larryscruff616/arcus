import { useEffect, useMemo, useState } from 'react';
import { AlertTriangle, Check, KeyRound, Loader2, RefreshCw, RotateCcw, X } from 'lucide-react';
import { useArcus } from '../../store/ArcusStore';
import { arcusApi } from '../../lib/api';
import type {
  ArtworkProviderId,
  MetadataProviderId,
  MetadataRoutingKey,
  SourceMetadataRoute,
} from '../../types/arcus';
import {
  compareNamesAZ,
  DEFAULT_SOURCE_METADATA_ROUTES,
  METADATA_ROUTING_KEYS,
} from '../../lib/format';
import {
  ARTWORK_PROVIDER_OPTIONS,
  METADATA_PROVIDER_OPTIONS,
  ROUTING_SOURCE_LABELS,
  formatLauncherLabel,
} from './types';

export function MetadataTab() {
  const {
    settings,
    updateSettings,
    syncStatus,
    cancelSync,
    activeSettingsTab,
    bulkUpdateMetadata,
    games,
    activeModal,
    removeConfirm,
    refreshLibrary,
    pushToast,
  } = useArcus();

  const isAnySyncRunning =
    syncStatus.is_syncing || Object.values(syncStatus.stores).some((s) => s.is_running);

  // Bulk metadata update state
  const [overwriteArtwork, setOverwriteArtwork] = useState(false);
  const [selectedBulkStore, setSelectedBulkStore] = useState<MetadataRoutingKey>('gog');
  const [selectedBulkPlatform, setSelectedBulkPlatform] = useState('');

  // Metadata API key state
  const [igdbClientId, setIgdbClientId] = useState('');
  const [igdbSecret, setIgdbSecret] = useState('');
  const [sgdbKey, setSgdbKey] = useState('');
  const [testingKey, setTestingKey] = useState<'none' | 'igdb' | 'sgdb'>('none');
  const [clearingKey, setClearingKey] = useState<'none' | 'igdb' | 'sgdb'>('none');
  const [confirmClearKey, setConfirmClearKey] = useState<'none' | 'igdb' | 'sgdb'>('none');

  const availablePlatforms = useMemo(() => {
    const set = new Set<string>();
    for (const game of games) {
      for (const src of game.sources ?? []) {
        const label = src.platform_label?.trim();
        if (label) set.add(label);
      }
    }
    return Array.from(set).sort(compareNamesAZ);
  }, [games]);

  const activeBulkPlatform = useMemo(() => {
    if (selectedBulkPlatform && availablePlatforms.includes(selectedBulkPlatform)) {
      return selectedBulkPlatform;
    }
    return availablePlatforms[0] ?? '';
  }, [availablePlatforms, selectedBulkPlatform]);

  const handleTestIgdb = async () => {
    const hadExisting = Boolean(settings.has_igdb_credentials);
    const newClientId = igdbClientId.trim();
    const newSecret = igdbSecret.trim();
    let wroteClientId = false;
    let wroteSecret = false;
    setTestingKey('igdb');
    try {
      if (newClientId) {
        await arcusApi.saveCredential('igdb_client_id', newClientId);
        wroteClientId = true;
      }
      if (newSecret) {
        await arcusApi.saveCredential('igdb_client_secret', newSecret);
        wroteSecret = true;
      }
      const ok = await arcusApi.testIgdbConnection();
      if (ok) {
        setIgdbClientId('');
        setIgdbSecret('');
        pushToast('IGDB connection verified & saved', 'success');
      } else {
        if (!hadExisting && (wroteClientId || wroteSecret)) {
          await arcusApi.saveCredential('igdb_client_id', '').catch(() => {});
          await arcusApi.saveCredential('igdb_client_secret', '').catch(() => {});
        }
        pushToast('IGDB authentication failed — check Twitch Client ID & Secret', 'error');
      }
    } catch (err) {
      if (!hadExisting && (wroteClientId || wroteSecret)) {
        await arcusApi.saveCredential('igdb_client_id', '').catch(() => {});
        await arcusApi.saveCredential('igdb_client_secret', '').catch(() => {});
      }
      pushToast(`IGDB test failed: ${String(err)}`, 'error');
    } finally {
      await refreshLibrary().catch(() => {});
      setTestingKey('none');
    }
  };

  const handleTestSgdb = async () => {
    const hadExisting = Boolean(settings.has_steamgriddb_key);
    const newKey = sgdbKey.trim();
    let wroteKey = false;
    setTestingKey('sgdb');
    try {
      if (newKey) {
        await arcusApi.saveCredential('steamgriddb_api_key', newKey);
        wroteKey = true;
      }
      const ok = await arcusApi.testSteamGridDbConnection();
      if (ok) {
        setSgdbKey('');
        pushToast('SteamGridDB connection verified & saved', 'success');
      } else {
        if (!hadExisting && wroteKey) {
          await arcusApi.saveCredential('steamgriddb_api_key', '').catch(() => {});
        }
        pushToast('SteamGridDB verification failed — check your API key', 'error');
      }
    } catch (err) {
      if (!hadExisting && wroteKey) {
        await arcusApi.saveCredential('steamgriddb_api_key', '').catch(() => {});
      }
      pushToast(`SteamGridDB test failed: ${String(err)}`, 'error');
    } finally {
      await refreshLibrary().catch(() => {});
      setTestingKey('none');
    }
  };

  const handleClearIgdb = async () => {
    setClearingKey('igdb');
    try {
      await arcusApi.saveCredential('igdb_client_id', '');
      await arcusApi.saveCredential('igdb_client_secret', '');
      setIgdbClientId('');
      setIgdbSecret('');
      setConfirmClearKey('none');
      await refreshLibrary();
      pushToast('IGDB credentials cleared', 'info');
    } catch (err) {
      pushToast(`Failed to clear IGDB credentials: ${String(err)}`, 'error');
    } finally {
      setClearingKey('none');
    }
  };

  const handleClearSgdb = async () => {
    setClearingKey('sgdb');
    try {
      await arcusApi.saveCredential('steamgriddb_api_key', '');
      setSgdbKey('');
      setConfirmClearKey('none');
      await refreshLibrary();
      pushToast('SteamGridDB API key cleared', 'info');
    } catch (err) {
      pushToast(`Failed to clear SteamGridDB key: ${String(err)}`, 'error');
    } finally {
      setClearingKey('none');
    }
  };

  const handleUpdateMetadataRoute = (
    key: MetadataRoutingKey,
    patch: Partial<SourceMetadataRoute>
  ) => {
    const current = settings.source_metadata_routes?.[key] ?? DEFAULT_SOURCE_METADATA_ROUTES[key];
    const nextRoute: SourceMetadataRoute = {
      ...current,
      ...patch,
    };
    if (nextRoute.fallback && nextRoute.fallback === nextRoute.primary) {
      nextRoute.fallback = null;
    }
    void updateSettings({
      source_metadata_routes: {
        ...settings.source_metadata_routes,
        [key]: nextRoute,
      },
    });
  };

  const handleResetMetadataRoutes = () => {
    void updateSettings({
      source_metadata_routes: { ...DEFAULT_SOURCE_METADATA_ROUTES },
    });
    pushToast('Metadata routing reset to defaults', 'info');
  };

  useEffect(() => {
    if (activeSettingsTab !== 'metadata') return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      if (activeModal.type !== 'none' || removeConfirm !== null) return;
      if (confirmClearKey !== 'none') {
        e.preventDefault();
        e.stopPropagation();
        setConfirmClearKey('none');
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [activeSettingsTab, activeModal.type, removeConfirm, confirmClearKey]);

  return (
    <>
      <div>
        <h1 className="text-[15px] font-bold text-slate-100">Metadata</h1>
        <p className="mt-0.5 text-[11px] text-slate-400">
          Configure per-source routing for Metadata, Cover Art, Background, and Clear Logo, plus optional API keys.
        </p>
      </div>

      {syncStatus.is_syncing && (() => {
        const activeStoreEntry = Object.values(syncStatus.stores).find((s) => s.is_running);
        const msg =
          activeStoreEntry?.detail_message ||
          (syncStatus.active_store === 'all'
            ? 'Syncing enabled stores…'
            : syncStatus.active_store
              ? `Syncing ${formatLauncherLabel(syncStatus.active_store)}…`
              : 'Updating metadata…');
        const cur = activeStoreEntry?.progress_current ?? 0;
        const tot = activeStoreEntry?.progress_total ?? 0;
        const pct = tot > 0 ? Math.min(100, Math.round((cur / tot) * 100)) : 0;
        return (
          <div className="space-y-2 rounded-none border border-[#06C8C8]/30 bg-[#06C8C8]/10 p-3">
            <div className="flex items-center justify-between gap-3 text-[12px]">
              <span className="flex min-w-0 items-center gap-2 font-medium text-[#2DD4BF]">
                <Loader2 className="h-3.5 w-3.5 shrink-0 animate-spin" />
                <span className="truncate">{msg}</span>
              </span>
              <div className="flex shrink-0 items-center gap-2.5">
                {tot > 0 && (
                  <span className="font-mono text-[11px] text-slate-300 tabular-nums">
                    {cur} / {tot}
                  </span>
                )}
                <button
                  type="button"
                  onClick={() => void cancelSync()}
                  className="flex items-center gap-1 rounded-none border border-rose-500/35 bg-rose-500/12 px-2 py-0.5 text-[11px] font-medium text-rose-300 hover:bg-rose-500/20"
                >
                  <X className="h-3 w-3" />
                  Cancel
                </button>
              </div>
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

      {/* Section 1 — Per-Source Metadata Routing */}
      <section className="rounded-none border border-white/[0.08] bg-[#161B26] p-4 space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div>
            <h2 className="text-[13px] font-semibold text-slate-100">
              Per-Source Metadata &amp; Artwork Routing
            </h2>
            <p className="mt-0.5 text-[11px] text-slate-400">
              Route Metadata, Cover Art, Background, and Clear Logo independently per launcher or ROM source. Clear Logos default to SteamGridDB.
            </p>
          </div>
          <button
            type="button"
            onClick={handleResetMetadataRoutes}
            className="flex items-center gap-1.5 rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[12px] text-slate-200 hover:border-[#06C8C8]/50"
          >
            <RotateCcw className="h-3.5 w-3.5" />
            Reset Defaults
          </button>
        </div>

        <div className="space-y-2">
          {METADATA_ROUTING_KEYS.map((key) => {
            const route =
              settings.source_metadata_routes?.[key] ?? DEFAULT_SOURCE_METADATA_ROUTES[key];
            const coverVal: ArtworkProviderId = route.cover_artwork ?? route.artwork ?? 'same';
            const heroVal: ArtworkProviderId = route.hero_artwork ?? route.artwork ?? 'same';
            const logoVal: ArtworkProviderId = route.logo_artwork ?? 'steamgriddb';

            const missingIgdb =
              !settings.has_igdb_credentials &&
              (route.primary === 'igdb' ||
                route.fallback === 'igdb' ||
                coverVal === 'igdb' ||
                heroVal === 'igdb' ||
                logoVal === 'igdb');
            const missingSgdb =
              !settings.has_steamgriddb_key &&
              (coverVal === 'steamgriddb' ||
                heroVal === 'steamgriddb' ||
                logoVal === 'steamgriddb');

            return (
              <div
                key={key}
                className="rounded-none border border-white/[0.06] bg-[#0E1015] p-3 space-y-2.5"
              >
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="text-[12px] font-semibold text-slate-100">
                      {ROUTING_SOURCE_LABELS[key]}
                    </span>
                    {missingIgdb && (
                      <span className="inline-flex items-center gap-1 rounded-none border border-amber-400/30 bg-amber-400/12 px-1.5 py-0.5 text-[10px] font-medium text-amber-300">
                        <AlertTriangle className="h-2.5 w-2.5" />
                        IGDB key missing
                      </span>
                    )}
                    {missingSgdb && (
                      <span className="inline-flex items-center gap-1 rounded-none border border-amber-400/30 bg-amber-400/12 px-1.5 py-0.5 text-[10px] font-medium text-amber-300">
                        <AlertTriangle className="h-2.5 w-2.5" />
                        SteamGridDB key missing
                      </span>
                    )}
                  </div>
                  <button
                    type="button"
                    disabled={isAnySyncRunning}
                    onClick={() => void bulkUpdateMetadata('store', key, overwriteArtwork).catch(() => {})}
                    className="inline-flex shrink-0 items-center justify-center gap-1.5 rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[11px] font-medium text-slate-200 transition-colors hover:border-[#06C8C8]/50 hover:text-white disabled:cursor-not-allowed disabled:opacity-50"
                  >
                    <RefreshCw className="h-3 w-3 text-[#06C8C8]" />
                    Update Metadata
                  </button>
                </div>

                <div className="grid grid-cols-1 gap-2 sm:grid-cols-2 lg:grid-cols-5">
                  <label className="block">
                    <span className="mb-1 block text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                      Metadata
                    </span>
                    <select
                      value={route.primary}
                      onChange={(e) =>
                        handleUpdateMetadataRoute(key, {
                          primary: e.target.value as MetadataProviderId,
                        })
                      }
                      className="w-full rounded-none border border-white/10 bg-[#161B26] px-2 py-1 text-[11px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
                    >
                      {METADATA_PROVIDER_OPTIONS.map((opt) => (
                        <option key={opt.value} value={opt.value}>
                          {opt.label}
                        </option>
                      ))}
                    </select>
                  </label>

                  <label className="block">
                    <span className="mb-1 block text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                      Fallback
                    </span>
                    <select
                      value={route.fallback === route.primary ? '' : (route.fallback ?? '')}
                      onChange={(e) =>
                        handleUpdateMetadataRoute(key, {
                          fallback: e.target.value
                            ? (e.target.value as MetadataProviderId)
                            : null,
                        })
                      }
                      className="w-full rounded-none border border-white/10 bg-[#161B26] px-2 py-1 text-[11px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
                    >
                      <option value="">None</option>
                      {METADATA_PROVIDER_OPTIONS.map((opt) => (
                        <option
                          key={opt.value}
                          value={opt.value}
                          disabled={opt.value === route.primary}
                        >
                          {opt.label}
                        </option>
                      ))}
                    </select>
                  </label>

                  <label className="block">
                    <span className="mb-1 block text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                      Cover Art
                    </span>
                    <select
                      value={coverVal}
                      onChange={(e) =>
                        handleUpdateMetadataRoute(key, {
                          cover_artwork: e.target.value as ArtworkProviderId,
                        })
                      }
                      className="w-full rounded-none border border-white/10 bg-[#161B26] px-2 py-1 text-[11px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
                    >
                      {ARTWORK_PROVIDER_OPTIONS.map((opt) => (
                        <option key={opt.value} value={opt.value}>
                          {opt.label}
                        </option>
                      ))}
                    </select>
                  </label>

                  <label className="block">
                    <span className="mb-1 block text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                      Background
                    </span>
                    <select
                      value={heroVal}
                      onChange={(e) =>
                        handleUpdateMetadataRoute(key, {
                          hero_artwork: e.target.value as ArtworkProviderId,
                        })
                      }
                      className="w-full rounded-none border border-white/10 bg-[#161B26] px-2 py-1 text-[11px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
                    >
                      {ARTWORK_PROVIDER_OPTIONS.map((opt) => (
                        <option key={opt.value} value={opt.value}>
                          {opt.label}
                        </option>
                      ))}
                    </select>
                  </label>

                  <label className="block">
                    <span className="mb-1 block text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
                      Clear Logo
                    </span>
                    <select
                      value={logoVal}
                      onChange={(e) =>
                        handleUpdateMetadataRoute(key, {
                          logo_artwork: e.target.value as ArtworkProviderId,
                        })
                      }
                      className="w-full rounded-none border border-white/10 bg-[#161B26] px-2 py-1 text-[11px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
                    >
                      {ARTWORK_PROVIDER_OPTIONS.map((opt) => (
                        <option key={opt.value} value={opt.value}>
                          {opt.label}
                        </option>
                      ))}
                    </select>
                  </label>
                </div>
              </div>
            );
          })}
        </div>
      </section>

      {/* Bulk Metadata Update */}
      <section className="rounded-none border border-white/[0.08] bg-[#161B26] p-3.5 space-y-2.5">
        <div>
          <h2 className="text-[13px] font-semibold text-slate-100">Bulk Metadata Update</h2>
          <p className="mt-0.5 text-[11px] text-slate-400">
            Refresh metadata for an entire storefront or platform using the routing rules above. Live progress and a Cancel bar appear at the top, and Franchise Lock, Collection Lock, and manual Generation overrides are respected.
          </p>
        </div>

        <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
          <div className="space-y-1.5 rounded-none border border-white/[0.06] bg-[#0E1015] p-3">
            <span className="block text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
              By Store
            </span>
            <div className="flex items-center gap-2">
              <select
                value={selectedBulkStore}
                onChange={(e) => setSelectedBulkStore(e.target.value as MetadataRoutingKey)}
                className="min-w-0 flex-1 rounded-none border border-white/10 bg-[#161B26] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
              >
                {METADATA_ROUTING_KEYS.map((key) => (
                  <option key={key} value={key}>
                    {ROUTING_SOURCE_LABELS[key]}
                  </option>
                ))}
              </select>
              <button
                type="button"
                disabled={isAnySyncRunning}
                onClick={() =>
                  void bulkUpdateMetadata('store', selectedBulkStore, overwriteArtwork).catch(() => {})
                }
                className="inline-flex shrink-0 items-center gap-1.5 rounded-none bg-[#06C8C8] px-2.5 py-1 text-[12px] font-semibold text-[#081214] hover:bg-[#1ADADA] disabled:cursor-not-allowed disabled:opacity-50"
              >
                <RefreshCw className="h-3.5 w-3.5" />
                Update Store
              </button>
            </div>
          </div>

          <div className="space-y-1.5 rounded-none border border-white/[0.06] bg-[#0E1015] p-3">
            <span className="block text-[10px] font-semibold tracking-wider text-slate-500 uppercase">
              By Platform
            </span>
            <div className="flex items-center gap-2">
              <select
                value={activeBulkPlatform}
                disabled={availablePlatforms.length === 0}
                onChange={(e) => setSelectedBulkPlatform(e.target.value)}
                className="min-w-0 flex-1 rounded-none border border-white/10 bg-[#161B26] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60 disabled:opacity-50"
              >
                {availablePlatforms.length === 0 ? (
                  <option value="">No platforms in library</option>
                ) : (
                  availablePlatforms.map((plat) => (
                    <option key={plat} value={plat}>
                      {plat}
                    </option>
                  ))
                )}
              </select>
              <button
                type="button"
                disabled={isAnySyncRunning || !activeBulkPlatform}
                onClick={() =>
                  void bulkUpdateMetadata('platform', activeBulkPlatform, overwriteArtwork).catch(() => {})
                }
                className="inline-flex shrink-0 items-center gap-1.5 rounded-none bg-[#06C8C8] px-2.5 py-1 text-[12px] font-semibold text-[#081214] hover:bg-[#1ADADA] disabled:cursor-not-allowed disabled:opacity-50"
              >
                <RefreshCw className="h-3.5 w-3.5" />
                Update Platform
              </button>
            </div>
          </div>
        </div>

        <label className="flex cursor-pointer items-center gap-2.5 text-[12px] text-slate-200">
          <input
            type="checkbox"
            checked={overwriteArtwork}
            onChange={(e) => setOverwriteArtwork(e.target.checked)}
            className="h-3.5 w-3.5 accent-[#06C8C8]"
          />
          <span>Overwrite existing artwork</span>
          <span className="text-[11px] text-slate-500">
            (Leave unchecked to keep existing and custom artwork safe)
          </span>
        </label>
      </section>

      {/* Section 2 — Metadata Providers & API Keys */}
      <div className="space-y-3 pt-1">
        <div>
          <h2 className="text-[13px] font-semibold text-slate-100">
            Metadata Providers & API Keys
          </h2>
          <p className="mt-0.5 text-[11px] text-slate-400">
            GOG, Steam, and LaunchBox work without keys. Add optional IGDB or SteamGridDB credentials to unlock extra metadata and community artwork.
          </p>
        </div>

        <div className="flex flex-wrap gap-2">
          {(['GOG', 'Steam', 'LaunchBox'] as const).map((provider) => (
            <span
              key={provider}
              className="inline-flex items-center gap-1.5 rounded-none border border-emerald-500/30 bg-emerald-500/10 px-3 py-1 text-[11px] font-medium text-emerald-300"
            >
              <Check className="h-3 w-3" />
              {provider} — Ready out of the box
            </span>
          ))}
        </div>
      </div>

      {/* IGDB Credentials */}
      <form
        onSubmit={(e) => {
          e.preventDefault();
          if (testingKey === 'igdb' || clearingKey !== 'none') return;
          if (!settings.has_igdb_credentials && (!igdbClientId.trim() || !igdbSecret.trim())) return;
          void handleTestIgdb();
        }}
        className="rounded-none border border-white/[0.08] bg-[#161B26] p-3.5 space-y-2.5"
      >
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <KeyRound className="h-3.5 w-3.5 text-[#06C8C8]" />
            <h2 className="text-[13px] font-semibold text-slate-100">IGDB (Twitch OAuth)</h2>
          </div>
          {settings.has_igdb_credentials && (
            <span className="rounded-none border border-[#06C8C8]/40 bg-[#06C8C8]/14 px-2 py-0.5 text-[10px] font-semibold text-[#2DD4BF]">
              Saved in DPAPI
            </span>
          )}
        </div>
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <input
            value={igdbClientId}
            onChange={(e) => setIgdbClientId(e.target.value)}
            placeholder="Twitch Client ID"
            className="rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
          />
          <input
            type="password"
            value={igdbSecret}
            onChange={(e) => setIgdbSecret(e.target.value)}
            placeholder="Twitch Client Secret"
            className="rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
          />
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <button
            type="submit"
            disabled={
              testingKey === 'igdb' ||
              clearingKey !== 'none' ||
              (!settings.has_igdb_credentials && (!igdbClientId.trim() || !igdbSecret.trim()))
            }
            className="flex items-center gap-1.5 rounded-none bg-[#06C8C8] px-3 py-1 text-[12px] font-semibold text-[#081214] disabled:cursor-not-allowed disabled:opacity-50"
          >
            {testingKey === 'igdb' && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
            Save & Test IGDB
          </button>
          {settings.has_igdb_credentials &&
            (confirmClearKey === 'igdb' ? (
              <>
                <button
                  type="button"
                  disabled={clearingKey !== 'none'}
                  onClick={() => void handleClearIgdb()}
                  className="inline-flex items-center gap-1 rounded-none border border-rose-500/40 bg-rose-500/20 px-2.5 py-1 text-[12px] font-semibold text-rose-200 hover:bg-rose-500/30 disabled:opacity-50"
                >
                  {clearingKey === 'igdb' && <Loader2 className="h-3 w-3 animate-spin" />}
                  Confirm Clear
                </button>
                <button
                  type="button"
                  disabled={clearingKey !== 'none'}
                  onClick={() => setConfirmClearKey('none')}
                  className="rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[12px] text-slate-300 hover:text-white"
                >
                  Cancel
                </button>
              </>
            ) : (
              <button
                type="button"
                disabled={testingKey === 'igdb' || clearingKey !== 'none'}
                onClick={() => setConfirmClearKey('igdb')}
                className="rounded-none border border-rose-500/30 bg-rose-500/10 px-2.5 py-1 text-[12px] text-rose-300 hover:bg-rose-500/20 disabled:opacity-50"
              >
                Clear
              </button>
            ))}
        </div>
      </form>

      {/* SteamGridDB Credentials */}
      <form
        onSubmit={(e) => {
          e.preventDefault();
          if (testingKey === 'sgdb' || clearingKey !== 'none') return;
          if (!settings.has_steamgriddb_key && !sgdbKey.trim()) return;
          void handleTestSgdb();
        }}
        className="rounded-none border border-white/[0.08] bg-[#161B26] p-3.5 space-y-2.5"
      >
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <KeyRound className="h-3.5 w-3.5 text-[#06C8C8]" />
            <h2 className="text-[13px] font-semibold text-slate-100">SteamGridDB</h2>
          </div>
          {settings.has_steamgriddb_key && (
            <span className="rounded-none border border-[#06C8C8]/40 bg-[#06C8C8]/14 px-2 py-0.5 text-[10px] font-semibold text-[#2DD4BF]">
              Saved in DPAPI
            </span>
          )}
        </div>
        <div className="flex flex-wrap gap-2">
          <input
            type="password"
            value={sgdbKey}
            onChange={(e) => setSgdbKey(e.target.value)}
            placeholder="SteamGridDB API Key"
            className="flex-1 rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
          />
          <button
            type="submit"
            disabled={
              testingKey === 'sgdb' ||
              clearingKey !== 'none' ||
              (!settings.has_steamgriddb_key && !sgdbKey.trim())
            }
            className="flex items-center gap-1.5 rounded-none bg-[#06C8C8] px-3 py-1 text-[12px] font-semibold text-[#081214] disabled:cursor-not-allowed disabled:opacity-50"
          >
            {testingKey === 'sgdb' && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
            Save & Test Key
          </button>
          {settings.has_steamgriddb_key &&
            (confirmClearKey === 'sgdb' ? (
              <>
                <button
                  type="button"
                  disabled={clearingKey !== 'none'}
                  onClick={() => void handleClearSgdb()}
                  className="inline-flex items-center gap-1 rounded-none border border-rose-500/40 bg-rose-500/20 px-2.5 py-1 text-[12px] font-semibold text-rose-200 hover:bg-rose-500/30 disabled:opacity-50"
                >
                  {clearingKey === 'sgdb' && <Loader2 className="h-3 w-3 animate-spin" />}
                  Confirm Clear
                </button>
                <button
                  type="button"
                  disabled={clearingKey !== 'none'}
                  onClick={() => setConfirmClearKey('none')}
                  className="rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[12px] text-slate-300 hover:text-white"
                >
                  Cancel
                </button>
              </>
            ) : (
              <button
                type="button"
                disabled={testingKey === 'sgdb' || clearingKey !== 'none'}
                onClick={() => setConfirmClearKey('sgdb')}
                className="rounded-none border border-rose-500/30 bg-rose-500/10 px-2.5 py-1 text-[12px] text-rose-300 hover:bg-rose-500/20 disabled:opacity-50"
              >
                Clear
              </button>
            ))}
        </div>
      </form>

    </>
  );
}
