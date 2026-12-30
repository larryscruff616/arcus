import {
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import {
  Lock,
  Trash2,
  X,
} from 'lucide-react';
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
import { MediaSearchModal, MetadataSearchModal } from './MetadataSearchModal';
import type { CollectionPickerItem } from './edit-game/PortalDropdown';
import {
  findRootSeriesId,
  getDescendantSubSeriesItems,
  normalizeDateInputValue,
} from './edit-game/seriesHelpers';
import {
  CollectionTab,
  DetailsTab,
  type TriLock,
} from './edit-game/DetailsTab';
import { MediaTab, type SupportedArtworkKind } from './edit-game/MediaTab';
import { SourcesTab } from './edit-game/SourcesTab';

type ModalTab = 'general' | 'collection' | 'artwork' | 'sources';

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
    if (resolvedSingleId) {
      const single = games.find((g) => g.id === resolvedSingleId);
      return single ? [single] : [];
    }
    return [];
  }, [isBulk, gameIds, resolvedSingleId, games]);

  useEffect(() => {
    if (targetGames.length === 0) {
      onClose();
    }
  }, [targetGames.length, onClose]);

  const singleGame = !isBulk ? targetGames[0] : undefined;

  const [tab, setTab] = useState<ModalTab>('general');
  const [saving, setSaving] = useState(false);
  const savingRef = useRef(false);

  // Shared value helpers for bulk mode
  const sharedString = (getter: (g: (typeof targetGames)[number]) => string | null | undefined) => {
    if (targetGames.length === 0) return { mixed: false, value: '' };
    const first = getter(targetGames[0]) ?? '';
    const allSame = targetGames.every((g) => (getter(g) ?? '') === first);
    return { mixed: !allSame, value: allSame ? first : '' };
  };

  const sharedLock = (getter: (g: (typeof targetGames)[number]) => boolean | undefined): TriLock => {
    if (targetGames.length === 0) return 'unlocked';
    const first = Boolean(getter(targetGames[0]));
    const allSame = targetGames.every((g) => Boolean(getter(g)) === first);
    if (!allSame) return 'mixed';
    return first ? 'locked' : 'unlocked';
  };

  const devInit = useMemo(() => sharedString((g) => g.developer), [targetGames]);
  const pubInit = useMemo(() => sharedString((g) => g.publisher), [targetGames]);
  const ctrlInit = useMemo(() => sharedString((g) => g.controller_support), [targetGames]);
  const statusInit = useMemo(() => sharedString((g) => g.completion_status), [targetGames]);
  const genInit = useMemo(() => sharedString((g) => g.generation_id), [targetGames]);
  const editionInit = useMemo(() => sharedString((g) => g.edition_tag), [targetGames]);
  const franchiseInit = useMemo(() => sharedString((g) => g.franchise), [targetGames]);
  const franchiseLockInit = useMemo(
    () => sharedLock((g) => g.is_franchise_locked),
    [targetGames]
  );
  const seriesLockInit = useMemo(
    () => sharedLock((g) => g.is_series_manual_override),
    [targetGames]
  );
  const extraGensInit = useMemo(() => {
    if (targetGames.length === 0) return { mixed: false, values: [] as string[] };
    const normalize = (ids: string[] | undefined) =>
      Array.from(new Set((ids ?? []).filter(Boolean))).sort();
    const first = normalize(targetGames[0].extra_generation_ids);
    const firstKey = first.join('|');
    const allSame = targetGames.every((g) => normalize(g.extra_generation_ids).join('|') === firstKey);
    return { mixed: !allSame, values: allSame ? first : [] };
  }, [targetGames]);

  // Initial values for dirty/smart-title-case checks (Issue #21)
  const [initialTitle, setInitialTitle] = useState(singleGame?.title ?? '');
  const [initialSortTitle, setInitialSortTitle] = useState(singleGame?.sort_title ?? '');
  const [initialDev, setInitialDev] = useState(isBulk ? devInit.value : singleGame?.developer ?? '');
  const [initialPub, setInitialPub] = useState(isBulk ? pubInit.value : singleGame?.publisher ?? '');

  // Single-game fields
  const [title, setTitle] = useState(singleGame?.title ?? '');
  const [sortTitle, setSortTitle] = useState(singleGame?.sort_title ?? '');
  const [releaseDate, setReleaseDate] = useState(() =>
    normalizeDateInputValue(singleGame?.release_date)
  );
  const [touchedReleaseDate, setTouchedReleaseDate] = useState(false);
  const [description, setDescription] = useState(singleGame?.description ?? '');
  const [posterPath, setPosterPath] = useState<string | null>(singleGame?.poster_path ?? null);
  const [heroPath, setHeroPath] = useState<string | null>(singleGame?.hero_path ?? null);
  const [logoPath, setLogoPath] = useState<string | null>(singleGame?.logo_path ?? null);

  // Shared/Bulk fields
  const [developer, setDeveloper] = useState(isBulk ? devInit.value : singleGame?.developer ?? '');
  const [publisher, setPublisher] = useState(isBulk ? pubInit.value : singleGame?.publisher ?? '');
  const [controllerSupport, setControllerSupport] = useState<string>(
    isBulk ? (ctrlInit.mixed ? '__mixed__' : ctrlInit.value) : singleGame?.controller_support ?? 'km_only'
  );
  const [completionStatus, setCompletionStatus] = useState<string>(
    isBulk ? (statusInit.mixed ? '__mixed__' : statusInit.value) : singleGame?.completion_status ?? 'unplayed'
  );
  const [editionTag, setEditionTag] = useState<string>(
    isBulk ? (editionInit.mixed ? '__mixed__' : editionInit.value) : singleGame?.edition_tag ?? ''
  );
  const [generationId, setGenerationId] = useState<string>(
    isBulk
      ? genInit.mixed
        ? '__mixed__'
        : genInit.value
      : singleGame?.is_generation_manual_override
      ? singleGame.generation_id ?? ''
      : ''
  );
  const [extraGenerationIds, setExtraGenerationIds] = useState<string[]>(
    isBulk
      ? extraGensInit.values
      : Array.from(new Set((singleGame?.extra_generation_ids ?? []).filter(Boolean)))
  );
  const [franchise, setFranchise] = useState<string>(
    isBulk
      ? franchiseInit.mixed
        ? '__unchanged__'
        : franchiseInit.value
      : singleGame?.franchise ?? ''
  );
  const [franchiseLock, setFranchiseLock] = useState<TriLock>(
    isBulk ? franchiseLockInit : singleGame?.is_franchise_locked ? 'locked' : 'unlocked'
  );
  const [createdFranchises, setCreatedFranchises] = useState<string[]>([]);

  // Track which fields were touched so untouched fields are never overwritten
  const [touchedTitle, setTouchedTitle] = useState(false);
  const [touchedSortTitle, setTouchedSortTitle] = useState(false);
  const [touchedDev, setTouchedDev] = useState(false);
  const [touchedPub, setTouchedPub] = useState(false);
  const [touchedCtrl, setTouchedCtrl] = useState(false);
  const [touchedStatus, setTouchedStatus] = useState(false);
  const [touchedEdition, setTouchedEdition] = useState(false);
  const [touchedGen, setTouchedGen] = useState(false);
  const [touchedExtraGens, setTouchedExtraGens] = useState(false);
  const [touchedFranchise, setTouchedFranchise] = useState(false);
  const [touchedFranchiseLock, setTouchedFranchiseLock] = useState(false);
  const [touchedSeries, setTouchedSeries] = useState(false);
  const [touchedSeriesLock, setTouchedSeriesLock] = useState(false);

  // Collection state
  const seriesById = useMemo(() => new Map(series.map((s) => [s.id, s])), [series]);
  const currentSeriesObj = singleGame?.series_id
    ? seriesById.get(singleGame.series_id) ?? null
    : null;
  const initialRootId = currentSeriesObj
    ? findRootSeriesId(currentSeriesObj.id, seriesById)
    : '';
  const initialMainId = currentSeriesObj ? initialRootId : '';
  const initialSubId =
    currentSeriesObj && currentSeriesObj.id !== initialRootId
      ? currentSeriesObj.id
      : '';

  const [mainSeriesId, setMainSeriesId] = useState(isBulk ? '__unchanged__' : initialMainId);
  const [subSeriesId, setSubSeriesId] = useState(isBulk ? '' : initialSubId);
  const [collectionLock, setCollectionLock] = useState<TriLock>(
    isBulk ? seriesLockInit : singleGame?.is_series_manual_override ? 'locked' : 'unlocked'
  );

  // Indeterminate checkbox refs for bulk tri-state locks
  const franchiseLockRef = useRef<HTMLInputElement | null>(null);
  const collectionLockRef = useRef<HTMLInputElement | null>(null);

  // Obsidian picker dropdown popover state (Franchise, Main Collection, Sub-Collection)
  const [franchiseDropdownOpen, setFranchiseDropdownOpen] = useState(false);
  const franchiseTriggerRef = useRef<HTMLButtonElement | null>(null);

  const [mainDropdownOpen, setMainDropdownOpen] = useState(false);
  const mainTriggerRef = useRef<HTMLButtonElement | null>(null);

  const [subDropdownOpen, setSubDropdownOpen] = useState(false);
  const subTriggerRef = useRef<HTMLButtonElement | null>(null);

  const handleSaveRef = useRef<() => Promise<void>>(async () => {});

  // Metadata & media search modals and inline URL prompt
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
  const [sourceLabelDrafts, setSourceLabelDrafts] = useState<Record<string, string>>(() => {
    const init: Record<string, string> = {};
    for (const src of singleGame?.sources ?? []) {
      init[src.id] = src.edition_label ?? '';
    }
    return init;
  });
  const sourceLabelDraftsRef = useRef(sourceLabelDrafts);
  sourceLabelDraftsRef.current = sourceLabelDrafts;

  useEffect(() => {
    const dirty = dirtySourceLabelIdsRef.current;
    const activeIds = new Set((singleGame?.sources ?? []).map((s) => s.id));
    for (const id of Array.from(dirty)) {
      if (!activeIds.has(id)) dirty.delete(id);
    }
    setSourceLabelDrafts((prev) => {
      const next: Record<string, string> = {};
      for (const src of singleGame?.sources ?? []) {
        next[src.id] = dirty.has(src.id)
          ? prev[src.id] ?? src.edition_label ?? ''
          : src.edition_label ?? '';
      }
      return next;
    });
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
    if (franchiseLockRef.current) {
      franchiseLockRef.current.indeterminate = franchiseLock === 'mixed';
    }
  }, [franchiseLock, tab]);

  useEffect(() => {
    if (collectionLockRef.current) {
      collectionLockRef.current.indeterminate = collectionLock === 'mixed';
    }
  }, [collectionLock, tab]);

  const autoDetectedGenId = useMemo(() => {
    if (!singleGame) return null;
    return computeGameGeneration(
      {
        ...singleGame,
        release_date: touchedReleaseDate
          ? releaseDate.trim() || null
          : singleGame.release_date ?? null,
        generation_id: null,
        is_generation_manual_override: false,
      },
      settings.generations
    );
  }, [singleGame, releaseDate, touchedReleaseDate, settings.generations]);

  const autoDetectedGenLabel = useMemo(() => {
    if (!autoDetectedGenId) return 'None';
    return settings.generations.find((r) => r.id === autoDetectedGenId)?.name ?? autoDetectedGenId;
  }, [autoDetectedGenId, settings.generations]);

  const effectivePrimaryGenId = useMemo(() => {
    if (isBulk) {
      return generationId && generationId !== '__mixed__' ? generationId : '';
    }
    return generationId !== '' ? generationId : autoDetectedGenId ?? '';
  }, [isBulk, generationId, autoDetectedGenId]);

  const visibleExtraGenIds = useMemo(() => {
    return extraGenerationIds.filter((id) => id && id !== effectivePrimaryGenId);
  }, [extraGenerationIds, effectivePrimaryGenId]);

  const availableExtraGenerations = useMemo(() => {
    const taken = new Set(visibleExtraGenIds);
    if (effectivePrimaryGenId) taken.add(effectivePrimaryGenId);
    return settings.generations.filter((g) => !taken.has(g.id));
  }, [settings.generations, visibleExtraGenIds, effectivePrimaryGenId]);

  const franchiseItems = useMemo<CollectionPickerItem[]>(() => {
    const byLower = new Map<string, string>();
    const addCandidate = (raw: string | null | undefined) => {
      const trimmed = raw?.trim();
      if (!trimmed) return;
      const key = trimmed.toLowerCase();
      if (!byLower.has(key)) {
        byLower.set(key, trimmed);
      }
    };
    for (const g of games) addCandidate(g.franchise);
    for (const s of series) {
      if (s.parent_series_id === null) addCandidate(s.name);
    }
    for (const name of createdFranchises) addCandidate(name);
    if (franchise && franchise !== '__unchanged__') addCandidate(franchise);

    return Array.from(byLower.values())
      .sort((a, b) => compareNamesAZ(a, b))
      .map((name) => ({ id: name, label: name }));
  }, [games, series, createdFranchises, franchise]);

  const mainSeriesItems = useMemo<CollectionPickerItem[]>(() => {
    return series
      .filter((s) => s.parent_series_id === null)
      .sort((a, b) => compareNamesAZ(a.name, b.name))
      .map((s) => ({ id: s.id, label: s.name }));
  }, [series]);

  const subSeriesItems = useMemo<CollectionPickerItem[]>(
    () => getDescendantSubSeriesItems(series, mainSeriesId),
    [series, mainSeriesId]
  );

  const selectedFranchiseLabel = useMemo(() => {
    if (franchise === '__unchanged__') return 'Keep Unchanged (Mixed)';
    if (!franchise) return 'None';
    return franchise;
  }, [franchise]);

  const selectedMainLabel = useMemo(() => {
    if (mainSeriesId === '__unchanged__') return 'Keep Unchanged (Mixed)';
    if (!mainSeriesId) return 'None / Standalone';
    return series.find((s) => s.id === mainSeriesId)?.name ?? 'None / Standalone';
  }, [mainSeriesId, series]);

  const selectedSubLabel = useMemo(() => {
    if (!subSeriesId) return 'None (place in Main Collection)';
    return series.find((s) => s.id === subSeriesId)?.name ?? 'None (place in Main Collection)';
  }, [subSeriesId, series]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || e.defaultPrevented) return;
      if (showMetaSearch || mediaSearchKind) return;
      if (saving || downloadingUrl) {
        e.preventDefault();
        e.stopPropagation();
        return;
      }
      if (urlPromptKind) {
        e.preventDefault();
        e.stopPropagation();
        setUrlPromptKind(null);
        setUrlInput('');
        return;
      }
      if (franchiseDropdownOpen) {
        e.preventDefault();
        e.stopPropagation();
        setFranchiseDropdownOpen(false);
        return;
      }
      if (mainDropdownOpen) {
        e.preventDefault();
        e.stopPropagation();
        setMainDropdownOpen(false);
        return;
      }
      if (subDropdownOpen) {
        e.preventDefault();
        e.stopPropagation();
        setSubDropdownOpen(false);
        return;
      }
      e.preventDefault();
      e.stopPropagation();
      onClose();
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [
    onClose,
    saving,
    downloadingUrl,
    franchiseDropdownOpen,
    mainDropdownOpen,
    subDropdownOpen,
    showMetaSearch,
    mediaSearchKind,
    urlPromptKind,
  ]);

  useEffect(() => {
    const anyDropdownOpen =
      franchiseDropdownOpen || mainDropdownOpen || subDropdownOpen;
    if (
      saving ||
      downloadingUrl ||
      showMetaSearch ||
      mediaSearchKind ||
      urlPromptKind ||
      anyDropdownOpen
    )
      return;

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== 'Enter' || e.shiftKey || e.defaultPrevented) return;
      const active = document.activeElement;
      if (
        active instanceof HTMLTextAreaElement ||
        active instanceof HTMLButtonElement ||
        active instanceof HTMLSelectElement
      ) {
        return;
      }
      e.preventDefault();
      void handleSaveRef.current();
    };

    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [
    saving,
    downloadingUrl,
    showMetaSearch,
    mediaSearchKind,
    urlPromptKind,
    franchiseDropdownOpen,
    mainDropdownOpen,
    subDropdownOpen,
  ]);

  if (targetGames.length === 0) return null;

  const canPickSub = Boolean(mainSeriesId && mainSeriesId !== '__unchanged__');

  const formatIfEdited = (raw: string, initial: string, touched: boolean): string => {
    const trimmed = raw.trim();
    if (!trimmed) return '';
    if (!touched || trimmed === initial.trim()) return trimmed;
    return toSmartTitleCase(trimmed);
  };

  const handleToggleFranchiseDropdown = () => {
    if (!franchiseDropdownOpen) {
      setMainDropdownOpen(false);
      setSubDropdownOpen(false);
    }
    setFranchiseDropdownOpen((open) => !open);
  };

  const handleToggleMainDropdown = () => {
    if (!mainDropdownOpen) {
      setFranchiseDropdownOpen(false);
      setSubDropdownOpen(false);
    }
    setMainDropdownOpen((open) => !open);
  };

  const handleToggleSubDropdown = () => {
    if (!canPickSub) return;
    if (!subDropdownOpen) {
      setFranchiseDropdownOpen(false);
      setMainDropdownOpen(false);
    }
    setSubDropdownOpen((open) => !open);
  };

  const handleSelectFranchise = (name: string) => {
    setFranchise(name);
    setTouchedFranchise(true);
    setFranchiseLock('locked');
    setTouchedFranchiseLock(true);
    setFranchiseDropdownOpen(false);
  };

  const handleCreateFranchise = (rawName: string) => {
    const formatted = toSmartTitleCase(rawName);
    if (!formatted) return;
    setCreatedFranchises((prev) =>
      prev.some((f) => f.toLowerCase() === formatted.toLowerCase()) ? prev : [...prev, formatted]
    );
    setFranchise(formatted);
    setTouchedFranchise(true);
    setFranchiseLock('locked');
    setTouchedFranchiseLock(true);
    setFranchiseDropdownOpen(false);
  };

  const handleAddExtraGeneration = (genId: string) => {
    if (!genId) return;
    setTouchedExtraGens(true);
    setExtraGenerationIds((prev) => (prev.includes(genId) ? prev : [...prev, genId]));
  };

  const handleRemoveExtraGeneration = (genId: string) => {
    setTouchedExtraGens(true);
    setExtraGenerationIds((prev) => prev.filter((id) => id !== genId));
  };

  const handleCreateMainSeries = async (name: string) => {
    const created = await createSeries(name, null);
    if (created) {
      setMainSeriesId(created.id);
      setSubSeriesId('');
      setPendingAppliedSeriesId(null);
      setTouchedSeries(true);
      setCollectionLock('locked');
      setTouchedSeriesLock(true);
      setMainDropdownOpen(false);
    }
  };

  const handleCreateSubSeries = async (name: string) => {
    if (!canPickSub) return;
    const created = await createSeries(name, mainSeriesId);
    if (created) {
      setSubSeriesId(created.id);
      setPendingAppliedSeriesId(null);
      setTouchedSeries(true);
      setCollectionLock('locked');
      setTouchedSeriesLock(true);
      setSubDropdownOpen(false);
    }
  };

  const handleSave = async () => {
    if (savingRef.current) return;
    savingRef.current = true;
    setSaving(true);
    try {
      if (isBulk) {
        const req: BulkUpdateGamesRequest = {
          game_ids: targetGames.map((g) => g.id),
        };
        if (touchedDev) req.developer = formatIfEdited(developer, initialDev, touchedDev);
        if (touchedPub) req.publisher = formatIfEdited(publisher, initialPub, touchedPub);
        if (touchedCtrl && controllerSupport !== '__mixed__') {
          req.controller_support = controllerSupport as ControllerSupport;
        }
        if (touchedStatus && completionStatus !== '__mixed__') {
          req.completion_status = completionStatus as CompletionStatus;
        }
        if (touchedEdition && editionTag !== '__mixed__') {
          req.edition_tag = editionTag ? (editionTag as EditionTag) : null;
        }
        if (touchedGen && generationId !== '__mixed__') {
          req.generation_id = generationId || null;
          req.lock_generation = Boolean(generationId);
        }
        if (touchedExtraGens && (!extraGensInit.mixed || allowReplaceMixedExtraGens)) {
          const primaryForExclude =
            touchedGen && generationId !== '__mixed__' && generationId
              ? generationId
              : !genInit.mixed && genInit.value
              ? genInit.value
              : null;
          req.extra_generation_ids = Array.from(
            new Set(extraGenerationIds.filter((id) => id && id !== primaryForExclude))
          );
        }
        if (touchedFranchise && franchise !== '__unchanged__') {
          req.franchise = franchise.trim() ? toSmartTitleCase(franchise) : null;
        }
        if (
          (touchedFranchiseLock || (touchedFranchise && franchise !== '__unchanged__')) &&
          franchiseLock !== 'mixed'
        ) {
          req.lock_franchise = franchiseLock === 'locked';
        }
        if (touchedSeries && mainSeriesId !== '__unchanged__') {
          req.series_id = subSeriesId || mainSeriesId || null;
        }
        if (
          (touchedSeriesLock || (touchedSeries && mainSeriesId !== '__unchanged__')) &&
          collectionLock !== 'mixed'
        ) {
          req.lock_series = collectionLock === 'locked';
        }
        const ok = await bulkUpdateGames(req);
        if (!ok) {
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
      const finalSeriesId = subSeriesId || mainSeriesId || null;
      const isManualGen = generationId !== '';
      const finalGenId = isManualGen ? generationId : autoDetectedGenId;
      const cleanTitleValue = (raw: string): string => {
        const trimmed = raw.trim();
        if (!trimmed) return '';
        const cleaned = stripTrademarkSymbols(trimmed).replace(/\s+:/g, ':').trim();
        return cleaned || trimmed;
      };
      const finalTitle = cleanTitleValue(
        formatIfEdited(title, initialTitle, touchedTitle) || singleGame.title
      );
      const finalSortTitle =
        cleanTitleValue(formatIfEdited(sortTitle, initialSortTitle, touchedSortTitle)) ||
        finalTitle;
      const finalDev = formatIfEdited(developer, initialDev, touchedDev) || null;
      const finalPub = formatIfEdited(publisher, initialPub, touchedPub) || null;
      const finalFranchise = touchedFranchise
        ? franchise.trim()
          ? toSmartTitleCase(franchise)
          : null
        : singleGame.franchise ?? null;
      const finalFranchiseLocked =
        touchedFranchise || touchedFranchiseLock
          ? franchiseLock === 'locked'
          : Boolean(singleGame.is_franchise_locked);
      const finalSeriesLocked =
        touchedSeries || touchedSeriesLock
          ? collectionLock === 'locked'
          : Boolean(singleGame.is_series_manual_override);
      const finalExtraGenIds = Array.from(
        new Set(extraGenerationIds.filter((id) => id && id !== finalGenId))
      );

      let patchedAnySource = false;
      const dirtyIds = Array.from(dirtySourceLabelIdsRef.current);
      try {
        for (const src of singleGame.sources ?? []) {
          if (!dirtyIds.includes(src.id)) continue;
          const raw = sourceLabelDraftsRef.current[src.id] ?? '';
          const nextLabel = raw.trim() || null;
          const curLabel = src.edition_label?.trim() || null;
          if (nextLabel !== curLabel) {
            await arcusApi.patchGameSource(src.id, { edition_label: nextLabel });
            patchedAnySource = true;
          }
          if ((sourceLabelDraftsRef.current[src.id] ?? '') === raw) {
            dirtySourceLabelIdsRef.current.delete(src.id);
          }
        }
      } catch (err) {
        pushToast(`Failed to update play menu label: ${String(err)}`, 'error');
        setSaving(false);
        savingRef.current = false;
        return;
      }
      if (patchedAnySource) {
        await refreshLibrary();
      }

      await updateGame(
        {
          ...singleGame,
          title: finalTitle,
          sort_title: finalSortTitle,
          release_date: touchedReleaseDate
            ? releaseDate.trim() || null
            : singleGame.release_date ?? null,
          developer: finalDev,
          publisher: finalPub,
          description: description.trim() || null,
          controller_support: controllerSupport as ControllerSupport,
          completion_status: completionStatus as CompletionStatus,
          edition_tag: editionTag ? (editionTag as EditionTag) : null,
          generation_id: finalGenId,
          is_generation_manual_override: isManualGen,
          extra_generation_ids: finalExtraGenIds,
          franchise: finalFranchise,
          is_franchise_locked: finalFranchiseLocked,
          series_id: finalSeriesId,
          is_series_manual_override: finalSeriesLocked,
          poster_path: posterPath,
          hero_path: heroPath,
          logo_path: logoPath,
        }
      );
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

  const openUrlPrompt = (kind: SupportedArtworkKind) => {
    if (urlPromptKind !== kind) {
      setUrlInput('');
    }
    setUrlPromptKind(kind);
  };

  const handleLocalFile = async (kind: SupportedArtworkKind) => {
    if (!singleGame) return;
    try {
      const file = await arcusApi.pickFile(`Select ${kind} image`, [
        'png',
        'jpg',
        'jpeg',
        'webp',
        'gif',
        'ico',
      ]);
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
      const paths = await arcusApi.importArtworkUrl(
        singleGame.id,
        urlPromptKind,
        urlInput.trim()
      );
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

  const primaryLauncher =
    (singleGame?.sources?.find((s) => s.is_default) ?? singleGame?.sources?.[0])
      ?.launcher_type ?? 'custom';
  const initialMetaSource =
    settings.source_metadata_routes[primaryLauncher]?.primary ?? 'igdb';
  const steamAppId =
    singleGame?.sources?.find((s) => s.launcher_type === 'steam')?.external_app_id ?? null;

  return (
    <>
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm"
      onContextMenu={(e) => e.preventDefault()}
      onWheel={(e) => e.stopPropagation()}
    >
      <div
        className="arcus-animate-in flex h-[min(720px,88vh)] w-[min(920px,92vw)] flex-col overflow-hidden rounded-none border border-white/12 bg-[#161B26] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header */}
        <div className="flex shrink-0 items-center justify-between border-b border-white/[0.07] px-4 py-2.5">
          <div className="flex items-center gap-2 truncate">
            <h2
              title={
                isBulk ? `Edit ${targetGames.length} Games` : `Edit Game — ${singleGame?.title}`
              }
              className="truncate text-[13px] font-semibold text-slate-100"
            >
              {isBulk ? `Edit ${targetGames.length} Games` : `Edit Game — ${singleGame?.title}`}
            </h2>
            {isBulk && (
              <span className="rounded-none border border-[#06C8C8]/35 bg-[#06C8C8]/14 px-2 py-0.5 text-[10px] font-semibold text-[#2DD4BF]">
                Bulk Mode
              </span>
            )}
          </div>
          <button
            type="button"
            disabled={saving || downloadingUrl}
            onClick={onClose}
            className="rounded-none p-1 text-slate-400 hover:bg-white/6 hover:text-white disabled:cursor-not-allowed disabled:opacity-45"
            aria-label="Close"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* Body */}
        <div className="flex min-h-0 flex-1 overflow-hidden">
          {/* Left Tab Rail */}
          <nav className="w-44 shrink-0 space-y-0.5 border-r border-white/[0.06] bg-[#131722] p-2">
            {(
              [
                { id: 'general', label: 'General', disabled: false },
                { id: 'collection', label: 'Collection', disabled: false },
                { id: 'artwork', label: 'Metadata', disabled: isBulk },
                { id: 'sources', label: 'Sources', disabled: isBulk },
              ] as { id: ModalTab; label: string; disabled: boolean }[]
            ).map((item) => (
              <button
                key={item.id}
                type="button"
                disabled={item.disabled || saving || downloadingUrl}
                onClick={() => {
                  if (item.disabled || saving || downloadingUrl) return;
                  if (item.id !== tab) {
                    setUrlPromptKind(null);
                    setUrlInput('');
                  }
                  setTab(item.id);
                }}
                title={item.disabled ? 'Unavailable in multi-game edit' : undefined}
                className={`relative flex w-full items-center justify-between rounded-none px-2.5 py-1.5 text-left text-[12px] font-medium transition-colors ${
                  item.disabled || saving || downloadingUrl
                    ? 'cursor-not-allowed text-slate-600'
                    : tab === item.id
                    ? 'bg-[#06C8C8]/14 text-[#2DD4BF]'
                    : 'text-slate-300 hover:bg-white/5 hover:text-white'
                }`}
              >
                <span className="flex items-center gap-2">
                  {tab === item.id && !item.disabled && (
                    <span className="absolute top-1.5 bottom-1.5 left-0 w-[3px] rounded-none bg-[#06C8C8]" />
                  )}
                  <span className="truncate">{item.label}</span>
                </span>
                {item.disabled && <Lock className="h-3 w-3 shrink-0 opacity-60" />}
              </button>
            ))}

            {isBulk && (
              <p className="mt-2.5 px-2 text-[10px] leading-relaxed text-slate-500">
                Metadata & Sources are locked during multi-game edit so individual posters and paths are never overwritten.
              </p>
            )}
          </nav>

          {/* Right Form Content (independently scrollable) */}
          <div
            aria-busy={saving}
            className={`flex-1 overflow-y-auto p-4 ${saving ? 'pointer-events-none opacity-75' : ''}`}
          >
            {tab === 'general' && (
              <DetailsTab
                isBulk={isBulk}
                singleGame={singleGame}
                onOpenMetaSearch={() => setShowMetaSearch(true)}
                title={title}
                initialTitle={initialTitle}
                touchedTitle={touchedTitle}
                setTitle={setTitle}
                setTouchedTitle={setTouchedTitle}
                sortTitle={sortTitle}
                initialSortTitle={initialSortTitle}
                touchedSortTitle={touchedSortTitle}
                setSortTitle={setSortTitle}
                setTouchedSortTitle={setTouchedSortTitle}
                releaseDate={releaseDate}
                setReleaseDate={setReleaseDate}
                setTouchedReleaseDate={setTouchedReleaseDate}
                developer={developer}
                initialDev={initialDev}
                devInitMixed={devInit.mixed}
                touchedDev={touchedDev}
                setDeveloper={setDeveloper}
                setTouchedDev={setTouchedDev}
                publisher={publisher}
                initialPub={initialPub}
                pubInitMixed={pubInit.mixed}
                touchedPub={touchedPub}
                setPublisher={setPublisher}
                setTouchedPub={setTouchedPub}
                franchise={franchise}
                franchiseLock={franchiseLock}
                franchiseLockInit={franchiseLockInit}
                franchiseLockRef={franchiseLockRef}
                franchiseTriggerRef={franchiseTriggerRef}
                franchiseDropdownOpen={franchiseDropdownOpen}
                setFranchiseDropdownOpen={setFranchiseDropdownOpen}
                handleToggleFranchiseDropdown={handleToggleFranchiseDropdown}
                selectedFranchiseLabel={selectedFranchiseLabel}
                franchiseItems={franchiseItems}
                setFranchise={setFranchise}
                setTouchedFranchise={setTouchedFranchise}
                setFranchiseLock={setFranchiseLock}
                setTouchedFranchiseLock={setTouchedFranchiseLock}
                handleSelectFranchise={handleSelectFranchise}
                handleCreateFranchise={handleCreateFranchise}
                controllerSupport={controllerSupport}
                ctrlInitMixed={ctrlInit.mixed}
                setControllerSupport={setControllerSupport}
                setTouchedCtrl={setTouchedCtrl}
                completionStatus={completionStatus}
                statusInitMixed={statusInit.mixed}
                setCompletionStatus={setCompletionStatus}
                setTouchedStatus={setTouchedStatus}
                generationId={generationId}
                genInitMixed={genInit.mixed}
                autoDetectedGenLabel={autoDetectedGenLabel}
                generations={settings.generations}
                setGenerationId={setGenerationId}
                setTouchedGen={setTouchedGen}
                editionTag={editionTag}
                editionInitMixed={editionInit.mixed}
                setEditionTag={setEditionTag}
                setTouchedEdition={setTouchedEdition}
                extraGensInitMixed={extraGensInit.mixed}
                allowReplaceMixedExtraGens={allowReplaceMixedExtraGens}
                setAllowReplaceMixedExtraGens={setAllowReplaceMixedExtraGens}
                setTouchedExtraGens={setTouchedExtraGens}
                setExtraGenerationIds={setExtraGenerationIds}
                visibleExtraGenIds={visibleExtraGenIds}
                availableExtraGenerations={availableExtraGenerations}
                handleAddExtraGeneration={handleAddExtraGeneration}
                handleRemoveExtraGeneration={handleRemoveExtraGeneration}
                description={description}
                setDescription={setDescription}
              />
            )}

            {tab === 'collection' && (
              <CollectionTab
                isBulk={isBulk}
                collectionLock={collectionLock}
                seriesLockInit={seriesLockInit}
                collectionLockRef={collectionLockRef}
                setCollectionLock={setCollectionLock}
                setTouchedSeriesLock={setTouchedSeriesLock}
                setTouchedSeries={setTouchedSeries}
                setPendingAppliedSeriesId={setPendingAppliedSeriesId}
                mainSeriesId={mainSeriesId}
                setMainSeriesId={setMainSeriesId}
                mainTriggerRef={mainTriggerRef}
                mainDropdownOpen={mainDropdownOpen}
                setMainDropdownOpen={setMainDropdownOpen}
                handleToggleMainDropdown={handleToggleMainDropdown}
                selectedMainLabel={selectedMainLabel}
                mainSeriesItems={mainSeriesItems}
                handleCreateMainSeries={handleCreateMainSeries}
                subSeriesId={subSeriesId}
                setSubSeriesId={setSubSeriesId}
                canPickSub={canPickSub}
                subTriggerRef={subTriggerRef}
                subDropdownOpen={subDropdownOpen}
                setSubDropdownOpen={setSubDropdownOpen}
                handleToggleSubDropdown={handleToggleSubDropdown}
                selectedSubLabel={selectedSubLabel}
                subSeriesItems={subSeriesItems}
                handleCreateSubSeries={handleCreateSubSeries}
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
                openUrlPrompt={openUrlPrompt}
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
        </div>

        {/* Footer */}
        <div className="flex shrink-0 items-center justify-between border-t border-white/[0.07] bg-[#131722]/70 px-4 py-2.5">
          <button
            type="button"
            disabled={saving || downloadingUrl}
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
              disabled={saving || downloadingUrl}
              onClick={onClose}
              className="rounded-none border border-white/10 bg-[#1A202E] px-3 py-1 text-[12px] font-medium text-slate-200 hover:bg-[#232B3D] disabled:cursor-not-allowed disabled:opacity-50"
            >
              Cancel
            </button>
            <button
              type="button"
              disabled={saving || downloadingUrl}
              onClick={() => void handleSave()}
              className="rounded-none bg-[#06C8C8] px-3 py-1 text-[12px] font-semibold text-[#081214] shadow-[0_0_14px_rgba(6,200,200,0.3)] hover:bg-[#1ADADA] disabled:cursor-not-allowed disabled:opacity-50"
            >
              {saving
                ? 'Saving...'
                : isBulk
                ? `Apply to ${targetGames.length} Games`
                : 'Save Changes'}
            </button>
          </div>
        </div>
      </div>
    </div>

    {showMetaSearch && singleGame && (
      <MetadataSearchModal
        gameId={singleGame.id}
        initialTitle={title.trim() || singleGame.title}
        initialSource={initialMetaSource}
        onApplied={(updated: Game, appliedFields: string[]) => {
          const applied = new Set(appliedFields);
          if (applied.has('title')) {
            setTitle(updated.title);
            setInitialTitle(updated.title);
            setTouchedTitle(false);
          }
          if (applied.has('sort_title')) {
            setSortTitle(updated.sort_title);
            setInitialSortTitle(updated.sort_title);
            setTouchedSortTitle(false);
          }
          if (applied.has('release_date')) {
            setReleaseDate(normalizeDateInputValue(updated.release_date));
            setTouchedReleaseDate(false);
          }
          if (applied.has('developer')) {
            setDeveloper(updated.developer ?? '');
            setInitialDev(updated.developer ?? '');
            setTouchedDev(false);
          }
          if (applied.has('publisher')) {
            setPublisher(updated.publisher ?? '');
            setInitialPub(updated.publisher ?? '');
            setTouchedPub(false);
          }
          if (applied.has('description')) {
            setDescription(updated.description ?? '');
          }
          if (applied.has('controller_support')) {
            setControllerSupport(updated.controller_support);
          }
          if (applied.has('franchise')) {
            setFranchise(updated.franchise ?? '');
            setFranchiseLock(updated.is_franchise_locked ? 'locked' : 'unlocked');
            setTouchedFranchise(false);
            setTouchedFranchiseLock(false);
          }
          if (applied.has('series_id')) {
            if (updated.series_id) {
              const nextSeriesObj = seriesById.get(updated.series_id);
              if (nextSeriesObj) {
                const rootId = findRootSeriesId(nextSeriesObj.id, seriesById);
                setMainSeriesId(rootId);
                setSubSeriesId(nextSeriesObj.id !== rootId ? nextSeriesObj.id : '');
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
            setTouchedSeries(false);
            setTouchedSeriesLock(false);
          }
          if (
            (applied.has('generation_id') || applied.has('release_date')) &&
            !updated.is_generation_manual_override
          ) {
            setGenerationId('');
            setTouchedGen(false);
          }
          if (applied.has('edition_tag')) {
            setEditionTag(updated.edition_tag ?? '');
          }
          if (applied.has('poster')) {
            setPosterPath(updated.poster_path);
          }
          if (applied.has('hero')) {
            setHeroPath(updated.hero_path);
          }
          if (applied.has('logo')) {
            setLogoPath(updated.logo_path);
          }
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
