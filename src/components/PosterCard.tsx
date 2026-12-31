import {
  memo,
  type ReactNode,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import { createPortal } from 'react-dom';
import { Check, CloudDownload, EyeOff, Link2Off, Pencil, Play, Plus } from 'lucide-react';
import type { CoverFitMode, Game, Series } from '../types/arcus';
import { useArcusBannerSettings, useCollectionDropHover } from '../store/ArcusStore';
import {
  compareNamesAZ,
  COVER_ASPECT_CLASS,
  LAUNCHER_LABELS,
  parseDDMMYYYYToIso,
  resolveSmartCoverFitClass,
} from '../lib/format';
import {
  resolveCollectionBannerUrl,
  resolveGameBannerUrl,
  toAssetUrl,
  toThumbAssetUrl,
} from '../lib/artwork';

function sortGamesByReleaseDate(list: Game[]): Game[] {
  return [...list].sort((a, b) => {
    const da = a.release_date ? parseDDMMYYYYToIso(a.release_date) : null;
    const db = b.release_date ? parseDDMMYYYYToIso(b.release_date) : null;
    if (da && db) {
      const cmp = da.localeCompare(db);
      if (cmp !== 0) return cmp;
    } else if (da && !db) {
      return -1;
    } else if (!da && db) {
      return 1;
    }
    return compareNamesAZ(a.sort_title || a.title, b.sort_title || b.title);
  });
}

function useFloatingMenu(open: boolean, setOpen: (v: boolean) => void, estHeight: number) {
  const btnRef = useRef<HTMLButtonElement | null>(null);
  const menuRef = useRef<HTMLDivElement | null>(null);
  const [pos, setPos] = useState<{ left: number; top: number } | null>(null);

  useLayoutEffect(() => {
    if (!open || !btnRef.current) {
      setPos(null);
      return;
    }
    const btnRect = btnRef.current.getBoundingClientRect();
    const width = menuRef.current?.offsetWidth || 240;
    const height = menuRef.current?.offsetHeight || estHeight;
    const pad = 8;

    const left = Math.max(
      pad,
      Math.min(btnRect.left + btnRect.width / 2 - width / 2, window.innerWidth - width - pad)
    );
    let top = btnRect.bottom + 6;
    if (top + height > window.innerHeight - pad) {
      const aboveTop = btnRect.top - height - 6;
      top = aboveTop >= pad ? aboveTop : Math.max(pad, window.innerHeight - height - pad);
    } else {
      top = Math.max(pad, top);
    }
    setPos({ left, top });
  }, [open, estHeight]);

  useEffect(() => {
    if (!open) return;
    const handleMouseDown = (e: MouseEvent) => {
      const target = e.target as Node | null;
      if (menuRef.current?.contains(target) || btnRef.current?.contains(target)) return;
      setOpen(false);
    };
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        setOpen(false);
      }
    };
    const close = () => setOpen(false);
    const handleScroll = (e: Event) => {
      if (menuRef.current?.contains(e.target as Node | null)) return;
      setOpen(false);
    };

    document.addEventListener('mousedown', handleMouseDown);
    document.addEventListener('keydown', handleKeyDown, true);
    window.addEventListener('blur', close);
    window.addEventListener('resize', close);
    window.addEventListener('scroll', handleScroll, true);
    return () => {
      document.removeEventListener('mousedown', handleMouseDown);
      document.removeEventListener('keydown', handleKeyDown, true);
      window.removeEventListener('blur', close);
      window.removeEventListener('resize', close);
      window.removeEventListener('scroll', handleScroll, true);
    };
  }, [open, setOpen]);

  return { btnRef, menuRef, pos };
}

function ThumbImg({
  path,
  alt,
  className,
  coverFitMode,
}: {
  path: string | null | undefined;
  alt: string;
  className?: string;
  coverFitMode?: CoverFitMode;
}) {
  const thumbUrl = toThumbAssetUrl(path);
  const fullUrl = toAssetUrl(path);
  const [failedThumbPath, setFailedThumbPath] = useState<string | null>(null);
  const [failedFullPath, setFailedFullPath] = useState<string | null>(null);
  const [naturalSize, setNaturalSize] = useState<{ w: number; h: number }>({ w: 0, h: 0 });
  const imgRef = useRef<HTMLImageElement | null>(null);

  const failedThumb = Boolean(path && failedThumbPath === path);
  const failedFull = Boolean(path && failedFullPath === path);
  const src = failedFull ? undefined : failedThumb ? fullUrl : thumbUrl ?? fullUrl;

  useEffect(() => {
    const img = imgRef.current;
    if (img && img.complete && img.naturalWidth > 0) {
      setNaturalSize({ w: img.naturalWidth, h: img.naturalHeight });
    } else {
      setNaturalSize({ w: 0, h: 0 });
    }
  }, [src]);

  if (!src) {
    if (!alt) return <div className={`h-full w-full bg-[#1A202E] ${className ?? ''}`} />;
    return (
      <div
        className={`flex h-full w-full items-center justify-center bg-[#1A202E] p-4 text-center text-xs font-semibold text-slate-300 ${className ?? ''}`}
      >
        {alt}
      </div>
    );
  }

  const fitClass = coverFitMode
    ? resolveSmartCoverFitClass(coverFitMode, naturalSize.w, naturalSize.h)
    : '';
  const combinedClassName = [fitClass, className].filter(Boolean).join(' ');

  return (
    <img
      ref={imgRef}
      src={src}
      alt={alt}
      loading="eager"
      decoding="async"
      className={combinedClassName}
      onLoad={(e) => {
        const img = e.currentTarget;
        if (img.naturalWidth > 0 && img.naturalHeight > 0) {
          setNaturalSize({ w: img.naturalWidth, h: img.naturalHeight });
        }
      }}
      onError={() => {
        if (path && failedThumbPath !== path && thumbUrl && fullUrl && thumbUrl !== fullUrl) {
          setFailedThumbPath(path);
        } else if (path) {
          setFailedFullPath(path);
        }
      }}
    />
  );
}

function CollectionDropOverlay({ seriesId }: { seriesId: string }) {
  const { hoveredCollectionDropId } = useCollectionDropHover();
  if (hoveredCollectionDropId !== seriesId) return null;
  return (
    <div className="pointer-events-none absolute inset-0 z-30 flex items-center justify-center rounded-none border-2 border-white bg-white/28">
      <Plus className="h-12 w-12 stroke-[2.75] text-white drop-shadow-[0_2px_10px_rgba(0,0,0,0.55)]" />
    </div>
  );
}

function CardBadges({ selected, isHidden }: { selected: boolean; isHidden: boolean }) {
  if (selected) {
    return (
      <span className="absolute top-2.5 left-2.5 z-20 flex h-5 w-5 items-center justify-center rounded-none bg-[#06C8C8] text-[#081214] shadow-[0_0_12px_rgba(6,200,200,0.7)]">
        <Check className="h-3.5 w-3.5 stroke-[3]" />
      </span>
    );
  }
  if (isHidden) {
    return (
      <span className="absolute top-2.5 left-2.5 z-10 inline-flex items-center gap-1 rounded-none bg-black/75 px-2 py-0.5 text-[10px] font-medium text-slate-300 backdrop-blur">
        <EyeOff className="h-3 w-3" />
        Hidden
      </span>
    );
  }
  return null;
}

function CardActionStrip({
  menuOpen,
  playBtnRef,
  playTitle,
  showPlay,
  isInstall = false,
  hasMenu = false,
  onPlayClick,
  editTitle,
  onEdit,
}: {
  menuOpen: boolean;
  playBtnRef?: React.RefObject<HTMLButtonElement | null>;
  playTitle: string;
  showPlay: boolean;
  isInstall?: boolean;
  hasMenu?: boolean;
  onPlayClick: (e: React.MouseEvent) => void;
  editTitle: string;
  onEdit?: () => void;
}) {
  if (!showPlay && !onEdit) return null;
  return (
    <div
      className={`pointer-events-none absolute inset-x-0 bottom-0 z-20 flex items-end justify-center bg-gradient-to-t from-black/75 via-black/30 to-transparent pb-2 pt-6 transition-opacity duration-150 ${
        menuOpen
          ? 'pointer-events-auto opacity-100'
          : 'opacity-0 group-hover:pointer-events-auto group-hover:opacity-100 focus-within:pointer-events-auto focus-within:opacity-100'
      }`}
    >
      <div className="flex items-center gap-2.5">
        {showPlay && (
          <button
            ref={playBtnRef}
            type="button"
            onClick={onPlayClick}
            className="flex items-center justify-center p-0.5 text-[#06C8C8] drop-shadow-[0_2px_6px_rgba(0,0,0,0.9)] transition-transform duration-150 hover:scale-115 hover:text-[#2DD4BF]"
            title={playTitle}
            aria-haspopup={hasMenu ? 'menu' : undefined}
            aria-expanded={hasMenu ? menuOpen : undefined}
          >
            {isInstall ? (
              <CloudDownload className="h-[18px] w-[18px]" strokeWidth={2.2} />
            ) : (
              <Play className="h-[18px] w-[18px] fill-current" strokeWidth={2.5} strokeLinejoin="round" />
            )}
          </button>
        )}
        {onEdit && (
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              onEdit();
            }}
            className="flex h-[18px] w-[18px] items-center justify-center rounded-none bg-[#06C8C8] text-[#081214] shadow-[0_2px_6px_rgba(0,0,0,0.85)] transition-transform duration-150 hover:scale-115 hover:bg-[#2DD4BF]"
            title={editTitle}
          >
            <Pencil className="h-2.5 w-2.5 stroke-[2.5]" />
          </button>
        )}
      </div>
    </div>
  );
}

function PlayMenuRow({
  installed,
  canAct,
  label,
  isHidden = false,
  onClick,
}: {
  installed: boolean;
  canAct: boolean;
  label: string;
  isHidden?: boolean;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      role="menuitem"
      disabled={!canAct}
      title={label}
      onClick={(e) => {
        e.stopPropagation();
        if (canAct) onClick();
      }}
      className="flex w-full items-start gap-2 rounded-none px-2.5 py-1.5 text-left text-[12px] transition-colors hover:bg-white/8 disabled:cursor-not-allowed disabled:opacity-45 disabled:hover:bg-transparent"
    >
      {installed ? (
        <Play className="mt-[2px] h-3.5 w-3.5 shrink-0 fill-current text-[#2DD4BF]" />
      ) : (
        <CloudDownload className="mt-[2px] h-3.5 w-3.5 shrink-0 text-slate-400" />
      )}
      <span
        className={`min-w-0 flex-1 whitespace-normal break-words leading-snug ${
          installed ? 'text-slate-100' : 'text-slate-400'
        }`}
      >
        {label}
      </span>
      {isHidden && <EyeOff className="mt-[2px] h-3.5 w-3.5 shrink-0 text-slate-500" />}
    </button>
  );
}

function PlayMenuPortal({
  menuRef,
  dataAttr,
  pos,
  maxHeightClass,
  title,
  children,
}: {
  menuRef: React.RefObject<HTMLDivElement | null>;
  dataAttr: 'data-collection-play-menu' | 'data-game-play-menu';
  pos: { left: number; top: number } | null;
  maxHeightClass: string;
  title: string;
  children: ReactNode;
}) {
  const attrs = { [dataAttr]: 'true' };
  return createPortal(
    <div
      ref={menuRef}
      {...attrs}
      role="menu"
      style={pos ? { left: `${pos.left}px`, top: `${pos.top}px` } : { left: '-9999px', top: '-9999px' }}
      className={`fixed z-[65] ${maxHeightClass} w-max min-w-[240px] max-w-[min(420px,calc(100vw-16px))] overflow-y-auto rounded-none border border-white/12 bg-[#161B26] p-1.5 shadow-2xl select-none`}
      onClick={(e) => e.stopPropagation()}
      onMouseDown={(e) => e.stopPropagation()}
    >
      <div className="break-words border-b border-white/6 px-2.5 py-1 text-[11px] font-semibold leading-snug text-slate-400">
        {title}
      </div>
      <div className="mt-1 flex flex-col gap-0.5">{children}</div>
    </div>,
    document.body
  );
}

function cardBorderClass(selected: boolean, focused: boolean) {
  if (selected) {
    return 'border-[#06C8C8] ring-2 ring-[#06C8C8]/75 shadow-[0_0_20px_rgba(6,200,200,0.3)]';
  }
  if (focused) {
    return 'border-[#06C8C8]/80 ring-2 ring-[#06C8C8]/55';
  }
  return '';
}

interface SeriesCardProps {
  seriesItem: Series;
  posters: string[];
  badgeText?: string;
  subtitle?: string;
  installed?: boolean;
  selected?: boolean;
  focused?: boolean;
  isHidden?: boolean;
  memberGames?: Game[];
  playMenuGames?: Game[];
  subSeries?: Series[];
  isGameInstalledFn?: (game: Game) => boolean;
  onPlayGame?: (gameId: string) => void;
  onInstallGame?: (gameId: string) => void;
  onEdit?: () => void;
  draggable?: boolean;
  onClick: (e: React.MouseEvent) => void;
  onContextMenu?: (e: React.MouseEvent) => void;
  onUnmerge?: () => void;
  onDragStart?: (e: React.DragEvent) => void;
  onDragOver?: (e: React.DragEvent) => void;
  onDrop?: (e: React.DragEvent) => void;
  onDragEnd?: (e: React.DragEvent) => void;
}

export const SeriesPosterCard = memo(function SeriesPosterCard({
  seriesItem,
  posters,
  subtitle,
  installed = true,
  selected = false,
  focused = false,
  isHidden = false,
  memberGames,
  playMenuGames,
  subSeries,
  isGameInstalledFn,
  onPlayGame,
  onInstallGame,
  onEdit,
  draggable = false,
  onClick,
  onContextMenu,
  onUnmerge,
  onDragStart,
  onDragOver,
  onDrop,
  onDragEnd,
}: SeriesCardProps) {
  const {
    showPlatformBanners,
    selectedPlatformBanners,
    customPlatformBanners,
    bannerManifest,
    coverFitMode,
    dimUninstalledGames,
    showCollectionStackEdge,
    showCollectionGameCount,
  } = useArcusBannerSettings();

  const [menuOpen, setMenuOpen] = useState(false);
  const [failedBannerUrl, setFailedBannerUrl] = useState<string | null>(null);

  const rawPlayGames = playMenuGames ?? memberGames ?? [];
  const hasPlayMenu = rawPlayGames.length > 0 && Boolean(onPlayGame || onInstallGame);

  const playMenuSections = useMemo(() => {
    if (!menuOpen || rawPlayGames.length === 0) {
      return [] as { id: string; label: string | null; games: Game[] }[];
    }
    const seriesList = subSeries ?? [];
    const seriesById = new Map(seriesList.map((s) => [s.id, s]));
    const orderedSubs = seriesList
      .filter(
        (s) =>
          !s.parent_series_id ||
          s.parent_series_id === seriesItem.id ||
          !seriesById.has(s.parent_series_id)
      )
      .sort((a, b) =>
        seriesItem.custom_sub_order
          ? a.sort_position - b.sort_position || compareNamesAZ(a.name, b.name)
          : compareNamesAZ(a.name, b.name)
      );
    const subIdSet = new Set(orderedSubs.map((s) => s.id));
    const resolveBucketId = (seriesId: string | null | undefined): string | null => {
      let cur: string | null | undefined = seriesId;
      const visited = new Set<string>();
      while (cur && !visited.has(cur)) {
        visited.add(cur);
        if (subIdSet.has(cur)) return cur;
        const node = seriesById.get(cur);
        if (!node?.parent_series_id) break;
        if (node.parent_series_id === seriesItem.id) return cur;
        cur = node.parent_series_id;
      }
      return null;
    };

    const subBuckets = new Map<string, Game[]>();
    const mainBucket: Game[] = [];
    for (const g of rawPlayGames) {
      const bucketId = resolveBucketId(g.series_id);
      if (bucketId) {
        const list = subBuckets.get(bucketId) ?? [];
        list.push(g);
        subBuckets.set(bucketId, list);
      } else {
        mainBucket.push(g);
      }
    }

    const nonEmptySubs = orderedSubs
      .map((sub) => ({
        id: sub.id,
        label: sub.name,
        games: sortGamesByReleaseDate(subBuckets.get(sub.id) ?? []),
      }))
      .filter((sec) => sec.games.length > 0);

    if (nonEmptySubs.length === 0) {
      return [{ id: '__flat__', label: null, games: sortGamesByReleaseDate(rawPlayGames) }];
    }

    const sections: { id: string; label: string | null; games: Game[] }[] = [];
    if (mainBucket.length > 0) {
      sections.push({ id: '__main__', label: null, games: sortGamesByReleaseDate(mainBucket) });
    }
    sections.push(...nonEmptySubs);
    return sections;
  }, [menuOpen, rawPlayGames, subSeries, seriesItem.id, seriesItem.custom_sub_order]);

  const estHeight = Math.min(320, 36 + rawPlayGames.length * 36 + playMenuSections.length * 22);
  const { btnRef: playBtnRef, menuRef, pos: menuPos } = useFloatingMenu(menuOpen, setMenuOpen, estHeight);

  const bannerUrl = showPlatformBanners
    ? resolveCollectionBannerUrl(bannerManifest, memberGames ?? [], selectedPlatformBanners, customPlatformBanners)
    : undefined;
  const showBanner = Boolean(bannerUrl && failedBannerUrl !== bannerUrl);
  const collagePaths = posters.filter((p) => p.trim().length > 0).slice(0, 4);
  const shouldDim = !installed && dimUninstalledGames;
  const dimClass = shouldDim ? 'brightness-[0.55] saturate-50' : '';

  const checkGameInstalled = (g: Game) =>
    isGameInstalledFn ? isGameInstalledFn(g) : Boolean(g.sources?.some((s) => s.is_installed));

  return (
    <div
      data-selectable-card="true"
      className="group flex cursor-pointer flex-col select-none"
      draggable={draggable}
      onClick={onClick}
      onContextMenu={onContextMenu}
      onDragStart={onDragStart}
      onDragOver={onDragOver}
      onDrop={onDrop}
      onDragEnd={onDragEnd}
    >
      <div className="relative pt-2">
        {showCollectionStackEdge && (
          <>
            <div className="pointer-events-none absolute top-0 right-[11px] left-[11px] h-[3px] border-x border-t border-x-white/8 border-t-[#06C8C8]/30 bg-[#141A24]" />
            <div className="pointer-events-none absolute top-[4px] right-[5px] left-[5px] h-[3px] border-x border-t border-x-white/12 border-t-[#06C8C8]/45 bg-[#1F2937]" />
          </>
        )}
        <div
          data-collection-drop-id={seriesItem.id}
          className={`arcus-card relative flex w-full flex-col overflow-hidden rounded-none ${cardBorderClass(selected, focused)}`}
        >
          {showBanner && bannerUrl && (
            <div className="w-full shrink-0 bg-[#0E1015]">
              <img
                src={bannerUrl}
                alt={`${seriesItem.name} platform banner`}
                loading="eager"
                decoding="async"
                className={`block aspect-[6/1] w-full object-cover ${dimClass}`}
                onError={() => setFailedBannerUrl(bannerUrl)}
              />
            </div>
          )}

          <div className={`relative ${COVER_ASPECT_CLASS} w-full overflow-hidden bg-[#1A202E]`}>
            {seriesItem.poster_path ? (
              <ThumbImg
                path={seriesItem.poster_path}
                alt={seriesItem.name}
                coverFitMode={coverFitMode}
                className={`h-full w-full transition-transform duration-200 group-hover:scale-[1.03] ${dimClass}`}
              />
            ) : collagePaths.length >= 2 ? (
              <div className="grid h-full w-full grid-cols-2 grid-rows-2 gap-[2px] bg-[#0E1015]">
                {[0, 1, 2, 3].map((idx) => {
                  const path = collagePaths[idx % collagePaths.length];
                  return (
                    <div key={idx} className="overflow-hidden bg-[#1A202E]">
                      {path && (
                        <ThumbImg
                          path={path}
                          alt=""
                          className={`h-full w-full object-cover transition-transform duration-200 group-hover:scale-[1.04] ${dimClass}`}
                        />
                      )}
                    </div>
                  );
                })}
              </div>
            ) : collagePaths[0] ? (
              <ThumbImg
                path={collagePaths[0]}
                alt={seriesItem.name}
                coverFitMode={coverFitMode}
                className={`h-full w-full transition-transform duration-200 group-hover:scale-[1.03] ${dimClass}`}
              />
            ) : (
              <div
                className={`flex h-full w-full items-center justify-center bg-gradient-to-br from-[#1A202E] to-[#0E1015] p-4 text-center text-sm font-semibold text-slate-300 ${dimClass}`}
              >
                {seriesItem.name}
              </div>
            )}

            <CardBadges selected={selected} isHidden={isHidden} />

            <CardActionStrip
              menuOpen={menuOpen}
              playBtnRef={playBtnRef}
              showPlay={hasPlayMenu}
              hasMenu
              playTitle={`Play a game in ${seriesItem.name}`}
              onPlayClick={(e) => {
                e.stopPropagation();
                setMenuOpen((prev) => !prev);
              }}
              editTitle={`Edit ${seriesItem.name}`}
              onEdit={onEdit}
            />

            {onUnmerge && (
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  onUnmerge();
                }}
                className="absolute top-2 right-2 z-20 flex items-center gap-1 rounded-none border border-white/15 bg-[#0E1015]/88 px-2.5 py-1 text-[11px] font-medium text-slate-100 shadow-lg backdrop-blur transition-colors hover:border-[#06C8C8] hover:text-[#2DD4BF]"
                title="Promote sub-collection to top-level Collection in Library"
              >
                <Link2Off className="h-3 w-3" />
                Unmerge
              </button>
            )}
          </div>

          <CollectionDropOverlay seriesId={seriesItem.id} />
        </div>
      </div>

      <div className="mt-2 px-0.5">
        <p
          title={seriesItem.name}
          className={`truncate text-[13px] font-medium ${
            shouldDim ? 'text-slate-400' : 'text-slate-100 group-hover:text-white'
          }`}
        >
          {seriesItem.name}
        </p>
        {showCollectionGameCount && subtitle && (
          <p title={subtitle} className="truncate text-[11px] leading-4 text-slate-400">
            {subtitle}
          </p>
        )}
      </div>

      {menuOpen && (
        <PlayMenuPortal
          menuRef={menuRef}
          dataAttr="data-collection-play-menu"
          pos={menuPos}
          maxHeightClass="max-h-80"
          title={seriesItem.name}
        >
          {playMenuSections.map((section, sectionIdx) => (
            <div
              key={section.id}
              className={section.label && sectionIdx > 0 ? 'mt-1 border-t border-white/6 pt-1' : undefined}
            >
              {section.label && (
                <div className="break-words px-2.5 py-1 text-[11px] font-semibold leading-snug text-slate-400">
                  {section.label}
                </div>
              )}
              <div className="flex flex-col gap-0.5">
                {section.games.map((g) => {
                  const gameInstalled = checkGameInstalled(g);
                  const canAct = gameInstalled ? Boolean(onPlayGame) : Boolean(onInstallGame);
                  return (
                    <PlayMenuRow
                      key={g.id}
                      installed={gameInstalled}
                      canAct={canAct}
                      label={g.title}
                      isHidden={g.is_hidden}
                      onClick={() => {
                        setMenuOpen(false);
                        if (gameInstalled) onPlayGame?.(g.id);
                        else onInstallGame?.(g.id);
                      }}
                    />
                  );
                })}
              </div>
            </div>
          ))}
        </PlayMenuPortal>
      )}
    </div>
  );
});

interface GameCardProps {
  game: Game;
  installed: boolean;
  selected?: boolean;
  focused?: boolean;
  subtitle?: string;
  draggable?: boolean;
  onClick: (e: React.MouseEvent) => void;
  onContextMenu: (e: React.MouseEvent) => void;
  onPlay: () => void;
  onPlaySource?: (sourceId: string) => void;
  onInstallSource?: (sourceId: string) => void;
  onEdit: () => void;
  onDragStart?: (e: React.DragEvent) => void;
  onDragOver?: (e: React.DragEvent) => void;
  onDrop?: (e: React.DragEvent) => void;
}

export const GamePosterCard = memo(function GamePosterCard({
  game,
  installed,
  selected = false,
  focused = false,
  subtitle,
  draggable = false,
  onClick,
  onContextMenu,
  onPlay,
  onPlaySource,
  onInstallSource,
  onEdit,
  onDragStart,
  onDragOver,
  onDrop,
}: GameCardProps) {
  const {
    showPlatformBanners,
    selectedPlatformBanners,
    customPlatformBanners,
    bannerManifest,
    coverFitMode,
    dimUninstalledGames,
  } = useArcusBannerSettings();

  const [gamePlayMenuOpen, setGamePlayMenuOpen] = useState(false);
  const [failedBannerUrl, setFailedBannerUrl] = useState<string | null>(null);

  const mergedSources = game.sources ?? [];
  const hasMergedPicker = mergedSources.length > 1 && Boolean(onPlaySource || onInstallSource);
  const { btnRef: gamePlayBtnRef, menuRef: gamePlayMenuRef, pos: gamePlayMenuPos } = useFloatingMenu(
    gamePlayMenuOpen,
    setGamePlayMenuOpen,
    Math.min(288, 36 + mergedSources.length * 36)
  );

  const defaultSource = mergedSources.find((s) => s.is_default) ?? mergedSources[0];
  const platformLabel = defaultSource?.platform_label?.trim() || 'PC';
  const bannerUrl = showPlatformBanners
    ? resolveGameBannerUrl(bannerManifest, game, selectedPlatformBanners, customPlatformBanners)
    : undefined;
  const showBanner = Boolean(bannerUrl && failedBannerUrl !== bannerUrl);
  const shouldDim = !installed && dimUninstalledGames;
  const dimClass = shouldDim ? 'brightness-[0.55] saturate-50' : '';

  return (
    <div
      data-selectable-card="true"
      className="group flex cursor-pointer flex-col select-none"
      onClick={onClick}
      onContextMenu={onContextMenu}
      draggable={draggable}
      onDragStart={onDragStart}
      onDragOver={onDragOver}
      onDrop={onDrop}
    >
      <div className="pt-2">
        <div
          className={`arcus-card relative flex w-full flex-col overflow-hidden rounded-none ${cardBorderClass(selected, focused)}`}
        >
          {showBanner && bannerUrl && (
            <div className="w-full shrink-0 bg-[#0E1015]">
              <img
                src={bannerUrl}
                alt={`${platformLabel} banner`}
                loading="eager"
                decoding="async"
                className={`block aspect-[6/1] w-full object-cover ${dimClass}`}
                onError={() => setFailedBannerUrl(bannerUrl)}
              />
            </div>
          )}

          <div className={`relative ${COVER_ASPECT_CLASS} w-full overflow-hidden bg-[#1A202E]`}>
            {game.poster_path ? (
              <ThumbImg
                path={game.poster_path}
                alt={game.title}
                coverFitMode={coverFitMode}
                className={`h-full w-full transition-transform duration-200 group-hover:scale-[1.03] ${dimClass}`}
              />
            ) : (
              <div
                className={`flex h-full w-full items-center justify-center bg-[#1A202E] p-4 text-center text-xs font-semibold text-slate-300 ${dimClass}`}
              >
                {game.title}
              </div>
            )}

            <CardBadges selected={selected} isHidden={game.is_hidden} />

            <CardActionStrip
              menuOpen={gamePlayMenuOpen}
              playBtnRef={gamePlayBtnRef}
              showPlay
              isInstall={!installed}
              hasMenu={hasMergedPicker}
              playTitle={
                hasMergedPicker
                  ? `Choose version to play for ${game.title}`
                  : installed
                  ? `Play ${game.title}`
                  : `Install ${game.title}`
              }
              onPlayClick={(e) => {
                e.stopPropagation();
                if (hasMergedPicker) setGamePlayMenuOpen((prev) => !prev);
                else onPlay();
              }}
              editTitle={`Edit ${game.title}`}
              onEdit={onEdit}
            />
          </div>
        </div>
      </div>

      <div className="mt-2 px-0.5">
        <p
          title={game.title}
          className={`truncate text-[13px] font-medium ${
            shouldDim ? 'text-slate-400' : 'text-slate-100 group-hover:text-white'
          }`}
        >
          {game.title}
        </p>
        {subtitle && (
          <p title={subtitle} className="truncate text-[11px] text-slate-500">
            {subtitle}
          </p>
        )}
      </div>

      {gamePlayMenuOpen && hasMergedPicker && (
        <PlayMenuPortal
          menuRef={gamePlayMenuRef}
          dataAttr="data-game-play-menu"
          pos={gamePlayMenuPos}
          maxHeightClass="max-h-72"
          title={game.title}
        >
          {mergedSources.map((src) => {
            const launcherLabel = LAUNCHER_LABELS[src.launcher_type] ?? src.launcher_type;
            const srcPlatform = src.platform_label?.trim();
            const label =
              src.edition_label?.trim() ||
              (srcPlatform ? `${launcherLabel} (${srcPlatform})` : launcherLabel);
            const canAct = src.is_installed ? Boolean(onPlaySource) : Boolean(onInstallSource);
            return (
              <PlayMenuRow
                key={src.id}
                installed={src.is_installed}
                canAct={canAct}
                label={label}
                onClick={() => {
                  setGamePlayMenuOpen(false);
                  if (src.is_installed) onPlaySource?.(src.id);
                  else onInstallSource?.(src.id);
                }}
              />
            );
          })}
        </PlayMenuPortal>
      )}
    </div>
  );
});
