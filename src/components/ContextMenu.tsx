import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import {
  Check,
  CheckCircle2,
  ChevronRight,
  CloudDownload,
  Eye,
  EyeOff,
  FolderOpen,
  GitMerge,
  Layers,
  PackageX,
  Pencil,
  Play,
  Search,
  Trash2,
} from 'lucide-react';
import type { CompletionStatus, MetadataSourceId } from '../types/arcus';
import {
  type ContextMenuState,
  useArcusCore,
  useArcusContextMenu,
} from '../store/ArcusStore';
import { LAUNCHER_LABELS, sortSeriesFlatAZ, STATUS_LABELS } from '../lib/format';
import { CollectionPicker, type CollectionPickerItem } from './CollectionPicker';

const METADATA_SOURCES: { id: MetadataSourceId; label: string }[] = [
  { id: 'igdb', label: 'IGDB' },
  { id: 'gog', label: 'GOG' },
  { id: 'steam', label: 'Steam' },
  { id: 'launchbox', label: 'LaunchBox' },
  { id: 'steamgriddb', label: 'SteamGridDB' },
];

const COMPLETION_STATUS_OPTIONS: CompletionStatus[] = [
  'unplayed',
  'playing',
  'completed',
];

type SubmenuKind = 'none' | 'play' | 'series' | 'status' | 'metadata';

export function ContextMenu() {
  const { contextMenu, closeContextMenu } = useArcusContextMenu();

  if (!contextMenu || contextMenu.kind === 'category') return null;

  const targetId =
    contextMenu.kind === 'game' ? contextMenu.gameId : contextMenu.seriesId;

  return (
    <ContextMenuPanel
      key={`${contextMenu.kind}:${targetId}:${contextMenu.x}:${contextMenu.y}`}
      contextMenu={contextMenu}
      closeContextMenu={closeContextMenu}
    />
  );
}

function ContextMenuPanel({
  contextMenu,
  closeContextMenu,
}: {
  contextMenu: Exclude<ContextMenuState, { kind: 'category' }>;
  closeContextMenu: () => void;
}) {
  const {
    games,
    series,
    selectedKeys,
    selectedGameIds,
    isGameInstalled,
    launchGame,
    installGame,
    uninstallGame,
    openInstallFolder,
    setActiveModal,
    moveGamesToSeries,
    createSeries,
    bulkUpdateGames,
    toggleHideGame,
    hideSeries,
    getSeriesMembers,
    requestRemoveGames,
  } = useArcusCore();

  const [submenu, setSubmenu] = useState<SubmenuKind>('none');
  const [menuPos, setMenuPos] = useState<{ left: number; top: number }>({
    left: contextMenu.x,
    top: contextMenu.y,
  });
  const [submenuPos, setSubmenuPos] = useState<{
    left: number;
    top: number;
    side: 'right' | 'left';
  } | null>(null);

  const menuRef = useRef<HTMLDivElement>(null);
  const playRowRef = useRef<HTMLDivElement>(null);
  const seriesRowRef = useRef<HTMLDivElement>(null);
  const statusRowRef = useRef<HTMLDivElement>(null);
  const metadataRowRef = useRef<HTMLDivElement>(null);
  const submenuRef = useRef<HTMLDivElement>(null);
  const closeTimerRef = useRef<number | null>(null);

  const cancelCloseSubmenu = useCallback(() => {
    if (closeTimerRef.current !== null) {
      window.clearTimeout(closeTimerRef.current);
      closeTimerRef.current = null;
    }
  }, []);

  const scheduleCloseSubmenu = useCallback(
    (expected: Exclude<SubmenuKind, 'none'>) => {
      cancelCloseSubmenu();
      closeTimerRef.current = window.setTimeout(() => {
        closeTimerRef.current = null;
        if (submenuRef.current?.contains(document.activeElement)) return;
        setSubmenu((cur) => (cur === expected ? 'none' : cur));
      }, 140);
    },
    [cancelCloseSubmenu]
  );

  const closeSubmenuNow = useCallback(() => {
    cancelCloseSubmenu();
    setSubmenu('none');
  }, [cancelCloseSubmenu]);

  useEffect(() => {
    return () => {
      cancelCloseSubmenu();
    };
  }, [cancelCloseSubmenu]);

  useLayoutEffect(() => {
    if (!menuRef.current) return;
    const rect = menuRef.current.getBoundingClientRect();
    const pad = 8;
    let left = contextMenu.x;
    let top = contextMenu.y;

    if (left + rect.width > window.innerWidth - pad) {
      left = contextMenu.x - rect.width;
    }
    if (left < pad) {
      left = Math.max(pad, window.innerWidth - rect.width - pad);
    }

    if (top + rect.height > window.innerHeight - pad) {
      top = contextMenu.y - rect.height;
    }
    if (top < pad) {
      top = Math.max(pad, window.innerHeight - rect.height - pad);
    }

    setMenuPos({ left, top });
  }, [contextMenu.x, contextMenu.y]);

  useLayoutEffect(() => {
    const anchor =
      submenu === 'play'
        ? playRowRef.current
        : submenu === 'series'
        ? seriesRowRef.current
        : submenu === 'status'
        ? statusRowRef.current
        : submenu === 'metadata'
        ? metadataRowRef.current
        : null;
    if (!anchor) {
      setSubmenuPos(null);
      return;
    }

    const pad = 8;
    const rowRect = anchor.getBoundingClientRect();
    const subRect = submenuRef.current?.getBoundingClientRect();
    const subWidth = subRect?.width ?? 244;
    const subHeight = subRect?.height ?? 310;

    const fitsRight = rowRect.right + subWidth <= window.innerWidth - pad;
    const side: 'right' | 'left' = fitsRight ? 'right' : 'left';
    let left = side === 'right' ? rowRect.right - 2 : rowRect.left - subWidth + 2;
    left = Math.max(pad, Math.min(left, window.innerWidth - subWidth - pad));

    let top = rowRect.top;
    top = Math.max(pad, Math.min(top, window.innerHeight - subHeight - pad));

    setSubmenuPos({ left, top, side });
  }, [submenu, menuPos]);

  useEffect(() => {
    const onMouseDown = (e: MouseEvent) => {
      // Allow right-clicks to reach target onContextMenu handlers so switching targets is seamless.
      if (e.button === 2) return;
      if (
        (menuRef.current && menuRef.current.contains(e.target as Node)) ||
        (submenuRef.current && submenuRef.current.contains(e.target as Node))
      ) {
        return;
      }
      closeContextMenu();
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        closeContextMenu();
      }
    };
    const onBlur = () => closeContextMenu();

    document.addEventListener('mousedown', onMouseDown);
    window.addEventListener('keydown', onKey, true);
    window.addEventListener('blur', onBlur);
    return () => {
      document.removeEventListener('mousedown', onMouseDown);
      window.removeEventListener('keydown', onKey, true);
      window.removeEventListener('blur', onBlur);
    };
  }, [closeContextMenu]);

  const targetExists =
    contextMenu.kind === 'series'
      ? series.some((s) => s.id === contextMenu.seriesId)
      : games.some((g) => g.id === contextMenu.gameId);

  useEffect(() => {
    if (!targetExists) {
      closeContextMenu();
    }
  }, [targetExists, closeContextMenu]);

  const seriesItems = useMemo<CollectionPickerItem[]>(() => {
    const sorted = sortSeriesFlatAZ(series);
    const byId = new Map(series.map((s) => [s.id, s]));
    return sorted.map((s) => ({
      id: s.id,
      label: s.name,
      isSub: Boolean(s.parent_series_id),
      parentLabel: s.parent_series_id ? byId.get(s.parent_series_id)?.name : undefined,
    }));
  }, [series]);

  const submenuWrapperClass = `fixed z-50 ${submenuPos?.side === 'left' ? 'pr-1' : 'pl-1'}`;
  const submenuWrapperStyle: React.CSSProperties = {
    left: submenuPos?.left ?? -9999,
    top: submenuPos?.top ?? -9999,
    opacity: submenuPos ? 1 : 0,
  };

  let game: (typeof games)[number] | undefined;
  let isBulk = false;
  let targetIds: string[] = [];
  let showStandalone = false;

  if (contextMenu.kind === 'series') {
    const targetSeries = series.find((s) => s.id === contextMenu.seriesId);
    if (!targetSeries) return null;
    const members = getSeriesMembers(targetSeries.id, true);
    const seriesKey = `series:${targetSeries.id}`;
    const isBulkSelection =
      selectedKeys.includes(seriesKey) && selectedKeys.length > 1 && selectedGameIds.length > 0;

    if (!isBulkSelection) {
      const allHidden = members.length > 0 && members.every((g) => g.is_hidden);

      return (
        <div
          ref={menuRef}
          data-context-menu="true"
          className="arcus-animate-in fixed z-50 w-56 rounded-none border border-white/12 bg-[#161B26] p-1.5 shadow-2xl select-none"
          style={{ left: menuPos.left, top: menuPos.top }}
          onClick={(e) => e.stopPropagation()}
          onContextMenu={(e) => e.preventDefault()}
        >
          <div className="mb-1 truncate border-b border-white/6 px-2.5 py-1.5 text-[11px] font-semibold text-slate-400">
            {targetSeries.name}
          </div>

          <button
            type="button"
            onClick={() => {
              setActiveModal({ type: 'edit_series', seriesId: targetSeries.id });
              closeContextMenu();
            }}
            className="flex w-full items-center gap-2.5 rounded-none px-2.5 py-1.5 text-xs text-slate-200 transition-colors hover:bg-white/6"
          >
            <Pencil className="h-3.5 w-3.5 text-slate-400" />
            Edit Collection
          </button>

          {members.length > 0 && (
            <button
              type="button"
              onClick={() => {
                setActiveModal({
                  type: 'bulk_search_metadata',
                  gameIds: members.map((m) => m.id),
                  fromSeries: true,
                });
                closeContextMenu();
              }}
              className="flex w-full items-center gap-2.5 rounded-none px-2.5 py-1.5 text-xs text-slate-200 transition-colors hover:bg-white/6"
            >
              <Search className="h-3.5 w-3.5 text-slate-400" />
              {`Search Metadata (${members.length} ${members.length === 1 ? 'Game' : 'Games'})...`}
            </button>
          )}

          <button
            type="button"
            onClick={() => {
              void hideSeries(targetSeries.id, !allHidden);
              closeContextMenu();
            }}
            className="flex w-full items-center gap-2.5 rounded-none px-2.5 py-1.5 text-xs text-slate-200 transition-colors hover:bg-white/6"
          >
            {allHidden ? (
              <Eye className="h-3.5 w-3.5 text-slate-400" />
            ) : (
              <EyeOff className="h-3.5 w-3.5 text-slate-400" />
            )}
            {allHidden ? 'Unhide Collection' : 'Hide Collection'}
          </button>
        </div>
      );
    }

    isBulk = true;
    targetIds = selectedGameIds;
    showStandalone = true;
  } else {
    game = games.find((g) => g.id === contextMenu.gameId);
    if (!game) return null;

    isBulk = selectedGameIds.length > 1 && selectedGameIds.includes(game.id);
    targetIds = isBulk ? selectedGameIds : [game.id];
    showStandalone = isBulk || Boolean(game.series_id);
  }

  const installed = game ? isGameInstalled(game) : false;
  const hasInstallPath = game
    ? (game.sources ?? []).some((s) =>
        Boolean(s.install_dir?.trim() || s.executable_path?.trim() || s.rom_path?.trim())
      )
    : false;
  const isStoreInstalled = (s: NonNullable<NonNullable<typeof game>['sources']>[number]) =>
    s.is_installed && s.launcher_type !== 'emulator' && s.launcher_type !== 'custom';
  const uninstallableSource = game
    ? (game.sources ?? []).find((s) => s.is_default && isStoreInstalled(s)) ??
      (game.sources ?? []).find(isStoreInstalled)
    : undefined;
  const targetGames = games.filter((g) => targetIds.includes(g.id));
  const targetIsHidden =
    targetGames.length > 0 && targetGames.every((g) => g.is_hidden);
  const commonCompletionStatus: CompletionStatus | null =
    targetGames.length > 0 &&
    targetGames.every((g) => g.completion_status === targetGames[0].completion_status)
      ? targetGames[0].completion_status
      : null;

  return (
    <>
      <div
        ref={menuRef}
        data-context-menu="true"
        className="arcus-animate-in fixed z-50 w-56 rounded-none border border-white/12 bg-[#161B26] p-1.5 shadow-2xl select-none"
        style={{ left: menuPos.left, top: menuPos.top }}
        onClick={(e) => e.stopPropagation()}
        onContextMenu={(e) => e.preventDefault()}
      >
        <div className="mb-1 truncate border-b border-white/6 px-2.5 py-1.5 text-[11px] font-semibold text-slate-400">
          {isBulk ? `${targetIds.length} Games Selected` : game?.title}
        </div>

        {!isBulk && game && (
          (game.sources?.length ?? 0) > 1 ? (
            <div
              ref={playRowRef}
              className="relative"
              onMouseEnter={() => {
                cancelCloseSubmenu();
                setSubmenu('play');
              }}
              onMouseLeave={() => scheduleCloseSubmenu('play')}
            >
              <button
                type="button"
                onClick={() => {
                  cancelCloseSubmenu();
                  setSubmenu((cur) => (cur === 'play' ? 'none' : 'play'));
                }}
                className={`flex w-full items-center justify-between rounded-none px-2.5 py-1.5 text-xs font-medium text-[#2DD4BF] transition-colors ${
                  submenu === 'play' ? 'bg-[#06C8C8]/16' : 'hover:bg-[#06C8C8]/12'
                }`}
              >
                <span className="flex items-center gap-2.5">
                  {installed ? (
                    <Play className="h-3.5 w-3.5" />
                  ) : (
                    <CloudDownload className="h-3.5 w-3.5" />
                  )}
                  {installed ? 'Play' : 'Install'}
                </span>
                <ChevronRight className="h-3.5 w-3.5 text-[#2DD4BF]/70" />
              </button>
            </div>
          ) : (
            <button
              type="button"
              onMouseEnter={closeSubmenuNow}
              onClick={() => {
                void (installed ? launchGame(game.id) : installGame(game.id));
                closeContextMenu();
              }}
              className="flex w-full items-center gap-2.5 rounded-none px-2.5 py-1.5 text-xs font-medium text-[#2DD4BF] transition-colors hover:bg-[#06C8C8]/12"
            >
              {installed ? <Play className="h-3.5 w-3.5" /> : <CloudDownload className="h-3.5 w-3.5" />}
              {installed ? 'Play' : 'Install'}
            </button>
          )
        )}

        <button
          type="button"
          onMouseEnter={closeSubmenuNow}
          onClick={() => {
            if (isBulk) {
              setActiveModal({ type: 'bulk_edit_games', gameIds: targetIds });
            } else if (game) {
              setActiveModal({ type: 'edit_game', gameId: game.id });
            }
            closeContextMenu();
          }}
          className="flex w-full items-center gap-2.5 rounded-none px-2.5 py-1.5 text-xs text-slate-200 transition-colors hover:bg-white/6"
        >
          <Pencil className="h-3.5 w-3.5 text-slate-400" />
          {isBulk ? `Edit ${targetIds.length} Games` : 'Edit Game'}
        </button>

        {isBulk && targetIds.length >= 2 && (
          <button
            type="button"
            onMouseEnter={closeSubmenuNow}
            onClick={() => {
              setActiveModal({ type: 'merge_games', gameIds: targetIds });
              closeContextMenu();
            }}
            className="flex w-full items-center gap-2.5 rounded-none px-2.5 py-1.5 text-xs text-slate-200 transition-colors hover:bg-white/6"
          >
            <GitMerge className="h-3.5 w-3.5 text-slate-400" />
            Merge Games...
          </button>
        )}

        {/* Search Metadata (single game submenu / bulk modal) */}
        {isBulk ? (
          <button
            type="button"
            onMouseEnter={closeSubmenuNow}
            onClick={() => {
              setActiveModal({ type: 'bulk_search_metadata', gameIds: targetIds });
              closeContextMenu();
            }}
            className="flex w-full items-center gap-2.5 rounded-none px-2.5 py-1.5 text-xs text-slate-200 transition-colors hover:bg-white/6"
          >
            <Search className="h-3.5 w-3.5 text-slate-400" />
            Search Metadata...
          </button>
        ) : (
          <div
            ref={metadataRowRef}
            className="relative"
            onMouseEnter={() => {
              cancelCloseSubmenu();
              setSubmenu('metadata');
            }}
            onMouseLeave={() => scheduleCloseSubmenu('metadata')}
          >
            <button
              type="button"
              onClick={() => {
                cancelCloseSubmenu();
                setSubmenu((cur) => (cur === 'metadata' ? 'none' : 'metadata'));
              }}
              className={`flex w-full items-center justify-between rounded-none px-2.5 py-1.5 text-xs transition-colors ${
                submenu === 'metadata'
                  ? 'bg-white/8 text-white'
                  : 'text-slate-200 hover:bg-white/6'
              }`}
            >
              <span className="flex items-center gap-2.5">
                <Search className="h-3.5 w-3.5 text-slate-400" />
                Search Metadata
              </span>
              <ChevronRight className="h-3.5 w-3.5 text-slate-500" />
            </button>
          </div>
        )}

        {/* Completion Status submenu trigger */}
        <div
          ref={statusRowRef}
          className="relative"
          onMouseEnter={() => {
            cancelCloseSubmenu();
            setSubmenu('status');
          }}
          onMouseLeave={() => scheduleCloseSubmenu('status')}
        >
          <button
            type="button"
            onClick={() => {
              cancelCloseSubmenu();
              setSubmenu((cur) => (cur === 'status' ? 'none' : 'status'));
            }}
            className={`flex w-full items-center justify-between rounded-none px-2.5 py-1.5 text-xs transition-colors ${
              submenu === 'status'
                ? 'bg-white/8 text-white'
                : 'text-slate-200 hover:bg-white/6'
            }`}
          >
            <span className="flex items-center gap-2.5">
              <CheckCircle2 className="h-3.5 w-3.5 text-slate-400" />
              Completion Status
            </span>
            <ChevronRight className="h-3.5 w-3.5 text-slate-500" />
          </button>
        </div>

        {/* Add to Collection submenu trigger */}
        <div
          ref={seriesRowRef}
          className="relative"
          onMouseEnter={() => {
            cancelCloseSubmenu();
            setSubmenu('series');
          }}
          onMouseLeave={() => scheduleCloseSubmenu('series')}
        >
          <button
            type="button"
            onClick={() => {
              cancelCloseSubmenu();
              setSubmenu((cur) => (cur === 'series' ? 'none' : 'series'));
            }}
            className={`flex w-full items-center justify-between rounded-none px-2.5 py-1.5 text-xs transition-colors ${
              submenu === 'series'
                ? 'bg-white/8 text-white'
                : 'text-slate-200 hover:bg-white/6'
            }`}
          >
            <span className="flex items-center gap-2.5">
              <Layers className="h-3.5 w-3.5 text-slate-400" />
              Add to Collection
            </span>
            <ChevronRight className="h-3.5 w-3.5 text-slate-500" />
          </button>
        </div>

        {!isBulk && game && hasInstallPath && (
          <button
            type="button"
            onMouseEnter={closeSubmenuNow}
            onClick={() => {
              void openInstallFolder(game.id);
              closeContextMenu();
            }}
            className="flex w-full items-center gap-2.5 rounded-none px-2.5 py-1.5 text-xs text-slate-200 transition-colors hover:bg-white/6"
          >
            <FolderOpen className="h-3.5 w-3.5 text-slate-400" />
            Open Install Folder
          </button>
        )}

        {!isBulk && game && installed && uninstallableSource && (
          <button
            type="button"
            onMouseEnter={closeSubmenuNow}
            onClick={() => {
              void uninstallGame(game.id, uninstallableSource.id);
              closeContextMenu();
            }}
            className="flex w-full items-center gap-2.5 rounded-none px-2.5 py-1.5 text-xs text-slate-200 transition-colors hover:bg-white/6"
          >
            <PackageX className="h-3.5 w-3.5 text-slate-400" />
            Uninstall
          </button>
        )}

        <div className="my-1 h-px bg-white/6" />

        <button
          type="button"
          onMouseEnter={closeSubmenuNow}
          onClick={() => {
            void toggleHideGame(targetIds, !targetIsHidden);
            closeContextMenu();
          }}
          className="flex w-full items-center gap-2.5 rounded-none px-2.5 py-1.5 text-xs text-slate-200 transition-colors hover:bg-white/6"
        >
          {targetIsHidden ? (
            <Eye className="h-3.5 w-3.5 text-slate-400" />
          ) : (
            <EyeOff className="h-3.5 w-3.5 text-slate-400" />
          )}
          {targetIsHidden ? 'Unhide' : 'Hide'}
        </button>

        <button
          type="button"
          onMouseEnter={closeSubmenuNow}
          onClick={() => {
            requestRemoveGames(targetIds);
            closeContextMenu();
          }}
          className="flex w-full items-center gap-2.5 rounded-none px-2.5 py-1.5 text-xs text-rose-400 transition-colors hover:bg-rose-500/12"
        >
          <Trash2 className="h-3.5 w-3.5" />
          Remove
        </button>
      </div>

      {submenu !== 'none' &&
        createPortal(
          <div
            key={submenu}
            ref={submenuRef}
            data-context-menu="true"
            className={submenuWrapperClass}
            style={submenuWrapperStyle}
            onMouseEnter={cancelCloseSubmenu}
            onMouseLeave={() => scheduleCloseSubmenu(submenu)}
            onClick={(e) => e.stopPropagation()}
            onContextMenu={(e) => e.preventDefault()}
          >
            {submenu === 'play' && !isBulk && game && (
              <div className="max-h-80 w-60 overflow-y-auto rounded-none border border-white/12 bg-[#161B26] p-1.5 shadow-2xl">
                {(game.sources ?? []).map((s) => {
                  const launcherLabel = LAUNCHER_LABELS[s.launcher_type] ?? s.launcher_type;
                  const platformLabel = s.platform_label?.trim();
                  const label =
                    s.edition_label?.trim() ||
                    (platformLabel ? `${launcherLabel} (${platformLabel})` : launcherLabel);
                  return (
                    <button
                      key={s.id}
                      type="button"
                      title={label}
                      onClick={() => {
                        void (s.is_installed
                          ? launchGame(game.id, s.id)
                          : installGame(game.id, s.id));
                        closeContextMenu();
                      }}
                      className="flex w-full items-start gap-2 rounded-none px-2.5 py-1.5 text-left text-xs text-slate-200 transition-colors hover:bg-[#06C8C8]/12 hover:text-[#2DD4BF]"
                    >
                      {s.is_installed ? (
                        <Play className="mt-0.5 h-3.5 w-3.5 shrink-0 text-[#2DD4BF]" />
                      ) : (
                        <CloudDownload className="mt-0.5 h-3.5 w-3.5 shrink-0 text-slate-400" />
                      )}
                      <span className="min-w-0 flex-1 whitespace-normal break-words leading-snug">
                        {label}
                      </span>
                    </button>
                  );
                })}
              </div>
            )}

            {submenu === 'metadata' && !isBulk && game && (
              <div className="w-44 rounded-none border border-white/12 bg-[#161B26] p-1.5 shadow-2xl">
                {METADATA_SOURCES.map((src) => (
                  <button
                    key={src.id}
                    type="button"
                    onClick={() => {
                      setActiveModal({
                        type: 'search_metadata',
                        gameId: game.id,
                        initialSource: src.id,
                      });
                      closeContextMenu();
                    }}
                    className="flex w-full items-center gap-2 rounded-none px-2.5 py-1.5 text-xs text-slate-200 transition-colors hover:bg-[#06C8C8]/12 hover:text-[#2DD4BF]"
                  >
                    {src.label}
                  </button>
                ))}
              </div>
            )}

            {submenu === 'status' && (
              <div className="w-44 rounded-none border border-white/12 bg-[#161B26] p-1.5 shadow-2xl">
                {COMPLETION_STATUS_OPTIONS.map((st) => {
                  const isActive = commonCompletionStatus === st;
                  return (
                    <button
                      key={st}
                      type="button"
                      onClick={() => {
                        void bulkUpdateGames({
                          game_ids: targetIds,
                          completion_status: st,
                        }).catch(() => {});
                        closeContextMenu();
                      }}
                      className={`flex w-full items-center justify-between rounded-none px-2.5 py-1.5 text-xs transition-colors ${
                        isActive
                          ? 'bg-[#06C8C8]/16 text-[#2DD4BF]'
                          : 'text-slate-200 hover:bg-[#06C8C8]/12 hover:text-[#2DD4BF]'
                      }`}
                    >
                      <span>{STATUS_LABELS[st]}</span>
                      {isActive && <Check className="h-3.5 w-3.5 shrink-0 text-[#06C8C8]" />}
                    </button>
                  );
                })}
              </div>
            )}

            {submenu === 'series' && (
              <CollectionPicker
                items={seriesItems}
                placeholder="Search or create collection..."
                selectedId={!isBulk && game ? game.series_id : undefined}
                showStandalone={showStandalone}
                standaloneLabel="None / Standalone"
                standaloneActive={!isBulk && Boolean(game && !game.series_id)}
                onSelectStandalone={() => {
                  void moveGamesToSeries(targetIds, null);
                  closeContextMenu();
                }}
                onSelect={(seriesId) => {
                  void moveGamesToSeries(targetIds, seriesId);
                  closeContextMenu();
                }}
                onCreate={async (name) => {
                  const created = await createSeries(name, null);
                  if (created) {
                    void moveGamesToSeries(targetIds, created.id);
                    closeContextMenu();
                  }
                }}
                emptyLabel="No collections yet"
                className="w-60 max-h-[calc(100vh-16px)]"
                listClassName="h-[min(248px,calc(100vh-120px))]"
              />
            )}
          </div>,
          document.body
        )}
    </>
  );
}
