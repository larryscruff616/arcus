import { useMemo, useState } from 'react';
import { AlertTriangle, Check, KeyRound, Loader2, RefreshCw, RotateCcw } from 'lucide-react';
import { InlineConfirmActions, SectionCard } from '../../components/ui/SettingsPrimitives';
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
  CLS_BTN,
  CLS_BTN_PRIMARY,
  CLS_INPUT,
  CLS_INPUT_CARD,
  CLS_LABEL,
  SyncProgressBanner,
  TabHeader,
} from './shared';
import {
  ARTWORK_PROVIDER_OPTIONS,
  METADATA_PROVIDER_OPTIONS,
  ROUTING_SOURCE_LABELS,
} from './types';

function RouteSelect({
  label,
  value,
  options,
  includeNone,
  disabledValue,
  onChange,
}: {
  label: string;
  value: string;
  options: { value: string; label: string }[];
  includeNone?: boolean;
  disabledValue?: string;
  onChange: (value: string) => void;
}) {
  return (
    <label className="block">
      <span className={CLS_LABEL}>{label}</span>
      <select
        value={value}
        onChange={(e) => onChange(e.target.value)}
        className={`${CLS_INPUT_CARD} w-full px-2 text-[11px]`}
      >
        {includeNone && <option value="">None</option>}
        {options.map((opt) => (
          <option key={opt.value} value={opt.value} disabled={opt.value === disabledValue}>
            {opt.label}
          </option>
        ))}
      </select>
    </label>
  );
}

export function MetadataTab() {
  const {
    settings,
    updateSettings,
    syncStatus,
    cancelSync,
    bulkUpdateMetadata,
    games,
    refreshLibrary,
    pushToast,
  } = useArcus();

  const isAnySyncRunning =
    syncStatus.is_syncing || Object.values(syncStatus.stores).some((s) => s.is_running);

  const [overwriteArtwork, setOverwriteArtwork] = useState(false);
  const [selectedBulkStore, setSelectedBulkStore] = useState<MetadataRoutingKey>('gog');
  const [selectedBulkPlatform, setSelectedBulkPlatform] = useState('');

  const [igdbClientId, setIgdbClientId] = useState('');
  const [igdbSecret, setIgdbSecret] = useState('');
  const [sgdbKey, setSgdbKey] = useState('');
  const [testingKey, setTestingKey] = useState<'none' | 'igdb' | 'sgdb'>('none');
  const [clearingKey, setClearingKey] = useState<'none' | 'igdb' | 'sgdb'>('none');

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

  const activeBulkPlatform =
    selectedBulkPlatform && availablePlatforms.includes(selectedBulkPlatform)
      ? selectedBulkPlatform
      : (availablePlatforms[0] ?? '');

  const handleTestCredentials = async (
    kind: 'igdb' | 'sgdb',
    hadExisting: boolean,
    writes: [string, string][],
    testFn: () => Promise<boolean>,
    onSuccess: () => void,
    messages: { ok: string; authFail: string; errorPrefix: string }
  ) => {
    const written: string[] = [];
    setTestingKey(kind);
    try {
      for (const [key, val] of writes) {
        if (val) {
          await arcusApi.saveCredential(key, val);
          written.push(key);
        }
      }
      if (await testFn()) {
        onSuccess();
        pushToast(messages.ok, 'success');
      } else {
        if (!hadExisting) {
          for (const key of written) await arcusApi.saveCredential(key, '').catch(() => {});
        }
        pushToast(messages.authFail, 'error');
      }
    } catch (err) {
      if (!hadExisting) {
        for (const key of written) await arcusApi.saveCredential(key, '').catch(() => {});
      }
      pushToast(`${messages.errorPrefix}: ${String(err)}`, 'error');
    } finally {
      await refreshLibrary().catch(() => {});
      setTestingKey('none');
    }
  };

  const handleClearCredentials = async (
    kind: 'igdb' | 'sgdb',
    keys: string[],
    onReset: () => void,
    label: string
  ) => {
    setClearingKey(kind);
    try {
      for (const key of keys) await arcusApi.saveCredential(key, '');
      onReset();
      await refreshLibrary();
      pushToast(`${label} cleared`, 'info');
    } catch (err) {
      pushToast(`Failed to clear ${label}: ${String(err)}`, 'error');
    } finally {
      setClearingKey('none');
    }
  };

  const handleUpdateMetadataRoute = (
    key: MetadataRoutingKey,
    patch: Partial<SourceMetadataRoute>
  ) => {
    const current = settings.source_metadata_routes?.[key] ?? DEFAULT_SOURCE_METADATA_ROUTES[key];
    const nextRoute: SourceMetadataRoute = { ...current, ...patch };
    if (nextRoute.fallback && nextRoute.fallback === nextRoute.primary) nextRoute.fallback = null;
    void updateSettings({
      source_metadata_routes: { ...settings.source_metadata_routes, [key]: nextRoute },
    });
  };

  return (
    <>
      <TabHeader
        title="Metadata"
        description="Configure per-source routing for Metadata, Cover Art, Background, and Clear Logo, plus optional API keys."
      />

      <SyncProgressBanner
        syncStatus={syncStatus}
        fallbackMessage="Updating metadata…"
        onCancel={() => void cancelSync()}
      />

      <SectionCard
        title="Per-Source Metadata & Artwork Routing"
        description="Route Metadata, Cover Art, Background, and Clear Logo independently per launcher or ROM source. Clear Logos default to SteamGridDB."
        headerAction={
          <button
            type="button"
            onClick={() => {
              void updateSettings({ source_metadata_routes: { ...DEFAULT_SOURCE_METADATA_ROUTES } });
              pushToast('Metadata routing reset to defaults', 'info');
            }}
            className={CLS_BTN}
          >
            <RotateCcw className="h-3.5 w-3.5" />
            Reset Defaults
          </button>
        }
        className="space-y-3 p-4"
      >
        <div className="space-y-2">
          {METADATA_ROUTING_KEYS.map((key) => {
            const route = settings.source_metadata_routes?.[key] ?? DEFAULT_SOURCE_METADATA_ROUTES[key];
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
              (coverVal === 'steamgriddb' || heroVal === 'steamgriddb' || logoVal === 'steamgriddb');

            return (
              <div key={key} className="space-y-2.5 rounded-none border border-white/[0.06] bg-[#0E1015] p-3">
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
                    className={`${CLS_BTN} text-[11px] font-medium`}
                  >
                    <RefreshCw className="h-3 w-3 text-[#06C8C8]" />
                    Update Metadata
                  </button>
                </div>

                <div className="grid grid-cols-1 gap-2 sm:grid-cols-2 lg:grid-cols-5">
                  <RouteSelect
                    label="Metadata"
                    value={route.primary}
                    options={METADATA_PROVIDER_OPTIONS}
                    onChange={(v) => handleUpdateMetadataRoute(key, { primary: v as MetadataProviderId })}
                  />
                  <RouteSelect
                    label="Fallback"
                    value={route.fallback === route.primary ? '' : (route.fallback ?? '')}
                    options={METADATA_PROVIDER_OPTIONS}
                    includeNone
                    disabledValue={route.primary}
                    onChange={(v) =>
                      handleUpdateMetadataRoute(key, { fallback: v ? (v as MetadataProviderId) : null })
                    }
                  />
                  <RouteSelect
                    label="Cover Art"
                    value={coverVal}
                    options={ARTWORK_PROVIDER_OPTIONS}
                    onChange={(v) => handleUpdateMetadataRoute(key, { cover_artwork: v as ArtworkProviderId })}
                  />
                  <RouteSelect
                    label="Background"
                    value={heroVal}
                    options={ARTWORK_PROVIDER_OPTIONS}
                    onChange={(v) => handleUpdateMetadataRoute(key, { hero_artwork: v as ArtworkProviderId })}
                  />
                  <RouteSelect
                    label="Clear Logo"
                    value={logoVal}
                    options={ARTWORK_PROVIDER_OPTIONS}
                    onChange={(v) => handleUpdateMetadataRoute(key, { logo_artwork: v as ArtworkProviderId })}
                  />
                </div>
              </div>
            );
          })}
        </div>
      </SectionCard>

      <SectionCard
        title="Bulk Metadata Update"
        description="Refresh metadata for an entire storefront or platform using the routing rules above. Live progress and a Cancel bar appear at the top, and Franchise Lock, Collection Lock, and manual Generation overrides are respected."
      >
        <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
          <div className="space-y-1.5 rounded-none border border-white/[0.06] bg-[#0E1015] p-3">
            <span className={CLS_LABEL}>By Store</span>
            <div className="flex items-center gap-2">
              <select
                value={selectedBulkStore}
                onChange={(e) => setSelectedBulkStore(e.target.value as MetadataRoutingKey)}
                className={`${CLS_INPUT_CARD} min-w-0 flex-1`}
              >
                {METADATA_ROUTING_KEYS.map((key) => (
                  <option key={key} value={key}>{ROUTING_SOURCE_LABELS[key]}</option>
                ))}
              </select>
              <button
                type="button"
                disabled={isAnySyncRunning}
                onClick={() => void bulkUpdateMetadata('store', selectedBulkStore, overwriteArtwork).catch(() => {})}
                className={`${CLS_BTN_PRIMARY} shrink-0`}
              >
                <RefreshCw className="h-3.5 w-3.5" />
                Update Store
              </button>
            </div>
          </div>

          <div className="space-y-1.5 rounded-none border border-white/[0.06] bg-[#0E1015] p-3">
            <span className={CLS_LABEL}>By Platform</span>
            <div className="flex items-center gap-2">
              <select
                value={activeBulkPlatform}
                disabled={availablePlatforms.length === 0}
                onChange={(e) => setSelectedBulkPlatform(e.target.value)}
                className={`${CLS_INPUT_CARD} min-w-0 flex-1 disabled:opacity-50`}
              >
                {availablePlatforms.length === 0 ? (
                  <option value="">No platforms in library</option>
                ) : (
                  availablePlatforms.map((plat) => <option key={plat} value={plat}>{plat}</option>)
                )}
              </select>
              <button
                type="button"
                disabled={isAnySyncRunning || !activeBulkPlatform}
                onClick={() => void bulkUpdateMetadata('platform', activeBulkPlatform, overwriteArtwork).catch(() => {})}
                className={`${CLS_BTN_PRIMARY} shrink-0`}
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
      </SectionCard>

      <div className="space-y-3 pt-1">
        <div>
          <h2 className="text-[13px] font-semibold text-slate-100">Metadata Providers &amp; API Keys</h2>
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

      <form
        onSubmit={(e) => {
          e.preventDefault();
          if (testingKey === 'igdb' || clearingKey !== 'none') return;
          if (!settings.has_igdb_credentials && (!igdbClientId.trim() || !igdbSecret.trim())) return;
          void handleTestCredentials(
            'igdb',
            Boolean(settings.has_igdb_credentials),
            [
              ['igdb_client_id', igdbClientId.trim()],
              ['igdb_client_secret', igdbSecret.trim()],
            ],
            () => arcusApi.testIgdbConnection(),
            () => {
              setIgdbClientId('');
              setIgdbSecret('');
            },
            {
              ok: 'IGDB connection verified & saved',
              authFail: 'IGDB authentication failed — check Twitch Client ID & Secret',
              errorPrefix: 'IGDB test failed',
            }
          );
        }}
        className="space-y-2.5 rounded-none border border-white/[0.08] bg-[#161B26] p-3.5"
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
            className={CLS_INPUT}
          />
          <input
            type="password"
            value={igdbSecret}
            onChange={(e) => setIgdbSecret(e.target.value)}
            placeholder="Twitch Client Secret"
            className={CLS_INPUT}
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
            className={`${CLS_BTN_PRIMARY} px-3`}
          >
            {testingKey === 'igdb' && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
            Save &amp; Test IGDB
          </button>
          {settings.has_igdb_credentials && (
            <InlineConfirmActions
              label="Clear"
              confirmLabel="Confirm Clear"
              disabled={testingKey === 'igdb' || clearingKey !== 'none'}
              busy={clearingKey === 'igdb'}
              onConfirm={() =>
                handleClearCredentials(
                  'igdb',
                  ['igdb_client_id', 'igdb_client_secret'],
                  () => {
                    setIgdbClientId('');
                    setIgdbSecret('');
                  },
                  'IGDB credentials'
                )
              }
            />
          )}
        </div>
      </form>

      <form
        onSubmit={(e) => {
          e.preventDefault();
          if (testingKey === 'sgdb' || clearingKey !== 'none') return;
          if (!settings.has_steamgriddb_key && !sgdbKey.trim()) return;
          void handleTestCredentials(
            'sgdb',
            Boolean(settings.has_steamgriddb_key),
            [['steamgriddb_api_key', sgdbKey.trim()]],
            () => arcusApi.testSteamGridDbConnection(),
            () => setSgdbKey(''),
            {
              ok: 'SteamGridDB connection verified & saved',
              authFail: 'SteamGridDB verification failed — check your API key',
              errorPrefix: 'SteamGridDB test failed',
            }
          );
        }}
        className="space-y-2.5 rounded-none border border-white/[0.08] bg-[#161B26] p-3.5"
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
            className={`${CLS_INPUT} flex-1`}
          />
          <button
            type="submit"
            disabled={
              testingKey === 'sgdb' ||
              clearingKey !== 'none' ||
              (!settings.has_steamgriddb_key && !sgdbKey.trim())
            }
            className={`${CLS_BTN_PRIMARY} px-3`}
          >
            {testingKey === 'sgdb' && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
            Save &amp; Test Key
          </button>
          {settings.has_steamgriddb_key && (
            <InlineConfirmActions
              label="Clear"
              confirmLabel="Confirm Clear"
              disabled={testingKey === 'sgdb' || clearingKey !== 'none'}
              busy={clearingKey === 'sgdb'}
              onConfirm={() =>
                handleClearCredentials('sgdb', ['steamgriddb_api_key'], () => setSgdbKey(''), 'SteamGridDB key')
              }
            />
          )}
        </div>
      </form>
    </>
  );
}
