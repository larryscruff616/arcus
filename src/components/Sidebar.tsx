import { useMemo, useState } from 'react';
import {
  BookOpen,
  ChevronDown,
  ChevronRight,
  Eye,
  EyeOff,
  FolderKanban,
  GripVertical,
  Home,
  Layers,
  Lock,
  Pencil,
  Plus,
  RotateCcw,
  Star,
  X,
} from 'lucide-react';
import { useArcusCore, useArcusContextMenu } from '../store/ArcusStore';
import type { Category, LauncherType, SidebarLayoutSettings } from '../types/arcus';
import { DEFAULT_SIDEBAR_LAYOUT, LAUNCHER_LABELS } from '../lib/format';
import { StoreIcon } from './StoreIcons';

type DragGroup = 'nav' | 'categories' | 'sources';

const DEFAULT_NAV_IDS = ['home', 'collections', 'favorites'] as const;
const DEFAULT_SOURCE_IDS: LauncherType[] = [
  'gog',
  'steam',
  'epic',
  'ea',
  'xbox',
  'ubisoft',
  'emulator',
];

function navLabel(id: string): string {
  switch (id) {
    case 'home':
      return 'Home';
    case 'collections':
      return 'Collections';
    case 'favorites':
      return 'Favorites';
    default:
      return id;
  }
}

function NavIcon({ id, className }: { id: string; className?: string }) {
  switch (id) {
    case 'home':
      return <Home className={className} />;
    case 'collections':
      return <Layers className={className} />;
    case 'favorites':
      return <Star className={className} />;
    default:
      return <BookOpen className={className} />;
  }
}

function sourceShortLabel(source: LauncherType): string {
  if (source === 'epic') return 'Epic';
  if (source === 'ea') return 'EA App';
  if (source === 'xbox') return 'Xbox';
  if (source === 'ubisoft') return 'Ubisoft';
  return LAUNCHER_LABELS[source];
}

function orderWithFallback(orderedIds: string[], allIds: string[]): string[] {
  const validSet = new Set(allIds);
  const result: string[] = [];
  const seen = new Set<string>();
  for (const id of orderedIds) {
    if (validSet.has(id) && !seen.has(id)) {
      seen.add(id);
      result.push(id);
    }
  }
  for (const id of allIds) {
    if (!seen.has(id)) {
      seen.add(id);
      result.push(id);
    }
  }
  return result;
}

function reorderList(list: string[], fromId: string, toId: string): string[] {
  const fromIdx = list.indexOf(fromId);
  const toIdx = list.indexOf(toId);
  if (fromIdx === -1 || toIdx === -1 || fromIdx === toIdx) return list;
  const next = [...list];
  const [moved] = next.splice(fromIdx, 1);
  next.splice(toIdx, 0, moved);
  return next;
}

export function Sidebar() {
  const {
    activeView,
    filters,
    categories,
    settings,
    isEditingSidebar,
    setIsEditingSidebar,
    updateSidebarLayout,
    getCategoryGameCount,
    navigateLibrary,
    navigateHome,
    navigateSeriesList,
    updateFilters,
    setActiveModal,
  } = useArcusCore();
  const { openCategoryContextMenu } = useArcusContextMenu();

  const [dragState, setDragState] = useState<{ group: DragGroup; id: string } | null>(null);
  const [dragOver, setDragOver] = useState<{ group: DragGroup; id: string } | null>(null);
  const [categoriesExpanded, setCategoriesExpanded] = useState(true);

  const layout = settings.sidebar_layout ?? DEFAULT_SIDEBAR_LAYOUT;

  const allCategoryIds = useMemo(() => categories.map((c) => c.id), [categories]);
  const categoryMap = useMemo(() => {
    const map = new Map<string, Category>();
    for (const c of categories) map.set(c.id, c);
    return map;
  }, [categories]);

  const orderedNavIds = useMemo(
    () => orderWithFallback(layout.nav_order, [...DEFAULT_NAV_IDS]),
    [layout.nav_order]
  );
  const orderedCategoryIds = useMemo(
    () => orderWithFallback(layout.categories_order, allCategoryIds),
    [layout.categories_order, allCategoryIds]
  );
  const orderedSourceIds = useMemo(
    () => orderWithFallback(layout.sources_order, DEFAULT_SOURCE_IDS) as LauncherType[],
    [layout.sources_order]
  );

  const hiddenNavSet = useMemo(() => new Set(layout.hidden_nav), [layout.hidden_nav]);
  const hiddenCategorySet = useMemo(
    () => new Set(layout.hidden_categories),
    [layout.hidden_categories]
  );
  const hiddenSourceSet = useMemo(() => new Set(layout.hidden_sources), [layout.hidden_sources]);

  const visibleNavIds = orderedNavIds.filter((id) => !hiddenNavSet.has(id));
  const visibleCategoryIds = orderedCategoryIds.filter((id) => !hiddenCategorySet.has(id));
  const visibleSourceIds = orderedSourceIds.filter((id) => !hiddenSourceSet.has(id));

  const hiddenItems = useMemo(() => {
    const items: Array<{ group: DragGroup; id: string; label: string }> = [];
    for (const id of orderedNavIds) {
      if (hiddenNavSet.has(id)) items.push({ group: 'nav', id, label: navLabel(id) });
    }
    for (const id of orderedCategoryIds) {
      const cat = categoryMap.get(id);
      if (cat && hiddenCategorySet.has(id)) {
        items.push({ group: 'categories', id, label: cat.name });
      }
    }
    for (const id of orderedSourceIds) {
      if (hiddenSourceSet.has(id)) {
        items.push({ group: 'sources', id, label: sourceShortLabel(id) });
      }
    }
    return items;
  }, [
    orderedNavIds,
    orderedCategoryIds,
    orderedSourceIds,
    hiddenNavSet,
    hiddenCategorySet,
    hiddenSourceSet,
    categoryMap,
  ]);

  const persistLayout = (patch: Partial<SidebarLayoutSettings>) => {
    void updateSidebarLayout({ ...layout, ...patch });
  };

  const hideItem = (group: DragGroup, id: string) => {
    if (group === 'nav') {
      persistLayout({ hidden_nav: Array.from(new Set([...layout.hidden_nav, id])) });
    } else if (group === 'categories') {
      persistLayout({
        hidden_categories: Array.from(new Set([...layout.hidden_categories, id])),
      });
    } else {
      persistLayout({ hidden_sources: Array.from(new Set([...layout.hidden_sources, id])) });
    }
  };

  const restoreItem = (group: DragGroup, id: string) => {
    if (group === 'nav') {
      persistLayout({ hidden_nav: layout.hidden_nav.filter((x) => x !== id) });
    } else if (group === 'categories') {
      persistLayout({
        hidden_categories: layout.hidden_categories.filter((x) => x !== id),
      });
    } else {
      persistLayout({ hidden_sources: layout.hidden_sources.filter((x) => x !== id) });
    }
  };

  const handleDragStart = (group: DragGroup, id: string) => (e: React.DragEvent) => {
    setDragState({ group, id });
    e.dataTransfer.effectAllowed = 'move';
    e.dataTransfer.setData('text/plain', `${group}:${id}`);
  };

  const handleDragOver = (group: DragGroup, id: string) => (e: React.DragEvent) => {
    if (!dragState || dragState.group !== group || dragState.id === id) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = 'move';
    if (dragOver?.group !== group || dragOver?.id !== id) {
      setDragOver({ group, id });
    }
  };

  const handleDrop = (group: DragGroup, targetId: string) => (e: React.DragEvent) => {
    e.preventDefault();
    if (!dragState || dragState.group !== group || dragState.id === targetId) {
      setDragState(null);
      setDragOver(null);
      return;
    }
    if (group === 'nav') {
      persistLayout({ nav_order: reorderList(orderedNavIds, dragState.id, targetId) });
    } else if (group === 'categories') {
      persistLayout({
        categories_order: reorderList(orderedCategoryIds, dragState.id, targetId),
      });
    } else {
      persistLayout({
        sources_order: reorderList(orderedSourceIds, dragState.id, targetId),
      });
    }
    setDragState(null);
    setDragOver(null);
  };

  const handleDragEnd = () => {
    setDragState(null);
    setDragOver(null);
  };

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

  const handleNavClick = (id: string) => {
    if (id === 'home') {
      navigateHome();
    } else if (id === 'collections') {
      navigateSeriesList();
    } else if (id === 'favorites') {
      navigateLibrary({ resetSource: true, resetCategory: true, favoritesOnly: true });
    }
  };

  const isNavActive = (id: string) => {
    if (id === 'home') return activeView === 'home';
    if (id === 'collections') return activeView === 'series' || activeView === 'series_hub';
    if (id === 'favorites') return isFavorites;
    return false;
  };

  const navItemClass = (active: boolean) =>
    `group relative flex w-full items-center gap-2.5 rounded-lg px-3 py-2 text-[13px] font-medium transition-colors ${
      active
        ? 'bg-[#06C8C8]/14 text-[#2DD4BF]'
        : 'text-slate-300 hover:bg-white/[0.04] hover:text-white'
    }`;

  const editRowClass = (group: DragGroup, id: string) => {
    const isTarget = dragOver?.group === group && dragOver?.id === id;
    const isDragged = dragState?.group === group && dragState?.id === id;
    return `flex items-center gap-2 rounded-lg border px-2 py-1.5 text-[12.5px] font-medium transition-colors ${
      isTarget
        ? 'border-[#06C8C8] bg-[#06C8C8]/15 text-white'
        : 'border-white/10 bg-[#1A2130] text-slate-200 hover:border-white/20'
    } ${isDragged ? 'opacity-45' : ''}`;
  };

  return (
    <aside
      className={`flex w-52 shrink-0 flex-col bg-[#131722] transition-all ${
        isEditingSidebar
          ? 'border-r border-[#06C8C8]/70 shadow-[4px_0_24px_rgba(6,200,200,0.12)]'
          : 'border-r border-white/[0.06]'
      }`}
    >
      {/* Edit Mode Header */}
      {isEditingSidebar && (
        <div className="flex shrink-0 items-center justify-between border-b border-[#06C8C8]/25 bg-[#06C8C8]/10 px-3 py-2">
          <span className="flex items-center gap-1.5 text-[12px] font-semibold text-[#2DD4BF]">
            <Pencil className="h-3.5 w-3.5" />
            Edit Sidebar
          </span>
          <button
            type="button"
            onClick={() => setIsEditingSidebar(false)}
            className="rounded-full bg-[#06C8C8] px-3 py-0.5 text-[11px] font-bold text-[#081214] shadow-[0_0_10px_rgba(6,200,200,0.35)] transition-colors hover:bg-[#1ADADA]"
          >
            Done
          </button>
        </div>
      )}

      {/* Scrollable Body */}
      <div className="flex-1 overflow-y-auto px-2.5 py-3">
        {/* Primary navigation */}
        <nav className={isEditingSidebar ? 'space-y-1.5' : 'space-y-0.5'}>
          {/* Pinned Library */}
          {isEditingSidebar ? (
            <div className="flex items-center gap-2 rounded-lg border border-white/8 bg-[#151B27] px-2.5 py-1.5 text-[12.5px] font-medium text-slate-300">
              <BookOpen className="h-4 w-4 shrink-0 text-slate-400" />
              <span className="flex-1 truncate">Library</span>
              <Lock className="h-3.5 w-3.5 shrink-0 text-slate-500" aria-label="Pinned" />
            </div>
          ) : (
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
          )}

          {visibleNavIds.map((id) =>
            isEditingSidebar ? (
              <div
                key={id}
                draggable
                onDragStart={handleDragStart('nav', id)}
                onDragOver={handleDragOver('nav', id)}
                onDrop={handleDrop('nav', id)}
                onDragEnd={handleDragEnd}
                className={editRowClass('nav', id)}
              >
                <GripVertical className="h-3.5 w-3.5 shrink-0 cursor-grab text-slate-500 active:cursor-grabbing" />
                <NavIcon id={id} className="h-3.5 w-3.5 shrink-0 text-slate-300" />
                <span className="flex-1 truncate">{navLabel(id)}</span>
                <button
                  type="button"
                  onClick={() => hideItem('nav', id)}
                  className="rounded p-0.5 text-slate-500 transition-colors hover:bg-white/10 hover:text-slate-200"
                  title={`Hide ${navLabel(id)}`}
                  aria-label={`Hide ${navLabel(id)}`}
                >
                  <X className="h-3.5 w-3.5" />
                </button>
              </div>
            ) : (
              <button
                key={id}
                type="button"
                onClick={() => handleNavClick(id)}
                className={navItemClass(isNavActive(id))}
              >
                {isNavActive(id) && (
                  <span className="absolute top-1.5 bottom-1.5 left-0 w-[3px] rounded-full bg-[#06C8C8] shadow-[0_0_8px_#06C8C8]" />
                )}
                <NavIcon id={id} className="h-4 w-4 shrink-0" />
                <span>{navLabel(id)}</span>
              </button>
            )
          )}
        </nav>

        {/* CATEGORIES */}
        {(isEditingSidebar || layout.show_categories_section) && (
          <div className="mt-6">
            <div className="mb-1.5 flex items-center justify-between px-3">
              {isEditingSidebar ? (
                <span
                  className={`text-[10px] font-semibold tracking-[0.12em] uppercase ${
                    layout.show_categories_section ? 'text-slate-500' : 'text-slate-600 line-through'
                  }`}
                >
                  Categories
                </span>
              ) : (
                <button
                  type="button"
                  onClick={() => setCategoriesExpanded((prev) => !prev)}
                  className="flex items-center gap-1 text-[10px] font-semibold tracking-[0.12em] text-slate-500 uppercase transition-colors hover:text-slate-300"
                  aria-expanded={categoriesExpanded}
                >
                  {categoriesExpanded ? (
                    <ChevronDown className="h-3 w-3 shrink-0" />
                  ) : (
                    <ChevronRight className="h-3 w-3 shrink-0" />
                  )}
                  <span>Categories</span>
                  {!categoriesExpanded && visibleCategoryIds.length > 0 && (
                    <span className="ml-0.5 text-[10px] font-normal text-slate-600">
                      ({visibleCategoryIds.length})
                    </span>
                  )}
                </button>
              )}
              <div className="flex items-center gap-1">
                {isEditingSidebar && (
                  <button
                    type="button"
                    onClick={() =>
                      persistLayout({ show_categories_section: !layout.show_categories_section })
                    }
                    className={`rounded p-0.5 transition-colors hover:bg-white/5 ${
                      layout.show_categories_section
                        ? 'text-slate-400 hover:text-white'
                        : 'text-slate-600 hover:text-[#2DD4BF]'
                    }`}
                    title={
                      layout.show_categories_section
                        ? 'Hide Categories section'
                        : 'Show Categories section'
                    }
                    aria-label="Toggle Categories section"
                  >
                    {layout.show_categories_section ? (
                      <Eye className="h-3.5 w-3.5" />
                    ) : (
                      <EyeOff className="h-3.5 w-3.5" />
                    )}
                  </button>
                )}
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
            </div>

            {(isEditingSidebar || categoriesExpanded) && (
              <div
                className={
                  isEditingSidebar
                    ? 'space-y-1.5'
                    : 'max-h-[42vh] space-y-0.5 overflow-y-auto pr-0.5'
                }
              >
                {visibleCategoryIds.length === 0 ? (
                  <p className="px-3 py-1 text-[11px] text-slate-600">
                    {categories.length === 0 ? 'No categories yet' : 'All categories hidden'}
                  </p>
                ) : (
                  visibleCategoryIds.map((catId) => {
                    const cat = categoryMap.get(catId);
                    if (!cat) return null;
                    const active = activeView === 'library' && filters.category_id === cat.id;
                    const count = getCategoryGameCount(cat.id);

                    if (isEditingSidebar) {
                      return (
                        <div
                          key={cat.id}
                          draggable
                          onDragStart={handleDragStart('categories', cat.id)}
                          onDragOver={handleDragOver('categories', cat.id)}
                          onDrop={handleDrop('categories', cat.id)}
                          onDragEnd={handleDragEnd}
                          className={editRowClass('categories', cat.id)}
                        >
                          <GripVertical className="h-3.5 w-3.5 shrink-0 cursor-grab text-slate-500 active:cursor-grabbing" />
                          <FolderKanban className="h-3.5 w-3.5 shrink-0 text-slate-400" />
                          <span className="flex-1 truncate">{cat.name}</span>
                          <button
                            type="button"
                            onClick={() => hideItem('categories', cat.id)}
                            className="rounded p-0.5 text-slate-500 transition-colors hover:bg-white/10 hover:text-slate-200"
                            title={`Hide ${cat.name}`}
                            aria-label={`Hide ${cat.name}`}
                          >
                            <X className="h-3.5 w-3.5" />
                          </button>
                        </div>
                      );
                    }

                    return (
                      <div key={cat.id} className="group flex items-center">
                        <button
                          type="button"
                          onClick={() => selectCategory(cat.id)}
                          onContextMenu={(e) => {
                            e.preventDefault();
                            e.stopPropagation();
                            openCategoryContextMenu(e.clientX, e.clientY, cat.id);
                          }}
                          className={`group relative flex w-full items-center gap-2 rounded-lg px-3 py-1.5 text-[12.5px] font-medium transition-colors ${
                            active
                              ? 'bg-[#06C8C8]/14 text-[#2DD4BF]'
                              : 'text-slate-300 hover:bg-white/[0.04] hover:text-white'
                          }`}
                        >
                          {active && (
                            <span className="absolute top-1.5 bottom-1.5 left-0 w-[3px] rounded-full bg-[#06C8C8]" />
                          )}
                          <FolderKanban className="h-3.5 w-3.5 shrink-0 opacity-80" />
                          <span className="flex-1 truncate text-left">{cat.name}</span>
                          <span className="text-[10px] text-slate-500 group-hover:hidden">
                            {count}
                          </span>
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
            )}
          </div>
        )}

        {/* SOURCES */}
        {(isEditingSidebar || layout.show_sources_section) && (
          <div className="mt-6">
            <div className="mb-1.5 flex items-center justify-between px-3">
              <span
                className={`text-[10px] font-semibold tracking-[0.12em] uppercase ${
                  layout.show_sources_section ? 'text-slate-500' : 'text-slate-600 line-through'
                }`}
              >
                Sources
              </span>
              {isEditingSidebar && (
                <button
                  type="button"
                  onClick={() =>
                    persistLayout({ show_sources_section: !layout.show_sources_section })
                  }
                  className={`rounded p-0.5 transition-colors hover:bg-white/5 ${
                    layout.show_sources_section
                      ? 'text-slate-400 hover:text-white'
                      : 'text-slate-600 hover:text-[#2DD4BF]'
                  }`}
                  title={
                    layout.show_sources_section ? 'Hide Sources section' : 'Show Sources section'
                  }
                  aria-label="Toggle Sources section"
                >
                  {layout.show_sources_section ? (
                    <Eye className="h-3.5 w-3.5" />
                  ) : (
                    <EyeOff className="h-3.5 w-3.5" />
                  )}
                </button>
              )}
            </div>

            <div className={isEditingSidebar ? 'space-y-1.5' : 'space-y-0.5'}>
              {visibleSourceIds.map((source) => {
                const active =
                  activeView === 'library' &&
                  filters.sources.length === 1 &&
                  filters.sources[0] === source;
                const label = sourceShortLabel(source);

                if (isEditingSidebar) {
                  return (
                    <div
                      key={source}
                      draggable
                      onDragStart={handleDragStart('sources', source)}
                      onDragOver={handleDragOver('sources', source)}
                      onDrop={handleDrop('sources', source)}
                      onDragEnd={handleDragEnd}
                      className={editRowClass('sources', source)}
                    >
                      <GripVertical className="h-3.5 w-3.5 shrink-0 cursor-grab text-slate-500 active:cursor-grabbing" />
                      <StoreIcon store={source} className="h-3.5 w-3.5 shrink-0 opacity-85" />
                      <span className="flex-1 truncate">{label}</span>
                      <button
                        type="button"
                        onClick={() => hideItem('sources', source)}
                        className="rounded p-0.5 text-slate-500 transition-colors hover:bg-white/10 hover:text-slate-200"
                        title={`Hide ${label}`}
                        aria-label={`Hide ${label}`}
                      >
                        <X className="h-3.5 w-3.5" />
                      </button>
                    </div>
                  );
                }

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
                    <span className="truncate">{label}</span>
                  </button>
                );
              })}
            </div>
          </div>
        )}

        {/* HIDDEN (Edit Mode only) */}
        {isEditingSidebar && (
          <div className="mt-6 border-t border-white/[0.08] pt-4">
            <div className="mb-2 px-2 text-[10px] font-semibold tracking-[0.12em] text-slate-500 uppercase">
              Hidden ({hiddenItems.length})
            </div>
            {hiddenItems.length === 0 ? (
              <p className="px-2 text-[11px] text-slate-600">Click × on any item to hide it</p>
            ) : (
              <div className="space-y-1.5">
                {hiddenItems.map((item) => (
                  <div
                    key={`${item.group}:${item.id}`}
                    className="flex items-center gap-2 rounded-lg border border-dashed border-white/15 bg-white/[0.02] px-2.5 py-1.5 text-[12px] text-slate-400 opacity-70"
                  >
                    {item.group === 'nav' && (
                      <NavIcon id={item.id} className="h-3.5 w-3.5 shrink-0 opacity-80" />
                    )}
                    {item.group === 'categories' && (
                      <FolderKanban className="h-3.5 w-3.5 shrink-0 opacity-80" />
                    )}
                    {item.group === 'sources' && (
                      <StoreIcon
                        store={item.id as LauncherType}
                        className="h-3.5 w-3.5 shrink-0 opacity-80"
                      />
                    )}
                    <span className="flex-1 truncate">{item.label}</span>
                    <button
                      type="button"
                      onClick={() => restoreItem(item.group, item.id)}
                      className="rounded p-0.5 text-[#06C8C8] transition-colors hover:bg-[#06C8C8]/15 hover:text-[#2DD4BF]"
                      title={`Restore ${item.label}`}
                      aria-label={`Restore ${item.label}`}
                    >
                      <Plus className="h-3.5 w-3.5" />
                    </button>
                  </div>
                ))}
              </div>
            )}
          </div>
        )}
      </div>

      {/* Footer */}
      <div className="shrink-0 border-t border-white/[0.06] px-2.5 py-2">
        {isEditingSidebar ? (
          <button
            type="button"
            onClick={() => void updateSidebarLayout(DEFAULT_SIDEBAR_LAYOUT)}
            className="flex w-full items-center justify-center gap-1.5 rounded-lg px-2 py-1.5 text-[11.5px] font-medium text-slate-400 transition-colors hover:bg-white/[0.04] hover:text-slate-200"
          >
            <RotateCcw className="h-3.5 w-3.5" />
            Reset to Default
          </button>
        ) : (
          <button
            type="button"
            onClick={() => setIsEditingSidebar(true)}
            className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-[11.5px] font-medium text-slate-500 transition-colors hover:bg-white/[0.04] hover:text-[#2DD4BF]"
          >
            <Pencil className="h-3.5 w-3.5" />
            Edit Sidebar
          </button>
        )}
      </div>
    </aside>
  );
}
