import { useEffect, useState } from 'react';
import {
  ChevronRight,
  CloudDownload,
  Eye,
  EyeOff,
  FolderKanban,
  FolderOpen,
  Layers,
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
    series,
    categories,
    isGameInstalled,
    launchGame,
    installGame,
    openInstallFolder,
    setActiveModal,
    moveGamesToSeries,
    addGamesToCategory,
    toggleHideGame,
    removeOrBlacklistGames,
  } = useArcus();

  const [submenu, setSubmenu] = useState<'none' | 'series' | 'category'>('none');

  useEffect(() => {
    setSubmenu('none');
  }, [contextMenu?.gameId]);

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

  const installed = isGameInstalled(game);
  const topSeries = series.filter((s) => s.parent_series_id === null);

  return (
    <div
      className="arcus-animate-in fixed z-50 w-56 rounded-xl border border-white/12 bg-[#161B26] p-1.5 shadow-2xl"
      style={{ left: contextMenu.x, top: contextMenu.y }}
      onClick={(e) => e.stopPropagation()}
    >
      <div className="mb-1 truncate border-b border-white/6 px-2.5 py-1.5 text-[11px] font-semibold text-slate-400">
        {game.title}
      </div>

      <button
        type="button"
        onClick={() => {
          installed ? launchGame(game.id) : installGame(game.id);
          closeContextMenu();
        }}
        className="flex w-full items-center gap-2.5 rounded-lg px-2.5 py-1.5 text-xs font-medium text-[#2DD4BF] transition-colors hover:bg-[#06C8C8]/12"
      >
        {installed ? <Play className="h-3.5 w-3.5" /> : <CloudDownload className="h-3.5 w-3.5" />}
        {installed ? 'Play' : 'Install'}
      </button>

      <button
        type="button"
        onClick={() => {
          setActiveModal({ type: 'edit_game', gameId: game.id });
          closeContextMenu();
        }}
        className="flex w-full items-center gap-2.5 rounded-lg px-2.5 py-1.5 text-xs text-slate-200 transition-colors hover:bg-white/6"
      >
        <Pencil className="h-3.5 w-3.5 text-slate-400" />
        Edit Game
      </button>

      {/* Move to Series submenu */}
      <div
        className="relative"
        onMouseEnter={() => setSubmenu('series')}
        onMouseLeave={() => setSubmenu('none')}
      >
        <button
          type="button"
          className="flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-xs text-slate-200 transition-colors hover:bg-white/6"
        >
          <span className="flex items-center gap-2.5">
            <Layers className="h-3.5 w-3.5 text-slate-400" />
            Move to Series
          </span>
          <ChevronRight className="h-3.5 w-3.5 text-slate-500" />
        </button>

        {submenu === 'series' && (
          <div className="absolute top-0 left-full ml-1 w-52 rounded-xl border border-white/12 bg-[#161B26] p-1.5 shadow-2xl">
            <button
              type="button"
              onClick={() => {
                moveGamesToSeries([game.id], null);
                closeContextMenu();
              }}
              className="flex w-full items-center rounded-lg px-2.5 py-1.5 text-left text-xs text-slate-300 hover:bg-white/6"
            >
              None / Standalone
            </button>
            <div className="my-1 h-px bg-white/6" />
            {topSeries.map((s) => {
              const subs = series.filter((sub) => sub.parent_series_id === s.id);
              return (
                <div key={s.id}>
                  <button
                    type="button"
                    onClick={() => {
                      moveGamesToSeries([game.id], s.id);
                      closeContextMenu();
                    }}
                    className="flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-left text-xs text-slate-200 hover:bg-white/6"
                  >
                    <span className="truncate">{s.name}</span>
                  </button>
                  {subs.map((sub) => (
                    <button
                      key={sub.id}
                      type="button"
                      onClick={() => {
                        moveGamesToSeries([game.id], sub.id);
                        closeContextMenu();
                      }}
                      className="flex w-full items-center rounded-lg py-1 pr-2.5 pl-6 text-left text-[11px] text-slate-400 hover:bg-white/6 hover:text-slate-100"
                    >
                      ↳ {sub.name}
                    </button>
                  ))}
                </div>
              );
            })}
          </div>
        )}
      </div>

      {/* Add to Category submenu */}
      <div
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
          <div className="absolute top-0 left-full ml-1 w-44 rounded-xl border border-white/12 bg-[#161B26] p-1.5 shadow-2xl">
            {categories.map((cat) => (
              <button
                key={cat.id}
                type="button"
                onClick={() => {
                  addGamesToCategory([game.id], cat.id);
                  closeContextMenu();
                }}
                className="flex w-full items-center rounded-lg px-2.5 py-1.5 text-left text-xs text-slate-200 hover:bg-white/6"
              >
                {cat.name}
              </button>
            ))}
          </div>
        )}
      </div>

      <button
        type="button"
        onClick={() => {
          openInstallFolder(game.id);
          closeContextMenu();
        }}
        className="flex w-full items-center gap-2.5 rounded-lg px-2.5 py-1.5 text-xs text-slate-200 transition-colors hover:bg-white/6"
      >
        <FolderOpen className="h-3.5 w-3.5 text-slate-400" />
        Open Install Folder
      </button>

      <div className="my-1 h-px bg-white/6" />

      <button
        type="button"
        onClick={() => {
          toggleHideGame([game.id], !game.is_hidden);
          closeContextMenu();
        }}
        className="flex w-full items-center gap-2.5 rounded-lg px-2.5 py-1.5 text-xs text-slate-200 transition-colors hover:bg-white/6"
      >
        {game.is_hidden ? (
          <Eye className="h-3.5 w-3.5 text-slate-400" />
        ) : (
          <EyeOff className="h-3.5 w-3.5 text-slate-400" />
        )}
        {game.is_hidden ? 'Unhide Game' : 'Hide Game'}
      </button>

      <button
        type="button"
        onClick={() => {
          removeOrBlacklistGames([game.id], game.sources?.[0]?.launcher_type !== 'custom');
          closeContextMenu();
        }}
        className="flex w-full items-center gap-2.5 rounded-lg px-2.5 py-1.5 text-xs text-rose-400 transition-colors hover:bg-rose-500/12"
      >
        <Trash2 className="h-3.5 w-3.5" />
        Remove / Blacklist
      </button>
    </div>
  );
}
