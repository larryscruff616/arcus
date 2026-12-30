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
import { useArcusCore, useArcusToasts } from '../store/ArcusStore';
import { arcusApi } from '../lib/api';
import { toAssetUrl } from '../lib/artwork';
import type {
  BulkUpdateGamesRequest,
  CompletionStatus,
  ControllerSupport,
  EditionTag,
  Game,
} from '../types/arcus';

type SupportedArtworkKind = 'poster' | 'hero' | 'logo';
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

function normalizeDateInputValue(raw: string | null | undefined): string {
  const trimmed = raw?.trim() ?? '';
  if (!trimmed) return '';
  const isoMatch = /^(\d{4})-(\d{2})-(\d{2})/.exec(trimmed);
  if (isoMatch) return `${isoMatch[1]}-${isoMatch[2]}-${isoMatch[3]}`;
  const ymMatch = /^(\d{4})-(\d{2})$/.exec(trimmed);
  if (ymMatch) return `${ymMatch[1]}-${ymMatch[2]}-01`;
  const yMatch = /^(\d{4})$/.exec(trimmed);
  if (yMatch) return `${yMatch[1]}-01-01`;
  return '';
}

function findRootSeriesId(
  seriesId: string,
  seriesById: Map<string, { id: string; parent_series_id: string | null }>
): string {
  let currentId = seriesId;
  const visited = new Set<string>();
  while (currentId) {
    if (visited.has(currentId)) break;
    visited.add(currentId);
    const node = seriesById.get(currentId);
    if (!node || !node.parent_series_id) break;
    if (!seriesById.has(node.parent_series_id)) break;
    currentId = node.parent_series_id;
  }
  return currentId;
}

function FallbackImg({
  src,
  alt,
  className,
  fallback,
}: {
  src?: string | null;
  alt: string;
  className?: string;
  fallback: ReactNode;
}) {
  const [failedSrc, setFailedSrc] = useState<string | null>(null);
  if (!src || failedSrc === src) {
    return <>{fallback}</>;
  }
  return (
    <img
      src={src}
      alt={alt}
      className={className}
      onError={() => setFailedSrc(src)}
    />
  );
}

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

  const subSeriesItems = useMemo<CollectionPickerItem[]>(() => {
    if (!mainSeriesId || mainSeriesId === '__unchanged__') return [];
    const byId = new Map(series.map((s) => [s.id, s]));
    const isDescendant = (id: string): boolean => {
      const visited = new Set<string>([id]);
      let cur = byId.get(id)?.parent_series_id ?? null;
      while (cur) {
        if (cur === mainSeriesId) return true;
        if (visited.has(cur)) return false;
        visited.add(cur);
        cur = byId.get(cur)?.parent_series_id ?? null;
      }
      return false;
    };
    return series
      .filter((s) => isDescendant(s.id))
      .sort((a, b) => compareNamesAZ(a.name, b.name))
      .map((s) => ({ id: s.id, label: s.name }));
  }, [series, mainSeriesId]);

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
              <div className="space-y-3">
                {!isBulk && singleGame && (
                  <div className="flex justify-end">
                    <button
                      type="button"
                      onClick={() => setShowMetaSearch(true)}
                      className="flex items-center gap-1.5 rounded-none border border-white/10 bg-[#1A202E] px-2.5 py-1 text-[12px] font-medium text-[#2DD4BF] hover:border-[#06C8C8]/50"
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
                    className="w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50"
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
                      className="w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50"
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
                      onChange={(e) => {
                        setReleaseDate(e.target.value);
                        setTouchedReleaseDate(true);
                      }}
                      className="w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50"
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
                      className="w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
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
                      className="w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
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
                        className="h-3.5 w-3.5 rounded-none accent-[#06C8C8]"
                      />
                      Lock
                    </label>
                  </div>
                  <div className="relative">
                    <button
                      ref={franchiseTriggerRef}
                      type="button"
                      onClick={handleToggleFranchiseDropdown}
                      className="flex w-full items-center justify-between rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 transition-colors hover:border-white/20 focus:border-[#06C8C8]/60"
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
                          setFranchiseLock(franchiseLockInit);
                          setTouchedFranchiseLock(false);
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
                      className="w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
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
                      className="w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
                    >
                      {isBulk && statusInit.mixed && (
                        <option value="__mixed__">— Mixed —</option>
                      )}
                      {(['unplayed', 'playing', 'completed'] as CompletionStatus[]).map((st) => (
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
                      className="w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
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
                      className="w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60"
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
                <div className="rounded-none border border-white/[0.06] bg-[#131722] px-3 py-2">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <span className="text-[11px] font-medium text-slate-400">
                      Additional Generations
                    </span>
                    <select
                      value=""
                      disabled={
                        availableExtraGenerations.length === 0 ||
                        (isBulk && extraGensInit.mixed && !allowReplaceMixedExtraGens)
                      }
                      onChange={(e) => {
                        handleAddExtraGeneration(e.target.value);
                        e.target.value = '';
                      }}
                      className="rounded-none border border-white/10 bg-[#0E1015] px-2 py-0.5 text-[11px] text-slate-200 outline-none focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-45"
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
                            className="inline-flex items-center gap-1 rounded-none border border-[#06C8C8]/45 bg-[#06C8C8]/14 px-2 py-0.5 text-[11px] font-medium text-[#2DD4BF]"
                          >
                            <span className="max-w-[180px] truncate">{label}</span>
                            <button
                              type="button"
                              onClick={() => handleRemoveExtraGeneration(genId)}
                              className="rounded-none p-0.5 hover:bg-[#06C8C8]/25 hover:text-white"
                              aria-label={`Remove ${label}`}
                            >
                              <X className="h-3 w-3" />
                            </button>
                          </span>
                        );
                      })}
                    </div>
                  )}

                  {isBulk && extraGensInit.mixed && !allowReplaceMixedExtraGens && (
                    <div className="mt-1.5 flex flex-wrap items-center justify-between gap-2">
                      <p className="text-[11px] text-slate-500">
                        Mixed across selected games — leave untouched to preserve existing values.
                      </p>
                      <button
                        type="button"
                        onClick={() => setAllowReplaceMixedExtraGens(true)}
                        className="shrink-0 rounded-none border border-white/10 bg-[#1A202E] px-2 py-0.5 text-[10px] font-medium text-slate-300 hover:border-[#06C8C8]/50 hover:text-[#2DD4BF]"
                      >
                        Replace all
                      </button>
                    </div>
                  )}
                  {isBulk && extraGensInit.mixed && allowReplaceMixedExtraGens && (
                    <div className="mt-1.5 flex flex-wrap items-center justify-between gap-2">
                      <p className="text-[11px] text-amber-300/90">
                        Saving will replace additional generations on all selected games.
                      </p>
                      <button
                        type="button"
                        onClick={() => {
                          setAllowReplaceMixedExtraGens(false);
                          setTouchedExtraGens(false);
                          setExtraGenerationIds([]);
                        }}
                        className="shrink-0 rounded-none border border-white/10 bg-[#1A202E] px-2 py-0.5 text-[10px] font-medium text-slate-300 hover:text-white"
                      >
                        Keep mixed
                      </button>
                    </div>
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
                    className="w-full rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50"
                  />
                </label>
              </div>
            )}

            {tab === 'collection' && (
              <div className="space-y-3">
                <div className="rounded-none border border-white/[0.08] bg-[#131722] p-3">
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
                        className="h-3.5 w-3.5 rounded-none accent-[#06C8C8]"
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
                          className="flex w-full items-center justify-between rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 transition-colors hover:border-white/20 focus:border-[#06C8C8]/60"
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
                              setPendingAppliedSeriesId(null);
                              setTouchedSeries(false);
                              setCollectionLock(seriesLockInit);
                              setTouchedSeriesLock(false);
                              setMainDropdownOpen(false);
                            }}
                            showStandalone
                            standaloneLabel="None / Standalone"
                            standaloneActive={mainSeriesId === ''}
                            onSelectStandalone={() => {
                              setMainSeriesId('');
                              setSubSeriesId('');
                              setPendingAppliedSeriesId(null);
                              setTouchedSeries(true);
                              setCollectionLock('locked');
                              setTouchedSeriesLock(true);
                              setMainDropdownOpen(false);
                            }}
                            onSelect={(id) => {
                              setMainSeriesId(id);
                              setSubSeriesId('');
                              setPendingAppliedSeriesId(null);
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
                          className="flex w-full items-center justify-between rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 transition-colors hover:border-white/20 focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-45"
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
                              setPendingAppliedSeriesId(null);
                              setTouchedSeries(true);
                              setCollectionLock('locked');
                              setTouchedSeriesLock(true);
                              setSubDropdownOpen(false);
                            }}
                            onSelect={(id) => {
                              setSubSeriesId(id);
                              setPendingAppliedSeriesId(null);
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
              </div>
            )}

            {tab === 'artwork' && !isBulk && singleGame && (
              <div className="space-y-3">
                {/* Inline URL input prompt */}
                {urlPromptKind && (
                  <div className="flex items-center gap-2 rounded-none border border-[#06C8C8]/40 bg-[#06C8C8]/10 p-2.5">
                    <Link2 className="h-4 w-4 shrink-0 text-[#2DD4BF]" />
                    <input
                      disabled={downloadingUrl}
                      value={urlInput}
                      onChange={(e) => setUrlInput(e.target.value)}
                      onKeyDown={(e) => {
                        if (e.key === 'Enter') {
                          e.preventDefault();
                          e.stopPropagation();
                          void handleApplyUrl();
                        }
                      }}
                      placeholder={`Paste HTTPS image URL for ${
                        urlPromptKind === 'poster'
                          ? 'cover art'
                          : urlPromptKind === 'hero'
                          ? 'background image'
                          : 'clear logo'
                      }...`}
                      className="flex-1 rounded-none border border-white/10 bg-[#0E1015] px-2.5 py-1 text-[12px] text-slate-100 outline-none focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50"
                    />
                    <button
                      type="button"
                      disabled={downloadingUrl || !urlInput.trim()}
                      onClick={() => void handleApplyUrl()}
                      className="rounded-none bg-[#06C8C8] px-2.5 py-1 text-[12px] font-semibold text-[#081214] hover:bg-[#1ADADA] disabled:cursor-not-allowed disabled:opacity-50"
                    >
                      {downloadingUrl ? 'Downloading...' : 'Download'}
                    </button>
                    <button
                      type="button"
                      disabled={downloadingUrl}
                      onClick={() => {
                        setUrlPromptKind(null);
                        setUrlInput('');
                      }}
                      className="rounded-none p-1 text-slate-400 hover:text-white disabled:cursor-not-allowed disabled:opacity-45"
                      aria-label="Close URL prompt"
                    >
                      <X className="h-3.5 w-3.5" />
                    </button>
                  </div>
                )}

                <div className="grid grid-cols-1 gap-4 md:grid-cols-[220px_1fr]">
                  {/* Left column: Cover Art */}
                  <div className="space-y-3">
                    <div className="space-y-2">
                      <span className="block text-[11px] font-medium text-slate-400">
                        Cover Art
                      </span>
                      <div className="aspect-[264/374] overflow-hidden rounded-none border border-white/10 bg-[#0E1015]">
                        <FallbackImg
                          src={posterPath ? toAssetUrl(posterPath) : null}
                          alt="Cover art preview"
                          className="h-full w-full object-contain"
                          fallback={
                            <div className="flex h-full items-center justify-center text-slate-600">
                              <ImageIcon className="h-6 w-6" />
                            </div>
                          }
                        />
                      </div>
                      <div className="flex flex-wrap gap-1.5">
                        <button
                          type="button"
                          disabled={saving || downloadingUrl}
                          onClick={() => setMediaSearchKind('poster')}
                          className="flex items-center gap-1 rounded-none border border-[#06C8C8]/35 bg-[#06C8C8]/10 px-2.5 py-1.5 text-[11px] font-medium text-[#2DD4BF] hover:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50"
                        >
                          <Search className="h-3 w-3" /> Search
                        </button>
                        <button
                          type="button"
                          disabled={saving || downloadingUrl}
                          onClick={() => openUrlPrompt('poster')}
                          className="flex items-center gap-1 rounded-none border border-white/10 bg-[#1A202E] px-2.5 py-1.5 text-[11px] text-slate-200 hover:border-[#06C8C8]/50 disabled:cursor-not-allowed disabled:opacity-50"
                        >
                          <Link2 className="h-3 w-3" /> From URL
                        </button>
                        <button
                          type="button"
                          disabled={saving || downloadingUrl}
                          onClick={() => void handleLocalFile('poster')}
                          className="flex items-center gap-1 rounded-none border border-white/10 bg-[#1A202E] px-2.5 py-1.5 text-[11px] text-slate-200 hover:border-[#06C8C8]/50 disabled:cursor-not-allowed disabled:opacity-50"
                        >
                          <FolderOpen className="h-3 w-3" /> Local File
                        </button>
                        {posterPath && (
                          <button
                            type="button"
                            disabled={saving || downloadingUrl}
                            onClick={() => setPosterPath(null)}
                            className="flex items-center gap-1 rounded-none border border-rose-500/25 bg-rose-500/10 px-2.5 py-1.5 text-[11px] text-rose-300 hover:bg-rose-500/20 disabled:cursor-not-allowed disabled:opacity-50"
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
                      <div className="aspect-video overflow-hidden rounded-none border border-white/10 bg-[#0E1015]">
                        <FallbackImg
                          src={heroPath ? toAssetUrl(heroPath) : null}
                          alt="Background image preview"
                          className="h-full w-full object-cover"
                          fallback={
                            <div className="flex h-full items-center justify-center text-xs text-slate-600">
                              No background image set
                            </div>
                          }
                        />
                      </div>
                      <div className="flex flex-wrap gap-2">
                        <button
                          type="button"
                          disabled={saving || downloadingUrl}
                          onClick={() => setMediaSearchKind('hero')}
                          className="flex items-center gap-1.5 rounded-none border border-[#06C8C8]/35 bg-[#06C8C8]/10 px-3 py-1.5 text-[11px] font-medium text-[#2DD4BF] hover:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50"
                        >
                          <Search className="h-3 w-3" /> Search
                        </button>
                        <button
                          type="button"
                          disabled={saving || downloadingUrl}
                          onClick={() => openUrlPrompt('hero')}
                          className="flex items-center gap-1.5 rounded-none border border-white/10 bg-[#1A202E] px-3 py-1.5 text-[11px] text-slate-200 hover:border-[#06C8C8]/50 disabled:cursor-not-allowed disabled:opacity-50"
                        >
                          <Link2 className="h-3 w-3" /> From URL
                        </button>
                        <button
                          type="button"
                          disabled={saving || downloadingUrl}
                          onClick={() => void handleLocalFile('hero')}
                          className="flex items-center gap-1.5 rounded-none border border-white/10 bg-[#1A202E] px-3 py-1.5 text-[11px] text-slate-200 hover:border-[#06C8C8]/50 disabled:cursor-not-allowed disabled:opacity-50"
                        >
                          <FolderOpen className="h-3 w-3" /> Local File
                        </button>
                        {heroPath && (
                          <button
                            type="button"
                            disabled={saving || downloadingUrl}
                            onClick={() => setHeroPath(null)}
                            className="flex items-center gap-1.5 rounded-none border border-rose-500/25 bg-rose-500/10 px-3 py-1.5 text-[11px] text-rose-300 hover:bg-rose-500/20 disabled:cursor-not-allowed disabled:opacity-50"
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
                      <div className="flex h-20 items-center justify-center overflow-hidden rounded-none border border-white/10 bg-[#0E1015] px-4">
                        <FallbackImg
                          src={logoPath ? toAssetUrl(logoPath) : null}
                          alt="Clear logo preview"
                          className="max-h-12 w-auto object-contain"
                          fallback={
                            <span className="text-xs text-slate-600">No clear logo set</span>
                          }
                        />
                      </div>
                      <div className="flex flex-wrap gap-2">
                        <button
                          type="button"
                          disabled={saving || downloadingUrl}
                          onClick={() => setMediaSearchKind('logo')}
                          className="flex items-center gap-1.5 rounded-none border border-[#06C8C8]/35 bg-[#06C8C8]/10 px-3 py-1.5 text-[11px] font-medium text-[#2DD4BF] hover:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50"
                        >
                          <Search className="h-3 w-3" /> Search
                        </button>
                        <button
                          type="button"
                          disabled={saving || downloadingUrl}
                          onClick={() => openUrlPrompt('logo')}
                          className="flex items-center gap-1.5 rounded-none border border-white/10 bg-[#1A202E] px-3 py-1.5 text-[11px] text-slate-200 hover:border-[#06C8C8]/50 disabled:cursor-not-allowed disabled:opacity-50"
                        >
                          <Link2 className="h-3 w-3" /> From URL
                        </button>
                        <button
                          type="button"
                          disabled={saving || downloadingUrl}
                          onClick={() => void handleLocalFile('logo')}
                          className="flex items-center gap-1.5 rounded-none border border-white/10 bg-[#1A202E] px-3 py-1.5 text-[11px] text-slate-200 hover:border-[#06C8C8]/50 disabled:cursor-not-allowed disabled:opacity-50"
                        >
                          <FolderOpen className="h-3 w-3" /> Local File
                        </button>
                        {logoPath && (
                          <button
                            type="button"
                            disabled={saving || downloadingUrl}
                            onClick={() => setLogoPath(null)}
                            className="flex items-center gap-1.5 rounded-none border border-rose-500/25 bg-rose-500/10 px-3 py-1.5 text-[11px] text-rose-300 hover:bg-rose-500/20 disabled:cursor-not-allowed disabled:opacity-50"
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
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <p className="text-[12px] text-slate-400">
                    Linked launcher editions and ROM paths for this game.
                  </p>
                  <span className="text-[11px] text-slate-500">
                    Changes on this tab save immediately.
                  </span>
                </div>
                {(singleGame.sources ?? []).length === 0 ? (
                  <p className="rounded-none border border-dashed border-white/10 p-4 text-center text-[12px] text-slate-500">
                    No sources linked to this game.
                  </p>
                ) : (
                  (singleGame.sources ?? []).map((src) => {
                    const isSrcBusy = Boolean(updatingSourceIds[src.id]);
                    const setSrcBusy = (busy: boolean) =>
                      setUpdatingSourceIds((prev) => ({ ...prev, [src.id]: busy }));

                    return (
                      <div
                        key={src.id}
                        aria-busy={isSrcBusy}
                        className="rounded-none border border-white/[0.08] bg-[#131722] p-3"
                      >
                        <div className="flex items-center justify-between">
                          <div className="flex items-center gap-2">
                            <StoreIcon store={src.launcher_type} className="h-4 w-4 text-[#06C8C8]" />
                            <span className="text-[13px] font-semibold text-slate-100">
                              {LAUNCHER_LABELS[src.launcher_type]}
                            </span>
                            <span className="rounded-none bg-white/5 px-2 py-0.5 text-[10px] text-slate-300">
                              {src.platform_label}
                            </span>
                          </div>
                          <span
                            className={`rounded-none px-2 py-0.5 text-[10px] font-semibold ${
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
                              disabled={isSrcBusy}
                              value={sourceLabelDrafts[src.id] ?? ''}
                              placeholder="e.g. Main Game, Bonus Disc..."
                              onChange={(e) => {
                                const val = e.target.value;
                                dirtySourceLabelIdsRef.current.add(src.id);
                                setSourceLabelDrafts((prev) => ({
                                  ...prev,
                                  [src.id]: val,
                                }));
                              }}
                              onBlur={async () => {
                                if (isSrcBusy) return;
                                const raw = sourceLabelDraftsRef.current[src.id] ?? '';
                                const nextLabel = raw.trim() || null;
                                const curLabel = src.edition_label?.trim() || null;
                                if (nextLabel === curLabel) {
                                  dirtySourceLabelIdsRef.current.delete(src.id);
                                  return;
                                }
                                setSrcBusy(true);
                                try {
                                  await arcusApi.patchGameSource(src.id, {
                                    edition_label: nextLabel,
                                  });
                                  if ((sourceLabelDraftsRef.current[src.id] ?? '') === raw) {
                                    dirtySourceLabelIdsRef.current.delete(src.id);
                                  }
                                  await refreshLibrary();
                                } catch (err) {
                                  dirtySourceLabelIdsRef.current.delete(src.id);
                                  setSourceLabelDrafts((prev) => ({
                                    ...prev,
                                    [src.id]: src.edition_label ?? '',
                                  }));
                                  pushToast(
                                    `Failed to update play menu label: ${String(err)}`,
                                    'error'
                                  );
                                } finally {
                                  setSrcBusy(false);
                                }
                              }}
                              onKeyDown={(e) => {
                                if (e.key === 'Enter') {
                                  e.preventDefault();
                                  e.currentTarget.blur();
                                }
                              }}
                              className="min-w-0 flex-1 rounded-none border border-white/10 bg-[#0E1015] px-2 py-0.5 text-[11px] text-slate-200 placeholder-slate-500 outline-none focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50"
                            />
                          </label>
                          {(singleGame.sources?.length ?? 0) > 1 && (
                            <button
                              type="button"
                              disabled={isSrcBusy || splittingSourceId !== null}
                              onClick={async () => {
                                if (isSrcBusy || splittingSourceIdRef.current !== null) return;
                                splittingSourceIdRef.current = src.id;
                                setSplittingSourceId(src.id);
                                setSrcBusy(true);
                                try {
                                  const raw = sourceLabelDraftsRef.current[src.id] ?? '';
                                  const nextLabel = raw.trim() || null;
                                  const curLabel = src.edition_label?.trim() || null;
                                  if (nextLabel !== curLabel) {
                                    await arcusApi.patchGameSource(src.id, {
                                      edition_label: nextLabel,
                                    });
                                    dirtySourceLabelIdsRef.current.delete(src.id);
                                  }
                                  await splitGameSource(src.id);
                                } catch (err) {
                                  pushToast(
                                    `Failed to split source: ${String(err)}`,
                                    'error'
                                  );
                                } finally {
                                  splittingSourceIdRef.current = null;
                                  setSplittingSourceId(null);
                                  setSrcBusy(false);
                                }
                              }}
                              className="flex shrink-0 items-center gap-1 rounded-none border border-white/10 bg-[#1A202E] px-2 py-0.5 text-[11px] font-medium text-slate-200 transition-colors hover:border-[#06C8C8]/50 hover:text-[#2DD4BF] disabled:cursor-not-allowed disabled:opacity-50"
                            >
                              <Split className="h-3 w-3" />
                              {splittingSourceId === src.id
                                ? 'Splitting...'
                                : 'Split into Separate Game'}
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
                                  disabled={isSrcBusy}
                                  value={hasSelectedEmu ? src.emulator_id ?? '' : ''}
                                  onChange={async (e) => {
                                    if (isSrcBusy) return;
                                    const nextEmuId = e.target.value || null;
                                    setSrcBusy(true);
                                    try {
                                      await arcusApi.patchGameSource(src.id, {
                                        emulator_id: nextEmuId,
                                        emulator_profile_id: null,
                                      });
                                      await refreshLibrary();
                                    } catch (err) {
                                      pushToast(
                                        `Failed to update emulator: ${String(err)}`,
                                        'error'
                                      );
                                    } finally {
                                      setSrcBusy(false);
                                    }
                                  }}
                                  className="min-w-0 max-w-[320px] rounded-none border border-white/10 bg-[#0E1015] px-2 py-0.5 text-[11px] text-slate-200 outline-none focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50"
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
                                    disabled={isSrcBusy}
                                    value={src.emulator_profile_id ?? ''}
                                    onChange={async (e) => {
                                      if (isSrcBusy) return;
                                      const nextPlatId = e.target.value || null;
                                      const chosenPlat = nextPlatId
                                        ? platforms.find((p) => p.id === nextPlatId)
                                        : undefined;
                                      const nextPlatformLabel = chosenPlat?.platform_name?.trim()
                                        ? chosenPlat.platform_name
                                        : src.platform_label;
                                      setSrcBusy(true);
                                      try {
                                        await arcusApi.patchGameSource(src.id, {
                                          emulator_profile_id: nextPlatId,
                                          platform_label: nextPlatformLabel,
                                        });
                                        await refreshLibrary();
                                      } catch (err) {
                                        pushToast(
                                          `Failed to update emulator profile: ${String(err)}`,
                                          'error'
                                        );
                                      } finally {
                                        setSrcBusy(false);
                                      }
                                    }}
                                    className="min-w-0 max-w-[320px] rounded-none border border-white/10 bg-[#0E1015] px-2 py-0.5 text-[11px] text-slate-200 outline-none focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50"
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
                              disabled={isSrcBusy}
                              value={
                                src.skip_launcher_override === true
                                  ? 'skip'
                                  : src.skip_launcher_override === false
                                  ? 'keep'
                                  : ''
                              }
                              onChange={async (e) => {
                                if (isSrcBusy) return;
                                const raw = e.target.value;
                                const nextVal = raw === 'skip' ? true : raw === 'keep' ? false : null;
                                setSrcBusy(true);
                                try {
                                  await arcusApi.patchGameSource(src.id, {
                                    skip_launcher_override: nextVal,
                                  });
                                  await refreshLibrary();
                                  pushToast('Updated launcher skip setting', 'success');
                                } catch (err) {
                                  pushToast(
                                    `Failed to update launcher skip setting: ${String(err)}`,
                                    'error'
                                  );
                                } finally {
                                  setSrcBusy(false);
                                }
                              }}
                              className="rounded-none border border-white/10 bg-[#0E1015] px-2 py-0.5 text-[11px] text-slate-200 outline-none focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50"
                            >
                              <option value="">Auto (Global)</option>
                              <option value="skip">Always Skip</option>
                              <option value="keep">Never Skip</option>
                            </select>
                          </div>
                        )}
                      </div>
                    );
                  })
                )}
              </div>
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
