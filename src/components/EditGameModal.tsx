import { useEffect, useMemo, useRef, useState } from 'react';
import {
  Check,
  Globe,
  Image as ImageIcon,
  Layers,
  Link2,
  Plus,
  RefreshCw,
  Search,
  Settings2,
  Trash2,
  Upload,
  X,
} from 'lucide-react';
import { useArcus } from '../store/ArcusStore';
import type {
  CompletionStatus,
  ControllerSupport,
  Game,
  GameSource,
} from '../types/arcus';
import { formatPlaytime, formatRelativeDate, LAUNCHER_LABELS, STATUS_LABELS } from '../lib/format';
import { StoreBadge } from './StoreIcons';

type EditTab = 'general' | 'series' | 'artwork' | 'sources';

export function EditGameModal({ gameId, onClose }: { gameId: string; onClose: () => void }) {
  const {
    games,
    series,
    categories,
    getGameCategoryIds,
    updateGame,
    setGameCategories,
    createSeries,
    createCategory,
    pushToast,
  } = useArcus();

  const game = games.find((g) => g.id === gameId);
  const [tab, setTab] = useState<EditTab>('general');

  // Local editable form state
  const [title, setTitle] = useState(game?.title ?? '');
  const [sortTitle, setSortTitle] = useState(game?.sort_title ?? '');
  const [releaseDate, setReleaseDate] = useState(game?.release_date ?? '');
  const [developer, setDeveloper] = useState(game?.developer ?? '');
  const [publisher, setPublisher] = useState(game?.publisher ?? '');
  const [controllerSupport, setControllerSupport] = useState<ControllerSupport>(
    game?.controller_support ?? 'full'
  );
  const [status, setStatus] = useState<CompletionStatus>(game?.completion_status ?? 'unplayed');
  const [platform, setPlatform] = useState(game?.sources?.[0]?.platform_label ?? 'PC');
  const [description, setDescription] = useState(game?.description ?? '');
  const [playtimeHours, setPlaytimeHours] = useState(
    String(Math.round(((game?.total_playtime_sec ?? 0) / 3600) * 10) / 10)
  );

  // Series & Categories
  const currentSeries = series.find((s) => s.id === game?.series_id);
  const [mainSeriesId, setMainSeriesId] = useState<string>(
    currentSeries?.parent_series_id ?? currentSeries?.id ?? ''
  );
  const [subSeriesId, setSubSeriesId] = useState<string>(
    currentSeries?.parent_series_id ? currentSeries.id : ''
  );
  const [lockSeries, setLockSeries] = useState(true);
  const [selectedCategories, setSelectedCategories] = useState<string[]>(
    game ? getGameCategoryIds(game.id) : []
  );
  const [categorySearch, setCategorySearch] = useState('');
  const [newCategoryName, setNewCategoryName] = useState('');
  const [newSeriesName, setNewSeriesName] = useState('');
  const [showNewSeries, setShowNewSeries] = useState(false);
  const [newSubSeriesName, setNewSubSeriesName] = useState('');
  const [showNewSubSeries, setShowNewSubSeries] = useState(false);

  // Artwork
  const [posterPath, setPosterPath] = useState(game?.poster_path ?? '');
  const [heroPath, setHeroPath] = useState(game?.hero_path ?? '');
  const [logoPath, setLogoPath] = useState(game?.logo_path ?? '');
  const [urlPromptTarget, setUrlPromptTarget] = useState<'poster' | 'hero' | 'logo' | null>(null);
  const [urlInput, setUrlInput] = useState('');
  const fileInputRef = useRef<HTMLInputElement>(null);
  const fileTargetRef = useRef<'poster' | 'hero' | 'logo'>('poster');

  // Sources
  const [sources, setSources] = useState<GameSource[]>(game?.sources ?? []);
  const defaultSource = sources.find((s) => s.is_default) ?? sources[0];
  const [launchTarget, setLaunchTarget] = useState(
    defaultSource?.launch_uri ?? defaultSource?.executable_path ?? ''
  );
  const [launchArgs, setLaunchArgs] = useState(defaultSource?.launch_args ?? '');

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onClose]);

  const topSeries = useMemo(() => series.filter((s) => s.parent_series_id === null), [series]);
  const subSeriesOptions = useMemo(
    () => series.filter((s) => s.parent_series_id === mainSeriesId && mainSeriesId !== ''),
    [series, mainSeriesId]
  );
  const filteredCategories = useMemo(
    () =>
      categories.filter((c) =>
        c.name.toLowerCase().includes(categorySearch.trim().toLowerCase())
      ),
    [categories, categorySearch]
  );

  if (!game) return null;

  const handleSave = () => {
    const finalSeriesId = subSeriesId || mainSeriesId || null;
    const hoursNum = Number.parseFloat(playtimeHours);
    const totalSec = Number.isFinite(hoursNum) && hoursNum >= 0 ? Math.round(hoursNum * 3600) : game.total_playtime_sec;

    const updatedSources = sources.map((s) => {
      if (defaultSource && s.id === defaultSource.id) {
        return {
          ...s,
          platform_label: platform,
          launch_args: launchArgs || null,
          launch_uri: s.executable_path ? s.launch_uri : launchTarget || s.launch_uri,
          executable_path: s.executable_path ? launchTarget || s.executable_path : s.executable_path,
        };
      }
      return s;
    });

    const updated: Game = {
      ...game,
      title: title.trim() || game.title,
      sort_title: sortTitle.trim() || title.trim() || game.sort_title,
      release_date: releaseDate || null,
      developer: developer.trim() || null,
      publisher: publisher.trim() || null,
      controller_support: controllerSupport,
      completion_status: status,
      description: description.trim() || null,
      total_playtime_sec: totalSec,
      series_id: finalSeriesId,
      poster_path: posterPath || null,
      hero_path: heroPath || null,
      logo_path: logoPath || null,
      sources: updatedSources,
    };

    updateGame(updated);
    setGameCategories(game.id, selectedCategories);
    onClose();
  };

  const toggleCategory = (catId: string) => {
    setSelectedCategories((prev) =>
      prev.includes(catId) ? prev.filter((id) => id !== catId) : [...prev, catId]
    );
  };

  const handleCreateCategory = () => {
    const clean = newCategoryName.trim();
    if (!clean) return;
    const created = createCategory(clean);
    setSelectedCategories((prev) => [...prev, created.id]);
    setNewCategoryName('');
  };

  const handleCreateSeries = () => {
    const clean = newSeriesName.trim();
    if (!clean) return;
    const created = createSeries(clean, null);
    setMainSeriesId(created.id);
    setSubSeriesId('');
    setNewSeriesName('');
    setShowNewSeries(false);
  };

  const handleCreateSubSeries = () => {
    const clean = newSubSeriesName.trim();
    if (!clean || !mainSeriesId) return;
    const created = createSeries(clean, mainSeriesId);
    setSubSeriesId(created.id);
    setNewSubSeriesName('');
    setShowNewSubSeries(false);
  };

  const triggerLocalFile = (target: 'poster' | 'hero' | 'logo') => {
    fileTargetRef.current = target;
    fileInputRef.current?.click();
  };

  const handleFileChange = (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    const reader = new FileReader();
    reader.onload = () => {
      const result = String(reader.result);
      if (fileTargetRef.current === 'poster') setPosterPath(result);
      if (fileTargetRef.current === 'hero') setHeroPath(result);
      if (fileTargetRef.current === 'logo') setLogoPath(result);
      pushToast('Local image loaded', file.name, 'success');
    };
    reader.readAsDataURL(file);
    e.target.value = '';
  };

  const tabs: { id: EditTab; label: string; icon: React.ReactNode }[] = [
    { id: 'general', label: 'General', icon: <Settings2 className="h-4 w-4" /> },
    { id: 'series', label: 'Series & Categories', icon: <Layers className="h-4 w-4" /> },
    { id: 'artwork', label: 'Artwork', icon: <ImageIcon className="h-4 w-4" /> },
    { id: 'sources', label: 'Sources & Launch', icon: <Globe className="h-4 w-4" /> },
  ];

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm"
      onClick={onClose}
    >
      <div
        className="arcus-animate-in flex h-[610px] w-full max-w-4xl flex-col overflow-hidden rounded-2xl border border-white/12 bg-[#161B26] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header */}
        <div className="flex items-center justify-between border-b border-white/[0.07] px-6 py-4">
          <h2 className="truncate text-lg font-semibold text-slate-100">
            Edit Game: {game.title}
          </h2>
          <button
            type="button"
            onClick={onClose}
            className="rounded-lg p-1.5 text-slate-400 transition-colors hover:bg-white/6 hover:text-white"
            aria-label="Close modal"
          >
            <X className="h-5 w-5" />
          </button>
        </div>

        {/* Body */}
        <div className="flex min-h-0 flex-1">
          {/* Left Tab Nav */}
          <nav className="w-52 shrink-0 border-r border-white/[0.07] bg-[#131722]/70 p-3">
            <div className="space-y-1">
              {tabs.map((t) => {
                const active = tab === t.id;
                return (
                  <button
                    key={t.id}
                    type="button"
                    onClick={() => setTab(t.id)}
                    className={`flex w-full items-center gap-2.5 rounded-lg px-3 py-2.5 text-left text-[13px] font-medium transition-colors ${
                      active
                        ? 'border border-[#06C8C8]/25 bg-[#06C8C8]/16 text-[#2DD4BF]'
                        : 'text-slate-300 hover:bg-white/[0.04] hover:text-white'
                    }`}
                  >
                    {t.icon}
                    <span>{t.label}</span>
                  </button>
                );
              })}
            </div>
          </nav>

          {/* Tab Content */}
          <div className="flex-1 overflow-y-auto p-6">
            {tab === 'general' && (
              <div className="space-y-4">
                <div className="grid grid-cols-2 gap-4">
                  <label className="block">
                    <span className="mb-1.5 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                      Title
                    </span>
                    <input
                      value={title}
                      onChange={(e) => setTitle(e.target.value)}
                      className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-sm text-slate-100 outline-none focus:border-[#06C8C8]/60"
                    />
                  </label>
                  <label className="block">
                    <span className="mb-1.5 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                      Sort Title
                    </span>
                    <input
                      value={sortTitle}
                      onChange={(e) => setSortTitle(e.target.value)}
                      className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-sm text-slate-100 outline-none focus:border-[#06C8C8]/60"
                    />
                  </label>
                </div>

                <div className="grid grid-cols-3 gap-4">
                  <label className="block">
                    <span className="mb-1.5 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                      Release Date
                    </span>
                    <input
                      type="date"
                      value={releaseDate}
                      onChange={(e) => setReleaseDate(e.target.value)}
                      className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-sm text-slate-100 outline-none focus:border-[#06C8C8]/60"
                    />
                  </label>
                  <label className="block">
                    <span className="mb-1.5 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                      Developer
                    </span>
                    <input
                      value={developer}
                      onChange={(e) => setDeveloper(e.target.value)}
                      className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-sm text-slate-100 outline-none focus:border-[#06C8C8]/60"
                    />
                  </label>
                  <label className="block">
                    <span className="mb-1.5 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                      Publisher
                    </span>
                    <input
                      value={publisher}
                      onChange={(e) => setPublisher(e.target.value)}
                      className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-sm text-slate-100 outline-none focus:border-[#06C8C8]/60"
                    />
                  </label>
                </div>

                <div className="grid grid-cols-2 gap-4">
                  <div>
                    <span className="mb-2 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                      Controller Support
                    </span>
                    <div className="flex items-center gap-2">
                      {(['full', 'partial', 'km_only'] as ControllerSupport[]).map((opt) => (
                        <button
                          key={opt}
                          type="button"
                          onClick={() => setControllerSupport(opt)}
                          className={`flex-1 rounded-lg border px-2.5 py-2 text-xs font-medium transition-colors ${
                            controllerSupport === opt
                              ? 'border-[#06C8C8] bg-[#06C8C8]/16 text-[#2DD4BF]'
                              : 'border-white/10 bg-[#0E1015] text-slate-400 hover:text-slate-200'
                          }`}
                        >
                          {opt === 'full' ? 'Full' : opt === 'partial' ? 'Partial' : 'K&M Only'}
                        </button>
                      ))}
                    </div>
                  </div>
                  <div className="grid grid-cols-2 gap-3">
                    <label className="block">
                      <span className="mb-2 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                        Status
                      </span>
                      <select
                        value={status}
                        onChange={(e) => setStatus(e.target.value as CompletionStatus)}
                        className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-2.5 py-2 text-xs text-slate-100 outline-none focus:border-[#06C8C8]/60"
                      >
                        {(['unplayed', 'playing', 'completed', 'dropped'] as CompletionStatus[]).map((st) => (
                          <option key={st} value={st}>
                            {STATUS_LABELS[st]}
                          </option>
                        ))}
                      </select>
                    </label>
                    <label className="block">
                      <span className="mb-2 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                        Platform
                      </span>
                      <input
                        value={platform}
                        onChange={(e) => setPlatform(e.target.value)}
                        className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-2.5 py-2 text-xs text-slate-100 outline-none focus:border-[#06C8C8]/60"
                      />
                    </label>
                  </div>
                </div>

                <label className="block">
                  <span className="mb-1.5 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                    Synopsis
                  </span>
                  <textarea
                    rows={4}
                    value={description}
                    onChange={(e) => setDescription(e.target.value)}
                    className="w-full resize-none rounded-lg border border-white/10 bg-[#0E1015] p-3 text-sm text-slate-200 outline-none focus:border-[#06C8C8]/60"
                  />
                </label>

                <div className="flex items-center justify-between rounded-xl border border-white/[0.07] bg-[#0E1015]/70 px-4 py-3 text-xs">
                  <div className="flex items-center gap-3">
                    <span className="text-slate-400">Playtime (hours):</span>
                    <input
                      type="number"
                      step="0.5"
                      min="0"
                      value={playtimeHours}
                      onChange={(e) => setPlaytimeHours(e.target.value)}
                      className="w-20 rounded-md border border-white/10 bg-[#161B26] px-2 py-1 text-slate-100 outline-none focus:border-[#06C8C8]/60"
                    />
                    <span className="text-slate-500">({formatPlaytime(game.total_playtime_sec)})</span>
                  </div>
                  <span className="text-slate-400">
                    Last Played: <strong className="text-slate-200">{formatRelativeDate(game.last_played_at)}</strong>
                  </span>
                </div>
              </div>
            )}

            {tab === 'series' && (
              <div className="space-y-5">
                {/* Main Series */}
                <div>
                  <span className="mb-1.5 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                    Main Series
                  </span>
                  <div className="flex gap-2">
                    <select
                      value={mainSeriesId}
                      onChange={(e) => {
                        setMainSeriesId(e.target.value);
                        setSubSeriesId('');
                      }}
                      className="flex-1 rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-sm text-slate-100 outline-none focus:border-[#06C8C8]/60"
                    >
                      <option value="">None / Standalone</option>
                      {topSeries.map((s) => (
                        <option key={s.id} value={s.id}>
                          {s.name}
                        </option>
                      ))}
                    </select>
                    <button
                      type="button"
                      onClick={() => setShowNewSeries((v) => !v)}
                      className="flex shrink-0 items-center gap-1.5 rounded-lg border border-[#06C8C8]/45 bg-[#06C8C8]/10 px-3 py-2 text-xs font-semibold text-[#2DD4BF] hover:bg-[#06C8C8]/20"
                    >
                      <Plus className="h-3.5 w-3.5" />
                      New Series
                    </button>
                  </div>
                  {showNewSeries && (
                    <div className="mt-2 flex gap-2">
                      <input
                        value={newSeriesName}
                        onChange={(e) => setNewSeriesName(e.target.value)}
                        placeholder="Enter new series name..."
                        className="flex-1 rounded-lg border border-white/10 bg-[#0E1015] px-3 py-1.5 text-xs text-slate-100 outline-none focus:border-[#06C8C8]"
                      />
                      <button
                        type="button"
                        onClick={handleCreateSeries}
                        className="rounded-lg bg-[#06C8C8] px-3 py-1.5 text-xs font-semibold text-[#081214]"
                      >
                        Create
                      </button>
                    </div>
                  )}
                </div>

                {/* Sub-Series */}
                <div>
                  <span className="mb-1.5 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                    Sub-Series (Optional)
                  </span>
                  <div className="flex gap-2">
                    <select
                      disabled={!mainSeriesId}
                      value={subSeriesId}
                      onChange={(e) => setSubSeriesId(e.target.value)}
                      className="flex-1 rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-sm text-slate-100 outline-none focus:border-[#06C8C8]/60 disabled:opacity-45"
                    >
                      <option value="">Main Series (Root)</option>
                      {subSeriesOptions.map((sub) => (
                        <option key={sub.id} value={sub.id}>
                          {sub.name}
                        </option>
                      ))}
                    </select>
                    <button
                      type="button"
                      disabled={!mainSeriesId}
                      onClick={() => setShowNewSubSeries((v) => !v)}
                      className="flex shrink-0 items-center gap-1.5 rounded-lg border border-[#06C8C8]/45 bg-[#06C8C8]/10 px-3 py-2 text-xs font-semibold text-[#2DD4BF] hover:bg-[#06C8C8]/20 disabled:opacity-40"
                    >
                      <Plus className="h-3.5 w-3.5" />
                      New Sub-Series
                    </button>
                  </div>
                  {showNewSubSeries && mainSeriesId && (
                    <div className="mt-2 flex gap-2">
                      <input
                        value={newSubSeriesName}
                        onChange={(e) => setNewSubSeriesName(e.target.value)}
                        placeholder="Enter new sub-series name..."
                        className="flex-1 rounded-lg border border-white/10 bg-[#0E1015] px-3 py-1.5 text-xs text-slate-100 outline-none focus:border-[#06C8C8]"
                      />
                      <button
                        type="button"
                        onClick={handleCreateSubSeries}
                        className="rounded-lg bg-[#06C8C8] px-3 py-1.5 text-xs font-semibold text-[#081214]"
                      >
                        Create
                      </button>
                    </div>
                  )}

                  <label className="mt-3 flex cursor-pointer items-center gap-2.5 text-xs text-slate-300">
                    <input
                      type="checkbox"
                      checked={lockSeries}
                      onChange={(e) => setLockSeries(e.target.checked)}
                      className="h-4 w-4 rounded border-white/20 accent-[#06C8C8]"
                    />
                    Lock series assignment (prevent Smart Match override)
                  </label>
                </div>

                <div className="h-px bg-white/[0.07]" />

                {/* Categories */}
                <div>
                  <span className="mb-2 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                    Categories
                  </span>
                  <div className="mb-3 flex items-center gap-2 rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2">
                    <Search className="h-3.5 w-3.5 text-slate-500" />
                    <input
                      value={categorySearch}
                      onChange={(e) => setCategorySearch(e.target.value)}
                      placeholder="Search categories..."
                      className="w-full bg-transparent text-xs text-slate-100 placeholder-slate-500 outline-none"
                    />
                  </div>

                  <div className="flex flex-wrap gap-2">
                    {filteredCategories.map((cat) => {
                      const active = selectedCategories.includes(cat.id);
                      return (
                        <button
                          key={cat.id}
                          type="button"
                          onClick={() => toggleCategory(cat.id)}
                          className={`flex items-center gap-1.5 rounded-lg border px-3 py-1.5 text-xs font-medium transition-colors ${
                            active
                              ? 'border-[#06C8C8] bg-[#06C8C8] text-[#081214]'
                              : 'border-white/12 bg-[#0E1015] text-slate-300 hover:border-white/25'
                          }`}
                        >
                          {active && <Check className="h-3.5 w-3.5" />}
                          {cat.name}
                        </button>
                      );
                    })}
                  </div>

                  <div className="mt-4 flex gap-2">
                    <input
                      value={newCategoryName}
                      onChange={(e) => setNewCategoryName(e.target.value)}
                      onKeyDown={(e) => {
                        if (e.key === 'Enter') handleCreateCategory();
                      }}
                      placeholder="+ Add new category..."
                      className="flex-1 rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 text-xs text-slate-100 placeholder-slate-500 outline-none focus:border-[#06C8C8]/60"
                    />
                    <button
                      type="button"
                      onClick={handleCreateCategory}
                      className="rounded-lg bg-[#06C8C8] px-4 py-2 text-xs font-semibold text-[#081214] hover:bg-[#1ADADA]"
                    >
                      Create
                    </button>
                  </div>
                </div>
              </div>
            )}

            {tab === 'artwork' && (
              <div className="grid grid-cols-[190px_1fr] gap-6">
                <input
                  ref={fileInputRef}
                  type="file"
                  accept="image/*"
                  className="hidden"
                  onChange={handleFileChange}
                />

                {/* Poster 2:3 */}
                <div>
                  <span className="mb-2 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                    Poster (2:3)
                  </span>
                  <div className="aspect-[2/3] w-full overflow-hidden rounded-xl border border-white/10 bg-[#0E1015]">
                    {posterPath ? (
                      <img src={posterPath} alt="Poster preview" className="h-full w-full object-cover" />
                    ) : (
                      <div className="flex h-full items-center justify-center text-xs text-slate-500">
                        No Poster
                      </div>
                    )}
                  </div>
                  <div className="mt-2.5 flex flex-col gap-1.5">
                    <button
                      type="button"
                      onClick={() => pushToast('SteamGridDB Picker', 'Showing cached grids for ' + game.title, 'info')}
                      className="flex items-center justify-center gap-1.5 rounded-lg bg-[#06C8C8]/16 px-2.5 py-1.5 text-xs font-medium text-[#2DD4BF] hover:bg-[#06C8C8]/25"
                    >
                      <ImageIcon className="h-3.5 w-3.5" /> SteamGridDB
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        setUrlPromptTarget('poster');
                        setUrlInput('');
                      }}
                      className="flex items-center justify-center gap-1.5 rounded-lg border border-white/10 bg-[#0E1015] px-2.5 py-1.5 text-xs text-slate-300 hover:border-white/25"
                    >
                      <Link2 className="h-3.5 w-3.5" /> From URL
                    </button>
                    <button
                      type="button"
                      onClick={() => triggerLocalFile('poster')}
                      className="flex items-center justify-center gap-1.5 rounded-lg border border-white/10 bg-[#0E1015] px-2.5 py-1.5 text-xs text-slate-300 hover:border-white/25"
                    >
                      <Upload className="h-3.5 w-3.5" /> Local File
                    </button>
                  </div>
                </div>

                {/* Hero + Logo */}
                <div className="space-y-5">
                  <div>
                    <span className="mb-2 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                      Hero Backdrop (16:9)
                    </span>
                    <div className="aspect-[16/9] w-full overflow-hidden rounded-xl border border-white/10 bg-[#0E1015]">
                      {heroPath ? (
                        <img src={heroPath} alt="Hero preview" className="h-full w-full object-cover" />
                      ) : (
                        <div className="flex h-full items-center justify-center text-xs text-slate-500">
                          No Hero Backdrop
                        </div>
                      )}
                    </div>
                    <div className="mt-2 flex gap-2">
                      <button
                        type="button"
                        onClick={() => pushToast('SteamGridDB Heroes', 'Showing top community hero art.', 'info')}
                        className="rounded-lg bg-[#06C8C8]/16 px-3 py-1.5 text-xs font-medium text-[#2DD4BF] hover:bg-[#06C8C8]/25"
                      >
                        SteamGridDB
                      </button>
                      <button
                        type="button"
                        onClick={() => {
                          setUrlPromptTarget('hero');
                          setUrlInput('');
                        }}
                        className="rounded-lg border border-white/10 bg-[#0E1015] px-3 py-1.5 text-xs text-slate-300 hover:border-white/25"
                      >
                        From URL
                      </button>
                      <button
                        type="button"
                        onClick={() => triggerLocalFile('hero')}
                        className="rounded-lg border border-white/10 bg-[#0E1015] px-3 py-1.5 text-xs text-slate-300 hover:border-white/25"
                      >
                        Local File
                      </button>
                    </div>
                  </div>

                  <div>
                    <span className="mb-2 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                      Clear Logo (Transparent PNG)
                    </span>
                    <div className="flex h-24 w-full items-center justify-center overflow-hidden rounded-xl border border-white/10 bg-[#0E1015] p-4">
                      {logoPath ? (
                        <img src={logoPath} alt="Logo preview" className="max-h-14 w-auto object-contain" />
                      ) : (
                        <span className="text-xs text-slate-500">No Clear Logo</span>
                      )}
                    </div>
                    <div className="mt-2 flex gap-2">
                      <button
                        type="button"
                        onClick={() => pushToast('SteamGridDB Logos', 'Showing transparent clear logos.', 'info')}
                        className="rounded-lg bg-[#06C8C8]/16 px-3 py-1.5 text-xs font-medium text-[#2DD4BF] hover:bg-[#06C8C8]/25"
                      >
                        SteamGridDB
                      </button>
                      <button
                        type="button"
                        onClick={() => {
                          setUrlPromptTarget('logo');
                          setUrlInput('');
                        }}
                        className="rounded-lg border border-white/10 bg-[#0E1015] px-3 py-1.5 text-xs text-slate-300 hover:border-white/25"
                      >
                        From URL
                      </button>
                      <button
                        type="button"
                        onClick={() => triggerLocalFile('logo')}
                        className="rounded-lg border border-white/10 bg-[#0E1015] px-3 py-1.5 text-xs text-slate-300 hover:border-white/25"
                      >
                        Local File
                      </button>
                    </div>
                  </div>

                  {urlPromptTarget && (
                    <div className="flex gap-2 rounded-xl border border-[#06C8C8]/35 bg-[#0E1015] p-3">
                      <input
                        value={urlInput}
                        onChange={(e) => setUrlInput(e.target.value)}
                        placeholder={`Paste image URL for ${urlPromptTarget}...`}
                        className="flex-1 bg-transparent text-xs text-slate-100 outline-none"
                      />
                      <button
                        type="button"
                        onClick={() => {
                          if (urlInput.trim()) {
                            if (urlPromptTarget === 'poster') setPosterPath(urlInput.trim());
                            if (urlPromptTarget === 'hero') setHeroPath(urlInput.trim());
                            if (urlPromptTarget === 'logo') setLogoPath(urlInput.trim());
                          }
                          setUrlPromptTarget(null);
                        }}
                        className="rounded-lg bg-[#06C8C8] px-3 py-1 text-xs font-semibold text-[#081214]"
                      >
                        Apply
                      </button>
                    </div>
                  )}
                </div>
              </div>
            )}

            {tab === 'sources' && (
              <div className="space-y-5">
                <div>
                  <span className="mb-2 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                    Linked Copies / Sources
                  </span>
                  <div className="space-y-2">
                    {sources.map((s) => (
                      <div
                        key={s.id}
                        className="flex items-center justify-between rounded-xl border border-white/[0.08] bg-[#0E1015] px-3.5 py-2.5"
                      >
                        <div className="flex items-center gap-3">
                          <input
                            type="radio"
                            name="default-source"
                            checked={s.is_default}
                            onChange={() =>
                              setSources((prev) =>
                                prev.map((item) => ({ ...item, is_default: item.id === s.id }))
                              )
                            }
                            className="accent-[#06C8C8]"
                          />
                          <StoreBadge store={s.launcher_type} size="sm" />
                          <div>
                            <p className="text-xs font-medium text-slate-100">
                              {LAUNCHER_LABELS[s.launcher_type]}
                              {s.edition_label ? ` • ${s.edition_label}` : ''}
                            </p>
                            <p className="text-[11px] text-slate-500">
                              {s.is_installed ? 'Installed' : 'Uninstalled'} • {s.platform_label}
                              {s.is_default ? ' • Default' : ''}
                            </p>
                          </div>
                        </div>
                        <button
                          type="button"
                          disabled={sources.length <= 1}
                          onClick={() => setSources((prev) => prev.filter((item) => item.id !== s.id))}
                          className="flex items-center gap-1 rounded-lg px-2 py-1 text-[11px] text-rose-400 transition-colors hover:bg-rose-500/12 disabled:opacity-30"
                        >
                          <Trash2 className="h-3.5 w-3.5" />
                          Unlink
                        </button>
                      </div>
                    ))}
                  </div>
                </div>

                <div className="h-px bg-white/[0.07]" />

                <div className="space-y-3">
                  <label className="block">
                    <span className="mb-1.5 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                      Launch Target
                    </span>
                    <input
                      value={launchTarget}
                      onChange={(e) => setLaunchTarget(e.target.value)}
                      placeholder="steam://rungameid/... or C:\Games\game.exe"
                      className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 font-mono text-xs text-slate-200 outline-none focus:border-[#06C8C8]/60"
                    />
                  </label>
                  <label className="block">
                    <span className="mb-1.5 block text-[11px] font-semibold tracking-wider text-slate-400 uppercase">
                      Launch Arguments
                    </span>
                    <input
                      value={launchArgs}
                      onChange={(e) => setLaunchArgs(e.target.value)}
                      placeholder="-dx11 -novid"
                      className="w-full rounded-lg border border-white/10 bg-[#0E1015] px-3 py-2 font-mono text-xs text-slate-200 outline-none focus:border-[#06C8C8]/60"
                    />
                  </label>
                </div>
              </div>
            )}
          </div>
        </div>

        {/* Footer */}
        <div className="flex items-center justify-between border-t border-white/[0.07] bg-[#131722]/70 px-6 py-3.5">
          <button
            type="button"
            onClick={() => pushToast('Metadata refreshed', `Matched ${game.title} via IGDB / Steam Store.`, 'success')}
            className="flex items-center gap-1.5 rounded-lg border border-white/12 bg-[#1A202E] px-3.5 py-2 text-xs font-medium text-slate-200 hover:border-white/25"
          >
            <RefreshCw className="h-3.5 w-3.5" />
            Re-fetch Metadata
          </button>

          <div className="flex items-center gap-2.5">
            <button
              type="button"
              onClick={onClose}
              className="rounded-lg border border-white/10 bg-[#1A202E] px-4 py-2 text-xs font-medium text-slate-200 hover:border-white/20"
            >
              Cancel
            </button>
            <button
              type="button"
              onClick={handleSave}
              className="rounded-lg bg-[#06C8C8] px-5 py-2 text-xs font-semibold text-[#081214] shadow-[0_0_16px_rgba(6,200,200,0.3)] hover:bg-[#1ADADA]"
            >
              Save Changes
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
