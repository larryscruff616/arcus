import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import {
  ChevronRight,
  CloudDownload,
  Eye,
  EyeOff,
  FolderKanban,
  FolderOpen,
  Pencil,
  Play,
  Trash2,
} from 'lucide-react';
import { useArcus } from '../store/ArcusStore';

export function ContextMenu() {
  const {
    contextMenu,
    closeContextMenu,
    games,
    categories,
    selectedGameIds,
    isGameInstalled,
    launchGame,
    installGame,
    openInstallFolder,
    setActiveModal,
    addGamesToCategory,
    toggleHideGame,
    requestRemoveGames,
  } = useArcus();

  const [submenu, setSubmenu] = useState<'none' | 'category'>('none');
  const [menuPos, setMenuPos] = useState<{ left: number; top: number } | null>(null);
  const [submenuAlign, setSubmenuAlign] = useState<{ flipX: boolean; flipY: boolean }>({
    flipX: false,
    flipY: false,
  });

  const menuRef = useRef<HTMLDivElement>(null);
  const categoryRowRef = useRef<HTMLDivElement>(null);
  const submenuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    setSubmenu('none');
    setMenuPos(null);
    setSubmenuAlign({ flipX: false, flipY: false });
  }, [contextMenu?.gameId, contextMenu?.x, contextMenu?.y]);

  useLayoutEffect(() => {
    if (!contextMenu || !menuRef.current) return;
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
  }, [contextMenu]);

  useLayoutEffect(() => {
    if (submenu !== 'category' || !categoryRowRef.current) return;
    const pad = 8;
    const rowRect = categoryRowRef.current.getBoundingClientRect();
    const subRect = submenuRef.current?.getBoundingClientRect();
    const subWidth = subRect?.width ?? 176;
    const subHeight = subRect?.height ?? 200;

    const flipX = rowRect.right + subWidth + 4 > window.innerWidth - pad;
    const flipY = rowRect.top + subHeight > window.innerHeight - pad;

    setSubmenuAlign({ flipX, flipY });
  }, [submenu, categories.length, menuPos]);

  useEffect(() => {
    if (!contextMenu) return;
    const onDown = () => closeContextMenu();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') closeContextMenu();
    };
    window.addEventListener('click', onDown);
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('click', onDown);
      window.removeEventListener('keydown', onKey);
    };
  }, [contextMenu, closeContextMenu]);

  if (!contextMenu) return null;
  const game = games.find((g) => g.id === contextMenu.gameId);
  if (!game) return null;

  const isBulk =
    selectedGameIds.length > 1 && selectedGameIds.includes(game.id);
  const targetIds = isBulk ? selectedGameIds : [game.id];
  const installed = isGameInstalled(game);

  return (
    <div
      ref={menuRef}
      className="arcus-animate-in fixed z-50 w-56 rounded-xl border border-white/12 bg-[#161B26] p-1.5 shadow-2xl select-none"
      style={{
        left: menuPos?.left ?? contextMenu.x,
        top: menuPos?.top ?? contextMenu.y,
        visibility: menuPos ? 'visible' : 'hidden',
      }}
      onClick={(e) => e.stopPropagation()}
    >
      <div className="mb-1 truncate border-b border-white/6 px-2.5 py-1.5 text-[11px] font-semibold text-slate-400">
        {isBulk ? `${targetIds.length} selected games` : game.title}
      </div>

      {!isBulk && (
        <button
          type="button"
          onClick={() => {
            void (installed ? launchGame(game.id) : installGame(game.id));
            closeContextMenu();
          }}
          className="flex w-full items-center gap-2.5 rounded-lg px-2.5 py-1.5 text-xs font-medium text-[#2DD4BF] transition-colors hover:bg-[#06C8C8]/12"
        >
          {installed ? <Play className="h-3.5 w-3.5" /> : <CloudDownload className="h-3.5 w-3.5" />}
          {installed ? 'Play' : 'Install'}
        </button>
      )}

      <button
        type="button"
        onClick={() => {
          if (isBulk) {
            setActiveModal({ type: 'bulk_edit_games', gameIds: targetIds });
          } else {
            setActiveModal({ type: 'edit_game', gameId: game.id });
          }
          closeContextMenu();
        }}
        className="flex w-full items-center gap-2.5 rounded-lg px-2.5 py-1.5 text-xs text-slate-200 transition-colors hover:bg-white/6"
      >
        <Pencil className="h-3.5 w-3.5 text-slate-400" />
        {isBulk ? `Edit ${targetIds.length} Games` : 'Edit Game'}
      </button>

      {/* Add to Category submenu (Move to Series/Collection intentionally removed) */}
      <div
        ref={categoryRowRef}
        className="relative"
        onMouseEnter={() => setSubmenu('category')}
        onMouseLeave={() => setSubmenu('none')}
      >
        <button
          type="button"
          className="flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-xs text-slate-200 transition-colors hover:bg-white/6"
        >
          <span className="flex items-center gap-2.5">
            <FolderKanban className="h-3.5 w-3.5 text-slate-400" />
            Add to Category
          </span>
          <ChevronRight className="h-3.5 w-3.5 text-slate-500" />
        </button>

        {submenu === 'category' && (
          <div
            className={`absolute z-50 ${
              submenuAlign.flipX ? 'right-full pr-1' : 'left-full pl-1'
            } ${submenuAlign.flipY ? 'bottom-0' : 'top-0'}`}
          >
            <div
              ref={submenuRef}
              className="max-h-[60vh] w-44 overflow-y-auto rounded-xl border border-white/12 bg-[#161B26] p-1.5 shadow-2xl"
            >
              {categories.length === 0 ? (
                <div className="px-2.5 py-1.5 text-[11px] text-slate-500">No categories</div>
              ) : (
                categories.map((cat) => (
                  <button
                    key={cat.id}
                    type="button"
                    onClick={() => {
                      void addGamesToCategory(targetIds, cat.id);
                      closeContextMenu();
                    }}
                    className="flex w-full items-center truncate rounded-lg px-2.5 py-1.5 text-left text-xs text-slate-200 hover:bg-white/6"
                  >
                    {cat.name}
                  </button>
                ))
              )}
            </div>
          </div>
        )}
      </div>

      {!isBulk && (
        <button
          type="button"
          onClick={() => {
            void openInstallFolder(game.id);
            closeContextMenu();
          }}
          className="flex w-full items-center gap-2.5 rounded-lg px-2.5 py-1.5 text-xs text-slate-200 transition-colors hover:bg-white/6"
        >
          <FolderOpen className="h-3.5 w-3.5 text-slate-400" />
          Open Install Folder
        </button>
      )}

      <div className="my-1 h-px bg-white/6" />

      <button
        type="button"
        onClick={() => {
          void toggleHideGame(targetIds, !game.is_hidden);
          closeContextMenu();
        }}
        className="flex w-full items-center gap-2.5 rounded-lg px-2.5 py-1.5 text-xs text-slate-200 transition-colors hover:bg-white/6"
      >
        {game.is_hidden ? (
          <Eye className="h-3.5 w-3.5 text-slate-400" />
        ) : (
          <EyeOff className="h-3.5 w-3.5 text-slate-400" />
        )}
        {game.is_hidden ? 'Unhide' : 'Hide'}
      </button>

      <button
        type="button"
        onClick={() => {
          requestRemoveGames(targetIds);
          closeContextMenu();
        }}
        className="flex w-full items-center gap-2.5 rounded-lg px-2.5 py-1.5 text-xs text-rose-400 transition-colors hover:bg-rose-500/12"
      >
        <Trash2 className="h-3.5 w-3.5" />
        Remove
      </button>
    </div>
  );
}
