import { useMemo, useState } from 'react';
import { Check, RefreshCw, Search, Upload, X } from 'lucide-react';
import {
  InlineConfirmActions,
  SectionCard,
  SettingRow,
  ToggleSwitch,
} from '../../components/ui/SettingsPrimitives';
import { useArcus } from '../../store/ArcusStore';
import { arcusApi } from '../../lib/api';
import { getStorefrontBannerVariants, toAssetUrl } from '../../lib/artwork';
import type { CoverFitMode } from '../../types/arcus';
import { CLS_BTN, CLS_INPUT, TabHeader } from './shared';
import { PC_STOREFRONT_BANNER_IDS, groupBannerPlatforms } from './types';

function BannerPreview({
  src,
  alt,
  fallback,
  failed,
  onError,
}: {
  src: string | null | undefined;
  alt: string;
  fallback: string;
  failed: boolean;
  onError: () => void;
}) {
  if (!src || failed) {
    return (
      <div className="flex aspect-[6/1] w-full items-center justify-center bg-[#161B26] text-[9px] text-slate-500">
        {fallback}
      </div>
    );
  }
  return (
    <img
      src={src}
      alt={alt}
      loading="lazy"
      decoding="async"
      onError={onError}
      className="aspect-[6/1] w-full bg-[#161B26] object-contain"
    />
  );
}

const VIEW_MODES = [
  {
    mode: 'series_merged',
    title: 'Merged Collections',
    desc: 'Group franchise entries into stacked Collection cards (2×2 collage).',
  },
  {
    mode: 'flat',
    title: 'Flat Grid',
    desc: 'Show every individual game directly in the main Library grid.',
  },
] as const;

export function AppearanceTab() {
  const {
    settings,
    updateSettings,
    bannerManifest,
    refreshBannerManifest,
    refreshLibrary,
    pushToast,
  } = useArcus();

  const [bannerSearch, setBannerSearch] = useState('');
  const [checkingBanners, setCheckingBanners] = useState(false);
  const [failedBannerImgs, setFailedBannerImgs] = useState<Record<string, boolean>>({});

  const enabledBannerIds = useMemo(
    () => settings.enabled_banner_platforms ?? [],
    [settings.enabled_banner_platforms]
  );
  const enabledBannerSet = useMemo(() => new Set(enabledBannerIds), [enabledBannerIds]);

  const groupedBannerPlatforms = useMemo(() => {
    if (!bannerManifest) return [];
    const q = bannerSearch.trim().toLowerCase();
    const matched = bannerManifest.platforms.filter(
      (p) =>
        !q ||
        p.name.toLowerCase().includes(q) ||
        p.id.toLowerCase().includes(q) ||
        p.aliases.some((a) => a.toLowerCase().includes(q))
    );
    return groupBannerPlatforms(matched);
  }, [bannerManifest, bannerSearch]);

  const enabledGroupedBannerPlatforms = useMemo(() => {
    if (!bannerManifest) return [];
    return groupBannerPlatforms(
      bannerManifest.platforms.filter((p) => enabledBannerSet.has(p.id) || p.id === 'multi-system')
    );
  }, [bannerManifest, enabledBannerSet]);

  const visibleBannerPlatformCount = useMemo(
    () => enabledGroupedBannerPlatforms.reduce((sum, g) => sum + g.platforms.length, 0),
    [enabledGroupedBannerPlatforms]
  );

  const handleToggleBannerPlatform = (platId: string) => {
    const next = enabledBannerSet.has(platId)
      ? enabledBannerIds.filter((id) => id !== platId)
      : [...enabledBannerIds, platId];
    void updateSettings({ enabled_banner_platforms: next });
  };

  const handleEnablePcStoreBanners = () => {
    const availableIds = bannerManifest ? new Set(bannerManifest.platforms.map((p) => p.id)) : null;
    const toAdd = PC_STOREFRONT_BANNER_IDS.filter(
      (id) => (!availableIds || availableIds.has(id)) && !enabledBannerSet.has(id)
    );
    if (toAdd.length === 0 && settings.show_platform_banners) return;
    void updateSettings({
      show_platform_banners: true,
      enabled_banner_platforms: toAdd.length > 0 ? [...enabledBannerIds, ...toAdd] : enabledBannerIds,
    });
  };

  const handleCheckBannerUpdates = async () => {
    setCheckingBanners(true);
    try {
      const status = await arcusApi.checkBannerUpdates();
      if (status.error) pushToast(`Banner check failed: ${status.error}`, 'error');
      else if (status.update_available) pushToast('New Banner Depot updates are available!', 'info');
      else pushToast('Platform banners are up to date', 'success');
    } catch (err) {
      pushToast(`Banner check failed: ${String(err)}`, 'error');
    } finally {
      setCheckingBanners(false);
    }
  };

  const handleUploadCustomBanner = async (platformId: string) => {
    try {
      const file = await arcusApi.pickFile('Select Custom Platform Banner', ['png', 'jpg', 'jpeg', 'webp']);
      if (!file) return;
      await arcusApi.uploadCustomBanner(platformId, file);
      await refreshLibrary();
      await refreshBannerManifest();
      pushToast(`Updated custom banner for ${platformId}`, 'success');
    } catch (err) {
      pushToast(`Custom banner upload failed: ${String(err)}`, 'error');
    }
  };

  const handleRemoveCustomBanner = async (platformId: string) => {
    const currentCustom = settings.custom_platform_banners ?? {};
    if (!(platformId in currentCustom)) return;
    const nextCustom = { ...currentCustom };
    delete nextCustom[platformId];
    await updateSettings({ custom_platform_banners: nextCustom });
    pushToast(`Removed custom banner for ${platformId}`, 'info');
  };

  const appearanceToggles = [
    {
      label: 'Dim uninstalled games',
      description: 'Turn off to display uninstalled games at full brightness.',
      checked: settings.dim_uninstalled_games,
      onChange: (checked: boolean) => void updateSettings({ dim_uninstalled_games: checked }),
    },
    {
      label: 'Show stacked card edge on collections',
      description: 'Displays a subtle stacked-edge indicator above collection cover art.',
      checked: settings.show_collection_stack_edge ?? true,
      onChange: (checked: boolean) => void updateSettings({ show_collection_stack_edge: checked }),
    },
    {
      label: 'Show game count under collections',
      description: 'Shows the number of games beneath collection titles instead of on the cover.',
      checked: settings.show_collection_game_count ?? true,
      onChange: (checked: boolean) => void updateSettings({ show_collection_game_count: checked }),
    },
  ];

  return (
    <>
      <TabHeader
        title="Appearance"
        description="Library grid layout, cover display options, and Banner Depot platform overlays."
      />

      <SectionCard title="Library Organization">
        <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
          {VIEW_MODES.map((opt) => {
            const active = settings.library_view_mode === opt.mode;
            return (
              <button
                key={opt.mode}
                type="button"
                onClick={() => void updateSettings({ library_view_mode: opt.mode })}
                className={`rounded-none border p-2.5 text-left transition-colors ${
                  active ? 'border-[#06C8C8] bg-[#06C8C8]/12' : 'border-white/10 bg-[#0E1015] hover:border-white/20'
                }`}
              >
                <div className="flex items-center justify-between">
                  <span className="text-[12px] font-semibold text-slate-100">{opt.title}</span>
                  {active && <Check className="h-3.5 w-3.5 text-[#06C8C8]" />}
                </div>
                <p className="mt-0.5 text-[11px] text-slate-400">{opt.desc}</p>
              </button>
            );
          })}
        </div>

        <div className="border-t border-white/[0.06] pt-2.5">
          <div className="mb-1 text-[11px] font-semibold text-slate-300">Cover Display (Playnite Style)</div>
          <p className="mb-2 text-[11px] text-slate-400">
            Covers use the locked IGDB DVD box aspect ratio (264:374).
          </p>
          <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
            <label className="space-y-1">
              <span className="block text-[11px] text-slate-400">Cover Fit Mode</span>
              <select
                value={settings.cover_fit_mode}
                onChange={(e) => void updateSettings({ cover_fit_mode: e.target.value as CoverFitMode })}
                className={`${CLS_INPUT} w-full`}
              >
                <option value="auto">Smart Auto (Scale Close, Crop Square)</option>
                <option value="fill">Stretch to Fill (Fill)</option>
                <option value="cover">Crop to Fill (UniformToFill)</option>
                <option value="contain">Fit Inside (Uniform)</option>
              </select>
            </label>
          </div>
        </div>

        {appearanceToggles.map((t) => (
          <SettingRow
            key={t.label}
            label={t.label}
            description={t.description}
            className="border-t border-white/[0.06] pt-2.5"
          >
            <ToggleSwitch ariaLabel={t.label} checked={t.checked} onChange={t.onChange} />
          </SettingRow>
        ))}
      </SectionCard>

      <SectionCard
        title={
          <span>
            Platform Banners{' '}
            {bannerManifest && (
              <span className="ml-1.5 text-[11px] font-normal text-slate-400">
                ({bannerManifest.platform_count} platforms • {bannerManifest.banner_count} banners • EU defaults)
              </span>
            )}
          </span>
        }
        description="Bundled Banner Depot WebP overlays displayed across the top edge of game posters."
        headerAction={
          <>
            <button
              type="button"
              disabled={checkingBanners}
              onClick={() => void handleCheckBannerUpdates()}
              className={CLS_BTN}
            >
              <RefreshCw className={`h-3.5 w-3.5 ${checkingBanners ? 'animate-spin' : ''}`} />
              Check Updates
            </button>
            <div className="flex items-center gap-1.5 text-[12px] text-slate-200">
              <ToggleSwitch
                ariaLabel="Enable platform banners"
                checked={settings.show_platform_banners}
                onChange={(checked) => void updateSettings({ show_platform_banners: checked })}
              />
              <span>Enabled</span>
            </div>
          </>
        }
      >
        {!bannerManifest ? (
          <p className="py-6 text-center text-[12px] text-slate-500">
            Banner Depot manifest is available inside the Arcus desktop runtime.
          </p>
        ) : (
          <div className={`space-y-3 transition-opacity ${settings.show_platform_banners ? '' : 'opacity-50'}`}>
            {/* Step 1 — Choose Platforms */}
            <div className="space-y-2.5 rounded-none border border-white/[0.06] bg-[#0E1015]/70 p-3">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-2">
                  <span className="text-[11px] font-semibold tracking-wider text-slate-200 uppercase">
                    Step 1 — Choose Platforms
                  </span>
                  <span className="rounded-none border border-[#06C8C8]/25 bg-[#06C8C8]/10 px-2 py-0.5 text-[10px] font-medium text-[#2DD4BF]">
                    {enabledBannerIds.length} enabled
                  </span>
                </div>
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={handleEnablePcStoreBanners}
                    className="rounded-none border border-white/10 bg-[#161B26] px-2.5 py-1 text-[10px] font-medium text-slate-200 hover:border-[#06C8C8]/50 hover:text-white"
                  >
                    PC Stores
                  </button>
                  {enabledBannerIds.length > 0 && (
                    <InlineConfirmActions
                      label="Clear All"
                      confirmLabel="Confirm Clear"
                      buttonClassName="border-white/10 bg-[#161B26] text-slate-300 hover:border-rose-400/50 hover:text-rose-200 text-[10px]"
                      onConfirm={() => {
                        if (enabledBannerIds.length > 0) void updateSettings({ enabled_banner_platforms: [] });
                      }}
                    />
                  )}
                </div>
              </div>

              <div className="flex items-center gap-2 rounded-none border border-white/10 bg-[#161B26] px-2.5 py-1">
                <Search className="h-3.5 w-3.5 text-slate-400" />
                <input
                  value={bannerSearch}
                  onChange={(e) => setBannerSearch(e.target.value)}
                  placeholder="Search platforms (e.g. GOG, Steam, PS2, GameCube)..."
                  className="w-full bg-transparent text-[12px] text-slate-100 placeholder-slate-500 outline-none"
                />
                {bannerSearch && (
                  <button
                    type="button"
                    onClick={() => setBannerSearch('')}
                    aria-label="Clear platform search"
                    className="text-slate-500 hover:text-slate-200"
                  >
                    <X className="h-3.5 w-3.5" />
                  </button>
                )}
              </div>

              {groupedBannerPlatforms.length === 0 ? (
                <p className="py-4 text-center text-[11px] text-slate-500">
                  No platforms match &ldquo;{bannerSearch}&rdquo;.
                </p>
              ) : (
                <div className="space-y-3">
                  {groupedBannerPlatforms.map(({ group, platforms }) => (
                    <div key={group} className="space-y-1.5">
                      <div className="text-[10px] font-semibold tracking-wider text-slate-500 uppercase">{group}</div>
                      <div className="flex flex-wrap gap-1.5">
                        {platforms.map((plat) => {
                          const isEnabled = enabledBannerSet.has(plat.id);
                          return (
                            <button
                              key={plat.id}
                              type="button"
                              onClick={() => handleToggleBannerPlatform(plat.id)}
                              className={`inline-flex items-center gap-1 rounded-none border px-2.5 py-1 text-[11px] font-medium transition-colors ${
                                isEnabled
                                  ? 'border-[#06C8C8] bg-[#06C8C8]/15 text-[#2DD4BF]'
                                  : 'border-white/10 bg-[#161B26] text-slate-300 hover:border-white/25 hover:text-white'
                              }`}
                            >
                              {isEnabled && <Check className="h-3 w-3 shrink-0" />}
                              {plat.name}
                            </button>
                          );
                        })}
                      </div>
                    </div>
                  ))}
                </div>
              )}
            </div>

            {/* Step 2 — Customize Banners */}
            <div className="space-y-3">
              <div className="flex items-center justify-between gap-2">
                <span className="text-[11px] font-semibold tracking-wider text-slate-200 uppercase">
                  Step 2 — Customize Banners
                </span>
                {visibleBannerPlatformCount > 0 && (
                  <span className="text-[10px] text-slate-400">
                    Showing {visibleBannerPlatformCount} platform{visibleBannerPlatformCount === 1 ? '' : 's'}
                  </span>
                )}
              </div>

              {enabledGroupedBannerPlatforms.length === 0 ? (
                <div className="rounded-none border border-dashed border-white/10 bg-[#0E1015]/50 px-3 py-5 text-center text-[12px] text-slate-400">
                  Select platforms above to customize their poster banners.
                </div>
              ) : (
                <div className="max-h-[540px] space-y-3 overflow-y-auto pr-1">
                  {enabledGroupedBannerPlatforms.map(({ group, platforms }) => (
                    <div key={group} className="space-y-2.5">
                      <div className="text-[10px] font-semibold tracking-wider text-slate-400 uppercase">{group}</div>
                      {platforms.map((plat) => {
                        const variants = getStorefrontBannerVariants(bannerManifest, plat);
                        const ownVariantFiles = new Set(plat.variants.map((v) => v.file));
                        const selectedFile = settings.selected_platform_banners[plat.id] ?? plat.default_banner;
                        const customPath = settings.custom_platform_banners?.[plat.id];
                        const customImgKey = `custom:${plat.id}:${customPath ?? ''}`;
                        return (
                          <div key={plat.id} className="rounded-none border border-white/[0.06] bg-[#0E1015]/80 p-3">
                            <div className="mb-2 flex items-center justify-between gap-2">
                              <div className="min-w-0">
                                <span className="text-[12px] font-semibold text-slate-100">{plat.name}</span>
                                <span className="ml-2 text-[10px] text-slate-500">
                                  {plat.category} • {variants.length} variant{variants.length === 1 ? '' : 's'}
                                </span>
                              </div>
                              <button
                                type="button"
                                onClick={() => void handleUploadCustomBanner(plat.id)}
                                className="flex items-center gap-1 rounded-none border border-white/10 bg-[#161B26] px-2.5 py-1 text-[10px] text-slate-300 hover:border-[#06C8C8]/50 hover:text-white"
                              >
                                <Upload className="h-3 w-3" />
                                Upload Custom
                              </button>
                            </div>

                            <div className="grid grid-cols-2 gap-2 sm:grid-cols-3 md:grid-cols-4">
                              {customPath && (
                                <div className="overflow-hidden rounded-none border-2 border-[#06C8C8] bg-[#161B26]">
                                  <BannerPreview
                                    src={toAssetUrl(customPath)}
                                    alt={`${plat.name} custom`}
                                    fallback="Image unavailable"
                                    failed={Boolean(failedBannerImgs[customImgKey])}
                                    onError={() => setFailedBannerImgs((p) => ({ ...p, [customImgKey]: true }))}
                                  />
                                  <div className="flex items-center justify-between gap-1 px-1.5 py-1">
                                    <span className="truncate text-[10px] text-[#2DD4BF]">Custom Upload</span>
                                    <button
                                      type="button"
                                      onClick={() => void handleRemoveCustomBanner(plat.id)}
                                      className="shrink-0 rounded-none border border-rose-500/35 bg-rose-500/12 px-1.5 py-0.5 text-[9px] font-medium text-rose-300 hover:bg-rose-500/25"
                                    >
                                      Remove
                                    </button>
                                  </div>
                                </div>
                              )}
                              {variants.map((v) => {
                                const active = !customPath && selectedFile === v.file;
                                const variantImgKey = `var:${plat.id}:${v.file}`;
                                return (
                                  <button
                                    key={v.file}
                                    type="button"
                                    onClick={() => {
                                      const nextSelected = { ...settings.selected_platform_banners, [plat.id]: v.file };
                                      if (settings.custom_platform_banners?.[plat.id]) {
                                        const nextCustom = { ...settings.custom_platform_banners };
                                        delete nextCustom[plat.id];
                                        void updateSettings({
                                          selected_platform_banners: nextSelected,
                                          custom_platform_banners: nextCustom,
                                        });
                                      } else {
                                        void updateSettings({ selected_platform_banners: nextSelected });
                                      }
                                    }}
                                    className={`overflow-hidden rounded-none border text-left transition-colors ${
                                      active ? 'border-[#06C8C8] ring-1 ring-[#06C8C8]/50' : 'border-white/10 hover:border-white/30'
                                    }`}
                                  >
                                    <BannerPreview
                                      src={toAssetUrl(v.resolved_file_path ?? v.file)}
                                      alt={v.label}
                                      fallback="Preview unavailable"
                                      failed={Boolean(failedBannerImgs[variantImgKey])}
                                      onError={() => setFailedBannerImgs((p) => ({ ...p, [variantImgKey]: true }))}
                                    />
                                    <div className="flex items-center justify-between gap-1 bg-[#161B26] px-1.5 py-1 text-[10px]">
                                      <span className="truncate text-slate-300">{v.label}</span>
                                      <div className="flex shrink-0 items-center gap-1">
                                        {!ownVariantFiles.has(v.file) && (
                                          <span className="rounded-none border border-[#06C8C8]/30 bg-[#06C8C8]/12 px-1 text-[9px] font-medium text-[#2DD4BF]">
                                            PC
                                          </span>
                                        )}
                                        {v.region && (
                                          <span className="rounded-none bg-white/5 px-1 text-[9px] text-slate-400">
                                            {v.region}
                                          </span>
                                        )}
                                      </div>
                                    </div>
                                  </button>
                                );
                              })}
                            </div>
                          </div>
                        );
                      })}
                    </div>
                  ))}
                </div>
              )}
            </div>
          </div>
        )}
      </SectionCard>
    </>
  );
}
