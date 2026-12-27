import { useEffect, useMemo, useRef, useState } from 'react';
import {
  Check,
  ChevronDown,
  FolderOpen,
  Image as ImageIcon,
  Layers,
  Link2,
  Loader2,
  Lock,
  Plus,
  RefreshCw,
  Search,
  Sparkles,
  Trash2,
  X,
} from 'lucide-react';
import { useArcus } from '../store/ArcusStore';
import { arcusApi } from '../lib/api';
import { toAssetUrl } from '../lib/artwork';
import type {
  ArtworkCandidate,
  ArtworkCandidates,
  BulkUpdateGamesRequest,
  CompletionStatus,
  ControllerSupport,
  MetadataSourceId,
} from '../types/arcus';
import {
  computeGameGeneration,
  CONTROLLER_LABELS,
  LAUNCHER_LABELS,
  STATUS_LABELS,
} from '../lib/format';
import { StoreIcon } from './StoreIcons';

type ModalTab = 'general' | 'collection' | 'artwork' | 'sources';

const ARTWORK_SOURCE_OPTIONS: { id: MetadataSourceId; label: string }[] = [
  { id: 'steamgriddb', label: 'SteamGridDB' },
  { id: 'igdb', label: 'IGDB' },
  { id: 'launchbox', label: 'LaunchBox' },
  { id: 'gog', label: 'GOG' },
  { id: 'steam', label: 'Steam' },
];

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
    settings,
    getGameCategoryIds,
    createSeries,
    createCategory,
    updateGame,
    bulkUpdateGames,
    refreshLibrary,
    requestRemoveGames,
    pushToast,
    clearSelection,
  } = useArcus();

  const isBulk = Boolean(gameIds && gameIds.length > 1);
  const targetGames = useMemo(() => {
    if (isBulk && gameIds) {
      const set = new Set(gameIds);
      return games.filter((g) => set.has(g.id));
    }
    if (gameId) {
      const single = games.find((g) => g.id === gameId);
      return single ? [single] : [];
    }
    return [];
  }, [isBulk, gameIds, gameId, games]);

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

  const devInit = useMemo(() => sharedString((g) => g.developer), [targetGames]);
  const pubInit = useMemo(() => sharedString((g) => g.publisher), [targetGames]);
  const ctrlInit = useMemo(() => sharedString((g) => g.controller_support), [targetGames]);
  const statusInit = useMemo(() => sharedString((g) => g.completion_status), [targetGames]);
  const genInit = useMemo(() => sharedString((g) => g.generation_id), [targetGames]);

  // Single-game fields
  const [title, setTitle] = useState(singleGame?.title ?? '');
  const [sortTitle, setSortTitle] = useState(singleGame?.sort_title ?? '');
  const [releaseDate, setReleaseDate] = useState(singleGame?.release_date ?? '');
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
  const [generationId, setGenerationId] = useState<string>(
    isBulk
      ? genInit.mixed
        ? '__mixed__'
        : genInit.value
      : singleGame?.is_generation_manual_override
      ? singleGame.generation_id ?? ''
      : ''
  );

  // Track which bulk fields were touched so untouched fields are never overwritten
  const [touchedDev, setTouchedDev] = useState(false);
  const [touchedPub, setTouchedPub] = useState(false);
  const [touchedCtrl, setTouchedCtrl] = useState(false);
  const [touchedStatus, setTouchedStatus] = useState(false);
  const [touchedGen, setTouchedGen] = useState(false);
  const [touchedSeries, setTouchedSeries] = useState(false);
  const [touchedCategories, setTouchedCategories] = useState(false);

  // Collection & Categories state
  const topSeries = series.filter((s) => s.parent_series_id === null);
  const currentSeriesObj = singleGame?.series_id
    ? series.find((s) => s.id === singleGame.series_id)
    : null;
  const initialMainId = currentSeriesObj?.parent_series_id ?? currentSeriesObj?.id ?? '';
  const initialSubId = currentSeriesObj?.parent_series_id ? currentSeriesObj.id : '';

  const [mainSeriesId, setMainSeriesId] = useState(isBulk ? '__unchanged__' : initialMainId);
  const [subSeriesId, setSubSeriesId] = useState(isBulk ? '' : initialSubId);
  const [lockCollection, setLockCollection] = useState(true);
  const [selectedCategories, setSelectedCategories] = useState<string[]>(
    singleGame ? getGameCategoryIds(singleGame.id) : []
  );

  // Inline collection creation state
  const [showNewMain, setShowNewMain] = useState(false);
  const [newMainName, setNewMainName] = useState('');
  const [creatingMain, setCreatingMain] = useState(false);
  const [showNewSub, setShowNewSub] = useState(false);
  const [newSubName, setNewSubName] = useState('');
  const [creatingSub, setCreatingSub] = useState(false);

  // Category dropdown popover state
  const [catDropdownOpen, setCatDropdownOpen] = useState(false);
  const [catFlipUp, setCatFlipUp] = useState(false);
  const [newCatName, setNewCatName] = useState('');
  const [creatingCat, setCreatingCat] = useState(false);
  const catDropdownRef = useRef<HTMLDivElement | null>(null);
  const catTriggerRef = useRef<HTMLButtonElement | null>(null);

  // Artwork picker state
  const [artSource, setArtSource] = useState<MetadataSourceId>('steamgriddb');
  const [searchingArt, setSearchingArt] = useState(false);
  const [artCandidates, setArtCandidates] = useState<ArtworkCandidates | null>(null);
  const [activeArtPickerKind, setActiveArtPickerKind] = useState<'poster' | 'hero' | 'logo' | null>(null);
  const [urlPromptKind, setUrlPromptKind] = useState<'poster' | 'hero' | 'logo' | null>(null);
  const [urlInput, setUrlInput] = useState('');
  const [refetchingMeta, setRefetchingMeta] = useState(false);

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

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      if (catDropdownOpen) {
        e.stopPropagation();
        setCatDropdownOpen(false);
        return;
      }
      if (showNewMain) {
        e.stopPropagation();
        setShowNewMain(false);
        setNewMainName('');
        return;
      }
      if (showNewSub) {
        e.stopPropagation();
        setShowNewSub(false);
        setNewSubName('');
        return;
      }
      onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onClose, catDropdownOpen, showNewMain, showNewSub]);

  useEffect(() => {
    if (!catDropdownOpen) return;
    const onMouseDown = (e: MouseEvent) => {
      if (catDropdownRef.current && !catDropdownRef.current.contains(e.target as Node)) {
        setCatDropdownOpen(false);
      }
    };
    document.addEventListener('mousedown', onMouseDown);
    return () => document.removeEventListener('mousedown', onMouseDown);
  }, [catDropdownOpen]);

  if (targetGames.length === 0) return null;

  const subOptions =
    mainSeriesId && mainSeriesId !== '__unchanged__'
      ? series.filter((s) => s.parent_series_id === mainSeriesId)
      : [];

  const handleToggleCategory = (catId: string) => {
    setTouchedCategories(true);
    setSelectedCategories((prev) =>
      prev.includes(catId) ? prev.filter((id) => id !== catId) : [...prev, catId]
    );
  };

  const handleToggleCatDropdown = () => {
    if (!catDropdownOpen && catTriggerRef.current) {
      const rect = catTriggerRef.current.getBoundingClientRect();
      setCatFlipUp(window.innerHeight - rect.bottom < 280 && rect.top > 240);
    }
    setCatDropdownOpen((open) => !open);
  };

  const handleCreateMainSeries = async () => {
    const trimmed = newMainName.trim();
    if (!trimmed || creatingMain) return;
    setCreatingMain(true);
    try {
      const created = await createSeries(trimmed, null);
      if (created) {
        setMainSeriesId(created.id);
        setSubSeriesId('');
        setTouchedSeries(true);
        setNewMainName('');
        setShowNewMain(false);
      }
    } finally {
      setCreatingMain(false);
    }
  };

  const handleCreateSubSeries = async () => {
    const trimmed = newSubName.trim();
    if (!trimmed || creatingSub || !mainSeriesId || mainSeriesId === '__unchanged__') return;
    setCreatingSub(true);
    try {
      const created = await createSeries(trimmed, mainSeriesId);
      if (created) {
        setSubSeriesId(created.id);
        setTouchedSeries(true);
        setNewSubName('');
        setShowNewSub(false);
      }
    } finally {
      setCreatingSub(false);
    }
  };

  const handleQuickCreateCategory = async () => {
    const trimmed = newCatName.trim();
    if (!trimmed || creatingCat) return;
    setCreatingCat(true);
    try {
      const created = await createCategory(trimmed);
      if (created) {
        setTouchedCategories(true);
        setSelectedCategories((prev) => (prev.includes(created.id) ? prev : [...prev, created.id]));
        setNewCatName('');
      }
    } finally {
      setCreatingCat(false);
    }
  };

  const handleSave = async () => {
    setSaving(true);
    try {
      if (isBulk) {
        const req: BulkUpdateGamesRequest = {
          game_ids: targetGames.map((g) => g.id),
        };
        if (touchedDev) req.developer = developer.trim();
        if (touchedPub) req.publisher = publisher.trim();
        if (touchedCtrl && controllerSupport !== '__mixed__') {
          req.controller_support = controllerSupport as ControllerSupport;
        }
        if (touchedStatus && completionStatus !== '__mixed__') {
          req.completion_status = completionStatus as CompletionStatus;
        }
        if (touchedGen && generationId !== '__mixed__') {
          req.generation_id = generationId || null;
          req.lock_generation = Boolean(generationId);
        }
        if (touchedSeries && mainSeriesId !== '__unchanged__') {
          req.series_id = subSeriesId || mainSeriesId || null;
          req.lock_series = lockCollection;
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
      await updateGame(
        {
          ...singleGame,
          title: title.trim() || singleGame.title,
          sort_title: sortTitle.trim() || title.trim() || singleGame.title,
          release_date: releaseDate.trim() || null,
          developer: developer.trim() || null,
          publisher: publisher.trim() || null,
          description: description.trim() || null,
          controller_support: controllerSupport as ControllerSupport,
          completion_status: completionStatus as CompletionStatus,
          generation_id: finalGenId,
          is_generation_manual_override: isManualGen,
          series_id: finalSeriesId,
          poster_path: posterPath,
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

  const handleSearchArtwork = async () => {
    if (!singleGame) return;
    setSearchingArt(true);
    try {
      const steamAppId =
        singleGame.sources?.find((s) => s.launcher_type === 'steam')?.external_app_id ?? null;
      const res = await arcusApi.fetchArtworkBySource(
        title.trim() || singleGame.title,
        artSource,
        steamAppId
      );
      setArtCandidates(res);
      setActiveArtPickerKind('poster');
      const total =
        res.posters.length + res.heroes.length + res.logos.length;
      if (total === 0) {
        pushToast(`No artwork found on ${artSource} for "${singleGame.title}"`, 'warning');
      }
    } catch (err) {
      pushToast(`Artwork search failed: ${String(err)}`, 'error');
    } finally {
      setSearchingArt(false);
    }
  };

  const handleApplyCandidate = async (kind: 'poster' | 'hero' | 'logo', cand: ArtworkCandidate) => {
    if (!singleGame) return;
    try {
      const paths = await arcusApi.importArtworkUrl(singleGame.id, kind, cand.url);
      if (kind === 'poster') setPosterPath(paths.full_path);
      if (kind === 'hero') setHeroPath(paths.full_path);
      if (kind === 'logo') setLogoPath(paths.full_path);
      await refreshLibrary();
      pushToast(`Updated ${kind} from ${cand.source}`, 'success');
    } catch (err) {
      pushToast(`Failed to import artwork: ${String(err)}`, 'error');
    }
  };

  const handleLocalFile = async (kind: 'poster' | 'hero' | 'logo') => {
    if (!singleGame) return;
    try {
      const file = await arcusApi.pickFile(`Select ${kind} image`, [
        'png',
        'jpg',
        'jpeg',
        'webp',
        'gif',
      ]);
      if (!file) return;
      const paths = await arcusApi.importArtworkLocal(singleGame.id, kind, file);
      if (kind === 'poster') setPosterPath(paths.full_path);
      if (kind === 'hero') setHeroPath(paths.full_path);
      if (kind === 'logo') setLogoPath(paths.full_path);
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
      if (urlPromptKind === 'poster') setPosterPath(paths.full_path);
      if (urlPromptKind === 'hero') setHeroPath(paths.full_path);
      if (urlPromptKind === 'logo') setLogoPath(paths.full_path);
      await refreshLibrary();
      pushToast(`Downloaded ${urlPromptKind} from URL`, 'success');
      setUrlPromptKind(null);
      setUrlInput('');
    } catch (err) {
      pushToast(`URL import failed: ${String(err)}`, 'error');
    }
  };

  const handleRefetchMetadata = async () => {
    if (!singleGame) return;
    setRefetchingMeta(true);
    try {
      const fetched = await arcusApi.refetchGameMetadata(singleGame.id);
      if (fetched.title) setTitle(fetched.title);
      if (fetched.release_date) setReleaseDate(fetched.release_date);
      if (fetched.developer) setDeveloper(fetched.developer);
      if (fetched.publisher) setPublisher(fetched.publisher);
      if (fetched.description) setDescription(fetched.description);
      if (fetched.controller_support) setControllerSupport(fetched.controller_support);
      await refreshLibrary();
      pushToast('Metadata refreshed from enabled sources', 'success');
    } catch (err) {
      pushToast(`Metadata fetch failed: ${String(err)}`, 'error');
    } finally {
      setRefetchingMeta(false);
    }
  };

  const activeCandidatesList: ArtworkCandidate[] =
    artCandidates && activeArtPickerKind
      ? activeArtPickerKind === 'poster'
        ? artCandidates.posters
        : activeArtPickerKind === 'hero'
        ? artCandidates.heroes
        : artCandidates.logos
      : [];

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm"
      onClick={onClose}
    >
      <div
        className="arcus-animate-in flex max-h-[90vh] w-full max-w-4xl flex-col overflow-hidden rounded-2xl border border-white/12 bg-[#161B26] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header */}
        <div className="flex shrink-0 items-center justify-between border-b border-white/[0.07] px-6 py-4">
          <div className="flex items-center gap-2.5 truncate">
            <h2 className="truncate text-base font-semibold text-slate-100">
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
          <nav className="w-48 shrink-0 space-y-1 border-r border-white/[0.06] bg-[#131722] p-3">
            {(
              [
                { id: 'general', label: 'General', disabled: false },
                { id: 'collection', label: 'Collection & Categories', disabled: false },
                { id: 'artwork', label: 'Artwork', disabled: isBulk },
                { id: 'sources', label: 'Sources', disabled: isBulk },
              ] as { id: ModalTab; label: string; disabled: boolean }[]
            ).map((item) => (
              <button
                key={item.id}
                type="button"
                disabled={item.disabled}
                onClick={() => !item.disabled && setTab(item.id)}
                title={item.disabled ? 'Unavailable in multi-game edit' : undefined}
                className={`relative flex w-full items-center justify-between rounded-lg px-3 py-2 text-left text-xs font-medium transition-colors ${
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
              <p className="mt-3 px-2 text-[10px] leading-relaxed text-slate-500">
                Artwork & Sources are locked during multi-game edit so individual posters and paths are never overwritten.
              </p>
            )}
          </nav>

          {/* Right Form Content (independently scrollable with generous bottom padding) */}
          <div className="flex-1 overflow-y-auto p-6 pb-8">
            {tab === 'general' && (
              <div className="space-y-4">
                {!isBulk && (
                  <div className="flex items-center justify-between">
                    <p className="text-xs text-slate-400">
                      Core metadata fields only (no playtime, genres, or ratings).
                    </p>
                    <button
                      type="button"
                      disabled={refetchingMeta}
                      onClick={() => void handleRefetchMetadata()}
                      className="flex items-center gap-1.5 rounded-lg border border-white/10 bg-[#1A202E] px-3 py-1.5 text-xs font-medium text-[#2DD4BF] hover:border-[#06C8C8]/50 disabled:opacity-50"
                    >
                      <RefreshCw className={`h-3.5 w-3.5 ${refetchingMeta ? 'animate-spin' : ''}`} />
                      {refetchingMeta ? 'Fetching...' : 'Re-fetch Metadata'}
                    </button>
                  </div>
                )}

                <label className="block">
                  <span className="mb-1.5 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                    Title
                  </span>
                  <input
                    disabled={isBulk}
                    value={isBulk ? '' : title}
                    placeholder={isBulk ? 'Disabled when editing multiple games' : undefined}
                    onChange={(e) => setTitle(e.target.value)}
                    className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-sm text-slate-100 outline-none focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50"
                  />
                </label>

                <div className="grid grid-cols-2 gap-4">
                  <label className="block">
                    <span className="mb-1.5 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                      Sort Title
                    </span>
                    <input
                      disabled={isBulk}
                      value={isBulk ? '' : sortTitle}
                      placeholder={isBulk ? 'Disabled when editing multiple games' : undefined}
                      onChange={(e) => setSortTitle(e.target.value)}
                      className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-sm text-slate-100 outline-none focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50"
                    />
                  </label>
                  <label className="block">
                    <span className="mb-1.5 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                      Release Date
                    </span>
                    <input
                      type={isBulk ? 'text' : 'date'}
                      disabled={isBulk}
                      value={isBulk ? '' : releaseDate}
                      placeholder={isBulk ? 'Disabled when editing multiple games' : undefined}
                      onChange={(e) => setReleaseDate(e.target.value)}
                      className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-sm text-slate-100 outline-none focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50"
                    />
                  </label>
                </div>

                <div className="grid grid-cols-2 gap-4">
                  <label className="block">
                    <span className="mb-1.5 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                      Developer
                    </span>
                    <input
                      value={developer}
                      placeholder={isBulk && devInit.mixed ? '— Mixed —' : undefined}
                      onChange={(e) => {
                        setDeveloper(e.target.value);
                        setTouchedDev(true);
                      }}
                      className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-sm text-slate-100 outline-none focus:border-[#06C8C8]/60"
                    />
                  </label>
                  <label className="block">
                    <span className="mb-1.5 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                      Publisher
                    </span>
                    <input
                      value={publisher}
                      placeholder={isBulk && pubInit.mixed ? '— Mixed —' : undefined}
                      onChange={(e) => {
                        setPublisher(e.target.value);
                        setTouchedPub(true);
                      }}
                      className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-sm text-slate-100 outline-none focus:border-[#06C8C8]/60"
                    />
                  </label>
                </div>

                <div className="grid grid-cols-2 gap-4">
                  <label className="block">
                    <span className="mb-1.5 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                      Controller Support
                    </span>
                    <select
                      value={controllerSupport}
                      onChange={(e) => {
                        setControllerSupport(e.target.value);
                        setTouchedCtrl(true);
                      }}
                      className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-sm text-slate-100 outline-none focus:border-[#06C8C8]/60"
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
                    <span className="mb-1.5 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                      Status
                    </span>
                    <select
                      value={completionStatus}
                      onChange={(e) => {
                        setCompletionStatus(e.target.value);
                        setTouchedStatus(true);
                      }}
                      className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-sm text-slate-100 outline-none focus:border-[#06C8C8]/60"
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

                <label className="block">
                  <span className="mb-1.5 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                    Generation
                  </span>
                  <select
                    value={generationId}
                    onChange={(e) => {
                      setGenerationId(e.target.value);
                      setTouchedGen(true);
                    }}
                    className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-sm text-slate-100 outline-none focus:border-[#06C8C8]/60"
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
                  <span className="mb-1.5 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                    Synopsis
                  </span>
                  <textarea
                    rows={3}
                    disabled={isBulk}
                    value={isBulk ? '' : description}
                    placeholder={isBulk ? 'Disabled when editing multiple games' : undefined}
                    onChange={(e) => setDescription(e.target.value)}
                    className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-sm text-slate-100 outline-none focus:border-[#06C8C8]/60 disabled:cursor-not-allowed disabled:opacity-50"
                  />
                </label>
              </div>
            )}

            {tab === 'collection' && (
              <div className="space-y-5">
                <div className="rounded-xl border border-white/[0.08] bg-[#131722] p-4">
                  <div className="mb-3 flex items-center gap-2 text-xs font-semibold text-slate-200">
                    <Layers className="h-4 w-4 text-[#06C8C8]" />
                    Collection Assignment (Franchise Nesting)
                  </div>

                  <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
                    <div className="block">
                      <div className="mb-1.5 flex items-center justify-between gap-2">
                        <span className="text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                          Main Collection
                        </span>
                        <button
                          type="button"
                          onClick={() => {
                            setShowNewMain((v) => !v);
                            setNewMainName('');
                          }}
                          className="flex items-center gap-1 rounded px-1.5 py-0.5 text-[11px] font-medium text-[#2DD4BF] hover:bg-[#06C8C8]/12"
                        >
                          <Plus className="h-3 w-3" />
                          New
                        </button>
                      </div>
                      <select
                        value={mainSeriesId}
                        onChange={(e) => {
                          setMainSeriesId(e.target.value);
                          setSubSeriesId('');
                          setTouchedSeries(true);
                        }}
                        className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-sm text-slate-100 outline-none focus:border-[#06C8C8]/60"
                      >
                        {isBulk && <option value="__unchanged__">— Keep unchanged —</option>}
                        <option value="">None / Standalone</option>
                        {topSeries.map((s) => (
                          <option key={s.id} value={s.id}>
                            {s.name}
                          </option>
                        ))}
                      </select>
                      {showNewMain && (
                        <div className="mt-2 flex items-center gap-1.5">
                          <input
                            autoFocus
                            value={newMainName}
                            onChange={(e) => setNewMainName(e.target.value)}
                            onKeyDown={(e) => {
                              if (e.key === 'Enter') {
                                e.preventDefault();
                                void handleCreateMainSeries();
                              }
                            }}
                            placeholder="New collection name..."
                            className="min-w-0 flex-1 rounded-lg border border-[#06C8C8]/50 bg-[#0E1015] px-2.5 py-1.5 text-xs text-slate-100 outline-none focus:border-[#06C8C8]"
                          />
                          <button
                            type="button"
                            disabled={!newMainName.trim() || creatingMain}
                            onClick={() => void handleCreateMainSeries()}
                            className="shrink-0 rounded-lg bg-[#06C8C8] px-2.5 py-1.5 text-xs font-semibold text-[#081214] hover:bg-[#1ADADA] disabled:opacity-50"
                          >
                            {creatingMain ? '...' : 'Add'}
                          </button>
                        </div>
                      )}
                    </div>

                    <div className="block">
                      <div className="mb-1.5 flex items-center justify-between gap-2">
                        <span className="text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                          Sub-Collection (Optional)
                        </span>
                        <button
                          type="button"
                          disabled={!mainSeriesId || mainSeriesId === '__unchanged__'}
                          onClick={() => {
                            setShowNewSub((v) => !v);
                            setNewSubName('');
                          }}
                          className="flex items-center gap-1 rounded px-1.5 py-0.5 text-[11px] font-medium text-[#2DD4BF] hover:bg-[#06C8C8]/12 disabled:cursor-not-allowed disabled:opacity-40"
                        >
                          <Plus className="h-3 w-3" />
                          New
                        </button>
                      </div>
                      <select
                        value={subSeriesId}
                        disabled={!mainSeriesId || mainSeriesId === '__unchanged__' || subOptions.length === 0}
                        onChange={(e) => {
                          setSubSeriesId(e.target.value);
                          setTouchedSeries(true);
                        }}
                        className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-sm text-slate-100 outline-none focus:border-[#06C8C8]/60 disabled:opacity-45"
                      >
                        <option value="">None (place in Main Collection)</option>
                        {subOptions.map((sub) => (
                          <option key={sub.id} value={sub.id}>
                            {sub.name}
                          </option>
                        ))}
                      </select>
                      {showNewSub && mainSeriesId && mainSeriesId !== '__unchanged__' && (
                        <div className="mt-2 flex items-center gap-1.5">
                          <input
                            autoFocus
                            value={newSubName}
                            onChange={(e) => setNewSubName(e.target.value)}
                            onKeyDown={(e) => {
                              if (e.key === 'Enter') {
                                e.preventDefault();
                                void handleCreateSubSeries();
                              }
                            }}
                            placeholder="New sub-collection name..."
                            className="min-w-0 flex-1 rounded-lg border border-[#06C8C8]/50 bg-[#0E1015] px-2.5 py-1.5 text-xs text-slate-100 outline-none focus:border-[#06C8C8]"
                          />
                          <button
                            type="button"
                            disabled={!newSubName.trim() || creatingSub}
                            onClick={() => void handleCreateSubSeries()}
                            className="shrink-0 rounded-lg bg-[#06C8C8] px-2.5 py-1.5 text-xs font-semibold text-[#081214] hover:bg-[#1ADADA] disabled:opacity-50"
                          >
                            {creatingSub ? '...' : 'Add'}
                          </button>
                        </div>
                      )}
                    </div>
                  </div>

                  <label className="mt-4 flex items-center gap-2 text-xs text-slate-300">
                    <input
                      type="checkbox"
                      checked={lockCollection}
                      onChange={(e) => setLockCollection(e.target.checked)}
                      className="accent-[#06C8C8]"
                    />
                    Lock collection assignment so future Smart Match syncs never revert it
                  </label>
                </div>

                {/* User Categories */}
                <div className="rounded-xl border border-white/[0.08] bg-[#131722] p-4">
                  <div className="mb-3 text-xs font-semibold text-slate-200">
                    {isBulk ? 'Add Selected Games to Categories' : 'Categories (User Sidebar Playlists)'}
                  </div>

                  {selectedCategories.length > 0 && (
                    <div className="mb-2.5 flex flex-wrap gap-1.5">
                      {selectedCategories.map((catId) => {
                        const cat = categories.find((c) => c.id === catId);
                        if (!cat) return null;
                        return (
                          <span
                            key={cat.id}
                            className="inline-flex items-center gap-1 rounded-full border border-[#06C8C8]/45 bg-[#06C8C8]/14 px-2.5 py-0.5 text-[11px] font-medium text-[#2DD4BF]"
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

                  <div className="relative" ref={catDropdownRef}>
                    <button
                      ref={catTriggerRef}
                      type="button"
                      onClick={handleToggleCatDropdown}
                      className="flex w-full items-center justify-between rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-xs text-slate-200 transition-colors hover:border-white/20 focus:border-[#06C8C8]/60"
                    >
                      <span className={selectedCategories.length === 0 ? 'text-slate-400' : 'text-slate-100'}>
                        {selectedCategories.length === 0
                          ? 'Select categories...'
                          : `${selectedCategories.length} ${selectedCategories.length === 1 ? 'category' : 'categories'} selected`}
                      </span>
                      <ChevronDown
                        className={`h-4 w-4 shrink-0 text-slate-400 transition-transform ${
                          catDropdownOpen ? 'rotate-180' : ''
                        }`}
                      />
                    </button>

                    {catDropdownOpen && (
                      <div
                        className={`absolute right-0 left-0 z-30 overflow-hidden rounded-xl border border-white/12 bg-[#161B26] shadow-2xl ${
                          catFlipUp ? 'bottom-full mb-1.5' : 'top-full mt-1.5'
                        }`}
                      >
                        <div className="max-h-56 overflow-y-auto p-1.5">
                          {categories.length === 0 ? (
                            <p className="px-2.5 py-3 text-center text-xs text-slate-500">
                              No categories yet. Add one below.
                            </p>
                          ) : (
                            categories.map((cat) => {
                              const checked = selectedCategories.includes(cat.id);
                              const isSmart = Boolean(cat.is_smart_filter);
                              return (
                                <button
                                  key={cat.id}
                                  type="button"
                                  disabled={isSmart}
                                  onClick={() => !isSmart && handleToggleCategory(cat.id)}
                                  className={`flex w-full items-center justify-between gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs transition-colors ${
                                    isSmart
                                      ? 'cursor-not-allowed text-slate-500'
                                      : checked
                                      ? 'bg-[#06C8C8]/12 text-[#2DD4BF]'
                                      : 'text-slate-200 hover:bg-white/6'
                                  }`}
                                >
                                  <span className="flex min-w-0 items-center gap-2">
                                    <span
                                      className={`flex h-4 w-4 shrink-0 items-center justify-center rounded border ${
                                        isSmart
                                          ? 'border-white/10 bg-white/[0.03]'
                                          : checked
                                          ? 'border-[#06C8C8] bg-[#06C8C8] text-[#081214]'
                                          : 'border-white/20 bg-[#0E1015]'
                                      }`}
                                    >
                                      {checked && !isSmart && <Check className="h-3 w-3 stroke-[3]" />}
                                    </span>
                                    <span className="truncate">{cat.name}</span>
                                  </span>
                                  {isSmart && (
                                    <span className="shrink-0 rounded border border-[#06C8C8]/30 bg-[#06C8C8]/10 px-1.5 py-0.5 text-[10px] font-medium text-[#2DD4BF]/80">
                                      Smart
                                    </span>
                                  )}
                                </button>
                              );
                            })
                          )}
                        </div>

                        <div className="flex items-center gap-1.5 border-t border-white/[0.07] bg-[#131722] p-2">
                          <Plus className="h-3.5 w-3.5 shrink-0 text-[#06C8C8]" />
                          <input
                            value={newCatName}
                            onChange={(e) => setNewCatName(e.target.value)}
                            onKeyDown={(e) => {
                              if (e.key === 'Enter') {
                                e.preventDefault();
                                void handleQuickCreateCategory();
                              }
                            }}
                            placeholder="New category..."
                            className="min-w-0 flex-1 rounded-md border border-white/10 bg-[#0E1015] px-2 py-1 text-xs text-slate-100 outline-none focus:border-[#06C8C8]"
                          />
                          <button
                            type="button"
                            disabled={!newCatName.trim() || creatingCat}
                            onClick={() => void handleQuickCreateCategory()}
                            className="shrink-0 rounded-md bg-[#06C8C8] px-2.5 py-1 text-[11px] font-semibold text-[#081214] hover:bg-[#1ADADA] disabled:opacity-50"
                          >
                            {creatingCat ? '...' : 'Add'}
                          </button>
                        </div>
                      </div>
                    )}
                  </div>
                </div>
              </div>
            )}

            {tab === 'artwork' && !isBulk && singleGame && (
              <div className="space-y-5">
                {/* Multi-source artwork search bar */}
                <div className="flex flex-wrap items-center gap-2 rounded-xl border border-white/[0.08] bg-[#131722] p-3">
                  <Sparkles className="h-4 w-4 shrink-0 text-[#06C8C8]" />
                  <select
                    value={artSource}
                    onChange={(e) => setArtSource(e.target.value as MetadataSourceId)}
                    className="rounded-lg border border-white/10 bg-[#0E1015] px-2.5 py-1.5 text-xs text-slate-100 outline-none focus:border-[#06C8C8]/60"
                  >
                    {ARTWORK_SOURCE_OPTIONS.map((opt) => (
                      <option key={opt.id} value={opt.id}>
                        {opt.label}
                      </option>
                    ))}
                  </select>
                  <button
                    type="button"
                    disabled={searchingArt}
                    onClick={() => void handleSearchArtwork()}
                    className="flex items-center gap-1.5 rounded-lg bg-[#06C8C8] px-3 py-1.5 text-xs font-semibold text-[#081214] hover:bg-[#1ADADA] disabled:opacity-50"
                  >
                    {searchingArt ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <Search className="h-3.5 w-3.5" />
                    )}
                    Search Artwork
                  </button>
                  <span className="ml-auto text-[11px] text-slate-500">
                    All selected images are cached locally as WebP.
                  </span>
                </div>

                {/* Inline URL input prompt */}
                {urlPromptKind && (
                  <div className="flex items-center gap-2 rounded-xl border border-[#06C8C8]/40 bg-[#06C8C8]/10 p-3">
                    <Link2 className="h-4 w-4 shrink-0 text-[#2DD4BF]" />
                    <input
                      value={urlInput}
                      onChange={(e) => setUrlInput(e.target.value)}
                      placeholder={`Paste HTTPS image URL for ${urlPromptKind}...`}
                      className="flex-1 rounded-lg border border-white/10 bg-[#0E1015] px-3 py-1.5 text-xs text-slate-100 outline-none"
                    />
                    <button
                      type="button"
                      onClick={() => void handleApplyUrl()}
                      className="rounded-lg bg-[#06C8C8] px-3 py-1.5 text-xs font-semibold text-[#081214]"
                    >
                      Download
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        setUrlPromptKind(null);
                        setUrlInput('');
                      }}
                      className="rounded-lg p-1.5 text-slate-400 hover:text-white"
                    >
                      <X className="h-3.5 w-3.5" />
                    </button>
                  </div>
                )}

                {/* Candidate thumbnail picker */}
                {artCandidates && activeArtPickerKind && (
                  <div className="rounded-xl border border-white/10 bg-[#131722] p-4">
                    <div className="mb-3 flex items-center justify-between">
                      <div className="flex gap-1.5">
                        {(['poster', 'hero', 'logo'] as const).map((k) => {
                          const count =
                            k === 'poster'
                              ? artCandidates.posters.length
                              : k === 'hero'
                              ? artCandidates.heroes.length
                              : artCandidates.logos.length;
                          return (
                            <button
                              key={k}
                              type="button"
                              onClick={() => setActiveArtPickerKind(k)}
                              className={`rounded-lg px-2.5 py-1 text-xs font-medium capitalize ${
                                activeArtPickerKind === k
                                  ? 'bg-[#06C8C8]/18 text-[#2DD4BF]'
                                  : 'text-slate-400 hover:text-white'
                              }`}
                            >
                              {k}s ({count})
                            </button>
                          );
                        })}
                      </div>
                      <button
                        type="button"
                        onClick={() => setActiveArtPickerKind(null)}
                        className="text-xs text-slate-400 hover:text-white"
                      >
                        Close picker
                      </button>
                    </div>
                    {activeCandidatesList.length === 0 ? (
                      <p className="py-4 text-center text-xs text-slate-500">
                        No {activeArtPickerKind} candidates returned by {artSource}.
                      </p>
                    ) : (
                      <div className="grid max-h-56 grid-cols-3 gap-2.5 overflow-y-auto sm:grid-cols-4">
                        {activeCandidatesList.map((cand, i) => (
                          <button
                            key={`${cand.url}-${i}`}
                            type="button"
                            onClick={() => void handleApplyCandidate(activeArtPickerKind, cand)}
                            className="group overflow-hidden rounded-lg border border-white/10 bg-[#0E1015] text-left hover:border-[#06C8C8]"
                          >
                            <div
                              className={`overflow-hidden ${
                                activeArtPickerKind === 'poster'
                                  ? 'aspect-[2/3]'
                                  : activeArtPickerKind === 'hero'
                                  ? 'aspect-video'
                                  : 'aspect-[3/1] p-2'
                              }`}
                            >
                              <img
                                src={cand.thumb_url || cand.url}
                                alt=""
                                loading="lazy"
                                className={`h-full w-full ${
                                  activeArtPickerKind === 'logo'
                                    ? 'object-contain'
                                    : 'object-cover'
                                }`}
                              />
                            </div>
                            <div className="px-2 py-1 text-[10px] text-slate-400">
                              {(cand.width ?? 0) > 0 && (cand.height ?? 0) > 0
                                ? `${cand.width}×${cand.height}`
                                : cand.source}
                            </div>
                          </button>
                        ))}
                      </div>
                    )}
                  </div>
                )}

                <div className="grid grid-cols-1 gap-5 md:grid-cols-[200px_1fr]">
                  {/* 2:3 Poster */}
                  <div className="space-y-2.5">
                    <span className="block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                      Poster (2:3)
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
                    <div className="grid grid-cols-2 gap-1.5">
                      <button
                        type="button"
                        onClick={() => setUrlPromptKind('poster')}
                        className="flex items-center justify-center gap-1 rounded-lg border border-white/10 bg-[#1A202E] py-1.5 text-[11px] text-slate-200 hover:border-[#06C8C8]/50"
                      >
                        <Link2 className="h-3 w-3" /> From URL
                      </button>
                      <button
                        type="button"
                        onClick={() => void handleLocalFile('poster')}
                        className="flex items-center justify-center gap-1 rounded-lg border border-white/10 bg-[#1A202E] py-1.5 text-[11px] text-slate-200 hover:border-[#06C8C8]/50"
                      >
                        <FolderOpen className="h-3 w-3" /> Local File
                      </button>
                    </div>
                  </div>

                  {/* Hero + Clear Logo */}
                  <div className="space-y-5">
                    <div className="space-y-2.5">
                      <span className="block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                        Hero Backdrop (16:9)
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
                            No hero backdrop set
                          </div>
                        )}
                      </div>
                      <div className="flex flex-wrap gap-2">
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
                      </div>
                    </div>

                    <div className="space-y-2.5">
                      <span className="block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                        Clear Logo (PNG/WebP)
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
                      </div>
                    </div>
                  </div>
                </div>
              </div>
            )}

            {tab === 'sources' && !isBulk && singleGame && (
              <div className="space-y-3">
                <p className="text-xs text-slate-400">
                  Linked launcher editions and ROM paths for this game.
                </p>
                {(singleGame.sources ?? []).length === 0 ? (
                  <p className="rounded-xl border border-dashed border-white/10 p-6 text-center text-xs text-slate-500">
                    No sources linked to this game.
                  </p>
                ) : (
                  (singleGame.sources ?? []).map((src) => (
                    <div
                      key={src.id}
                      className="rounded-xl border border-white/[0.08] bg-[#131722] p-4"
                    >
                      <div className="flex items-center justify-between">
                        <div className="flex items-center gap-2.5">
                          <StoreIcon store={src.launcher_type} className="h-4 w-4 text-[#06C8C8]" />
                          <span className="text-sm font-semibold text-slate-100">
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
                      <div className="mt-2.5 space-y-1 font-mono text-[11px] text-slate-400">
                        {src.executable_path && <div>EXE: {src.executable_path}</div>}
                        {src.rom_path && <div>ROM: {src.rom_path}</div>}
                        {src.install_dir && <div>DIR: {src.install_dir}</div>}
                        {src.launch_uri && <div>URI: {src.launch_uri}</div>}
                      </div>
                    </div>
                  ))
                )}
              </div>
            )}
          </div>
        </div>

        {/* Footer */}
        <div className="flex shrink-0 items-center justify-between border-t border-white/[0.07] bg-[#131722]/70 px-6 py-3.5">
          <button
            type="button"
            onClick={() => {
              onClose();
              requestRemoveGames(targetGames.map((g) => g.id));
            }}
            className="flex items-center gap-1.5 rounded-lg border border-rose-500/30 bg-rose-500/10 px-3 py-2 text-xs font-medium text-rose-300 hover:bg-rose-500/20"
          >
            <Trash2 className="h-3.5 w-3.5" />
            Remove
          </button>

          <div className="flex items-center gap-2.5">
            <button
              type="button"
              onClick={onClose}
              className="rounded-lg border border-white/10 bg-[#1A202E] px-4 py-2 text-xs font-medium text-slate-200 hover:bg-[#232B3D]"
            >
              Cancel
            </button>
            <button
              type="button"
              disabled={saving}
              onClick={() => void handleSave()}
              className="rounded-lg bg-[#06C8C8] px-5 py-2 text-xs font-semibold text-[#081214] shadow-[0_0_14px_rgba(6,200,200,0.3)] hover:bg-[#1ADADA] disabled:opacity-50"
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
  );
}
