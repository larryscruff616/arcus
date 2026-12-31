import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Check, Image as ImageIcon, Loader2, Search } from 'lucide-react';
import { arcusApi } from '../lib/api';
import {
  normalizeControllerSupport,
  stripTrademarkSymbols,
  toSmartTitleCase,
} from '../lib/format';
import { useArcusCore, useArcusToasts } from '../store/ArcusStore';
import type {
  MetadataSearchResult,
  MetadataSourceId,
  ParsedShortcutItem,
} from '../types/arcus';
import { ModalShell } from './ui/ModalShell';

interface DraftShortcutItem {
  id: string;
  include: boolean;
  source_path: string;
  title: string;
  platform: string;
  source_type: string;
  launch_target: string;
  launch_args: string;
  working_dir: string;
  store_app_id: string;
  had_store_app_id: boolean;
  release_date: string | null;
  developer: string | null;
  publisher: string | null;
  description: string | null;
  franchise: string | null;
  controller_support: 'controller' | 'km_only' | null;
  cover_url: string | null;
  hero_url: string | null;
  logo_url: string | null;
  metadata_applied: boolean;
}

const DRAFT_SOURCE_OPTIONS: { id: MetadataSourceId; label: string }[] = [
  { id: 'igdb', label: 'IGDB' },
  { id: 'steam', label: 'Steam' },
  { id: 'gog', label: 'GOG' },
  { id: 'launchbox', label: 'LaunchBox' },
  { id: 'steamgriddb', label: 'SteamGridDB' },
];

const SOURCE_TYPE_OPTIONS = [
  'custom',
  'steam',
  'epic',
  'gog',
  'ea',
  'xbox',
  'ubisoft',
  'emulator',
];

const INPUT_CLASS =
  'w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8] disabled:opacity-50';
const BTN_SECONDARY =
  'rounded-none border border-white/10 bg-[#161B26] px-3 py-1 text-[12px] font-medium text-slate-200 hover:bg-white/6 disabled:opacity-40';

const PREVIEW_SLOTS: {
  key: 'cover_url' | 'hero_url' | 'logo_url';
  label: string;
  frameClass: string;
  imgClass: string;
}[] = [
  { key: 'cover_url', label: 'Cover', frameClass: 'aspect-[264/374]', imgClass: 'h-full w-full object-contain' },
  { key: 'hero_url', label: 'Hero', frameClass: 'aspect-video', imgClass: 'h-full w-full object-cover' },
  { key: 'logo_url', label: 'Clear Logo', frameClass: 'aspect-video p-2', imgClass: 'max-h-full max-w-full object-contain' },
];

function errText(err: unknown): string {
  if (typeof err === 'string') return err;
  if (err && typeof err === 'object' && 'message' in err) {
    return String((err as { message: unknown }).message);
  }
  return String(err);
}

function DraftInputField({
  label,
  value,
  disabled,
  mono,
  placeholder,
  colSpan2,
  onChange,
  onBlur,
}: {
  label: string;
  value: string;
  disabled: boolean;
  mono?: boolean;
  placeholder?: string;
  colSpan2?: boolean;
  onChange: (value: string) => void;
  onBlur?: () => void;
}) {
  return (
    <label className={`block ${colSpan2 ? 'sm:col-span-2' : ''}`}>
      <span className="mb-1 block text-[11px] font-medium text-slate-400">{label}</span>
      <input
        disabled={disabled}
        value={value}
        placeholder={placeholder}
        onChange={(e) => onChange(e.target.value)}
        onBlur={onBlur}
        className={`${INPUT_CLASS} ${mono ? 'font-mono text-slate-200' : ''}`}
      />
    </label>
  );
}

function DraftMetadataPickerModal({
  initialQuery,
  onApply,
  onClose,
}: {
  initialQuery: string;
  onApply: (result: MetadataSearchResult) => void;
  onClose: () => void;
}) {
  const { pushToast } = useArcusToasts();
  const [query, setQuery] = useState(() => stripTrademarkSymbols(initialQuery));
  const [source, setSource] = useState<MetadataSourceId>('steam');
  const [results, setResults] = useState<MetadataSearchResult[]>([]);
  const [loading, setLoading] = useState(false);
  const [applyingId, setApplyingId] = useState<string | null>(null);
  const [failedThumbs, setFailedThumbs] = useState<Set<string>>(() => new Set());
  const [error, setError] = useState<string | null>(null);

  const reqIdRef = useRef(0);
  const queryRef = useRef(query);
  queryRef.current = query;

  const runSearch = useCallback(async (q: string, src: MetadataSourceId) => {
    const trimmed = q.trim();
    if (!trimmed) {
      reqIdRef.current += 1;
      setResults([]);
      setError(null);
      setLoading(false);
      return;
    }
    const reqId = ++reqIdRef.current;
    setLoading(true);
    setError(null);
    setFailedThumbs(new Set());
    try {
      const items = await arcusApi.searchMetadataBySource(trimmed, src);
      if (reqId !== reqIdRef.current) return;
      setResults(items);
    } catch (err) {
      if (reqId !== reqIdRef.current) return;
      setResults([]);
      setError(errText(err));
    } finally {
      if (reqId === reqIdRef.current) setLoading(false);
    }
  }, []);

  useEffect(() => {
    void runSearch(queryRef.current, source);
  }, [source, runSearch]);

  const handleChoose = async (item: MetadataSearchResult) => {
    if (applyingId) return;
    setApplyingId(item.external_id);
    try {
      if (item.source === 'steamgriddb') {
        const art = await arcusApi.fetchSteamGridDbGameArtwork(item.external_id);
        onApply({
          ...item,
          cover_url: art.posters?.[0]?.url ?? item.cover_url,
          hero_url: art.heroes?.[0]?.url ?? item.hero_url,
          logo_url: art.logos?.[0]?.url ?? item.logo_url,
          icon_url: null,
        });
      } else {
        const enriched = await arcusApi.enrichMetadataSearchResult(item);
        onApply({ ...enriched, icon_url: null });
      }
      onClose();
    } catch (err) {
      pushToast(
        `Could not fetch full metadata for "${item.title}": ${errText(err)}. Applied basic match instead.`,
        'warning'
      );
      onApply({ ...item, icon_url: null });
      onClose();
    } finally {
      setApplyingId(null);
    }
  };

  return (
    <ModalShell
      onClose={onClose}
      canClose={!applyingId}
      zIndexClass="z-[60]"
      maxWidthClass="max-w-3xl"
      maxHeightClass="max-h-[84vh]"
      overlayClassName="bg-black/75"
      panelClassName="border-white/15 bg-[#0E1015]"
      headerClassName="border-white/8 bg-[#131722]"
      bodyClassName="flex min-h-0 flex-1 flex-col overflow-hidden"
      footerClassName="border-white/8 bg-[#131722]"
      icon={<Search className="h-3.5 w-3.5 text-[#06C8C8]" />}
      title="Search Metadata for Import"
      footer={
        <button type="button" disabled={Boolean(applyingId)} onClick={onClose} className={BTN_SECONDARY}>
          Close
        </button>
      }
    >
      <form
        className="flex shrink-0 items-center gap-2 border-b border-white/8 bg-[#131722]/60 px-4 py-2.5"
        onSubmit={(e) => {
          e.preventDefault();
          if (!applyingId) void runSearch(query, source);
        }}
      >
        <input
          type="text"
          disabled={Boolean(applyingId)}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="Game title..."
          autoFocus
          className="min-w-0 flex-1 rounded-none border border-white/10 bg-[#161B26] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8] disabled:opacity-50"
        />
        <select
          disabled={Boolean(applyingId)}
          value={source}
          onChange={(e) => setSource(e.target.value as MetadataSourceId)}
          className="rounded-none border border-white/10 bg-[#161B26] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8] disabled:opacity-50"
        >
          {DRAFT_SOURCE_OPTIONS.map((opt) => (
            <option key={opt.id} value={opt.id} className="bg-[#161B26]">
              {opt.label}
            </option>
          ))}
        </select>
        <button
          type="submit"
          disabled={loading || Boolean(applyingId)}
          className="inline-flex items-center gap-1.5 rounded-none bg-[#06C8C8] px-2.5 py-1 text-[12px] font-semibold text-[#081214] hover:bg-[#1ADADA] disabled:opacity-50"
        >
          {loading ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Search className="h-3.5 w-3.5" />}
          Search
        </button>
      </form>

      <div className="min-h-[220px] flex-1 overflow-y-auto p-4">
        {loading ? (
          <div className="flex h-44 flex-col items-center justify-center gap-2 text-[12px] text-slate-400">
            <Loader2 className="h-5 w-5 animate-spin text-[#06C8C8]" />
            Searching...
          </div>
        ) : error ? (
          <div className="flex h-44 items-center justify-center text-center text-[12px] text-rose-400">
            {error}
          </div>
        ) : results.length === 0 ? (
          <div className="flex h-44 items-center justify-center text-[12px] text-slate-400">
            No results found. Try another title or source.
          </div>
        ) : (
          <div className="space-y-2">
            {results.map((item, idx) => {
              const thumbKey = `${item.source}-${item.external_id}-${idx}`;
              const thumbSrc = item.cover_thumb_url || item.cover_url;
              const isBusy = applyingId === item.external_id;
              const pills = [
                item.cover_url && 'Cover',
                item.hero_url && 'Hero',
                item.logo_url && 'Logo',
              ].filter((p): p is string => Boolean(p));

              return (
                <button
                  key={thumbKey}
                  type="button"
                  disabled={Boolean(applyingId)}
                  onClick={() => void handleChoose(item)}
                  className="flex w-full items-center gap-3 rounded-none border border-white/10 bg-[#161B26] p-2.5 text-left transition-colors hover:border-[#06C8C8] hover:bg-[#1A202E] disabled:opacity-60"
                >
                  <div className="aspect-[264/374] w-14 shrink-0 overflow-hidden rounded-none border border-white/10 bg-[#0E1015]">
                    {thumbSrc && !failedThumbs.has(thumbKey) ? (
                      <img
                        src={thumbSrc}
                        alt={item.title}
                        loading="lazy"
                        decoding="async"
                        onError={() =>
                          setFailedThumbs((prev) => new Set(prev).add(thumbKey))
                        }
                        className="h-full w-full object-contain"
                      />
                    ) : (
                      <div className="flex h-full w-full items-center justify-center text-slate-600">
                        <ImageIcon className="h-4 w-4" />
                      </div>
                    )}
                  </div>
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-2">
                      <span className="truncate text-[13px] font-semibold text-slate-100">
                        {item.title}
                      </span>
                      {item.release_year && (
                        <span className="rounded-none border border-white/10 bg-[#0E1015] px-1.5 py-0.5 text-[10px] text-slate-300">
                          {item.release_year}
                        </span>
                      )}
                    </div>
                    {(item.developer || item.publisher) && (
                      <p className="mt-0.5 truncate text-[11px] text-slate-400">
                        {[item.developer, item.publisher].filter(Boolean).join(' · ')}
                      </p>
                    )}
                    {pills.length > 0 && (
                      <div className="mt-1.5 flex flex-wrap gap-1">
                        {pills.map((pill) => (
                          <span
                            key={pill}
                            className="rounded-none border border-[#06C8C8]/30 bg-[#06C8C8]/10 px-1.5 py-0.5 text-[10px] text-[#2DD4BF]"
                          >
                            {pill}
                          </span>
                        ))}
                      </div>
                    )}
                  </div>
                  <span className="shrink-0 rounded-none border border-[#06C8C8]/40 bg-[#06C8C8]/10 px-2 py-1 text-[11px] font-medium text-[#2DD4BF]">
                    {isBusy ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : 'Use Match'}
                  </span>
                </button>
              );
            })}
          </div>
        )}
      </div>
    </ModalShell>
  );
}

export function ShortcutImportModal({
  items,
  onClose,
}: {
  items: ParsedShortcutItem[];
  onClose: () => void;
}) {
  const { refreshLibrary } = useArcusCore();
  const { pushToast } = useArcusToasts();

  const [drafts, setDrafts] = useState<DraftShortcutItem[]>(() =>
    items.map((item, idx) => ({
      id: `${idx}-${item.source_path}`,
      include: true,
      source_path: item.source_path,
      title: toSmartTitleCase(item.title || '') || item.title,
      platform: item.suggested_platform || 'PC',
      source_type: item.source_type || 'custom',
      launch_target: item.launch_target || item.source_path,
      launch_args: item.launch_args || '',
      working_dir: item.working_dir || '',
      store_app_id: item.store_app_id || '',
      had_store_app_id: Boolean(item.store_app_id),
      release_date: null,
      developer: null,
      publisher: null,
      description: null,
      franchise: null,
      controller_support: null,
      cover_url: null,
      hero_url: null,
      logo_url: null,
      metadata_applied: false,
    }))
  );

  const [selectedIndex, setSelectedIndex] = useState(0);
  const [saving, setSaving] = useState(false);
  const [metaSearchTargetIndex, setMetaSearchTargetIndex] = useState<number | null>(null);
  const [failedPreviewUrls, setFailedPreviewUrls] = useState<Set<string>>(() => new Set());

  const isBatch = drafts.length > 1;
  const activeDraft = drafts[selectedIndex] ?? drafts[0];
  const metaSearchDraft =
    metaSearchTargetIndex !== null ? drafts[metaSearchTargetIndex] ?? null : null;
  const includedCount = useMemo(
    () => drafts.filter((d) => d.include && d.title.trim() && d.launch_target.trim()).length,
    [drafts]
  );

  useEffect(() => {
    if (items.length === 0 || !activeDraft) onClose();
  }, [items.length, activeDraft, onClose]);

  const updateActiveDraft = (patch: Partial<DraftShortcutItem>) => {
    setDrafts((prev) =>
      prev.map((item, idx) => (idx === selectedIndex ? { ...item, ...patch } : item))
    );
  };

  const handleApplyMetadata = (res: MetadataSearchResult, targetIndex: number) => {
    setDrafts((prev) =>
      prev.map((draft, idx) =>
        idx !== targetIndex
          ? draft
          : {
              ...draft,
              title: res.title ? toSmartTitleCase(stripTrademarkSymbols(res.title)) : draft.title,
              release_date:
                res.release_date ?? (res.release_year ? `${res.release_year}-01-01` : draft.release_date),
              developer: res.developer ?? draft.developer,
              publisher: res.publisher ?? draft.publisher,
              description: res.description ?? draft.description,
              franchise: res.franchise_name ?? draft.franchise,
              controller_support: res.controller_support
                ? normalizeControllerSupport(res.controller_support)
                : draft.controller_support,
              cover_url: res.cover_url ?? draft.cover_url,
              hero_url: res.hero_url ?? draft.hero_url,
              logo_url: res.logo_url ?? draft.logo_url,
              metadata_applied: true,
            }
      )
    );
  };

  const handleSave = async () => {
    if (saving) return;
    const toImport = drafts.filter((d) => d.include && d.title.trim() && d.launch_target.trim());
    if (toImport.length === 0) {
      pushToast('Select at least one valid item with a title and target.', 'warning');
      return;
    }

    setSaving(true);
    let importedCount = 0;
    const succeededIds = new Set<string>();
    const failures: string[] = [];
    const artworkWarnings: string[] = [];

    for (const draft of toImport) {
      let created: Awaited<ReturnType<typeof arcusApi.createManualGame>>;
      try {
        created = await arcusApi.createManualGame({
          title: toSmartTitleCase(draft.title) || draft.title.trim(),
          executablePath: draft.launch_target.trim(),
          launchArgs: draft.launch_args.trim(),
          platform: toSmartTitleCase(draft.platform) || 'PC',
          workingDir: draft.working_dir.trim() || null,
          launcherType: draft.source_type || 'custom',
          externalAppId: draft.store_app_id.trim() || null,
        });
        importedCount += 1;
        succeededIds.add(draft.id);
      } catch (err) {
        failures.push(`${draft.title}: ${errText(err)}`);
        continue;
      }

      try {
        const slots = [
          { kind: 'poster' as const, label: 'cover', url: draft.cover_url },
          { kind: 'hero' as const, label: 'hero', url: draft.hero_url },
          { kind: 'logo' as const, label: 'logo', url: draft.logo_url },
        ];
        const settled = await Promise.allSettled(
          slots.map((s) => (s.url ? arcusApi.importArtworkUrl(created.id, s.kind, s.url) : Promise.resolve(null)))
        );
        const failedSlots = slots.filter((_, i) => settled[i].status === 'rejected').map((s) => s.label);
        if (failedSlots.length > 0) artworkWarnings.push(`${draft.title} (${failedSlots.join(', ')})`);

        const getPath = (i: number) => {
          const r = settled[i];
          return r.status === 'fulfilled' && r.value ? r.value.full_path : null;
        };
        const [importedPoster, importedHero, importedLogo] = [getPath(0), getPath(1), getPath(2)];

        if (
          draft.metadata_applied ||
          draft.release_date ||
          draft.developer ||
          draft.publisher ||
          draft.description ||
          draft.franchise ||
          draft.controller_support ||
          importedPoster ||
          importedHero ||
          importedLogo
        ) {
          await arcusApi.updateGame({
            ...created,
            release_date: draft.release_date ?? created.release_date,
            developer: draft.developer ?? created.developer,
            publisher: draft.publisher ?? created.publisher,
            description: draft.description ?? created.description,
            franchise: draft.franchise ?? created.franchise,
            controller_support: draft.controller_support ?? created.controller_support,
            poster_path: importedPoster ?? created.poster_path,
            hero_path: importedHero ?? created.hero_path,
            logo_path: importedLogo ?? created.logo_path,
          });
        }
      } catch (err) {
        artworkWarnings.push(`${draft.title} (metadata save failed: ${errText(err)})`);
      }
    }

    await refreshLibrary();
    setSaving(false);

    if (failures.length === 0) {
      if (artworkWarnings.length > 0) {
        pushToast(
          `Imported ${importedCount} ${importedCount === 1 ? 'game' : 'games'}, but some metadata/artwork failed: ${artworkWarnings[0]}`,
          'warning'
        );
      } else {
        pushToast(`Imported ${importedCount} ${importedCount === 1 ? 'game' : 'games'}`, 'success');
      }
      onClose();
    } else if (importedCount > 0) {
      setDrafts((prev) => prev.filter((d) => !succeededIds.has(d.id)));
      setSelectedIndex(0);
      const artNote = artworkWarnings.length > 0 ? ` (${artworkWarnings.length} metadata/artwork warning(s))` : '';
      pushToast(`Imported ${importedCount}, failed ${failures.length}: ${failures[0]}${artNote}`, 'warning');
    } else {
      pushToast(`Failed to import: ${failures[0]}`, 'error');
    }
  };

  if (!activeDraft) return null;
  const hasArtwork = Boolean(activeDraft.cover_url || activeDraft.hero_url || activeDraft.logo_url);

  return (
    <>
      <ModalShell
        onClose={onClose}
        canClose={!saving}
        maxWidthClass={isBatch ? 'max-w-5xl' : 'max-w-2xl'}
        maxHeightClass="max-h-[88vh]"
        headerClassName="border-white/[0.08] bg-[#131722]"
        bodyClassName="flex min-h-0 flex-1 overflow-hidden"
        footerClassName="justify-between border-white/[0.08] bg-[#131722]"
        title={
          <span className="inline-flex items-center gap-2">
            <span>{isBatch ? `Import Shortcuts & Games (${drafts.length})` : 'Review Imported Shortcut'}</span>
            {isBatch && (
              <span className="rounded-none border border-[#06C8C8]/30 bg-[#06C8C8]/10 px-2 py-0.5 text-[10px] font-medium text-[#2DD4BF]">
                {includedCount} selected
              </span>
            )}
          </span>
        }
        footer={
          <>
            <span className="text-[11px] text-slate-400">
              {includedCount} {includedCount === 1 ? 'game' : 'games'} ready to import
            </span>
            <div className="flex items-center gap-2">
              <button type="button" disabled={saving} onClick={onClose} className={BTN_SECONDARY}>
                Cancel
              </button>
              <button
                type="button"
                disabled={saving || includedCount === 0}
                onClick={() => void handleSave()}
                className="inline-flex items-center gap-1.5 rounded-none bg-[#06C8C8] px-3 py-1 text-[12px] font-semibold text-[#081214] hover:bg-[#1ADADA] disabled:opacity-50"
              >
                {saving && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                Save Changes
              </button>
            </div>
          </>
        }
      >
        {isBatch && (
          <aside className="flex w-72 shrink-0 flex-col border-r border-white/[0.08] bg-[#131722]">
            <div className="flex items-center justify-between border-b border-white/[0.06] px-3 py-2 text-[11px] text-slate-400">
              <span>Detected Items</span>
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  disabled={saving}
                  onClick={() => setDrafts((prev) => prev.map((d) => ({ ...d, include: true })))}
                  className="text-[#2DD4BF] hover:underline disabled:opacity-40"
                >
                  All
                </button>
                <button
                  type="button"
                  disabled={saving}
                  onClick={() => setDrafts((prev) => prev.map((d) => ({ ...d, include: false })))}
                  className="hover:text-white hover:underline disabled:opacity-40"
                >
                  None
                </button>
              </div>
            </div>
            <div className="flex-1 divide-y divide-white/[0.05] overflow-y-auto">
              {drafts.map((item, idx) => {
                const isReady = Boolean(item.title.trim() && item.launch_target.trim());
                return (
                  <div
                    key={item.id}
                    className={`flex items-center gap-2.5 px-3 py-2 transition-colors ${
                      idx === selectedIndex ? 'bg-[#06C8C8]/12' : 'hover:bg-white/[0.03]'
                    }`}
                  >
                    <input
                      type="checkbox"
                      disabled={saving}
                      checked={item.include}
                      onChange={(e) =>
                        setDrafts((prev) =>
                          prev.map((d, i) => (i === idx ? { ...d, include: e.target.checked } : d))
                        )
                      }
                      className="h-3.5 w-3.5 shrink-0 rounded-none border-white/20 bg-[#0E1015] accent-[#06C8C8] disabled:opacity-40"
                    />
                    <button
                      type="button"
                      disabled={saving}
                      onClick={() => setSelectedIndex(idx)}
                      className="min-w-0 flex-1 text-left disabled:opacity-60"
                    >
                      <div className="flex items-center justify-between gap-2">
                        <span
                          className={`truncate text-[12px] font-medium ${
                            item.include ? 'text-slate-100' : 'text-slate-500 line-through'
                          }`}
                        >
                          {item.title || 'Untitled'}
                        </span>
                        {(item.metadata_applied || item.cover_url) && (
                          <Check className="h-3.5 w-3.5 shrink-0 text-[#06C8C8]" />
                        )}
                      </div>
                      <div className="mt-0.5 flex items-center gap-1.5 text-[10px] text-slate-400">
                        <span className="uppercase">{item.source_type}</span>
                        <span>·</span>
                        <span>{item.platform}</span>
                        {!isReady && <span className="text-amber-300">Incomplete</span>}
                      </div>
                    </button>
                  </div>
                );
              })}
            </div>
          </aside>
        )}

        <div className="flex-1 space-y-3 overflow-y-auto p-4">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <span className="truncate font-mono text-[10px] text-slate-500" title={activeDraft.source_path}>
              {activeDraft.source_path}
            </span>
            <button
              type="button"
              disabled={saving}
              onClick={() => setMetaSearchTargetIndex(selectedIndex)}
              className="inline-flex shrink-0 items-center gap-1.5 rounded-none border border-[#06C8C8]/40 bg-[#06C8C8]/10 px-2.5 py-1 text-[11px] font-medium text-[#2DD4BF] hover:bg-[#06C8C8]/20 disabled:opacity-40"
            >
              <Search className="h-3.5 w-3.5" />
              Search Metadata
            </button>
          </div>

          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <DraftInputField
              label="Title"
              colSpan2
              disabled={saving}
              value={activeDraft.title}
              onChange={(v) => updateActiveDraft({ title: v })}
              onBlur={() => updateActiveDraft({ title: toSmartTitleCase(activeDraft.title) })}
            />
            <DraftInputField
              label="Platform"
              disabled={saving}
              value={activeDraft.platform}
              onChange={(v) => updateActiveDraft({ platform: v })}
              onBlur={() => updateActiveDraft({ platform: toSmartTitleCase(activeDraft.platform) || 'PC' })}
            />
            <label className="block">
              <span className="mb-1 block text-[11px] font-medium text-slate-400">Source Type</span>
              <select
                disabled={saving}
                value={activeDraft.source_type}
                onChange={(e) => updateActiveDraft({ source_type: e.target.value })}
                className={INPUT_CLASS}
              >
                {SOURCE_TYPE_OPTIONS.map((opt) => (
                  <option key={opt} value={opt} className="bg-[#161B26]">
                    {opt}
                  </option>
                ))}
              </select>
            </label>
            <DraftInputField
              label="Launch Target / Executable"
              colSpan2
              mono
              disabled={saving}
              value={activeDraft.launch_target}
              onChange={(v) => updateActiveDraft({ launch_target: v })}
            />
            <DraftInputField
              label="Launch Args"
              mono
              placeholder="-fullscreen"
              disabled={saving}
              value={activeDraft.launch_args}
              onChange={(v) => updateActiveDraft({ launch_args: v })}
            />
            <DraftInputField
              label="Working Dir"
              mono
              placeholder="Optional"
              disabled={saving}
              value={activeDraft.working_dir}
              onChange={(v) => updateActiveDraft({ working_dir: v })}
            />
            {(activeDraft.had_store_app_id || activeDraft.store_app_id) && (
              <DraftInputField
                label="Store App ID"
                colSpan2
                mono
                disabled={saving}
                value={activeDraft.store_app_id}
                onChange={(v) => updateActiveDraft({ store_app_id: v })}
              />
            )}
          </div>

          <div className="border-t border-white/[0.07] pt-3">
            <div className="mb-2 flex items-center justify-between">
              <span className="text-[11px] font-medium text-slate-400">Artwork Preview</span>
              {hasArtwork && (
                <button
                  type="button"
                  disabled={saving}
                  onClick={() => updateActiveDraft({ cover_url: null, hero_url: null, logo_url: null })}
                  className="text-[10px] text-rose-300 hover:underline disabled:opacity-40"
                >
                  Clear artwork
                </button>
              )}
            </div>
            <div className="grid grid-cols-[96px_1fr_1fr] gap-3">
              {PREVIEW_SLOTS.map(({ key, label, frameClass, imgClass }) => {
                const url = activeDraft[key];
                return (
                  <div key={key}>
                    <div className="mb-1 text-[10px] text-slate-500">{label}</div>
                    <div className={`flex w-full items-center justify-center overflow-hidden rounded-none border border-white/10 bg-[#0E1015] ${frameClass}`}>
                      {url && !failedPreviewUrls.has(url) ? (
                        <img
                          src={url}
                          alt=""
                          onError={() => setFailedPreviewUrls((prev) => new Set(prev).add(url))}
                          className={imgClass}
                        />
                      ) : (
                        <ImageIcon className="h-4 w-4 text-slate-600" />
                      )}
                    </div>
                  </div>
                );
              })}
            </div>
          </div>
        </div>
      </ModalShell>

      {metaSearchTargetIndex !== null && metaSearchDraft && (
        <DraftMetadataPickerModal
          initialQuery={metaSearchDraft.title}
          onApply={(res) => handleApplyMetadata(res, metaSearchTargetIndex)}
          onClose={() => setMetaSearchTargetIndex(null)}
        />
      )}
    </>
  );
}
