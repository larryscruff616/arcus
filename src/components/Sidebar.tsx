import {
  BookOpen,
  FolderKanban,
  Home,
  Layers,
  Pencil,
  Plus,
  Star,
} from 'lucide-react';
import { useArcus } from '../store/ArcusStore';
import type { LauncherType } from '../types/arcus';
import { LAUNCHER_LABELS } from '../lib/format';
import { StoreIcon } from './StoreIcons';

const SIDEBAR_SOURCES: LauncherType[] = [
  'steam',
  'epic',
  'gog',
  'ea',
  'xbox',
  'ubisoft',
  'emulator',
];

export function Sidebar() {
  const {
    activeView,
    filters,
    categories,
    getCategoryGameCount,
    navigateLibrary,
    navigateHome,
    navigateSeriesList,
    updateFilters,
    setActiveModal,
  } = useArcus();

  const isLibraryAll =
    activeView === 'library' &&
    !filters.favorites_only &&
    !filters.category_id &&
    filters.sources.length === 0;

  const isFavorites = activeView === 'library' && filters.favorites_only;

  const toggleSource = (source: LauncherType) => {
    const active = filters.sources.length === 1 && filters.sources[0] === source;
    navigateLibrary({ resetCategory: true, favoritesOnly: false });
    updateFilters({ sources: active ? [] : [source] });
  };

  const selectCategory = (categoryId: string) => {
    const active = filters.category_id === categoryId && activeView === 'library';
    navigateLibrary({ resetSource: true, favoritesOnly: false });
    updateFilters({ category_id: active ? null : categoryId });
  };

  const navItemClass = (active: boolean) =>
    `group relative flex w-full items-center gap-2.5 rounded-lg px-3 py-2 text-[13px] font-medium transition-colors ${
      active
        ? 'bg-[#06C8C8]/14 text-[#2DD4BF]'
        : 'text-slate-300 hover:bg-white/[0.04] hover:text-white'
    }`;

  return (
    <aside className="flex w-52 shrink-0 flex-col overflow-y-auto border-r border-white/[0.06] bg-[#131722] px-2.5 py-3">
      {/* Primary navigation */}
      <nav className="space-y-0.5">
        <button
          type="button"
          onClick={() =>
            navigateLibrary({ resetSource: true, resetCategory: true, favoritesOnly: false })
          }
          className={navItemClass(isLibraryAll)}
        >
          {isLibraryAll && (
            <span className="absolute top-1.5 bottom-1.5 left-0 w-[3px] rounded-full bg-[#06C8C8] shadow-[0_0_8px_#06C8C8]" />
          )}
          <BookOpen className="h-4 w-4 shrink-0" />
          <span>Library</span>
        </button>

        <button
          type="button"
          onClick={navigateHome}
          className={navItemClass(activeView === 'home')}
        >
          {activeView === 'home' && (
            <span className="absolute top-1.5 bottom-1.5 left-0 w-[3px] rounded-full bg-[#06C8C8] shadow-[0_0_8px_#06C8C8]" />
          )}
          <Home className="h-4 w-4 shrink-0" />
          <span>Home</span>
        </button>

        <button
          type="button"
          onClick={navigateSeriesList}
          className={navItemClass(activeView === 'series' || activeView === 'series_hub')}
        >
          {(activeView === 'series' || activeView === 'series_hub') && (
            <span className="absolute top-1.5 bottom-1.5 left-0 w-[3px] rounded-full bg-[#06C8C8] shadow-[0_0_8px_#06C8C8]" />
          )}
          <Layers className="h-4 w-4 shrink-0" />
          <span>Collections</span>
        </button>

        <button
          type="button"
          onClick={() =>
            navigateLibrary({ resetSource: true, resetCategory: true, favoritesOnly: true })
          }
          className={navItemClass(isFavorites)}
        >
          {isFavorites && (
            <span className="absolute top-1.5 bottom-1.5 left-0 w-[3px] rounded-full bg-[#06C8C8] shadow-[0_0_8px_#06C8C8]" />
          )}
          <Star className="h-4 w-4 shrink-0" />
          <span>Favorites</span>
        </button>
      </nav>

      {/* CATEGORIES (user playlists) */}
      <div className="mt-6">
        <div className="mb-1.5 flex items-center justify-between px-3">
          <span className="text-[10px] font-semibold tracking-[0.12em] text-slate-500 uppercase">
            Categories
          </span>
          <button
            type="button"
            onClick={() => setActiveModal({ type: 'create_category' })}
            className="rounded p-0.5 text-slate-500 transition-colors hover:bg-white/5 hover:text-[#06C8C8]"
            title="New Category"
            aria-label="New Category"
          >
            <Plus className="h-3.5 w-3.5" />
          </button>
        </div>

        <div className="space-y-0.5">
          {categories.length === 0 ? (
            <p className="px-3 py-1 text-[11px] text-slate-600">No categories yet</p>
          ) : (
            categories.map((cat) => {
              const active = activeView === 'library' && filters.category_id === cat.id;
              const count = getCategoryGameCount(cat.id);
              return (
                <div key={cat.id} className="group flex items-center">
                  <button
                    type="button"
                    onClick={() => selectCategory(cat.id)}
                    className={navItemClass(active)}
                  >
                    {active && (
                      <span className="absolute top-1.5 bottom-1.5 left-0 w-[3px] rounded-full bg-[#06C8C8]" />
                    )}
                    <FolderKanban className="h-3.5 w-3.5 shrink-0 opacity-80" />
                    <span className="flex-1 truncate text-left">{cat.name}</span>
                    <span className="text-[10px] text-slate-500 group-hover:hidden">{count}</span>
                    <span
                      role="button"
                      tabIndex={0}
                      onClick={(e) => {
                        e.stopPropagation();
                        setActiveModal({ type: 'edit_category', categoryId: cat.id });
                      }}
                      onKeyDown={(e) => {
                        if (e.key === 'Enter') {
                          e.stopPropagation();
                          setActiveModal({ type: 'edit_category', categoryId: cat.id });
                        }
                      }}
                      className="hidden rounded p-0.5 text-slate-400 hover:bg-white/10 hover:text-white group-hover:inline-flex"
                      title={`Edit ${cat.name}`}
                    >
                      <Pencil className="h-3 w-3" />
                    </span>
                  </button>
                </div>
              );
            })
          )}
        </div>
      </div>

      {/* SOURCES */}
      <div className="mt-6">
        <div className="mb-1.5 px-3 text-[10px] font-semibold tracking-[0.12em] text-slate-500 uppercase">
          Sources
        </div>
        <div className="space-y-0.5">
          {SIDEBAR_SOURCES.map((source) => {
            const active =
              activeView === 'library' &&
              filters.sources.length === 1 &&
              filters.sources[0] === source;
            const shortLabel =
              source === 'epic'
                ? 'Epic'
                : source === 'ea'
                ? 'EA App'
                : source === 'xbox'
                ? 'Xbox'
                : source === 'ubisoft'
                ? 'Ubisoft'
                : LAUNCHER_LABELS[source];
            return (
              <button
                key={source}
                type="button"
                onClick={() => toggleSource(source)}
                className={navItemClass(active)}
              >
                {active && (
                  <span className="absolute top-1.5 bottom-1.5 left-0 w-[3px] rounded-full bg-[#06C8C8]" />
                )}
                <StoreIcon store={source} className="h-3.5 w-3.5 shrink-0 opacity-85" />
                <span className="truncate">{shortLabel}</span>
              </button>
            );
          })}
        </div>
      </div>
    </aside>
  );
}
