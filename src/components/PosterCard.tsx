import { memo } from 'react';
import { Check, CloudDownload, EyeOff, Link2Off, Pencil, Play } from 'lucide-react';
import type { Game, Series } from '../types/arcus';
import { useArcusBannerSettings } from '../store/ArcusStore';
import { resolveGameBannerUrl, toAssetUrl } from '../lib/artwork';

interface SeriesCardProps {
  seriesItem: Series;
  posters: string[];
  badgeText: string;
  subtitle?: string;
  selected?: boolean;
  isHidden?: boolean;
  onClick: (e: React.MouseEvent) => void;
  onContextMenu?: (e: React.MouseEvent) => void;
  onUnmerge?: () => void;
  onDragOver?: (e: React.DragEvent) => void;
  onDrop?: (e: React.DragEvent) => void;
}

export const SeriesPosterCard = memo(function SeriesPosterCard({
  seriesItem,
  posters,
  badgeText,
  subtitle,
  selected = false,
  isHidden = false,
  onClick,
  onContextMenu,
  onUnmerge,
  onDragOver,
  onDrop,
}: SeriesCardProps) {
  const collagePosters = posters
    .map((p) => toAssetUrl(p))
    .filter((u): u is string => Boolean(u))
    .slice(0, 4);
  const customPoster = toAssetUrl(seriesItem.poster_path);

  return (
    <div
      className="group flex cursor-pointer flex-col select-none"
      onClick={onClick}
      onContextMenu={onContextMenu}
      onDragOver={onDragOver}
      onDrop={onDrop}
    >
      <div className="arcus-series-stack pt-2">
        <div
          className={`arcus-card relative aspect-[2/3] w-full overflow-hidden ${
            selected ? 'border-[#06C8C8] ring-2 ring-[#06C8C8]/75 shadow-[0_0_20px_rgba(6,200,200,0.3)]' : ''
          }`}
        >
          {customPoster ? (
            <img
              src={customPoster}
              alt={seriesItem.name}
              loading="lazy"
              decoding="async"
              className="h-full w-full object-cover transition-transform duration-200 group-hover:scale-[1.03]"
            />
          ) : collagePosters.length >= 2 ? (
            <div className="grid h-full w-full grid-cols-2 grid-rows-2 gap-[2px] bg-[#0E1015]">
              {[0, 1, 2, 3].map((idx) => {
                const src = collagePosters[idx % collagePosters.length];
                return (
                  <div key={idx} className="overflow-hidden bg-[#1A202E]">
                    {src && (
                      <img
                        src={src}
                        alt=""
                        loading="lazy"
                        decoding="async"
                        className="h-full w-full object-cover transition-transform duration-200 group-hover:scale-[1.04]"
                      />
                    )}
                  </div>
                );
              })}
            </div>
          ) : collagePosters[0] ? (
            <img
              src={collagePosters[0]}
              alt={seriesItem.name}
              loading="lazy"
              decoding="async"
              className="h-full w-full object-cover"
            />
          ) : (
            <div className="flex h-full w-full items-center justify-center bg-gradient-to-br from-[#1A202E] to-[#0E1015] p-4 text-center text-sm font-semibold text-slate-300">
              {seriesItem.name}
            </div>
          )}

          {/* Multi-select checkmark badge */}
          {selected && (
            <span className="absolute top-2.5 left-2.5 z-20 flex h-5 w-5 items-center justify-center rounded-full bg-[#06C8C8] text-[#081214] shadow-[0_0_12px_rgba(6,200,200,0.7)]">
              <Check className="h-3.5 w-3.5 stroke-[3]" />
            </span>
          )}

          {/* Hidden indicator */}
          {isHidden && !selected && (
            <span className="absolute top-2.5 left-2.5 z-10 inline-flex items-center gap-1 rounded-full bg-black/75 px-2 py-0.5 text-[10px] font-medium text-slate-300 backdrop-blur">
              <EyeOff className="h-3 w-3" />
              Hidden
            </span>
          )}

          {/* Glowing turquoise count badge */}
          <span className="absolute top-2.5 right-2.5 z-10 rounded-full bg-[#06C8C8] px-2 py-0.5 text-[11px] font-bold text-[#081214] shadow-[0_0_12px_rgba(6,200,200,0.6)]">
            {badgeText}
          </span>

          {/* Optional unmerge pill for sub-collections */}
          {onUnmerge && (
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                onUnmerge();
              }}
              className="absolute right-2 bottom-2 z-10 flex items-center gap-1 rounded-full border border-white/15 bg-[#0E1015]/88 px-2.5 py-1 text-[11px] font-medium text-slate-100 shadow-lg backdrop-blur transition-colors hover:border-[#06C8C8] hover:text-[#2DD4BF]"
              title="Promote sub-collection to top-level Collection in Library"
            >
              <Link2Off className="h-3 w-3" />
              Unmerge
            </button>
          )}
        </div>
      </div>

      <div className="mt-2 px-0.5">
        <p className="truncate text-[13px] font-medium text-slate-100 group-hover:text-white">
          {seriesItem.name}
        </p>
        {subtitle && <p className="truncate text-[11px] text-slate-500">{subtitle}</p>}
      </div>
    </div>
  );
});

interface GameCardProps {
  game: Game;
  installed: boolean;
  selected?: boolean;
  subtitle?: string;
  draggable?: boolean;
  onClick: (e: React.MouseEvent) => void;
  onContextMenu: (e: React.MouseEvent) => void;
  onPlay: () => void;
  onEdit: () => void;
  onDragStart?: (e: React.DragEvent) => void;
  onDragOver?: (e: React.DragEvent) => void;
  onDrop?: (e: React.DragEvent) => void;
}

export const GamePosterCard = memo(function GamePosterCard({
  game,
  installed,
  selected = false,
  subtitle,
  draggable = false,
  onClick,
  onContextMenu,
  onPlay,
  onEdit,
  onDragStart,
  onDragOver,
  onDrop,
}: GameCardProps) {
  const { showPlatformBanners, selectedPlatformBanners, customPlatformBanners, bannerManifest } =
    useArcusBannerSettings();

  const platformLabel = game.sources?.[0]?.platform_label ?? 'PC';
  const bannerUrl = showPlatformBanners
    ? resolveGameBannerUrl(
        bannerManifest,
        game,
        selectedPlatformBanners,
        customPlatformBanners
      )
    : undefined;
  const posterUrl = toAssetUrl(game.poster_path);

  return (
    <div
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
          className={`arcus-card relative aspect-[2/3] w-full overflow-hidden ${
            selected ? 'border-[#06C8C8] ring-2 ring-[#06C8C8]/75 shadow-[0_0_20px_rgba(6,200,200,0.3)]' : ''
          }`}
        >
          {posterUrl ? (
            <img
              src={posterUrl}
              alt={game.title}
              loading="lazy"
              decoding="async"
              className={`h-full w-full object-cover transition-transform duration-200 group-hover:scale-[1.03] ${
                installed ? '' : 'opacity-65 saturate-50'
              }`}
            />
          ) : (
            <div
              className={`flex h-full w-full items-center justify-center bg-[#1A202E] p-4 text-center text-xs font-semibold text-slate-300 ${
                installed ? '' : 'opacity-65 saturate-50'
              }`}
            >
              {game.title}
            </div>
          )}

          {/* Real Banner Depot WebP Platform Banner Overlay (exact 6:1 proportional scaling) */}
          {bannerUrl && (
            <img
              src={bannerUrl}
              alt={`${platformLabel} banner`}
              loading="lazy"
              decoding="async"
              className={`pointer-events-none absolute top-0 right-0 left-0 z-10 h-auto w-full aspect-[6/1] object-contain shadow ${
                installed ? '' : 'opacity-65 saturate-50'
              }`}
            />
          )}

          {/* Multi-select checkmark badge */}
          {selected && (
            <span className="absolute top-2.5 left-2.5 z-20 flex h-5 w-5 items-center justify-center rounded-full bg-[#06C8C8] text-[#081214] shadow-[0_0_12px_rgba(6,200,200,0.7)]">
              <Check className="h-3.5 w-3.5 stroke-[3]" />
            </span>
          )}

          {/* Hidden indicator */}
          {game.is_hidden && !selected && (
            <span className="absolute top-2.5 left-2.5 z-10 inline-flex items-center gap-1 rounded-full bg-black/75 px-2 py-0.5 text-[10px] font-medium text-slate-300 backdrop-blur">
              <EyeOff className="h-3 w-3" />
              Hidden
            </span>
          )}

          {/* Uninstalled subtle cloud icon */}
          {!installed && (
            <span
              className="absolute right-2.5 bottom-2.5 z-10 flex h-6 w-6 items-center justify-center rounded-full border border-white/15 bg-black/65 text-slate-200 backdrop-blur transition-opacity duration-150 group-hover:opacity-0"
              title="Uninstalled"
            >
              <CloudDownload className="h-3.5 w-3.5" />
            </span>
          )}

          {/* Hover Play/Install button + bottom-right Edit pencil */}
          <div className="pointer-events-none absolute inset-0 z-20 flex items-center justify-center bg-[#080B10]/35 opacity-0 transition-opacity duration-150 group-hover:pointer-events-auto group-hover:opacity-100">
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                onPlay();
              }}
              className="flex h-12 w-12 items-center justify-center rounded-full bg-[#06C8C8] text-[#081214] shadow-[0_0_24px_rgba(6,200,200,0.65)] transition-transform duration-150 hover:scale-105 hover:bg-[#1ADADA]"
              title={installed ? `Play ${game.title}` : `Install ${game.title}`}
            >
              {installed ? (
                <Play className="ml-0.5 h-5 w-5 fill-current" />
              ) : (
                <CloudDownload className="h-5 w-5" />
              )}
            </button>

            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                onEdit();
              }}
              className="absolute right-2.5 bottom-2.5 flex h-7 w-7 items-center justify-center rounded-lg border border-white/15 bg-[#0E1015]/88 text-slate-200 transition-colors hover:border-[#06C8C8] hover:text-[#2DD4BF]"
              title={`Edit ${game.title}`}
            >
              <Pencil className="h-3.5 w-3.5" />
            </button>
          </div>
        </div>
      </div>

      <div className="mt-2 px-0.5">
        <p
          className={`truncate text-[13px] font-medium ${
            installed ? 'text-slate-100 group-hover:text-white' : 'text-slate-400'
          }`}
        >
          {game.title}
        </p>
        {subtitle && <p className="truncate text-[11px] text-slate-500">{subtitle}</p>}
      </div>
    </div>
  );
});
