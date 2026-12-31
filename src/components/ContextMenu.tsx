import { type ReactNode, type RefObject, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import {
  Check, CheckCircle2, ChevronRight, CloudDownload, Eye, EyeOff, FolderOpen,
  GitMerge, Layers, type LucideIcon, PackageX, Pencil, Play, Search, Trash2,
} from 'lucide-react';
import type { CompletionStatus, MetadataSourceId } from '../types/arcus';
import { type ContextMenuState, useArcusCore, useArcusContextMenu } from '../store/ArcusStore';
import { LAUNCHER_LABELS, sortSeriesFlatAZ, STATUS_LABELS } from '../lib/format';
import { CollectionPicker, type CollectionPickerItem } from './CollectionPicker';

const METADATA_SOURCES: { id: MetadataSourceId; label: string }[] = [
  { id: 'igdb', label: 'IGDB' },
  { id: 'gog', label: 'GOG' },
  { id: 'steam', label: 'Steam' },
  { id: 'launchbox', label: 'LaunchBox' },
  { id: 'steamgriddb', label: 'SteamGridDB' },
];
const COMPLETION_STATUS_OPTIONS: CompletionStatus[] = ['unplayed', 'playing', 'completed'];
const MENU_PANEL = 'rounded-none border border-white/12 bg-[#161B26] p-1.5 shadow-2xl';
const MENU_HEADER = 'mb-1 truncate border-b border-white/6 px-2.5 py-1.5 text-[11px] font-semibold text-slate-400';

type SubmenuKind = 'none' | 'play' | 'series' | 'status' | 'metadata';

interface MenuItemProps {
  icon?: LucideIcon;
  label: string;
  tone?: 'default' | 'accent' | 'danger';
  active?: boolean;
  trailing?: ReactNode;
  title?: string;
  alignTop?: boolean;
  onClick: () => void;
  onMouseEnter?: () => void;
}

function MenuItem({
  icon: Icon, label, tone = 'default', active = false, trailing, title, alignTop = false, onClick, onMouseEnter,
}: MenuItemProps) {
  const toneClass = tone === 'accent'
    ? active ? 'bg-[#06C8C8]/16 font-medium text-[#2DD4BF]' : 'font-medium text-[#2DD4BF] hover:bg-[#06C8C8]/12'
    : tone === 'danger' ? 'text-rose-400 hover:bg-rose-500/12'
    : active ? 'bg-white/8 text-white' : 'text-slate-200 hover:bg-white/6';
  const iconClass = tone === 'accent' ? 'text-[#2DD4BF]' : tone === 'danger' ? '' : 'text-slate-400';

  return (
    <button
      type="button"
      title={title}
      onMouseEnter={onMouseEnter}
      onClick={onClick}
      className={`flex w-full rounded-none px-2.5 py-1.5 text-xs transition-colors ${
        alignTop ? 'items-start gap-2 text-left' : 'items-center gap-2.5'
      } ${trailing ? 'justify-between' : ''} ${toneClass}`}
    >
      <span className={`flex min-w-0 ${alignTop ? 'items-start gap-2' : 'items-center gap-2.5'} ${trailing ? 'flex-1' : ''}`}>
        {Icon && <Icon className={`${alignTop ? 'mt-0.5 ' : ''}h-3.5 w-3.5 shrink-0 ${iconClass}`} />}
        <span className={alignTop ? 'min-w-0 flex-1 whitespace-normal break-words leading-snug' : 'truncate'}>{label}</span>
      </span>
      {trailing}
    </button>
  );
}

const MenuSeparator = () => <div className="my-1 h-px bg-white/6" />;

function MenuSubmenu({
  rowRef, kind, current, icon, label, tone = 'default', onOpen, onToggle, onScheduleClose,
}: {
  rowRef: RefObject<HTMLDivElement | null>;
  kind: Exclude<SubmenuKind, 'none'>;
  current: SubmenuKind;
  icon: LucideIcon;
  label: string;
  tone?: 'default' | 'accent';
  onOpen: (k: Exclude<SubmenuKind, 'none'>) => void;
  onToggle: (k: Exclude<SubmenuKind, 'none'>) => void;
  onScheduleClose: (k: Exclude<SubmenuKind, 'none'>) => void;
}) {
  return (
    <div ref={rowRef} className="relative" onMouseEnter={() => onOpen(kind)} onMouseLeave={() => onScheduleClose(kind)}>
      <MenuItem
        icon={icon}
        label={label}
        tone={tone}
        active={current === kind}
        onClick={() => onToggle(kind)}
        trailing={<ChevronRight className={`h-3.5 w-3.5 shrink-0 ${tone === 'accent' ? 'text-[#2DD4BF]/70' : 'text-slate-500'}`} />}
      />
    </div>
  );
}

export function ContextMenu() {
  const { contextMenu, closeContextMenu } = useArcusContextMenu();
  if (!contextMenu || contextMenu.kind === 'category') return null;
  const targetId = contextMenu.kind === 'game' ? contextMenu.gameId : contextMenu.seriesId;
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
    games, series, selectedKeys, selectedGameIds, isGameInstalled, launchGame, installGame,
    uninstallGame, openInstallFolder, setActiveModal, moveGamesToSeries, createSeries,
    bulkUpdateGames, toggleHideGame, hideSeries, getSeriesMembers, requestRemoveGames,
  } = useArcusCore();

  const [submenu, setSubmenu] = useState<SubmenuKind>('none');
  const [menuPos, setMenuPos] = useState({ left: contextMenu.x, top: contextMenu.y });
  const [submenuPos, setSubmenuPos] = useState<{ left: number; top: number; side: 'right' | 'left' } | null>(null);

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
  const scheduleCloseSubmenu = useCallback((expected: Exclude<SubmenuKind, 'none'>) => {
    cancelCloseSubmenu();
    closeTimerRef.current = window.setTimeout(() => {
      closeTimerRef.current = null;
      if (submenuRef.current?.contains(document.activeElement)) return;
      setSubmenu((cur) => (cur === expected ? 'none' : cur));
    }, 140);
  }, [cancelCloseSubmenu]);
  const openSubmenu = useCallback((k: Exclude<SubmenuKind, 'none'>) => { cancelCloseSubmenu(); setSubmenu(k); }, [cancelCloseSubmenu]);
  const toggleSubmenu = useCallback((k: Exclude<SubmenuKind, 'none'>) => { cancelCloseSubmenu(); setSubmenu((c) => (c === k ? 'none' : k)); }, [cancelCloseSubmenu]);
  const closeSubmenuNow = useCallback(() => { cancelCloseSubmenu(); setSubmenu('none'); }, [cancelCloseSubmenu]);

  useEffect(() => cancelCloseSubmenu, [cancelCloseSubmenu]);

  useLayoutEffect(() => {
    if (!menuRef.current) return;
    const rect = menuRef.current.getBoundingClientRect();
    const pad = 8;
    let left = contextMenu.x + rect.width > window.innerWidth - pad ? contextMenu.x - rect.width : contextMenu.x;
    if (left < pad) left = Math.max(pad, window.innerWidth - rect.width - pad);
    let top = contextMenu.y + rect.height > window.innerHeight - pad ? contextMenu.y - rect.height : contextMenu.y;
    if (top < pad) top = Math.max(pad, window.innerHeight - rect.height - pad);
    setMenuPos({ left, top });
  }, [contextMenu.x, contextMenu.y]);

  useLayoutEffect(() => {
    const anchors: Record<Exclude<SubmenuKind, 'none'>, HTMLDivElement | null> = {
      play: playRowRef.current, series: seriesRowRef.current, status: statusRowRef.current, metadata: metadataRowRef.current,
    };
    const anchor = submenu === 'none' ? null : anchors[submenu];
    if (!anchor) { setSubmenuPos(null); return; }
    const pad = 8;
    const rowRect = anchor.getBoundingClientRect();
    const subRect = submenuRef.current?.getBoundingClientRect();
    const subW = subRect?.width ?? 244;
    const subH = subRect?.height ?? 310;
    const side: 'right' | 'left' = rowRect.right + subW <= window.innerWidth - pad ? 'right' : 'left';
    const left = Math.max(pad, Math.min(side === 'right' ? rowRect.right - 2 : rowRect.left - subW + 2, window.innerWidth - subW - pad));
    const top = Math.max(pad, Math.min(rowRect.top, window.innerHeight - subH - pad));
    setSubmenuPos({ left, top, side });
  }, [submenu, menuPos]);

  useEffect(() => {
    const onMouseDown = (e: MouseEvent) => {
      if (e.button === 2) return;
      if (menuRef.current?.contains(e.target as Node) || submenuRef.current?.contains(e.target as Node)) return;
      closeContextMenu();
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); closeContextMenu(); }
    };
    document.addEventListener('mousedown', onMouseDown);
    window.addEventListener('keydown', onKey, true);
    window.addEventListener('blur', closeContextMenu);
    return () => {
      document.removeEventListener('mousedown', onMouseDown);
      window.removeEventListener('keydown', onKey, true);
      window.removeEventListener('blur', closeContextMenu);
    };
  }, [closeContextMenu]);

  const targetExists = contextMenu.kind === 'series'
    ? series.some((s) => s.id === contextMenu.seriesId)
    : games.some((g) => g.id === contextMenu.gameId);
  useEffect(() => { if (!targetExists) closeContextMenu(); }, [targetExists, closeContextMenu]);

  const seriesItems = useMemo<CollectionPickerItem[]>(() => {
    const byId = new Map(series.map((s) => [s.id, s]));
    return sortSeriesFlatAZ(series).map((s) => ({
      id: s.id, label: s.name, isSub: Boolean(s.parent_series_id),
      parentLabel: s.parent_series_id ? byId.get(s.parent_series_id)?.name : undefined,
    }));
  }, [series]);

  const panelProps = {
    'data-context-menu': 'true',
    onClick: (e: React.MouseEvent) => e.stopPropagation(),
    onContextMenu: (e: React.MouseEvent) => e.preventDefault(),
  };

  let game: (typeof games)[number] | undefined;
  let isBulk = false;
  let targetIds: string[] = [];
  let showStandalone = false;

  if (contextMenu.kind === 'series') {
    const targetSeries = series.find((s) => s.id === contextMenu.seriesId);
    if (!targetSeries) return null;
    const members = getSeriesMembers(targetSeries.id, true);
    const isBulkSelection = selectedKeys.includes(`series:${targetSeries.id}`) && selectedKeys.length > 1 && selectedGameIds.length > 0;
    if (!isBulkSelection) {
      const allHidden = members.length > 0 && members.every((g) => g.is_hidden);
      return (
        <div ref={menuRef} {...panelProps} className={`arcus-animate-in fixed z-50 w-56 select-none ${MENU_PANEL}`} style={{ left: menuPos.left, top: menuPos.top }}>
          <div className={MENU_HEADER}>{targetSeries.name}</div>
          <MenuItem icon={Pencil} label="Edit Collection" onClick={() => { setActiveModal({ type: 'edit_series', seriesId: targetSeries.id }); closeContextMenu(); }} />
          {members.length > 0 && (
            <MenuItem
              icon={Search}
              label={`Search Metadata (${members.length} ${members.length === 1 ? 'Game' : 'Games'})...`}
              onClick={() => { setActiveModal({ type: 'bulk_search_metadata', gameIds: members.map((m) => m.id), fromSeries: true }); closeContextMenu(); }}
            />
          )}
          <MenuItem icon={allHidden ? Eye : EyeOff} label={allHidden ? 'Unhide Collection' : 'Hide Collection'} onClick={() => { void hideSeries(targetSeries.id, !allHidden); closeContextMenu(); }} />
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
  const hasInstallPath = Boolean(game?.sources?.some((s) => s.install_dir?.trim() || s.executable_path?.trim() || s.rom_path?.trim()));
  const isStoreInstalled = (s: NonNullable<NonNullable<typeof game>['sources']>[number]) =>
    s.is_installed && s.launcher_type !== 'emulator' && s.launcher_type !== 'custom';
  const uninstallableSource = game?.sources?.find((s) => s.is_default && isStoreInstalled(s)) ?? game?.sources?.find(isStoreInstalled);
  const targetGames = games.filter((g) => targetIds.includes(g.id));
  const targetIsHidden = targetGames.length > 0 && targetGames.every((g) => g.is_hidden);
  const commonStatus: CompletionStatus | null = targetGames.length > 0 && targetGames.every((g) => g.completion_status === targetGames[0].completion_status)
    ? targetGames[0].completion_status : null;
  const subProps = { current: submenu, onOpen: openSubmenu, onToggle: toggleSubmenu, onScheduleClose: scheduleCloseSubmenu };

  return (
    <>
      <div ref={menuRef} {...panelProps} className={`arcus-animate-in fixed z-50 w-56 select-none ${MENU_PANEL}`} style={{ left: menuPos.left, top: menuPos.top }}>
        <div className={MENU_HEADER}>{isBulk ? `${targetIds.length} Games Selected` : game?.title}</div>

        {!isBulk && game && ((game.sources?.length ?? 0) > 1 ? (
          <MenuSubmenu {...subProps} rowRef={playRowRef} kind="play" icon={installed ? Play : CloudDownload} label={installed ? 'Play' : 'Install'} tone="accent" />
        ) : (
          <MenuItem icon={installed ? Play : CloudDownload} label={installed ? 'Play' : 'Install'} tone="accent" onMouseEnter={closeSubmenuNow} onClick={() => { void (installed ? launchGame(game.id) : installGame(game.id)); closeContextMenu(); }} />
        ))}

        <MenuItem
          icon={Pencil}
          label={isBulk ? `Edit ${targetIds.length} Games` : 'Edit Game'}
          onMouseEnter={closeSubmenuNow}
          onClick={() => {
            setActiveModal(isBulk ? { type: 'bulk_edit_games', gameIds: targetIds } : { type: 'edit_game', gameId: game!.id });
            closeContextMenu();
          }}
        />
        {isBulk && targetIds.length >= 2 && (
          <MenuItem icon={GitMerge} label="Merge Games..." onMouseEnter={closeSubmenuNow} onClick={() => { setActiveModal({ type: 'merge_games', gameIds: targetIds }); closeContextMenu(); }} />
        )}
        {isBulk ? (
          <MenuItem icon={Search} label="Search Metadata..." onMouseEnter={closeSubmenuNow} onClick={() => { setActiveModal({ type: 'bulk_search_metadata', gameIds: targetIds }); closeContextMenu(); }} />
        ) : (
          <MenuSubmenu {...subProps} rowRef={metadataRowRef} kind="metadata" icon={Search} label="Search Metadata" />
        )}
        <MenuSubmenu {...subProps} rowRef={statusRowRef} kind="status" icon={CheckCircle2} label="Completion Status" />
        <MenuSubmenu {...subProps} rowRef={seriesRowRef} kind="series" icon={Layers} label="Add to Collection" />
        {!isBulk && game && hasInstallPath && (
          <MenuItem icon={FolderOpen} label="Open Install Folder" onMouseEnter={closeSubmenuNow} onClick={() => { void openInstallFolder(game.id); closeContextMenu(); }} />
        )}
        {!isBulk && game && installed && uninstallableSource && (
          <MenuItem icon={PackageX} label="Uninstall" onMouseEnter={closeSubmenuNow} onClick={() => { void uninstallGame(game.id, uninstallableSource.id); closeContextMenu(); }} />
        )}
        <MenuSeparator />
        <MenuItem icon={targetIsHidden ? Eye : EyeOff} label={targetIsHidden ? 'Unhide' : 'Hide'} onMouseEnter={closeSubmenuNow} onClick={() => { void toggleHideGame(targetIds, !targetIsHidden); closeContextMenu(); }} />
        <MenuItem icon={Trash2} label="Remove" tone="danger" onMouseEnter={closeSubmenuNow} onClick={() => { requestRemoveGames(targetIds); closeContextMenu(); }} />
      </div>

      {submenu !== 'none' && createPortal(
        <div
          key={submenu}
          ref={submenuRef}
          {...panelProps}
          className={`fixed z-50 ${submenuPos?.side === 'left' ? 'pr-1' : 'pl-1'}`}
          style={{ left: submenuPos?.left ?? -9999, top: submenuPos?.top ?? -9999, opacity: submenuPos ? 1 : 0 }}
          onMouseEnter={cancelCloseSubmenu}
          onMouseLeave={() => scheduleCloseSubmenu(submenu)}
        >
          {submenu === 'play' && !isBulk && game && (
            <div className={`max-h-80 w-60 overflow-y-auto ${MENU_PANEL}`}>
              {(game.sources ?? []).map((s) => {
                const launcher = LAUNCHER_LABELS[s.launcher_type] ?? s.launcher_type;
                const platform = s.platform_label?.trim();
                const label = s.edition_label?.trim() || (platform ? `${launcher} (${platform})` : launcher);
                return (
                  <MenuItem
                    key={s.id} icon={s.is_installed ? Play : CloudDownload} label={label} title={label} alignTop
                    tone={s.is_installed ? 'accent' : 'default'}
                    onClick={() => { void (s.is_installed ? launchGame(game.id, s.id) : installGame(game.id, s.id)); closeContextMenu(); }}
                  />
                );
              })}
            </div>
          )}
          {submenu === 'metadata' && !isBulk && game && (
            <div className={`w-44 ${MENU_PANEL}`}>
              {METADATA_SOURCES.map((src) => (
                <MenuItem key={src.id} label={src.label} onClick={() => { setActiveModal({ type: 'search_metadata', gameId: game.id, initialSource: src.id }); closeContextMenu(); }} />
              ))}
            </div>
          )}
          {submenu === 'status' && (
            <div className={`w-44 ${MENU_PANEL}`}>
              {COMPLETION_STATUS_OPTIONS.map((st) => {
                const isActive = commonStatus === st;
                return (
                  <MenuItem
                    key={st} label={STATUS_LABELS[st]} tone={isActive ? 'accent' : 'default'} active={isActive}
                    trailing={isActive ? <Check className="h-3.5 w-3.5 shrink-0 text-[#06C8C8]" /> : undefined}
                    onClick={() => { void bulkUpdateGames({ game_ids: targetIds, completion_status: st }).catch(() => {}); closeContextMenu(); }}
                  />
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
              onSelectStandalone={() => { void moveGamesToSeries(targetIds, null); closeContextMenu(); }}
              onSelect={(seriesId) => { void moveGamesToSeries(targetIds, seriesId); closeContextMenu(); }}
              onCreate={async (name) => {
                const created = await createSeries(name, null);
                if (created) { void moveGamesToSeries(targetIds, created.id); closeContextMenu(); }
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
