import { useEffect, useMemo, useRef, useState } from 'react';
import { Lock, Trash2 } from 'lucide-react';
import { useArcusCore, useArcusToasts } from '../store/ArcusStore';
import { arcusApi } from '../lib/api';
import type {
  BulkUpdateGamesRequest,
  CompletionStatus,
  ControllerSupport,
  EditionTag,
  Game,
} from '../types/arcus';
import {
  compareNamesAZ,
  computeGameGeneration,
  stripTrademarkSymbols,
  toSmartTitleCase,
} from '../lib/format';
import { MetadataSearchModal, MediaSearchModal } from './MetadataSearchModal';
import { ModalShell } from './ui/ModalShell';
import type { CollectionPickerItem } from './edit-game/PortalDropdown';
import {
  findRootSeriesId,
  getDescendantSubSeriesItems,
  normalizeDateInputValue,
} from './edit-game/seriesHelpers';
import {
  CollectionTab,
  DetailsTab,
  type DropdownKey,
  type TriLock,
} from './edit-game/DetailsTab';
import { MediaTab, type SupportedArtworkKind } from './edit-game/MediaTab';
import { SourcesTab } from './edit-game/SourcesTab';

type ModalTab = 'general' | 'collection' | 'artwork' | 'sources';

const TABS: { id: ModalTab; label: string; singleOnly: boolean }[] = [
  { id: 'general', label: 'General', singleOnly: false },
  { id: 'collection', label: 'Collection', singleOnly: false },
  { id: 'artwork', label: 'Metadata', singleOnly: true },
  { id: 'sources', label: 'Sources', singleOnly: true },
];

const formatIfEdited = (raw: string, initial: string, touched: boolean): string => {
  const trimmed = raw.trim();
  if (!trimmed) return '';
  return !touched || trimmed === initial.trim() ? trimmed : toSmartTitleCase(trimmed);
};

const cleanTitleValue = (raw: string): string => {
  const trimmed = raw.trim();
  if (!trimmed) return '';
  return stripTrademarkSymbols(trimmed).replace(/\s+:/g, ':').trim() || trimmed;
};

interface EditGameModalProps {
  gameId?: string;
  gameIds?: string[];
  onClose: () => void;
}

export function EditGameModal({ gameId, gameIds, onClose }: EditGameModalProps) {
  const {
    games,
    series,
    emulators,
    settings,
    createSeries,
    updateGame,
    bulkUpdateGames,
    splitGameSource,
    refreshLibrary,
    requestRemoveGames,
    clearSelection,
  } = useArcusCore();
  const { pushToast } = useArcusToasts();

  const isBulk = Boolean(gameIds && gameIds.length > 1);
  const resolvedSingleId = gameId ?? (gameIds?.length === 1 ? gameIds[0] : undefined);
  const targetGames = useMemo(() => {
    if (isBulk && gameIds) {
      const set = new Set(gameIds);
      return games.filter((g) => set.has(g.id));
    }
    const single = resolvedSingleId ? games.find((g) => g.id === resolvedSingleId) : undefined;
    return single ? [single] : [];
  }, [isBulk, gameIds, resolvedSingleId, games]);

  useEffect(() => {
    if (targetGames.length === 0) onClose();
  }, [targetGames.length, onClose]);

  const singleGame = !isBulk ? targetGames[0] : undefined;

  const bulkInit = useMemo(() => {
    const sharedStr = (get: (g: Game) => string | null | undefined) => {
      if (targetGames.length === 0) return { mixed: false, value: '' };
      const first = get(targetGames[0]) ?? '';
      const allSame = targetGames.every((g) => (get(g) ?? '') === first);
      return { mixed: !allSame, value: allSame ? first : '' };
    };
    const sharedLock = (get: (g: Game) => boolean | undefined): TriLock => {
      if (targetGames.length === 0) return 'unlocked';
      const first = Boolean(get(targetGames[0]));
      return targetGames.every((g) => Boolean(get(g)) === first)
        ? first ? 'locked' : 'unlocked'
        : 'mixed';
    };
    const normIds = (ids: string[] | undefined) =>
      Array.from(new Set((ids ?? []).filter(Boolean))).sort();
    const firstExtras = targetGames[0] ? normIds(targetGames[0].extra_generation_ids) : [];
    const extrasSame =
      targetGames.length === 0 ||
      targetGames.every((g) => normIds(g.extra_generation_ids).join('|') === firstExtras.join('|'));

    return {
      dev: sharedStr((g) => g.developer),
      pub: sharedStr((g) => g.publisher),
      ctrl: sharedStr((g) => g.controller_support),
      status: sharedStr((g) => g.completion_status),
      gen: sharedStr((g) => g.generation_id),
      edition: sharedStr((g) => g.edition_tag),
      franchise: sharedStr((g) => g.franchise),
      franchiseLock: sharedLock((g) => g.is_franchise_locked),
      seriesLock: sharedLock((g) => g.is_series_manual_override),
      extraGens: { mixed: !extrasSame, values: extrasSame ? firstExtras : [] },
    };
  }, [targetGames]);

  const [tab, setTab] = useState<ModalTab>('general');
  const [saving, setSaving] = useState(false);
  const savingRef = useRef(false);

  const [initials, setInitials] = useState({
    title: singleGame?.title ?? '',
    sortTitle: singleGame?.sort_title ?? '',
    dev: isBulk ? bulkInit.dev.value : singleGame?.developer ?? '',
    pub: isBulk ? bulkInit.pub.value : singleGame?.publisher ?? '',
  });

  const [title, setTitle] = useState(singleGame?.title ?? '');
  const [sortTitle, setSortTitle] = useState(singleGame?.sort_title ?? '');
  const [releaseDate, setReleaseDate] = useState(() => normalizeDateInputValue(singleGame?.release_date));
  const [description, setDescription] = useState(singleGame?.description ?? '');
  const [posterPath, setPosterPath] = useState<string | null>(singleGame?.poster_path ?? null);
  const [heroPath, setHeroPath] = useState<string | null>(singleGame?.hero_path ?? null);
  const [logoPath, setLogoPath] = useState<string | null>(singleGame?.logo_path ?? null);

  const [developer, setDeveloper] = useState(isBulk ? bulkInit.dev.value : singleGame?.developer ?? '');
  const [publisher, setPublisher] = useState(isBulk ? bulkInit.pub.value : singleGame?.publisher ?? '');
  const [controllerSupport, setControllerSupport] = useState(
    isBulk ? (bulkInit.ctrl.mixed ? '__mixed__' : bulkInit.ctrl.value) : singleGame?.controller_support ?? 'km_only'
  );
  const [completionStatus, setCompletionStatus] = useState(
    isBulk ? (bulkInit.status.mixed ? '__mixed__' : bulkInit.status.value) : singleGame?.completion_status ?? 'unplayed'
  );
  const [editionTag, setEditionTag] = useState(
    isBulk ? (bulkInit.edition.mixed ? '__mixed__' : bulkInit.edition.value) : singleGame?.edition_tag ?? ''
  );
  const [generationId, setGenerationId] = useState(
    isBulk
      ? bulkInit.gen.mixed ? '__mixed__' : bulkInit.gen.value
      : singleGame?.is_generation_manual_override ? singleGame.generation_id ?? '' : ''
  );
  const [extraGenerationIds, setExtraGenerationIds] = useState<string[]>(
    isBulk ? bulkInit.extraGens.values : Array.from(new Set((singleGame?.extra_generation_ids ?? []).filter(Boolean)))
  );
  const [franchise, setFranchise] = useState(
    isBulk ? (bulkInit.franchise.mixed ? '__unchanged__' : bulkInit.franchise.value) : singleGame?.franchise ?? ''
  );
  const [franchiseLock, setFranchiseLock] = useState<TriLock>(
    isBulk ? bulkInit.franchiseLock : singleGame?.is_franchise_locked ? 'locked' : 'unlocked'
  );
  const [createdFranchises, setCreatedFranchises] = useState<string[]>([]);

  const [touched, setTouched] = useState<Set<string>>(() => new Set());
  const isTouched = (key: string) => touched.has(key);
  const markTouched = (key: string, on = true) =>
    setTouched((prev) => {
      if (prev.has(key) === on) return prev;
      const next = new Set(prev);
      if (on) next.add(key);
      else next.delete(key);
      return next;
    });

  const seriesById = useMemo(() => new Map(series.map((s) => [s.id, s])), [series]);
  const currentSeriesObj = singleGame?.series_id ? seriesById.get(singleGame.series_id) ?? null : null;
  const initialRootId = currentSeriesObj ? findRootSeriesId(currentSeriesObj.id, seriesById) : '';
  const [mainSeriesId, setMainSeriesId] = useState(isBulk ? '__unchanged__' : initialRootId);
  const [subSeriesId, setSubSeriesId] = useState(
    isBulk ? '' : currentSeriesObj && currentSeriesObj.id !== initialRootId ? currentSeriesObj.id : ''
  );
  const [collectionLock, setCollectionLock] = useState<TriLock>(
    isBulk ? bulkInit.seriesLock : singleGame?.is_series_manual_override ? 'locked' : 'unlocked'
  );

  const franchiseLockRef = useRef<HTMLInputElement | null>(null);
  const collectionLockRef = useRef<HTMLInputElement | null>(null);
  const franchiseTriggerRef = useRef<HTMLButtonElement | null>(null);
  const mainTriggerRef = useRef<HTMLButtonElement | null>(null);
  const subTriggerRef = useRef<HTMLButtonElement | null>(null);
  const [openDropdown, setOpenDropdown] = useState<DropdownKey | null>(null);
  const toggleDropdown = (key: DropdownKey) => setOpenDropdown((cur) => (cur === key ? null : key));
  const closeDropdowns = () => setOpenDropdown(null);

  const handleSaveRef = useRef<() => Promise<void>>(async () => {});
  const [showMetaSearch, setShowMetaSearch] = useState(false);
  const [mediaSearchKind, setMediaSearchKind] = useState<SupportedArtworkKind | null>(null);
  const [urlPromptKind, setUrlPromptKind] = useState<SupportedArtworkKind | null>(null);
  const [urlInput, setUrlInput] = useState('');
  const [downloadingUrl, setDownloadingUrl] = useState(false);
  const [pendingAppliedSeriesId, setPendingAppliedSeriesId] = useState<string | null>(null);
  const [allowReplaceMixedExtraGens, setAllowReplaceMixedExtraGens] = useState(false);
  const [updatingSourceIds, setUpdatingSourceIds] = useState<Record<string, boolean>>({});
  const [splittingSourceId, setSplittingSourceId] = useState<string | null>(null);
  const splittingSourceIdRef = useRef<string | null>(null);
  const dirtySourceLabelIdsRef = useRef<Set<string>>(new Set());
  const [sourceLabelDrafts, setSourceLabelDrafts] = useState<Record<string, string>>(() =>
    Object.fromEntries((singleGame?.sources ?? []).map((s) => [s.id, s.edition_label ?? '']))
  );
  const sourceLabelDraftsRef = useRef(sourceLabelDrafts);
  sourceLabelDraftsRef.current = sourceLabelDrafts;

  useEffect(() => {
    const dirty = dirtySourceLabelIdsRef.current;
    const activeIds = new Set((singleGame?.sources ?? []).map((s) => s.id));
    for (const id of Array.from(dirty)) {
      if (!activeIds.has(id)) dirty.delete(id);
    }
    setSourceLabelDrafts((prev) =>
      Object.fromEntries(
        (singleGame?.sources ?? []).map((s) => [
          s.id,
          dirty.has(s.id) ? prev[s.id] ?? s.edition_label ?? '' : s.edition_label ?? '',
        ])
      )
    );
  }, [singleGame?.sources]);

  useEffect(() => {
    if (!pendingAppliedSeriesId) return;
    const resolved = seriesById.get(pendingAppliedSeriesId);
    if (!resolved) return;
    const rootId = findRootSeriesId(resolved.id, seriesById);
    setMainSeriesId(rootId);
    setSubSeriesId(resolved.id !== rootId ? resolved.id : '');
    setPendingAppliedSeriesId(null);
  }, [pendingAppliedSeriesId, seriesById]);

  useEffect(() => {
    if (franchiseLockRef.current) franchiseLockRef.current.indeterminate = franchiseLock === 'mixed';
  }, [franchiseLock, tab]);

  useEffect(() => {
    if (collectionLockRef.current) collectionLockRef.current.indeterminate = collectionLock === 'mixed';
  }, [collectionLock, tab]);

  const autoDetectedGenId = useMemo(() => {
    if (!singleGame) return null;
    return computeGameGeneration(
      {
        ...singleGame,
        release_date: isTouched('releaseDate') ? releaseDate.trim() || null : singleGame.release_date ?? null,
        generation_id: null,
        is_generation_manual_override: false,
      },
      settings.generations
    );
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [singleGame, releaseDate, touched, settings.generations]);

  const autoDetectedGenLabel = autoDetectedGenId
    ? settings.generations.find((r) => r.id === autoDetectedGenId)?.name ?? autoDetectedGenId
    : 'None';

  const effectivePrimaryGenId = isBulk
    ? generationId && generationId !== '__mixed__' ? generationId : ''
    : generationId !== '' ? generationId : autoDetectedGenId ?? '';

  const visibleExtraGenIds = useMemo(
    () => extraGenerationIds.filter((id) => id && id !== effectivePrimaryGenId),
    [extraGenerationIds, effectivePrimaryGenId]
  );

  const availableExtraGenerations = useMemo(() => {
    const taken = new Set(visibleExtraGenIds);
    if (effectivePrimaryGenId) taken.add(effectivePrimaryGenId);
    return settings.generations.filter((g) => !taken.has(g.id));
  }, [settings.generations, visibleExtraGenIds, effectivePrimaryGenId]);

  const franchiseItems = useMemo<CollectionPickerItem[]>(() => {
    const byLower = new Map<string, string>();
    const add = (raw: string | null | undefined) => {
      const t = raw?.trim();
      if (t && !byLower.has(t.toLowerCase())) byLower.set(t.toLowerCase(), t);
    };
    games.forEach((g) => add(g.franchise));
    series.forEach((s) => { if (s.parent_series_id === null) add(s.name); });
    createdFranchises.forEach(add);
    if (franchise && franchise !== '__unchanged__') add(franchise);
    return Array.from(byLower.values()).sort(compareNamesAZ).map((name) => ({ id: name, label: name }));
  }, [games, series, createdFranchises, franchise]);

  const mainSeriesItems = useMemo<CollectionPickerItem[]>(
    () => series.filter((s) => s.parent_series_id === null).sort((a, b) => compareNamesAZ(a.name, b.name)).map((s) => ({ id: s.id, label: s.name })),
    [series]
  );

  const subSeriesItems = useMemo<CollectionPickerItem[]>(
    () => getDescendantSubSeriesItems(series, mainSeriesId),
    [series, mainSeriesId]
  );

  const selectedFranchiseLabel =
    franchise === '__unchanged__' ? 'Keep Unchanged (Mixed)' : franchise || 'None';
  const selectedMainLabel =
    mainSeriesId === '__unchanged__'
      ? 'Keep Unchanged (Mixed)'
      : (mainSeriesId && series.find((s) => s.id === mainSeriesId)?.name) || 'None / Standalone';
  const selectedSubLabel =
    (subSeriesId && series.find((s) => s.id === subSeriesId)?.name) || 'None (place in Main Collection)';

  useEffect(() => {
    if (saving || downloadingUrl || showMetaSearch || mediaSearchKind || urlPromptKind || openDropdown) {
      return;
    }
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== 'Enter' || e.shiftKey || e.defaultPrevented) return;
      const el = document.activeElement;
      if (el instanceof HTMLTextAreaElement || el instanceof HTMLButtonElement || el instanceof HTMLSelectElement) {
        return;
      }
      e.preventDefault();
      void handleSaveRef.current();
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [saving, downloadingUrl, showMetaSearch, mediaSearchKind, urlPromptKind, openDropdown]);

  if (targetGames.length === 0) return null;

  const canPickSub = Boolean(mainSeriesId && mainSeriesId !== '__unchanged__');
  const busy = saving || downloadingUrl;

  const selectFranchise = (name: string) => {
    setFranchise(name);
    markTouched('franchise');
    setFranchiseLock('locked');
    markTouched('franchiseLock');
    closeDropdowns();
  };

  const handleCreateFranchise = (rawName: string) => {
    const formatted = toSmartTitleCase(rawName);
    if (!formatted) return;
    setCreatedFranchises((prev) =>
      prev.some((f) => f.toLowerCase() === formatted.toLowerCase()) ? prev : [...prev, formatted]
    );
    selectFranchise(formatted);
  };

  const handleCreateSeries = async (name: string, parentId: string | null) => {
    const created = await createSeries(name, parentId);
    if (!created) return;
    if (parentId === null) {
      setMainSeriesId(created.id);
      setSubSeriesId('');
    } else {
      setSubSeriesId(created.id);
    }
    setPendingAppliedSeriesId(null);
    markTouched('series');
    setCollectionLock('locked');
    markTouched('seriesLock');
    closeDropdowns();
  };

  const handleSave = async () => {
    if (savingRef.current) return;
    savingRef.current = true;
    setSaving(true);
    try {
      if (isBulk) {
        const req: BulkUpdateGamesRequest = { game_ids: targetGames.map((g) => g.id) };
        if (isTouched('dev')) req.developer = formatIfEdited(developer, initials.dev, true);
        if (isTouched('pub')) req.publisher = formatIfEdited(publisher, initials.pub, true);
        if (isTouched('ctrl') && controllerSupport !== '__mixed__') req.controller_support = controllerSupport as ControllerSupport;
        if (isTouched('status') && completionStatus !== '__mixed__') req.completion_status = completionStatus as CompletionStatus;
        if (isTouched('edition') && editionTag !== '__mixed__') req.edition_tag = editionTag ? (editionTag as EditionTag) : null;
        if (isTouched('gen') && generationId !== '__mixed__') {
          req.generation_id = generationId || null;
          req.lock_generation = Boolean(generationId);
        }
        if (isTouched('extraGens') && (!bulkInit.extraGens.mixed || allowReplaceMixedExtraGens)) {
          const primaryForExclude =
            isTouched('gen') && generationId !== '__mixed__' && generationId
              ? generationId
              : !bulkInit.gen.mixed && bulkInit.gen.value ? bulkInit.gen.value : null;
          req.extra_generation_ids = Array.from(new Set(extraGenerationIds.filter((id) => id && id !== primaryForExclude)));
        }
        if (isTouched('franchise') && franchise !== '__unchanged__') {
          req.franchise = franchise.trim() ? toSmartTitleCase(franchise) : null;
        }
        if ((isTouched('franchiseLock') || (isTouched('franchise') && franchise !== '__unchanged__')) && franchiseLock !== 'mixed') {
          req.lock_franchise = franchiseLock === 'locked';
        }
        if (isTouched('series') && mainSeriesId !== '__unchanged__') req.series_id = subSeriesId || mainSeriesId || null;
        if ((isTouched('seriesLock') || (isTouched('series') && mainSeriesId !== '__unchanged__')) && collectionLock !== 'mixed') {
          req.lock_series = collectionLock === 'locked';
        }
        if (!(await bulkUpdateGames(req))) {
          setSaving(false);
          savingRef.current = false;
          return;
        }
        clearSelection();
        onClose();
        return;
      }

      if (!singleGame) {
        setSaving(false);
        savingRef.current = false;
        return;
      }

      const isManualGen = generationId !== '';
      const finalGenId = isManualGen ? generationId : autoDetectedGenId;
      const finalTitle = cleanTitleValue(formatIfEdited(title, initials.title, isTouched('title')) || singleGame.title);
      const finalSortTitle = cleanTitleValue(formatIfEdited(sortTitle, initials.sortTitle, isTouched('sortTitle'))) || finalTitle;

      let patchedAnySource = false;
      const dirtyIds = Array.from(dirtySourceLabelIdsRef.current);
      try {
        for (const src of singleGame.sources ?? []) {
          if (!dirtyIds.includes(src.id)) continue;
          const raw = sourceLabelDraftsRef.current[src.id] ?? '';
          const nextLabel = raw.trim() || null;
          if (nextLabel !== (src.edition_label?.trim() || null)) {
            await arcusApi.patchGameSource(src.id, { edition_label: nextLabel });
            patchedAnySource = true;
          }
          if ((sourceLabelDraftsRef.current[src.id] ?? '') === raw) dirtySourceLabelIdsRef.current.delete(src.id);
        }
      } catch (err) {
        pushToast(`Failed to update play menu label: ${String(err)}`, 'error');
        setSaving(false);
        savingRef.current = false;
        return;
      }
      if (patchedAnySource) await refreshLibrary();

      await updateGame({
        ...singleGame,
        title: finalTitle,
        sort_title: finalSortTitle,
        release_date: isTouched('releaseDate') ? releaseDate.trim() || null : singleGame.release_date ?? null,
        developer: formatIfEdited(developer, initials.dev, isTouched('dev')) || null,
        publisher: formatIfEdited(publisher, initials.pub, isTouched('pub')) || null,
        description: description.trim() || null,
        controller_support: controllerSupport as ControllerSupport,
        completion_status: completionStatus as CompletionStatus,
        edition_tag: editionTag ? (editionTag as EditionTag) : null,
        generation_id: finalGenId,
        is_generation_manual_override: isManualGen,
        extra_generation_ids: Array.from(new Set(extraGenerationIds.filter((id) => id && id !== finalGenId))),
        franchise: isTouched('franchise') ? (franchise.trim() ? toSmartTitleCase(franchise) : null) : singleGame.franchise ?? null,
        is_franchise_locked: isTouched('franchise') || isTouched('franchiseLock') ? franchiseLock === 'locked' : Boolean(singleGame.is_franchise_locked),
        series_id: subSeriesId || mainSeriesId || null,
        is_series_manual_override: isTouched('series') || isTouched('seriesLock') ? collectionLock === 'locked' : Boolean(singleGame.is_series_manual_override),
        poster_path: posterPath,
        hero_path: heroPath,
        logo_path: logoPath,
      });
      onClose();
    } catch {
      setSaving(false);
      savingRef.current = false;
    }
  };
  handleSaveRef.current = handleSave;

  const applyArtworkPath = (kind: SupportedArtworkKind, fullPath: string) => {
    if (kind === 'poster') setPosterPath(fullPath);
    if (kind === 'hero') setHeroPath(fullPath);
    if (kind === 'logo') setLogoPath(fullPath);
  };

  const handleLocalFile = async (kind: SupportedArtworkKind) => {
    if (!singleGame) return;
    try {
      const file = await arcusApi.pickFile(`Select ${kind} image`, ['png', 'jpg', 'jpeg', 'webp', 'gif', 'ico']);
      if (!file) return;
      const paths = await arcusApi.importArtworkLocal(singleGame.id, kind, file);
      applyArtworkPath(kind, paths.full_path);
      pushToast(`Selected local ${kind} image — save changes to apply`, 'info');
    } catch (err) {
      pushToast(`Local image import failed: ${String(err)}`, 'error');
    }
  };

  const handleApplyUrl = async () => {
    if (!singleGame || !urlPromptKind || !urlInput.trim() || downloadingUrl) return;
    setDownloadingUrl(true);
    try {
      const paths = await arcusApi.importArtworkUrl(singleGame.id, urlPromptKind, urlInput.trim());
      applyArtworkPath(urlPromptKind, paths.full_path);
      pushToast(`Selected ${urlPromptKind} from URL — save changes to apply`, 'info');
      setUrlPromptKind(null);
      setUrlInput('');
    } catch (err) {
      pushToast(`URL import failed: ${String(err)}`, 'error');
    } finally {
      setDownloadingUrl(false);
    }
  };

  const primaryLauncher = (singleGame?.sources?.find((s) => s.is_default) ?? singleGame?.sources?.[0])?.launcher_type ?? 'custom';
  const initialMetaSource = settings.source_metadata_routes[primaryLauncher]?.primary ?? 'igdb';
  const steamAppId = singleGame?.sources?.find((s) => s.launcher_type === 'steam')?.external_app_id ?? null;

  return (
    <>
      <ModalShell
        onClose={onClose}
        maxWidthClass="max-w-[min(920px,92vw)]"
        heightClass="h-[min(720px,88vh)]"
        maxHeightClass=""
        bodyClassName="flex min-h-0 flex-1 overflow-hidden"
        footerClassName="justify-between"
        canClose={!busy}
        disableEscape={Boolean(showMetaSearch || mediaSearchKind)}
        onEscape={() => {
          if (urlPromptKind) {
            setUrlPromptKind(null);
            setUrlInput('');
          } else {
            onClose();
          }
        }}
        title={
          <span className="flex items-center gap-2 truncate">
            <span className="truncate">
              {isBulk ? `Edit ${targetGames.length} Games` : `Edit Game — ${singleGame?.title}`}
            </span>
            {isBulk && (
              <span className="shrink-0 rounded-none border border-[#06C8C8]/35 bg-[#06C8C8]/14 px-2 py-0.5 text-[10px] font-semibold text-[#2DD4BF]">
                Bulk Mode
              </span>
            )}
          </span>
        }
        footer={
          <>
            <button
              type="button"
              disabled={busy}
              onClick={() => {
                onClose();
                requestRemoveGames(targetGames.map((g) => g.id));
              }}
              className="flex items-center gap-1.5 rounded-none border border-rose-500/30 bg-rose-500/10 px-3 py-1 text-[12px] font-medium text-rose-300 hover:bg-rose-500/20 disabled:cursor-not-allowed disabled:opacity-50"
            >
              <Trash2 className="h-3.5 w-3.5" />
              Remove
            </button>
            <div className="flex items-center gap-2">
              <button
                type="button"
                disabled={busy}
                onClick={onClose}
                className="rounded-none border border-white/10 bg-[#1A202E] px-3 py-1 text-[12px] font-medium text-slate-200 hover:bg-[#232B3D] disabled:cursor-not-allowed disabled:opacity-50"
              >
                Cancel
              </button>
              <button
                type="button"
                disabled={busy}
                onClick={() => void handleSave()}
                className="rounded-none bg-[#06C8C8] px-3 py-1 text-[12px] font-semibold text-[#081214] shadow-[0_0_14px_rgba(6,200,200,0.3)] hover:bg-[#1ADADA] disabled:cursor-not-allowed disabled:opacity-50"
              >
                {saving ? 'Saving...' : isBulk ? `Apply to ${targetGames.length} Games` : 'Save Changes'}
              </button>
            </div>
          </>
        }
      >
        <nav className="w-44 shrink-0 space-y-0.5 border-r border-white/[0.06] bg-[#131722] p-2">
          {TABS.map((item) => {
            const disabled = (item.singleOnly && isBulk) || busy;
            return (
              <button
                key={item.id}
                type="button"
                disabled={disabled}
                onClick={() => {
                  if (disabled) return;
                  if (item.id !== tab) {
                    setUrlPromptKind(null);
                    setUrlInput('');
                  }
                  setTab(item.id);
                }}
                title={item.singleOnly && isBulk ? 'Unavailable in multi-game edit' : undefined}
                className={`relative flex w-full items-center justify-between rounded-none px-2.5 py-1.5 text-left text-[12px] font-medium transition-colors ${
                  disabled
                    ? 'cursor-not-allowed text-slate-600'
                    : tab === item.id
                    ? 'bg-[#06C8C8]/14 text-[#2DD4BF]'
                    : 'text-slate-300 hover:bg-white/5 hover:text-white'
                }`}
              >
                <span className="flex items-center gap-2">
                  {tab === item.id && !(item.singleOnly && isBulk) && (
                    <span className="absolute top-1.5 bottom-1.5 left-0 w-[3px] rounded-none bg-[#06C8C8]" />
                  )}
                  <span className="truncate">{item.label}</span>
                </span>
                {item.singleOnly && isBulk && <Lock className="h-3 w-3 shrink-0 opacity-60" />}
              </button>
            );
          })}
          {isBulk && (
            <p className="mt-2.5 px-2 text-[10px] leading-relaxed text-slate-500">
              Metadata &amp; Sources are locked during multi-game edit so individual posters and paths are never overwritten.
            </p>
          )}
        </nav>

        <div aria-busy={saving} className={`flex-1 overflow-y-auto p-4 ${saving ? 'pointer-events-none opacity-75' : ''}`}>
          {tab === 'general' && (
            <DetailsTab
              isBulk={isBulk}
              singleGame={singleGame}
              onOpenMetaSearch={() => setShowMetaSearch(true)}
              isTouched={isTouched}
              markTouched={markTouched}
              initials={initials}
              bulkMixed={{
                dev: bulkInit.dev.mixed,
                pub: bulkInit.pub.mixed,
                ctrl: bulkInit.ctrl.mixed,
                status: bulkInit.status.mixed,
                gen: bulkInit.gen.mixed,
                edition: bulkInit.edition.mixed,
                extraGens: bulkInit.extraGens.mixed,
              }}
              title={title}
              setTitle={setTitle}
              sortTitle={sortTitle}
              setSortTitle={setSortTitle}
              releaseDate={releaseDate}
              setReleaseDate={setReleaseDate}
              developer={developer}
              setDeveloper={setDeveloper}
              publisher={publisher}
              setPublisher={setPublisher}
              franchise={franchise}
              setFranchise={setFranchise}
              franchiseLock={franchiseLock}
              setFranchiseLock={setFranchiseLock}
              franchiseLockInit={bulkInit.franchiseLock}
              franchiseLockRef={franchiseLockRef}
              franchiseTriggerRef={franchiseTriggerRef}
              openDropdown={openDropdown}
              toggleDropdown={toggleDropdown}
              closeDropdowns={closeDropdowns}
              selectedFranchiseLabel={selectedFranchiseLabel}
              franchiseItems={franchiseItems}
              onSelectFranchise={selectFranchise}
              onCreateFranchise={handleCreateFranchise}
              controllerSupport={controllerSupport}
              setControllerSupport={setControllerSupport}
              completionStatus={completionStatus}
              setCompletionStatus={setCompletionStatus}
              generationId={generationId}
              setGenerationId={setGenerationId}
              autoDetectedGenLabel={autoDetectedGenLabel}
              generations={settings.generations}
              editionTag={editionTag}
              setEditionTag={setEditionTag}
              allowReplaceMixedExtraGens={allowReplaceMixedExtraGens}
              setAllowReplaceMixedExtraGens={setAllowReplaceMixedExtraGens}
              setExtraGenerationIds={setExtraGenerationIds}
              visibleExtraGenIds={visibleExtraGenIds}
              availableExtraGenerations={availableExtraGenerations}
              onAddExtraGeneration={(genId) => {
                if (!genId) return;
                markTouched('extraGens');
                setExtraGenerationIds((prev) => (prev.includes(genId) ? prev : [...prev, genId]));
              }}
              onRemoveExtraGeneration={(genId) => {
                markTouched('extraGens');
                setExtraGenerationIds((prev) => prev.filter((id) => id !== genId));
              }}
              description={description}
              setDescription={setDescription}
            />
          )}

          {tab === 'collection' && (
            <CollectionTab
              isBulk={isBulk}
              collectionLock={collectionLock}
              seriesLockInit={bulkInit.seriesLock}
              collectionLockRef={collectionLockRef}
              setCollectionLock={setCollectionLock}
              markTouched={markTouched}
              setPendingAppliedSeriesId={setPendingAppliedSeriesId}
              mainSeriesId={mainSeriesId}
              setMainSeriesId={setMainSeriesId}
              mainTriggerRef={mainTriggerRef}
              selectedMainLabel={selectedMainLabel}
              mainSeriesItems={mainSeriesItems}
              onCreateMainSeries={(name) => void handleCreateSeries(name, null)}
              subSeriesId={subSeriesId}
              setSubSeriesId={setSubSeriesId}
              canPickSub={canPickSub}
              subTriggerRef={subTriggerRef}
              selectedSubLabel={selectedSubLabel}
              subSeriesItems={subSeriesItems}
              onCreateSubSeries={(name) => {
                if (canPickSub) void handleCreateSeries(name, mainSeriesId);
              }}
              openDropdown={openDropdown}
              toggleDropdown={toggleDropdown}
              closeDropdowns={closeDropdowns}
            />
          )}

          {tab === 'artwork' && !isBulk && singleGame && (
            <MediaTab
              saving={saving}
              downloadingUrl={downloadingUrl}
              urlPromptKind={urlPromptKind}
              urlInput={urlInput}
              setUrlInput={setUrlInput}
              setUrlPromptKind={setUrlPromptKind}
              openUrlPrompt={(kind) => {
                if (urlPromptKind !== kind) setUrlInput('');
                setUrlPromptKind(kind);
              }}
              handleApplyUrl={handleApplyUrl}
              handleLocalFile={handleLocalFile}
              setMediaSearchKind={setMediaSearchKind}
              posterPath={posterPath}
              setPosterPath={setPosterPath}
              heroPath={heroPath}
              setHeroPath={setHeroPath}
              logoPath={logoPath}
              setLogoPath={setLogoPath}
            />
          )}

          {tab === 'sources' && !isBulk && singleGame && (
            <SourcesTab
              singleGame={singleGame}
              emulators={emulators}
              updatingSourceIds={updatingSourceIds}
              setUpdatingSourceIds={setUpdatingSourceIds}
              splittingSourceId={splittingSourceId}
              setSplittingSourceId={setSplittingSourceId}
              splittingSourceIdRef={splittingSourceIdRef}
              dirtySourceLabelIdsRef={dirtySourceLabelIdsRef}
              sourceLabelDrafts={sourceLabelDrafts}
              setSourceLabelDrafts={setSourceLabelDrafts}
              sourceLabelDraftsRef={sourceLabelDraftsRef}
              splitGameSource={splitGameSource}
              refreshLibrary={refreshLibrary}
              pushToast={pushToast}
            />
          )}
        </div>
      </ModalShell>

      {showMetaSearch && singleGame && (
        <MetadataSearchModal
          gameId={singleGame.id}
          initialTitle={title.trim() || singleGame.title}
          initialSource={initialMetaSource}
          onApplied={(updated: Game, appliedFields: string[]) => {
            const has = (f: string) => appliedFields.includes(f);
            if (has('title')) {
              setTitle(updated.title);
              setInitials((prev) => ({ ...prev, title: updated.title }));
              markTouched('title', false);
            }
            if (has('sort_title')) {
              setSortTitle(updated.sort_title);
              setInitials((prev) => ({ ...prev, sortTitle: updated.sort_title }));
              markTouched('sortTitle', false);
            }
            if (has('release_date')) {
              setReleaseDate(normalizeDateInputValue(updated.release_date));
              markTouched('releaseDate', false);
            }
            if (has('developer')) {
              setDeveloper(updated.developer ?? '');
              setInitials((prev) => ({ ...prev, dev: updated.developer ?? '' }));
              markTouched('dev', false);
            }
            if (has('publisher')) {
              setPublisher(updated.publisher ?? '');
              setInitials((prev) => ({ ...prev, pub: updated.publisher ?? '' }));
              markTouched('pub', false);
            }
            if (has('description')) setDescription(updated.description ?? '');
            if (has('controller_support')) setControllerSupport(updated.controller_support);
            if (has('franchise')) {
              setFranchise(updated.franchise ?? '');
              setFranchiseLock(updated.is_franchise_locked ? 'locked' : 'unlocked');
              markTouched('franchise', false);
              markTouched('franchiseLock', false);
            }
            if (has('series_id')) {
              if (updated.series_id) {
                const nextObj = seriesById.get(updated.series_id);
                if (nextObj) {
                  const rootId = findRootSeriesId(nextObj.id, seriesById);
                  setMainSeriesId(rootId);
                  setSubSeriesId(nextObj.id !== rootId ? nextObj.id : '');
                  setPendingAppliedSeriesId(null);
                } else {
                  setMainSeriesId(updated.series_id);
                  setSubSeriesId('');
                  setPendingAppliedSeriesId(updated.series_id);
                }
              } else {
                setMainSeriesId('');
                setSubSeriesId('');
                setPendingAppliedSeriesId(null);
              }
              setCollectionLock(updated.is_series_manual_override ? 'locked' : 'unlocked');
              markTouched('series', false);
              markTouched('seriesLock', false);
            }
            if ((has('generation_id') || has('release_date')) && !updated.is_generation_manual_override) {
              setGenerationId('');
              markTouched('gen', false);
            }
            if (has('edition_tag')) setEditionTag(updated.edition_tag ?? '');
            if (has('poster')) setPosterPath(updated.poster_path);
            if (has('hero')) setHeroPath(updated.hero_path);
            if (has('logo')) setLogoPath(updated.logo_path);
          }}
          onClose={() => setShowMetaSearch(false)}
        />
      )}

      {mediaSearchKind && singleGame && (
        <MediaSearchModal
          gameId={singleGame.id}
          gameTitle={title.trim() || singleGame.title}
          steamAppId={steamAppId}
          kind={mediaSearchKind}
          onSelected={(paths) => applyArtworkPath(mediaSearchKind, paths.full_path)}
          onClose={() => setMediaSearchKind(null)}
        />
      )}
    </>
  );
}
