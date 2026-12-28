import {
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from 'react';
import { createPortal } from 'react-dom';
import {
  ChevronDown,
  FolderOpen,
  Image as ImageIcon,
  Layers,
  Link2,
  Lock,
  Search,
  Split,
  Trash2,
  X,
} from 'lucide-react';
import { useArcus } from '../store/ArcusStore';
import { arcusApi } from '../lib/api';
import { toAssetUrl } from '../lib/artwork';
import type {
  ArtworkKind,
  BulkUpdateGamesRequest,
  CompletionStatus,
  ControllerSupport,
  EditionTag,
  Game,
} from '../types/arcus';
import {
  compareNamesAZ,
  computeGameGeneration,
  CONTROLLER_LABELS,
  EDITION_TAG_LABELS,
  LAUNCHER_LABELS,
  STATUS_LABELS,
  stripTrademarkSymbols,
  toSmartTitleCase,
} from '../lib/format';
import { StoreIcon } from './StoreIcons';
import { CollectionPicker, type CollectionPickerItem } from './CollectionPicker';
import { MediaSearchModal, MetadataSearchModal } from './MetadataSearchModal';

type ModalTab = 'general' | 'collection' | 'artwork' | 'sources';
type TriLock = 'mixed' | 'locked' | 'unlocked';

interface PortalDropdownProps {
  anchorRef: RefObject<HTMLElement | null>;
  open: boolean;
  onClose: () => void;
  children: ReactNode;
  maxHeight?: number;
}

function PortalDropdown({
  anchorRef,
  open,
  onClose,
  children,
  maxHeight = 360,
}: PortalDropdownProps) {
  const popoverRef = useRef<HTMLDivElement | null>(null);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  const [coords, setCoords] = useState<{ left: number; top: number; width: number } | null>(null);

  useLayoutEffect(() => {
    if (!open) {
      setCoords(null);
      return;
    }

    const updatePosition = () => {
      const anchor = anchorRef.current;
      if (!anchor) return;
      const rect = anchor.getBoundingClientRect();
      const pad = 8;
      const gap = 6;
      const vw = window.innerWidth;
      const vh = window.innerHeight;

      const width = Math.min(Math.max(rect.width, 220), vw - pad * 2);
      let left = rect.left;
      if (left + width > vw - pad) left = vw - pad - width;
      if (left < pad) left = pad;

      const measuredHeight = popoverRef.current?.offsetHeight || 0;
      const estimatedHeight = measuredHeight > 0 ? Math.min(measuredHeight, maxHeight) : maxHeight;
      const spaceBelow = vh - rect.bottom - gap - pad;
      const spaceAbove = rect.top - gap - pad;

      let top: number;
      if (spaceBelow < estimatedHeight && spaceAbove > spaceBelow) {
        top = rect.top - gap - estimatedHeight;
      } else {
        top = rect.bottom + gap;
      }
      if (top + estimatedHeight > vh - pad) {
        top = Math.max(pad, vh - pad - estimatedHeight);
      }
      if (top < pad) {
        top = pad;
      }

      setCoords({ left, top, width });
    };

    updatePosition();
    const raf = requestAnimationFrame(updatePosition);
    window.addEventListener('resize', updatePosition);
    return () => {
      cancelAnimationFrame(raf);
      window.removeEventListener('resize', updatePosition);
    };
  }, [open, anchorRef, maxHeight]);

  useEffect(() => {
    if (!open) return;

    const onMouseDown = (e: MouseEvent) => {
      const target = e.target as Node;
      if (anchorRef.current?.contains(target)) return;
      if (popoverRef.current?.contains(target)) return;
      onCloseRef.current();
    };

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.stopPropagation();
        onCloseRef.current();
      }
    };

    const onScroll = (e: Event) => {
      const target = e.target;
      if (popoverRef.current && target instanceof Node && popoverRef.current.contains(target)) {
        return;
      }
      onCloseRef.current();
    };

    document.addEventListener('mousedown', onMouseDown);
    window.addEventListener('keydown', onKeyDown, true);
    document.addEventListener('scroll', onScroll, true);
    return () => {
      document.removeEventListener('mousedown', onMouseDown);
      window.removeEventListener('keydown', onKeyDown, true);
      document.removeEventListener('scroll', onScroll, true);
    };
  }, [open, anchorRef]);

  if (!open) return null;

  return createPortal(
    <div
      ref={popoverRef}
      data-portal-dropdown="true"
      className="fixed z-[70]"
      style={
        coords
          ? { left: coords.left, top: coords.top, width: coords.width, maxHeight }
          : { left: -9999, top: -9999, visibility: 'hidden', maxHeight }
      }
    >
      {children}
    </div>,
    document.body
  );
}

interface EditGameModalProps {
  gameId?: string;
  gameIds?: string[];
  onClose: () => void;
}

export function EditGameModal({ gameId, gameIds, onClose }: EditGameModalProps) {
  const {
    games,
    series,
    categories,
    emulators,
    settings,
    getGameCategoryIds,
    createSeries,
    createCategory,
    updateGame,
    bulkUpdateGames,
    splitGameSource,
    refreshLibrary,
    requestRemoveGames,
    pushToast,
    clearSelection,
  } = useArcus();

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

  const singleGame = !isBulk ? targetGames[0] : undefined;

  const [tab, setTab] = useState<ModalTab>('general');
  const [saving, setSaving] = useState(false);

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
  const [releaseDate, setReleaseDate] = useState(singleGame?.release_date ?? '');
  const [description, setDescription] = useState(singleGame?.description ?? '');
  const [posterPath, setPosterPath] = useState<string | null>(singleGame?.poster_path ?? null);
  const [iconPath, setIconPath] = useState<string | null>(singleGame?.icon_path ?? null);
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
  const [touchedCategories, setTouchedCategories] = useState(false);

  // Collection & Categories state
  const currentSeriesObj = singleGame?.series_id
    ? series.find((s) => s.id === singleGame.series_id)
    : null;
  const initialMainId = currentSeriesObj?.parent_series_id ?? currentSeriesObj?.id ?? '';
  const initialSubId = currentSeriesObj?.parent_series_id ? currentSeriesObj.id : '';

  const [mainSeriesId, setMainSeriesId] = useState(isBulk ? '__unchanged__' : initialMainId);
  const [subSeriesId, setSubSeriesId] = useState(isBulk ? '' : initialSubId);
  const [collectionLock, setCollectionLock] = useState<TriLock>(
    isBulk ? seriesLockInit : singleGame?.is_series_manual_override ? 'locked' : 'unlocked'
  );
  const [selectedCategories, setSelectedCategories] = useState<string[]>(
    singleGame ? getGameCategoryIds(singleGame.id) : []
  );

  // Indeterminate checkbox refs for bulk tri-state locks
  const franchiseLockRef = useRef<HTMLInputElement | null>(null);
  const collectionLockRef = useRef<HTMLInputElement | null>(null);

  // Obsidian picker dropdown popover state (Franchise, Main Collection, Sub-Collection, Categories)
  const [franchiseDropdownOpen, setFranchiseDropdownOpen] = useState(false);
  const franchiseTriggerRef = useRef<HTMLButtonElement | null>(null);

  const [mainDropdownOpen, setMainDropdownOpen] = useState(false);
  const mainTriggerRef = useRef<HTMLButtonElement | null>(null);

  const [subDropdownOpen, setSubDropdownOpen] = useState(false);
  const subTriggerRef = useRef<HTMLButtonElement | null>(null);

  const [catDropdownOpen, setCatDropdownOpen] = useState(false);
  const catTriggerRef = useRef<HTMLButtonElement | null>(null);

  const handleSaveRef = useRef<() => Promise<void>>(async () => {});

  // Metadata & media search modals and inline URL prompt
  const [showMetaSearch, setShowMetaSearch] = useState(false);
  const [mediaSearchKind, setMediaSearchKind] = useState<ArtworkKind | null>(null);
  const [urlPromptKind, setUrlPromptKind] = useState<ArtworkKind | null>(null);
  const [urlInput, setUrlInput] = useState('');
  const [sourceLabelDrafts, setSourceLabelDrafts] = useState<Record<string, string>>(() => {
    const init: Record<string, string> = {};
    for (const src of singleGame?.sources ?? []) {
      init[src.id] = src.edition_label ?? '';
    }
    return init;
  });

  useEffect(() => {
    const next: Record<string, string> = {};
    for (const src of singleGame?.sources ?? []) {
      next[src.id] = src.edition_label ?? '';
    }
    setSourceLabelDrafts(next);
  }, [singleGame?.sources]);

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
        release_date: releaseDate.trim() || null,
        generation_id: null,
        is_generation_manual_override: false,
      },
      settings.generations
    );
  }, [singleGame, releaseDate, settings.generations]);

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

  const subSeriesItems = useMemo<CollectionPickerItem[]>(() => {
    if (!mainSeriesId || mainSeriesId === '__unchanged__') return [];
    return series
      .filter((s) => s.parent_series_id === mainSeriesId)
      .sort((a, b) => compareNamesAZ(a.name, b.name))
      .map((s) => ({ id: s.id, label: s.name }));
  }, [series, mainSeriesId]);

  const categoryItems = useMemo<CollectionPickerItem[]>(() => {
    return [...categories]
      .sort((a, b) => compareNamesAZ(a.name, b.name))
      .map((cat) => ({
        id: cat.id,
        label: cat.name,
        disabled: Boolean(cat.is_smart_filter),
        badge: cat.is_smart_filter ? 'Smart' : undefined,
      }));
  }, [categories]);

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
      if (e.key !== 'Escape') return;
      if (showMetaSearch || mediaSearchKind) return;
      if (franchiseDropdownOpen) {
        e.stopPropagation();
        setFranchiseDropdownOpen(false);
        return;
      }
      if (mainDropdownOpen) {
        e.stopPropagation();
        setMainDropdownOpen(false);
        return;
      }
      if (subDropdownOpen) {
        e.stopPropagation();
        setSubDropdownOpen(false);
        return;
      }
      if (catDropdownOpen) {
        e.stopPropagation();
        setCatDropdownOpen(false);
        return;
      }
      onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [
    onClose,
    franchiseDropdownOpen,
    mainDropdownOpen,
    subDropdownOpen,
    catDropdownOpen,
    showMetaSearch,
    mediaSearchKind,
  ]);

  useEffect(() => {
    const anyDropdownOpen =
      franchiseDropdownOpen || mainDropdownOpen || subDropdownOpen || catDropdownOpen;
    if (saving || showMetaSearch || mediaSearchKind || urlPromptKind || anyDropdownOpen) return;

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== 'Enter' || e.shiftKey || e.defaultPrevented) return;
      const active = document.activeElement;
      if (active instanceof HTMLTextAreaElement || active instanceof HTMLButtonElement) {
        return;
      }
      e.preventDefault();
      void handleSaveRef.current();
    };

    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [
    saving,
    showMetaSearch,
    mediaSearchKind,
    urlPromptKind,
    franchiseDropdownOpen,
    mainDropdownOpen,
    subDropdownOpen,
    catDropdownOpen,
  ]);

  if (targetGames.length === 0) return null;

  const canPickSub = Boolean(mainSeriesId && mainSeriesId !== '__unchanged__');

  const formatIfEdited = (raw: string, initial: string, touched: boolean): string => {
    const trimmed = raw.trim();
    if (!trimmed) return '';
    if (!touched || trimmed === initial.trim()) return trimmed;
    return toSmartTitleCase(trimmed);
  };

  const handleToggleCategory = (catId: string) => {
    setTouchedCategories(true);
    setSelectedCategories((prev) =>
      prev.includes(catId) ? prev.filter((id) => id !== catId) : [...prev, catId]
    );
  };

  const handleToggleFranchiseDropdown = () => {
    if (!franchiseDropdownOpen) {
      setMainDropdownOpen(false);
      setSubDropdownOpen(false);
      setCatDropdownOpen(false);
    }
    setFranchiseDropdownOpen((open) => !open);
  };

  const handleToggleMainDropdown = () => {
    if (!mainDropdownOpen) {
      setFranchiseDropdownOpen(false);
      setSubDropdownOpen(false);
      setCatDropdownOpen(false);
    }
    setMainDropdownOpen((open) => !open);
  };

  const handleToggleSubDropdown = () => {
    if (!canPickSub) return;
    if (!subDropdownOpen) {
      setFranchiseDropdownOpen(false);
      setMainDropdownOpen(false);
      setCatDropdownOpen(false);
    }
    setSubDropdownOpen((open) => !open);
  };

  const handleToggleCatDropdown = () => {
    if (!catDropdownOpen) {
      setFranchiseDropdownOpen(false);
      setMainDropdownOpen(false);
      setSubDropdownOpen(false);
    }
    setCatDropdownOpen((open) => !open);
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
      setTouchedSeries(true);
      setCollectionLock('locked');
      setTouchedSeriesLock(true);
      setSubDropdownOpen(false);
    }
  };

  const handleQuickCreateCategory = async (name: string) => {
    const created = await createCategory(name);
    if (created) {
      setTouchedCategories(true);
      setSelectedCategories((prev) => (prev.includes(created.id) ? prev : [...prev, created.id]));
    }
  };

  const handleSave = async () => {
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
        if (touchedExtraGens) {
          const primaryForExclude =
            touchedGen && generationId !== '__mixed__' && generationId ? generationId : null;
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
        if (touchedCategories) {
          req.category_ids_add = selectedCategories;
        }
        await bulkUpdateGames(req);
        clearSelection();
        onClose();
        return;
      }

      if (!singleGame) return;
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

      await updateGame(
        {
          ...singleGame,
          title: finalTitle,
          sort_title: finalSortTitle,
          release_date: releaseDate.trim() || null,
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
          icon_path: iconPath,
          hero_path: heroPath,
          logo_path: logoPath,
        },
        selectedCategories
      );
      onClose();
    } catch {
      setSaving(false);
    }
  };
  handleSaveRef.current = handleSave;

  const applyArtworkPath = (kind: ArtworkKind, fullPath: string) => {
    if (kind === 'poster') setPosterPath(fullPath);
    if (kind === 'icon') setIconPath(fullPath);
    if (kind === 'hero') setHeroPath(fullPath);
    if (kind === 'logo') setLogoPath(fullPath);
  };

  const handleLocalFile = async (kind: ArtworkKind) => {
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
      await refreshLibrary();
      pushToast(`Imported local ${kind} image`, 'success');
    } catch (err) {
      pushToast(`Local image import failed: ${String(err)}`, 'error');
    }
  };

  const handleApplyUrl = async () => {
    if (!singleGame || !urlPromptKind || !urlInput.trim()) return;
    try {
      const paths = await arcusApi.importArtworkUrl(
        singleGame.id,
        urlPromptKind,
        urlInput.trim()
      );
      applyArtworkPath(urlPromptKind, paths.full_path);
      await refreshLibrary();
      pushToast(`Downloaded ${urlPromptKind} from URL`, 'success');
      setUrlPromptKind(null);
      setUrlInput('');
    } catch (err) {
      pushToast(`URL import failed: ${String(err)}`, 'error');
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
        className="arcus-animate-in flex h-[min(720px,88vh)] w-[min(920px,92vw)] flex-col overflow-hidden rounded-xl border border-white/12 bg-[#161B26] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header */}
        <div className="flex shrink-0 items-center justify-between border-b border-white/[0.07] px-4 py-2.5">
          <div className="flex items-center gap-2 truncate">
            <h2 className="truncate text-[13px] font-semibold text-slate-100">
              {isBulk ? `Edit ${targetGames.length} Games` : `Edit Game — ${singleGame?.title}`}
            </h2>
            {isBulk && (
              <span className="rounded-full border border-[#06C8C8]/35 bg-[#06C8C8]/14 px-2 py-0.5 text-[10px] font-semibold text-[#2DD4BF]">
                Bulk Mode
              </span>
            )}
          </div>
          <button
            type="button"
            onClick={onClose}
            className="rounded-lg p-1 text-slate-400 hover:bg-white/6 hover:text-white"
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
                { id: 'collection', label: 'Collection & Categories', disabled: false },
                { id: 'artwork', label: 'Metadata', disabled: isBulk },
                { id: 'sources', label: 'Sources', disabled: isBulk },
              ] as { id: ModalTab; label: string; disabled: boolean }[]
            ).map((item) => (
              <button
                key={item.id}
                type="button"
                disabled={item.disabled}
                onClick={() => !item.disabled && setTab(item.id)}
                title={item.disabled ? 'Unavailable in multi-game edit' : undefined}
                className={`relative flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-left text-[12px] font-medium transition-colors ${
                  item.disabled
                    ? 'cursor-not-allowed text-slate-600'
                    : tab === item.id
                    ? 'bg-[#06C8C8]/14 text-[#2DD4BF]'
                    : 'text-slate-300 hover:bg-white/5 hover:text-white'
                }`}
              >
                <span className="flex items-center gap-2">
                  {tab === item.id && !item.disabled && (
                    <span className="absolute top-1.5 bottom-1.5 left-0 w-[3px] rounded-full bg-[#06C8C8]" />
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
          <div className="flex-1 overflow-y-auto p-4">
            {tab === 'general' && (
              <div className="space-y-3">
                {!isBulk && singleGame && (
                  <div className="flex justify-end">
                    <button
                      type="button"
                      onClick={() => setShowMetaSearch(true)}
                      className="flex items-center gap-1.5 rounded-lg border border-white/10 bg-[#1A202E] px-2.5 py-1 text-[12px] font-medium text-[#2DD4BF] hover:border-[#06C8C8]/50"
                    >
                      <Search className="h-3.5 w-3.5" />
                      Search Metadata
                    </button>
                  </div>
                )}

                <label className="block">
                  <span className="mb-1 block text-[11px] font-medium text-slate-400">
                    Title
                  </span>
                  <input
                    disabled={isBulk}
                    value={isBulk ? '' : title}
                    placeholder={isBulk ? 'Disabled when editing multiple games' : undefined}
                    onChange={(e) => {
                      setTitle(e.target.value);
                      setTouchedTitle(true);
                    }}
                    onBlur={() => {
                      if (!isBulk && touchedTitle && title.trim() !== initialTitle.trim()) {
                        setTitle(toSmartTitleCase(title));
                      }
                    }}
                    className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50"
                  />
                </label>

                <div className="grid grid-cols-2 gap-3">
                  <label className="block">
                    <span className="mb-1 block text-[11px] font-medium text-slate-400">
                      Sort Title
                    </span>
                    <input
                      disabled={isBulk}
                      value={isBulk ? '' : sortTitle}
                      placeholder={isBulk ? 'Disabled when editing multiple games' : undefined}
                      onChange={(e) => {
                        setSortTitle(e.target.value);
                        setTouchedSortTitle(true);
                      }}
                      onBlur={() => {
                        if (
                          !isBulk &&
                          touchedSortTitle &&
                          sortTitle.trim() !== initialSortTitle.trim()
                        ) {
                          setSortTitle(toSmartTitleCase(sortTitle));
                        }
                      }}
                      className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50"
                    />
                  </label>
                  <label className="block">
                    <span className="mb-1 block text-[11px] font-medium text-slate-400">
                      Release Date
                    </span>
                    <input
                      type={isBulk ? 'text' : 'date'}
                      disabled={isBulk}
                      value={isBulk ? '' : releaseDate}
                      placeholder={isBulk ? 'Disabled when editing multiple games' : undefined}
                      onChange={(e) => setReleaseDate(e.target.value)}
                      className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50"
                    />
                  </label>
                </div>

                <div className="grid grid-cols-2 gap-3">
                  <label className="block">
                    <span className="mb-1 block text-[11px] font-medium text-slate-400">
                      Developer
                    </span>
                    <input
                      value={developer}
                      placeholder={isBulk && devInit.mixed ? '— Mixed —' : undefined}
                      onChange={(e) => {
                        setDeveloper(e.target.value);
                        setTouchedDev(true);
                      }}
                      onBlur={() => {
                        if (touchedDev && developer.trim() !== initialDev.trim()) {
                          setDeveloper(toSmartTitleCase(developer));
                        }
                      }}
                      className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
                    />
                  </label>
                  <label className="block">
                    <span className="mb-1 block text-[11px] font-medium text-slate-400">
                      Publisher
                    </span>
                    <input
                      value={publisher}
                      placeholder={isBulk && pubInit.mixed ? '— Mixed —' : undefined}
                      onChange={(e) => {
                        setPublisher(e.target.value);
                        setTouchedPub(true);
                      }}
                      onBlur={() => {
                        if (touchedPub && publisher.trim() !== initialPub.trim()) {
                          setPublisher(toSmartTitleCase(publisher));
                        }
                      }}
                      className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
                    />
                  </label>
                </div>

                {/* Franchise picker + compact Lock checkbox (Issue #11) */}
                <div className="block">
                  <div className="mb-1 flex items-center justify-between gap-2">
                    <span className="text-[11px] font-medium text-slate-400">
                      Franchise
                    </span>
                    <label
                      title="Never override Franchise on metadata updates"
                      className="flex cursor-pointer items-center gap-1.5 text-[11px] font-medium text-slate-400 select-none hover:text-slate-200"
                    >
                      <input
                        ref={franchiseLockRef}
                        type="checkbox"
                        checked={franchiseLock === 'locked'}
                        onChange={(e) => {
                          setFranchiseLock(e.target.checked ? 'locked' : 'unlocked');
                          setTouchedFranchiseLock(true);
                        }}
                        className="h-3.5 w-3.5 rounded accent-[#06C8C8]"
                      />
                      Lock
                    </label>
                  </div>
                  <div className="relative">
                    <button
                      ref={franchiseTriggerRef}
                      type="button"
                      onClick={handleToggleFranchiseDropdown}
                      className="flex w-full items-center justify-between rounded-lg border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 transition-colors hover:border-white/20 focus:border-[#06C8C8]/60"
                    >
                      <span
                        className={`truncate ${
                          !franchise || franchise === '__unchanged__'
                            ? 'text-slate-400'
                            : 'text-slate-100'
                        }`}
                      >
                        {selectedFranchiseLabel}
                      </span>
                      <ChevronDown
                        className={`ml-2 h-3.5 w-3.5 shrink-0 text-slate-400 transition-transform ${
                          franchiseDropdownOpen ? 'rotate-180' : ''
                        }`}
                      />
                    </button>

                    <PortalDropdown
                      anchorRef={franchiseTriggerRef}
                      open={franchiseDropdownOpen}
                      onClose={() => setFranchiseDropdownOpen(false)}
                    >
                      <CollectionPicker
                        items={franchiseItems}
                        placeholder="Search or create franchise..."
                        selectedId={
                          franchise && franchise !== '__unchanged__' ? franchise : null
                        }
                        showUnchanged={isBulk}
                        unchangedLabel="Keep Unchanged (Mixed)"
                        unchangedActive={franchise === '__unchanged__'}
                        onSelectUnchanged={() => {
                          setFranchise('__unchanged__');
                          setTouchedFranchise(false);
                          setFranchiseDropdownOpen(false);
                        }}
                        showStandalone
                        standaloneLabel="None"
                        standaloneActive={franchise === ''}
                        onSelectStandalone={() => handleSelectFranchise('')}
                        onSelect={(id) => handleSelectFranchise(id)}
                        onCreate={handleCreateFranchise}
                        emptyLabel="No franchises yet"
                        autoFocusSearch
                        className="w-full"
                        listClassName="max-h-[min(320px,40vh)]"
                      />
                    </PortalDropdown>
                  </div>
                </div>

                <div className="grid grid-cols-2 gap-3">
                  <label className="block">
                    <span className="mb-1 block text-[11px] font-medium text-slate-400">
                      Controller Support
                    </span>
                    <select
                      value={controllerSupport}
                      onChange={(e) => {
                        setControllerSupport(e.target.value);
                        setTouchedCtrl(true);
                      }}
                      className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
                    >
                      {isBulk && ctrlInit.mixed && (
                        <option value="__mixed__">— Mixed —</option>
                      )}
                      {(['controller', 'km_only'] as ControllerSupport[]).map((opt) => (
                        <option key={opt} value={opt}>
                          {CONTROLLER_LABELS[opt]}
                        </option>
                      ))}
                    </select>
                  </label>

                  <label className="block">
                    <span className="mb-1 block text-[11px] font-medium text-slate-400">
                      Status
                    </span>
                    <select
                      value={completionStatus}
                      onChange={(e) => {
                        setCompletionStatus(e.target.value);
                        setTouchedStatus(true);
                      }}
                      className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
                    >
                      {isBulk && statusInit.mixed && (
                        <option value="__mixed__">— Mixed —</option>
                      )}
                      {(['unplayed', 'playing', 'completed', 'dropped'] as CompletionStatus[]).map((st) => (
                        <option key={st} value={st}>
                          {STATUS_LABELS[st]}
                        </option>
                      ))}
                    </select>
                  </label>
                </div>

                <div className="grid grid-cols-2 gap-3">
                  <label className="block">
                    <span className="mb-1 block text-[11px] font-medium text-slate-400">
                      Generation
                    </span>
                    <select
                      value={generationId}
                      onChange={(e) => {
                        setGenerationId(e.target.value);
                        setTouchedGen(true);
                      }}
                      className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
                    >
                      {isBulk && genInit.mixed && (
                        <option value="__mixed__">— Mixed —</option>
                      )}
                      <option value="">
                        {isBulk ? 'Auto (re-detect)' : `Auto (${autoDetectedGenLabel})`}
                      </option>
                      {settings.generations.map((rule) => (
                        <option key={rule.id} value={rule.id}>
                          {rule.name}
                        </option>
                      ))}
                    </select>
                  </label>

                  <label className="block">
                    <span className="mb-1 block text-[11px] font-medium text-slate-400">
                      Release Type
                    </span>
                    <select
                      value={editionTag}
                      onChange={(e) => {
                        setEditionTag(e.target.value);
                        setTouchedEdition(true);
                      }}
                      className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
                    >
                      {isBulk && editionInit.mixed && (
                        <option value="__mixed__">— Mixed —</option>
                      )}
                      <option value="">None</option>
                      {(['remaster', 'remake'] as EditionTag[]).map((tag) => (
                        <option key={tag} value={tag}>
                          {EDITION_TAG_LABELS[tag]}
                        </option>
                      ))}
                    </select>
                  </label>
                </div>

                {/* Additional Generations (Issue #14) */}
                <div className="rounded-lg border border-white/[0.06] bg-[#131722] px-3 py-2">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <span className="text-[11px] font-medium text-slate-400">
                      Additional Generations
                    </span>
                    <select
                      value=""
                      disabled={availableExtraGenerations.length === 0}
                      onChange={(e) => {
                        handleAddExtraGeneration(e.target.value);
                        e.target.value = '';
                      }}
                      className="rounded-md border border-white/10 bg-[#0E1015] px-2 py-0.5 text-[11px] text-slate-200 outline-none focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-45"
                    >
                      <option value="">+ Add Generation</option>
                      {availableExtraGenerations.map((rule) => (
                        <option key={rule.id} value={rule.id}>
                          {rule.name}
                        </option>
                      ))}
                    </select>
                  </div>

                  {visibleExtraGenIds.length > 0 && (
                    <div className="mt-2 flex flex-wrap gap-1.5">
                      {visibleExtraGenIds.map((genId) => {
                        const rule = settings.generations.find((r) => r.id === genId);
                        const label = rule?.name ?? genId;
                        return (
                          <span
                            key={genId}
                            className="inline-flex items-center gap-1 rounded-full border border-[#06C8C8]/45 bg-[#06C8C8]/14 px-2 py-0.5 text-[11px] font-medium text-[#2DD4BF]"
                          >
                            <span className="max-w-[180px] truncate">{label}</span>
                            <button
                              type="button"
                              onClick={() => handleRemoveExtraGeneration(genId)}
                              className="rounded-full p-0.5 hover:bg-[#06C8C8]/25 hover:text-white"
                              aria-label={`Remove ${label}`}
                            >
                              <X className="h-3 w-3" />
                            </button>
                          </span>
                        );
                      })}
                    </div>
                  )}

                  {isBulk && extraGensInit.mixed && !touchedExtraGens && (
                    <p className="mt-1.5 text-[11px] text-slate-500">
                      Mixed across selected games — leave unchanged to preserve existing values.
                    </p>
                  )}
                </div>

                <label className="block">
                  <span className="mb-1 block text-[11px] font-medium text-slate-400">
                    Synopsis
                  </span>
                  <textarea
                    rows={3}
                    disabled={isBulk}
                    value={isBulk ? '' : description}
                    placeholder={isBulk ? 'Disabled when editing multiple games' : undefined}
                    onChange={(e) => setDescription(e.target.value)}
                    className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50"
                  />
                </label>
              </div>
            )}

            {tab === 'collection' && (
              <div className="space-y-3">
                <div className="rounded-xl border border-white/[0.08] bg-[#131722] p-3">
                  <div className="mb-2.5 flex items-center justify-between gap-2">
                    <div className="flex items-center gap-2 text-[12px] font-semibold text-slate-200">
                      <Layers className="h-3.5 w-3.5 text-[#06C8C8]" />
                      Collection Assignment
                    </div>
                    <label
                      title="Lock collection (never override on metadata updates)"
                      className="flex cursor-pointer items-center gap-1.5 text-[11px] font-medium text-slate-400 select-none hover:text-slate-200"
                    >
                      <input
                        ref={collectionLockRef}
                        type="checkbox"
                        checked={collectionLock === 'locked'}
                        onChange={(e) => {
                          setCollectionLock(e.target.checked ? 'locked' : 'unlocked');
                          setTouchedSeriesLock(true);
                        }}
                        className="h-3.5 w-3.5 rounded accent-[#06C8C8]"
                      />
                      Lock
                    </label>
                  </div>

                  <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
                    {/* Main Collection custom obsidian dropdown */}
                    <div className="block">
                      <span className="mb-1 block text-[11px] font-medium text-slate-400">
                        Main Collection
                      </span>
                      <div className="relative">
                        <button
                          ref={mainTriggerRef}
                          type="button"
                          onClick={handleToggleMainDropdown}
                          className="flex w-full items-center justify-between rounded-lg border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 transition-colors hover:border-white/20 focus:border-[#06C8C8]/60"
                        >
                          <span
                            className={`truncate ${
                              !mainSeriesId || mainSeriesId === '__unchanged__'
                                ? 'text-slate-400'
                                : 'text-slate-100'
                            }`}
                          >
                            {selectedMainLabel}
                          </span>
                          <ChevronDown
                            className={`ml-2 h-3.5 w-3.5 shrink-0 text-slate-400 transition-transform ${
                              mainDropdownOpen ? 'rotate-180' : ''
                            }`}
                          />
                        </button>

                        <PortalDropdown
                          anchorRef={mainTriggerRef}
                          open={mainDropdownOpen}
                          onClose={() => setMainDropdownOpen(false)}
                        >
                          <CollectionPicker
                            items={mainSeriesItems}
                            placeholder="Search or create collection..."
                            selectedId={
                              mainSeriesId && mainSeriesId !== '__unchanged__'
                                ? mainSeriesId
                                : null
                            }
                            showUnchanged={isBulk}
                            unchangedLabel="Keep Unchanged (Mixed)"
                            unchangedActive={mainSeriesId === '__unchanged__'}
                            onSelectUnchanged={() => {
                              setMainSeriesId('__unchanged__');
                              setSubSeriesId('');
                              setTouchedSeries(false);
                              setMainDropdownOpen(false);
                            }}
                            showStandalone
                            standaloneLabel="None / Standalone"
                            standaloneActive={mainSeriesId === ''}
                            onSelectStandalone={() => {
                              setMainSeriesId('');
                              setSubSeriesId('');
                              setTouchedSeries(true);
                              setCollectionLock('locked');
                              setTouchedSeriesLock(true);
                              setMainDropdownOpen(false);
                            }}
                            onSelect={(id) => {
                              setMainSeriesId(id);
                              setSubSeriesId('');
                              setTouchedSeries(true);
                              setCollectionLock('locked');
                              setTouchedSeriesLock(true);
                              setMainDropdownOpen(false);
                            }}
                            onCreate={handleCreateMainSeries}
                            emptyLabel="No collections yet"
                            autoFocusSearch
                            className="w-full"
                            listClassName="max-h-[min(320px,40vh)]"
                          />
                        </PortalDropdown>
                      </div>
                    </div>

                    {/* Sub-Collection custom obsidian dropdown */}
                    <div className="block">
                      <span className="mb-1 block text-[11px] font-medium text-slate-400">
                        Sub-Collection (Optional)
                      </span>
                      <div className="relative">
                        <button
                          ref={subTriggerRef}
                          type="button"
                          disabled={!canPickSub}
                          onClick={handleToggleSubDropdown}
                          className="flex w-full items-center justify-between rounded-lg border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 transition-colors hover:border-white/20 focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-45"
                        >
                          <span
                            className={`truncate ${
                              !subSeriesId ? 'text-slate-400' : 'text-slate-100'
                            }`}
                          >
                            {selectedSubLabel}
                          </span>
                          <ChevronDown
                            className={`ml-2 h-3.5 w-3.5 shrink-0 text-slate-400 transition-transform ${
                              subDropdownOpen ? 'rotate-180' : ''
                            }`}
                          />
                        </button>

                        <PortalDropdown
                          anchorRef={subTriggerRef}
                          open={subDropdownOpen && canPickSub}
                          onClose={() => setSubDropdownOpen(false)}
                        >
                          <CollectionPicker
                            items={subSeriesItems}
                            placeholder="Search or create sub-collection..."
                            selectedId={subSeriesId || null}
                            showStandalone
                            standaloneLabel="None (place in Main Collection)"
                            standaloneActive={!subSeriesId}
                            onSelectStandalone={() => {
                              setSubSeriesId('');
                              setTouchedSeries(true);
                              setCollectionLock('locked');
                              setTouchedSeriesLock(true);
                              setSubDropdownOpen(false);
                            }}
                            onSelect={(id) => {
                              setSubSeriesId(id);
                              setTouchedSeries(true);
                              setCollectionLock('locked');
                              setTouchedSeriesLock(true);
                              setSubDropdownOpen(false);
                            }}
                            onCreate={handleCreateSubSeries}
                            emptyLabel="No sub-collections yet"
                            autoFocusSearch
                            className="w-full"
                            listClassName="max-h-[min(320px,40vh)]"
                          />
                        </PortalDropdown>
                      </div>
                    </div>
                  </div>
                </div>

                {/* User Categories */}
                <div className="rounded-xl border border-white/[0.08] bg-[#131722] p-3">
                  <div className="mb-2 text-[12px] font-semibold text-slate-200">
                    {isBulk ? 'Add Selected Games to Categories' : 'Categories (User Sidebar Playlists)'}
                  </div>

                  {selectedCategories.length > 0 && (
                    <div className="mb-2 flex flex-wrap gap-1.5">
                      {selectedCategories.map((catId) => {
                        const cat = categories.find((c) => c.id === catId);
                        if (!cat) return null;
                        return (
                          <span
                            key={cat.id}
                            className="inline-flex items-center gap-1 rounded-full border border-[#06C8C8]/45 bg-[#06C8C8]/14 px-2 py-0.5 text-[11px] font-medium text-[#2DD4BF]"
                          >
                            <span className="max-w-[180px] truncate">{cat.name}</span>
                            <button
                              type="button"
                              onClick={() => handleToggleCategory(cat.id)}
                              className="rounded-full p-0.5 hover:bg-[#06C8C8]/25 hover:text-white"
                              aria-label={`Remove ${cat.name}`}
                            >
                              <X className="h-3 w-3" />
                            </button>
                          </span>
                        );
                      })}
                    </div>
                  )}

                  <div className="relative">
                    <button
                      ref={catTriggerRef}
                      type="button"
                      onClick={handleToggleCatDropdown}
                      className="flex w-full items-center justify-between rounded-lg border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-200 transition-colors hover:border-white/20 focus:border-[#06C8C8]/60"
                    >
                      <span className={selectedCategories.length === 0 ? 'text-slate-400' : 'text-slate-100'}>
                        {selectedCategories.length === 0
                          ? 'Select categories...'
                          : `${selectedCategories.length} ${selectedCategories.length === 1 ? 'category' : 'categories'} selected`}
                      </span>
                      <ChevronDown
                        className={`h-3.5 w-3.5 shrink-0 text-slate-400 transition-transform ${
                          catDropdownOpen ? 'rotate-180' : ''
                        }`}
                      />
                    </button>

                    <PortalDropdown
                      anchorRef={catTriggerRef}
                      open={catDropdownOpen}
                      onClose={() => setCatDropdownOpen(false)}
                    >
                      <CollectionPicker
                        items={categoryItems}
                        placeholder="Search or create category..."
                        selectedIds={selectedCategories}
                        multiSelect
                        onSelect={handleToggleCategory}
                        onCreate={handleQuickCreateCategory}
                        emptyLabel="No categories yet"
                        autoFocusSearch
                        className="w-full"
                        listClassName="max-h-[min(320px,40vh)]"
                      />
                    </PortalDropdown>
                  </div>
                </div>
              </div>
            )}

            {tab === 'artwork' && !isBulk && singleGame && (
              <div className="space-y-3">
                {/* Inline URL input prompt */}
                {urlPromptKind && (
                  <div className="flex items-center gap-2 rounded-xl border border-[#06C8C8]/40 bg-[#06C8C8]/10 p-2.5">
                    <Link2 className="h-4 w-4 shrink-0 text-[#2DD4BF]" />
                    <input
                      value={urlInput}
                      onChange={(e) => setUrlInput(e.target.value)}
                      placeholder={`Paste HTTPS image URL for ${
                        urlPromptKind === 'poster'
                          ? 'cover art'
                          : urlPromptKind === 'hero'
                          ? 'background image'
                          : urlPromptKind === 'logo'
                          ? 'clear logo'
                          : 'icon'
                      }...`}
                      className="flex-1 rounded-lg border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
                    />
                    <button
                      type="button"
                      onClick={() => void handleApplyUrl()}
                      className="rounded-lg bg-[#06C8C8] px-2.5 py-1 text-[12px] font-semibold text-[#081214] hover:bg-[#1ADADA]"
                    >
                      Download
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        setUrlPromptKind(null);
                        setUrlInput('');
                      }}
                      className="rounded-lg p-1 text-slate-400 hover:text-white"
                      aria-label="Close URL prompt"
                    >
                      <X className="h-3.5 w-3.5" />
                    </button>
                  </div>
                )}

                <div className="grid grid-cols-1 gap-4 md:grid-cols-[220px_1fr]">
                  {/* Left column: Cover Art (2:3) + Icon */}
                  <div className="space-y-3">
                    <div className="space-y-2">
                      <span className="block text-[11px] font-medium text-slate-400">
                        Cover Art (2:3)
                      </span>
                      <div className="aspect-[2/3] overflow-hidden rounded-xl border border-white/10 bg-[#0E1015]">
                        {posterPath ? (
                          <img
                            src={toAssetUrl(posterPath)}
                            alt=""
                            className="h-full w-full object-cover"
                          />
                        ) : (
                          <div className="flex h-full items-center justify-center text-slate-600">
                            <ImageIcon className="h-6 w-6" />
                          </div>
                        )}
                      </div>
                      <div className="flex flex-wrap gap-1.5">
                        <button
                          type="button"
                          onClick={() => setMediaSearchKind('poster')}
                          className="flex items-center gap-1 rounded-lg border border-[#06C8C8]/35 bg-[#06C8C8]/10 px-2.5 py-1.5 text-[11px] font-medium text-[#2DD4BF] hover:border-[#06C8C8]/60"
                        >
                          <Search className="h-3 w-3" /> Search
                        </button>
                        <button
                          type="button"
                          onClick={() => setUrlPromptKind('poster')}
                          className="flex items-center gap-1 rounded-lg border border-white/10 bg-[#1A202E] px-2.5 py-1.5 text-[11px] text-slate-200 hover:border-[#06C8C8]/50"
                        >
                          <Link2 className="h-3 w-3" /> From URL
                        </button>
                        <button
                          type="button"
                          onClick={() => void handleLocalFile('poster')}
                          className="flex items-center gap-1 rounded-lg border border-white/10 bg-[#1A202E] px-2.5 py-1.5 text-[11px] text-slate-200 hover:border-[#06C8C8]/50"
                        >
                          <FolderOpen className="h-3 w-3" /> Local File
                        </button>
                        {posterPath && (
                          <button
                            type="button"
                            onClick={() => setPosterPath(null)}
                            className="flex items-center gap-1 rounded-lg border border-rose-500/25 bg-rose-500/10 px-2.5 py-1.5 text-[11px] text-rose-300 hover:bg-rose-500/20"
                          >
                            <Trash2 className="h-3 w-3" /> Clear
                          </button>
                        )}
                      </div>
                    </div>

                    <div className="space-y-2.5">
                      <span className="block text-[11px] font-medium text-slate-400">
                        Icon
                      </span>
                      <div className="flex items-center justify-center rounded-xl border border-white/10 bg-[#0E1015] p-4">
                        <div className="flex h-24 w-24 items-center justify-center overflow-hidden rounded-xl border border-white/[0.06] bg-[#131722]">
                          {iconPath ? (
                            <img
                              src={toAssetUrl(iconPath)}
                              alt=""
                              className="h-full w-full object-contain"
                            />
                          ) : (
                            <ImageIcon className="h-6 w-6 text-slate-600" />
                          )}
                        </div>
                      </div>
                      <div className="flex flex-wrap gap-1.5">
                        <button
                          type="button"
                          onClick={() => setMediaSearchKind('icon')}
                          className="flex items-center gap-1 rounded-lg border border-[#06C8C8]/35 bg-[#06C8C8]/10 px-2.5 py-1.5 text-[11px] font-medium text-[#2DD4BF] hover:border-[#06C8C8]/60"
                        >
                          <Search className="h-3 w-3" /> Search
                        </button>
                        <button
                          type="button"
                          onClick={() => setUrlPromptKind('icon')}
                          className="flex items-center gap-1 rounded-lg border border-white/10 bg-[#1A202E] px-2.5 py-1.5 text-[11px] text-slate-200 hover:border-[#06C8C8]/50"
                        >
                          <Link2 className="h-3 w-3" /> From URL
                        </button>
                        <button
                          type="button"
                          onClick={() => void handleLocalFile('icon')}
                          className="flex items-center gap-1 rounded-lg border border-white/10 bg-[#1A202E] px-2.5 py-1.5 text-[11px] text-slate-200 hover:border-[#06C8C8]/50"
                        >
                          <FolderOpen className="h-3 w-3" /> Local File
                        </button>
                        {iconPath && (
                          <button
                            type="button"
                            onClick={() => setIconPath(null)}
                            className="flex items-center gap-1 rounded-lg border border-rose-500/25 bg-rose-500/10 px-2.5 py-1.5 text-[11px] text-rose-300 hover:bg-rose-500/20"
                          >
                            <Trash2 className="h-3 w-3" /> Clear
                          </button>
                        )}
                      </div>
                    </div>
                  </div>

                  {/* Right column: Background Image (16:9) + Clear Logo */}
                  <div className="space-y-5">
                    <div className="space-y-2.5">
                      <span className="block text-[11px] font-medium text-slate-400">
                        Background Image (16:9)
                      </span>
                      <div className="aspect-video overflow-hidden rounded-xl border border-white/10 bg-[#0E1015]">
                        {heroPath ? (
                          <img
                            src={toAssetUrl(heroPath)}
                            alt=""
                            className="h-full w-full object-cover"
                          />
                        ) : (
                          <div className="flex h-full items-center justify-center text-xs text-slate-600">
                            No background image set
                          </div>
                        )}
                      </div>
                      <div className="flex flex-wrap gap-2">
                        <button
                          type="button"
                          onClick={() => setMediaSearchKind('hero')}
                          className="flex items-center gap-1.5 rounded-lg border border-[#06C8C8]/35 bg-[#06C8C8]/10 px-3 py-1.5 text-[11px] font-medium text-[#2DD4BF] hover:border-[#06C8C8]/60"
                        >
                          <Search className="h-3 w-3" /> Search
                        </button>
                        <button
                          type="button"
                          onClick={() => setUrlPromptKind('hero')}
                          className="flex items-center gap-1.5 rounded-lg border border-white/10 bg-[#1A202E] px-3 py-1.5 text-[11px] text-slate-200 hover:border-[#06C8C8]/50"
                        >
                          <Link2 className="h-3 w-3" /> From URL
                        </button>
                        <button
                          type="button"
                          onClick={() => void handleLocalFile('hero')}
                          className="flex items-center gap-1.5 rounded-lg border border-white/10 bg-[#1A202E] px-3 py-1.5 text-[11px] text-slate-200 hover:border-[#06C8C8]/50"
                        >
                          <FolderOpen className="h-3 w-3" /> Local File
                        </button>
                        {heroPath && (
                          <button
                            type="button"
                            onClick={() => setHeroPath(null)}
                            className="flex items-center gap-1.5 rounded-lg border border-rose-500/25 bg-rose-500/10 px-3 py-1.5 text-[11px] text-rose-300 hover:bg-rose-500/20"
                          >
                            <Trash2 className="h-3 w-3" /> Clear
                          </button>
                        )}
                      </div>
                    </div>

                    <div className="space-y-2.5">
                      <span className="block text-[11px] font-medium text-slate-400">
                        Clear Logo
                      </span>
                      <div className="flex h-20 items-center justify-center overflow-hidden rounded-xl border border-white/10 bg-[#0E1015] px-4">
                        {logoPath ? (
                          <img
                            src={toAssetUrl(logoPath)}
                            alt=""
                            className="max-h-12 w-auto object-contain"
                          />
                        ) : (
                          <span className="text-xs text-slate-600">No clear logo set</span>
                        )}
                      </div>
                      <div className="flex flex-wrap gap-2">
                        <button
                          type="button"
                          onClick={() => setMediaSearchKind('logo')}
                          className="flex items-center gap-1.5 rounded-lg border border-[#06C8C8]/35 bg-[#06C8C8]/10 px-3 py-1.5 text-[11px] font-medium text-[#2DD4BF] hover:border-[#06C8C8]/60"
                        >
                          <Search className="h-3 w-3" /> Search
                        </button>
                        <button
                          type="button"
                          onClick={() => setUrlPromptKind('logo')}
                          className="flex items-center gap-1.5 rounded-lg border border-white/10 bg-[#1A202E] px-3 py-1.5 text-[11px] text-slate-200 hover:border-[#06C8C8]/50"
                        >
                          <Link2 className="h-3 w-3" /> From URL
                        </button>
                        <button
                          type="button"
                          onClick={() => void handleLocalFile('logo')}
                          className="flex items-center gap-1.5 rounded-lg border border-white/10 bg-[#1A202E] px-3 py-1.5 text-[11px] text-slate-200 hover:border-[#06C8C8]/50"
                        >
                          <FolderOpen className="h-3 w-3" /> Local File
                        </button>
                        {logoPath && (
                          <button
                            type="button"
                            onClick={() => setLogoPath(null)}
                            className="flex items-center gap-1.5 rounded-lg border border-rose-500/25 bg-rose-500/10 px-3 py-1.5 text-[11px] text-rose-300 hover:bg-rose-500/20"
                          >
                            <Trash2 className="h-3 w-3" /> Clear
                          </button>
                        )}
                      </div>
                    </div>
                  </div>
                </div>
              </div>
            )}

            {tab === 'sources' && !isBulk && singleGame && (
              <div className="space-y-2.5">
                <p className="text-[12px] text-slate-400">
                  Linked launcher editions and ROM paths for this game.
                </p>
                {(singleGame.sources ?? []).length === 0 ? (
                  <p className="rounded-xl border border-dashed border-white/10 p-4 text-center text-[12px] text-slate-500">
                    No sources linked to this game.
                  </p>
                ) : (
                  (singleGame.sources ?? []).map((src) => (
                    <div
                      key={src.id}
                      className="rounded-xl border border-white/[0.08] bg-[#131722] p-3"
                    >
                      <div className="flex items-center justify-between">
                        <div className="flex items-center gap-2">
                          <StoreIcon store={src.launcher_type} className="h-4 w-4 text-[#06C8C8]" />
                          <span className="text-[13px] font-semibold text-slate-100">
                            {LAUNCHER_LABELS[src.launcher_type]}
                          </span>
                          <span className="rounded bg-white/5 px-2 py-0.5 text-[10px] text-slate-300">
                            {src.platform_label}
                          </span>
                        </div>
                        <span
                          className={`rounded-full px-2 py-0.5 text-[10px] font-semibold ${
                            src.is_installed
                              ? 'border border-[#06C8C8]/40 bg-[#06C8C8]/14 text-[#2DD4BF]'
                              : 'border border-white/10 bg-white/5 text-slate-400'
                          }`}
                        >
                          {src.is_installed ? 'Installed' : 'Uninstalled'}
                        </span>
                      </div>
                      <div className="mt-2 space-y-1 font-mono text-[11px] text-slate-400">
                        {src.executable_path && <div>EXE: {src.executable_path}</div>}
                        {src.rom_path && <div>ROM: {src.rom_path}</div>}
                        {src.install_dir && <div>DIR: {src.install_dir}</div>}
                        {src.launch_uri && <div>URI: {src.launch_uri}</div>}
                      </div>
                      <div className="mt-2.5 flex flex-wrap items-center justify-between gap-2 border-t border-white/[0.06] pt-2">
                        <label className="flex min-w-[200px] flex-1 items-center gap-2">
                          <span className="shrink-0 text-[11px] font-medium text-slate-400">
                            Play Menu Label
                          </span>
                          <input
                            type="text"
                            value={sourceLabelDrafts[src.id] ?? ''}
                            placeholder="e.g. Main Game, Bonus Disc..."
                            onChange={(e) =>
                              setSourceLabelDrafts((prev) => ({
                                ...prev,
                                [src.id]: e.target.value,
                              }))
                            }
                            onBlur={async () => {
                              const raw = sourceLabelDrafts[src.id] ?? '';
                              const nextLabel = raw.trim() || null;
                              const curLabel = src.edition_label?.trim() || null;
                              if (nextLabel === curLabel) return;
                              try {
                                await arcusApi.updateGameSource({
                                  ...src,
                                  edition_label: nextLabel,
                                });
                                await refreshLibrary();
                              } catch (err) {
                                pushToast(
                                  `Failed to update play menu label: ${String(err)}`,
                                  'error'
                                );
                              }
                            }}
                            onKeyDown={(e) => {
                              if (e.key === 'Enter') {
                                e.preventDefault();
                                e.currentTarget.blur();
                              }
                            }}
                            className="min-w-0 flex-1 rounded-md border border-white/10 bg-[#0E1015] px-2 py-0.5 text-[11px] text-slate-200 placeholder-slate-500 outline-none focus:border-[#06C8C8]/60"
                          />
                        </label>
                        {(singleGame.sources?.length ?? 0) > 1 && (
                          <button
                            type="button"
                            onClick={() => void splitGameSource(src.id)}
                            className="flex shrink-0 items-center gap-1 rounded-md border border-white/10 bg-[#1A202E] px-2 py-0.5 text-[11px] font-medium text-slate-200 transition-colors hover:border-[#06C8C8]/50 hover:text-[#2DD4BF]"
                          >
                            <Split className="h-3 w-3" />
                            Split into Separate Game
                          </button>
                        )}
                      </div>
                      {src.launcher_type === 'emulator' && (() => {
                        const selectedEmulator = emulators.find((emu) => emu.id === src.emulator_id);
                        const hasSelectedEmu = Boolean(selectedEmulator);
                        const platforms = selectedEmulator?.platforms ?? [];
                        return (
                          <div className="mt-2.5 space-y-2 border-t border-white/[0.06] pt-2">
                            <div className="flex items-center justify-between gap-3">
                              <span className="shrink-0 text-[11px] font-medium text-slate-400">
                                Emulator
                              </span>
                              <select
                                value={hasSelectedEmu ? src.emulator_id ?? '' : ''}
                                onChange={async (e) => {
                                  const nextEmuId = e.target.value || null;
                                  try {
                                    await arcusApi.updateGameSource({
                                      ...src,
                                      emulator_id: nextEmuId,
                                      emulator_profile_id: null,
                                    });
                                    await refreshLibrary();
                                  } catch (err) {
                                    pushToast(
                                      `Failed to update emulator: ${String(err)}`,
                                      'error'
                                    );
                                  }
                                }}
                                className="min-w-0 max-w-[320px] rounded-md border border-white/10 bg-[#0E1015] px-2 py-0.5 text-[11px] text-slate-200 outline-none focus:border-[#06C8C8]/60"
                              >
                                {!hasSelectedEmu && (
                                  <option value="">Select emulator...</option>
                                )}
                                {emulators.map((emu) => (
                                  <option key={emu.id} value={emu.id}>
                                    {emu.name}
                                  </option>
                                ))}
                              </select>
                            </div>
                            {selectedEmulator && platforms.length > 0 && (
                              <div className="flex items-center justify-between gap-3">
                                <span className="shrink-0 text-[11px] font-medium text-slate-400">
                                  Core / Platform Profile
                                </span>
                                <select
                                  value={src.emulator_profile_id ?? ''}
                                  onChange={async (e) => {
                                    const nextPlatId = e.target.value || null;
                                    const chosenPlat = nextPlatId
                                      ? platforms.find((p) => p.id === nextPlatId)
                                      : undefined;
                                    const nextPlatformLabel = chosenPlat?.platform_name?.trim()
                                      ? chosenPlat.platform_name
                                      : src.platform_label;
                                    try {
                                      await arcusApi.updateGameSource({
                                        ...src,
                                        emulator_profile_id: nextPlatId,
                                        platform_label: nextPlatformLabel,
                                      });
                                      await refreshLibrary();
                                    } catch (err) {
                                      pushToast(
                                        `Failed to update emulator profile: ${String(err)}`,
                                        'error'
                                      );
                                    }
                                  }}
                                  className="min-w-0 max-w-[320px] rounded-md border border-white/10 bg-[#0E1015] px-2 py-0.5 text-[11px] text-slate-200 outline-none focus:border-[#06C8C8]/60"
                                >
                                  <option value="">
                                    Auto (Match by Platform: {src.platform_label})
                                  </option>
                                  {platforms.map((plat) => (
                                    <option key={plat.id} value={plat.id}>
                                      {plat.profile_name ? `${plat.profile_name} — ` : ''}
                                      {plat.platform_name || 'Default'}
                                    </option>
                                  ))}
                                </select>
                              </div>
                            )}
                          </div>
                        );
                      })()}
                      {src.launcher_type !== 'emulator' && (
                        <div className="mt-2.5 flex items-center justify-between gap-3 border-t border-white/[0.06] pt-2">
                          <span className="text-[11px] font-medium text-slate-400">
                            Sub-Launcher Skip
                          </span>
                          <select
                            value={
                              src.skip_launcher_override === true
                                ? 'skip'
                                : src.skip_launcher_override === false
                                ? 'keep'
                                : ''
                            }
                            onChange={async (e) => {
                              const raw = e.target.value;
                              const nextVal = raw === 'skip' ? true : raw === 'keep' ? false : null;
                              try {
                                await arcusApi.updateGameSource({
                                  ...src,
                                  skip_launcher_override: nextVal,
                                });
                                await refreshLibrary();
                                pushToast('Updated launcher skip setting', 'success');
                              } catch (err) {
                                pushToast(
                                  `Failed to update launcher skip setting: ${String(err)}`,
                                  'error'
                                );
                              }
                            }}
                            className="rounded-md border border-white/10 bg-[#0E1015] px-2 py-0.5 text-[11px] text-slate-200 outline-none focus:border-[#06C8C8]/60"
                          >
                            <option value="">Auto (Global)</option>
                            <option value="skip">Always Skip</option>
                            <option value="keep">Never Skip</option>
                          </select>
                        </div>
                      )}
                    </div>
                  ))
                )}
              </div>
            )}
          </div>
        </div>

        {/* Footer */}
        <div className="flex shrink-0 items-center justify-between border-t border-white/[0.07] bg-[#131722]/70 px-4 py-2.5">
          <button
            type="button"
            onClick={() => {
              onClose();
              requestRemoveGames(targetGames.map((g) => g.id));
            }}
            className="flex items-center gap-1.5 rounded-lg border border-rose-500/30 bg-rose-500/10 px-3 py-1 text-[12px] font-medium text-rose-300 hover:bg-rose-500/20"
          >
            <Trash2 className="h-3.5 w-3.5" />
            Remove
          </button>

          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={onClose}
              className="rounded-lg border border-white/10 bg-[#1A202E] px-3 py-1 text-[12px] font-medium text-slate-200 hover:bg-[#232B3D]"
            >
              Cancel
            </button>
            <button
              type="button"
              disabled={saving}
              onClick={() => void handleSave()}
              className="rounded-lg bg-[#06C8C8] px-3 py-1 text-[12px] font-semibold text-[#081214] shadow-[0_0_14px_rgba(6,200,200,0.3)] hover:bg-[#1ADADA] disabled:opacity-50"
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
        onApplied={(updated: Game) => {
          setTitle(updated.title);
          setInitialTitle(updated.title);
          setTouchedTitle(false);
          setSortTitle(updated.sort_title);
          setInitialSortTitle(updated.sort_title);
          setTouchedSortTitle(false);
          setReleaseDate(updated.release_date ?? '');
          setDeveloper(updated.developer ?? '');
          setInitialDev(updated.developer ?? '');
          setTouchedDev(false);
          setPublisher(updated.publisher ?? '');
          setInitialPub(updated.publisher ?? '');
          setTouchedPub(false);
          setDescription(updated.description ?? '');
          setControllerSupport(updated.controller_support);
          setFranchise(updated.franchise ?? '');
          setFranchiseLock(updated.is_franchise_locked ? 'locked' : 'unlocked');
          setTouchedFranchise(false);
          setTouchedFranchiseLock(false);
          setEditionTag(updated.edition_tag ?? '');
          setPosterPath(updated.poster_path);
          setIconPath(updated.icon_path ?? null);
          setHeroPath(updated.hero_path);
          setLogoPath(updated.logo_path);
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
