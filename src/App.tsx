import { useCallback, useEffect, useRef } from 'react';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import {
  ArcusProvider,
  useArcusContextMenu,
  useArcusCore,
  useArcusToasts,
  useCollectionDropHover,
} from './store/ArcusStore';
import { arcusApi, isTauriRuntime } from './lib/api';
import { Header } from './components/Header';
import { ContextMenu } from './components/ContextMenu';
import { BulkActionBar } from './components/BulkActionBar';
import { RemoveConfirmModal } from './components/RemoveConfirmModal';
import { EditGameModal } from './components/EditGameModal';
import { MetadataSearchModal } from './components/MetadataSearchModal';
import { BulkMetadataModal } from './components/BulkMetadataModal';
import { EditSeriesModal, SimpleNameModal } from './components/EditSeriesModal';
import { AddManualGameModal } from './components/AddManualGameModal';
import { MergeGamesModal } from './components/MergeGamesModal';
import { ShortcutImportModal } from './components/ShortcutImportModal';
import { MissingFilesModal } from './components/MissingFilesModal';
import { DuplicateFinderModal } from './components/DuplicateFinderModal';
import { ToastContainer } from './components/ToastContainer';
import { LibraryView } from './views/LibraryView';
import { SeriesHubView, SeriesListView } from './views/SeriesHubView';
import { GameDetailView } from './views/GameDetailView';
import { SettingsView } from './views/SettingsView';

const IMAGE_EXTENSIONS = new Set(['.png', '.jpg', '.jpeg', '.webp', '.gif', '.bmp', '.avif']);
const SHORTCUT_EXTENSIONS = new Set(['.lnk', '.url', '.exe']);
const MIN_POSTER_ZOOM = 76;
const MAX_POSTER_ZOOM = 300;

const getExt = (path: string) => {
  const idx = path.lastIndexOf('.');
  return idx === -1 ? '' : path.slice(idx).toLowerCase();
};
const isImagePath = (path: string) => IMAGE_EXTENSIONS.has(getExt(path));
const isShortcutPath = (path: string) => SHORTCUT_EXTENSIONS.has(getExt(path));

function findCollectionDropId(physicalX: number, physicalY: number): string | null {
  const dpr = window.devicePixelRatio || 1;
  const el = document.elementFromPoint(physicalX / dpr, physicalY / dpr);
  return el?.closest('[data-collection-drop-id]')?.getAttribute('data-collection-drop-id') || null;
}

function isEditableElement(el: Element | null): boolean {
  if (!el) return false;
  return (
    el.tagName === 'INPUT' ||
    el.tagName === 'TEXTAREA' ||
    el.tagName === 'SELECT' ||
    (el instanceof HTMLElement && el.isContentEditable)
  );
}

function ArcusShell() {
  const {
    games,
    series,
    settings,
    filters,
    activeView,
    selectedGameId,
    selectedSeriesId,
    selectedKeys,
    seriesHubCategoryId,
    seriesHubFilters,
    activeModal,
    setActiveModal,
    settingsModalOpen,
    openSettingsModal,
    closeSettingsModal,
    removeConfirm,
    closeRemoveConfirm,
    toggleDevMode,
    updateFilters,
    updateSettings,
    clearSelection,
    navigateLibrary,
    navigateSeriesList,
    goBack,
    canGoBack,
    createSeries,
    refreshLibrary,
  } = useArcusCore();
  const { contextMenu, closeContextMenu } = useArcusContextMenu();
  const { pushToast } = useArcusToasts();
  const { setHoveredCollectionDropId } = useCollectionDropHover();

  const closeModal = useCallback(() => setActiveModal({ type: 'none' }), [setActiveModal]);
  const hasOpenModal = activeModal.type !== 'none' || removeConfirm !== null;
  const backgroundInert = hasOpenModal || settingsModalOpen;

  // Guard activeModal against deleted/missing target entities or empty lists (CONF-08)
  useEffect(() => {
    const stale =
      ((activeModal.type === 'edit_game' || activeModal.type === 'search_metadata') &&
        !games.some((g) => g.id === activeModal.gameId)) ||
      (activeModal.type === 'edit_series' &&
        !series.some((s) => s.id === activeModal.seriesId)) ||
      (activeModal.type === 'shortcut_import' && activeModal.items.length === 0) ||
      ((activeModal.type === 'bulk_edit_games' ||
        activeModal.type === 'bulk_search_metadata' ||
        activeModal.type === 'merge_games') &&
        activeModal.gameIds.length === 0);
    if (stale) setActiveModal({ type: 'none' });
  }, [activeModal, games, series, setActiveModal]);

  const stateRef = useRef({
    series,
    settings,
    activeView,
    activeModal,
    settingsModalOpen,
    removeConfirm,
    contextMenu,
    searchQuery: filters.search_query,
    selectedKeysLength: selectedKeys.length,
    canGoBack,
  });
  stateRef.current = {
    series,
    settings,
    activeView,
    activeModal,
    settingsModalOpen,
    removeConfirm,
    contextMenu,
    searchQuery: filters.search_query,
    selectedKeysLength: selectedKeys.length,
    canGoBack,
  };

  const draggedPathsRef = useRef<string[]>([]);
  const zoomTargetRef = useRef<number>(settings.poster_zoom);
  const zoomTimerRef = useRef<number | null>(null);

  useEffect(() => {
    if (zoomTimerRef.current === null) zoomTargetRef.current = settings.poster_zoom;
  }, [settings.poster_zoom]);

  // Tauri v2 Drag-and-Drop (shortcuts/exe -> import modal; image -> COLLECTIONS ONLY)
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let unlisten: (() => void) | undefined;
    let cancelled = false;

    void getCurrentWebview()
      .onDragDropEvent(async (event) => {
        const s = stateRef.current;
        const isEditSeriesDrop = s.activeModal.type === 'edit_series' && s.removeConfirm === null;
        if (
          !isEditSeriesDrop &&
          (s.activeModal.type !== 'none' || s.settingsModalOpen || s.removeConfirm !== null)
        ) {
          draggedPathsRef.current = [];
          setHoveredCollectionDropId(null);
          return;
        }

        const payload = event.payload;
        if (payload.type === 'enter' || payload.type === 'over') {
          if (payload.type === 'enter') draggedPathsRef.current = payload.paths ?? [];
          setHoveredCollectionDropId(
            draggedPathsRef.current.some(isImagePath)
              ? findCollectionDropId(payload.position.x, payload.position.y)
              : null
          );
          return;
        }
        if (payload.type === 'leave') {
          draggedPathsRef.current = [];
          setHoveredCollectionDropId(null);
          return;
        }
        if (payload.type !== 'drop') return;

        setHoveredCollectionDropId(null);
        const paths = payload.paths?.length ? payload.paths : draggedPathsRef.current;
        draggedPathsRef.current = [];
        if (!paths.length) return;

        if (isEditSeriesDrop && s.activeModal.type === 'edit_series') {
          const imagePaths = paths.filter(isImagePath);
          if (imagePaths.length > 0) {
            window.dispatchEvent(
              new CustomEvent('arcus-edit-series-drop', {
                detail: {
                  seriesId: s.activeModal.seriesId,
                  paths: imagePaths,
                  position: payload.position,
                },
              })
            );
          }
          return;
        }

        const shortcutPaths = paths.filter(isShortcutPath);
        if (shortcutPaths.length > 0) {
          try {
            const items = await arcusApi.parseShortcuts(shortcutPaths);
            const cur = stateRef.current;
            if (cur.activeModal.type !== 'none' || cur.settingsModalOpen || cur.removeConfirm !== null) {
              return;
            }
            if (items.length > 0) setActiveModal({ type: 'shortcut_import', items });
            else pushToast('No importable shortcuts or executables found.', 'warning');
          } catch (err) {
            pushToast(`Failed to parse dropped shortcuts: ${String(err)}`, 'error');
          }
          return;
        }

        const imagePath = paths.find(isImagePath);
        if (!imagePath) return;
        const seriesId = findCollectionDropId(payload.position.x, payload.position.y);
        if (!seriesId) return; // Strictly COLLECTIONS ONLY
        const targetSeries = stateRef.current.series.find((item) => item.id === seriesId);
        if (!targetSeries) return;
        try {
          const imported = await arcusApi.importArtworkLocal(seriesId, 'poster', imagePath);
          await arcusApi.setSeriesPoster(targetSeries.id, imported.full_path, true);
          await refreshLibrary();
          pushToast(`Updated cover for ${targetSeries.name}`, 'success');
        } catch (err) {
          pushToast(`Failed to update collection cover: ${String(err)}`, 'error');
        }
      })
      .then((fn) => {
        if (cancelled) fn();
        else unlisten = fn;
      })
      .catch(() => {});

    return () => {
      cancelled = true;
      draggedPathsRef.current = [];
      setHoveredCollectionDropId(null);
      if (unlisten) unlisten();
    };
  }, [pushToast, refreshLibrary, setActiveModal, setHoveredCollectionDropId]);

  // Ctrl + Mouse Wheel smooth zoom (clamped, debounced save)
  useEffect(() => {
    const onWheel = (e: WheelEvent) => {
      if (!e.ctrlKey) return;
      e.preventDefault();
      const s = stateRef.current;
      if (s.activeModal.type !== 'none' || s.settingsModalOpen || s.removeConfirm !== null) return;
      if (s.activeView !== 'library' && s.activeView !== 'series' && s.activeView !== 'series_hub') {
        return;
      }
      const direction = e.deltaY < 0 ? 1 : e.deltaY > 0 ? -1 : 0;
      if (direction === 0) return;

      const base = zoomTimerRef.current !== null ? zoomTargetRef.current : s.settings.poster_zoom;
      const nextZoom = Math.min(MAX_POSTER_ZOOM, Math.max(MIN_POSTER_ZOOM, base + direction * 12));
      if (nextZoom === base) return;

      zoomTargetRef.current = nextZoom;
      if (zoomTimerRef.current !== null) window.clearTimeout(zoomTimerRef.current);
      zoomTimerRef.current = window.setTimeout(() => {
        zoomTimerRef.current = null;
        void updateSettings({ poster_zoom: zoomTargetRef.current });
      }, 90);
    };

    window.addEventListener('wheel', onWheel, { passive: false });
    return () => {
      window.removeEventListener('wheel', onWheel);
      if (zoomTimerRef.current !== null) {
        window.clearTimeout(zoomTimerRef.current);
        zoomTimerRef.current = null;
        void updateSettings({ poster_zoom: zoomTargetRef.current });
      }
    };
  }, [updateSettings]);

  // Global keyboard shortcuts & Esc back-stack
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const s = stateRef.current;
      const mod = e.ctrlKey || e.metaKey;
      const blockedByModal = s.activeModal.type !== 'none' || s.removeConfirm !== null;

      if (mod && !e.altKey) {
        const key = e.key.toLowerCase();
        if (key === 's') {
          e.preventDefault();
          if (!blockedByModal && !s.settingsModalOpen && !isEditableElement(document.activeElement)) {
            toggleDevMode();
          }
          return;
        }
        if (!e.shiftKey && key === '1' && !blockedByModal) {
          e.preventDefault();
          closeSettingsModal();
          navigateLibrary();
          return;
        }
        if (!e.shiftKey && key === '2' && !blockedByModal) {
          e.preventDefault();
          closeSettingsModal();
          navigateSeriesList();
          return;
        }
        if (key === ',' && !blockedByModal) {
          e.preventDefault();
          openSettingsModal();
          return;
        }
        if (key === 'f' && !blockedByModal && !s.settingsModalOpen) {
          e.preventDefault();
          const searchInput = document.querySelector<HTMLInputElement>('[data-search-input="true"]');
          searchInput?.focus();
          searchInput?.select();
          return;
        }
      }

      if (e.key !== 'Escape' || e.defaultPrevented) return;
      if (s.contextMenu !== null) {
        e.preventDefault();
        closeContextMenu();
      } else if (
        s.removeConfirm !== null ||
        s.activeModal.type !== 'none' ||
        s.settingsModalOpen
      ) {
        // ModalShell handles Escape for all modals and SettingsView (including nesting,
        // inline prompts, and canClose busy guards) so App never closes a parent modal early.
        return;
      } else {
        const menuCloseEvent = new CustomEvent('arcus:close-header-menus', { cancelable: true });
        window.dispatchEvent(menuCloseEvent);
        if (menuCloseEvent.defaultPrevented) {
          e.preventDefault();
        } else if (s.activeView === 'library' && s.searchQuery.trim().length > 0) {
          e.preventDefault();
          updateFilters({ search_query: '' });
        } else if (s.selectedKeysLength > 0) {
          e.preventDefault();
          clearSelection();
        } else if (s.activeView === 'game_detail' || s.activeView === 'series_hub') {
          e.preventDefault();
          if (s.canGoBack) goBack();
          else navigateLibrary();
        }
      }
    };

    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [
    clearSelection,
    closeContextMenu,
    closeRemoveConfirm,
    closeSettingsModal,
    goBack,
    navigateLibrary,
    navigateSeriesList,
    openSettingsModal,
    setActiveModal,
    toggleDevMode,
    updateFilters,
  ]);

  const renderModal = () => {
    switch (activeModal.type) {
      case 'edit_game':
        return <EditGameModal key={activeModal.gameId} gameId={activeModal.gameId} onClose={closeModal} />;
      case 'bulk_edit_games':
        return <EditGameModal key={activeModal.gameIds.join(',')} gameIds={activeModal.gameIds} onClose={closeModal} />;
      case 'bulk_search_metadata':
        return (
          <BulkMetadataModal
            key={activeModal.gameIds.join(',')}
            gameIds={activeModal.gameIds}
            fromSeries={activeModal.fromSeries}
            onClose={closeModal}
          />
        );
      case 'merge_games':
        return <MergeGamesModal key={activeModal.gameIds.join(',')} gameIds={activeModal.gameIds} onClose={closeModal} />;
      case 'edit_series':
        return <EditSeriesModal key={activeModal.seriesId} seriesId={activeModal.seriesId} onClose={closeModal} />;
      case 'add_manual_game':
        return <AddManualGameModal onClose={closeModal} />;
      case 'create_sub_series':
        return (
          <SimpleNameModal
            key={activeModal.parentSeriesId || 'root'}
            title={activeModal.parentSeriesId ? 'Create Sub-Collection' : 'Create New Collection'}
            placeholder={activeModal.parentSeriesId ? 'e.g. Spin-offs & Side Stories' : 'e.g. Dark Souls'}
            confirmLabel="Create"
            onConfirm={(name) => void createSeries(name, activeModal.parentSeriesId || null)}
            onClose={closeModal}
          />
        );
      case 'shortcut_import':
        return (
          <ShortcutImportModal
            key={activeModal.items.map((i) => i.source_path).join('|')}
            items={activeModal.items}
            onClose={closeModal}
          />
        );
      case 'missing_files':
        return <MissingFilesModal onClose={closeModal} />;
      case 'duplicate_finder':
        return <DuplicateFinderModal onClose={closeModal} />;
      case 'search_metadata': {
        const g = games.find((item) => item.id === activeModal.gameId);
        if (!g) return null;
        return (
          <MetadataSearchModal
            key={`${g.id}:${activeModal.initialSource}`}
            gameId={g.id}
            initialTitle={g.title}
            initialSource={activeModal.initialSource}
            onClose={closeModal}
          />
        );
      }
      default:
        return null;
    }
  };

  return (
    <div className="flex h-full w-full flex-col bg-[#0E1015] text-slate-100 select-none">
      <div
        className={`flex min-h-0 flex-1 flex-col overflow-hidden ${backgroundInert ? 'pointer-events-none' : ''}`}
        inert={backgroundInert ? true : undefined}
      >
        <Header />
        <div className="relative flex min-h-0 min-w-0 flex-1 overflow-hidden">
          {(activeView === 'library' || activeView === 'home' || activeView === 'settings') && <LibraryView />}
          {activeView === 'series' && <SeriesListView />}
          {activeView === 'series_hub' && selectedSeriesId && (
            <SeriesHubView
              seriesId={selectedSeriesId}
              categoryId={seriesHubCategoryId}
              libraryFilters={seriesHubFilters}
            />
          )}
          {activeView === 'game_detail' && selectedGameId && (
            <GameDetailView key={selectedGameId} gameId={selectedGameId} />
          )}
        </div>
        <BulkActionBar />
      </div>

      {settingsModalOpen && (
        <div className={hasOpenModal ? 'pointer-events-none' : ''} inert={hasOpenModal ? true : undefined}>
          <SettingsView />
        </div>
      )}

      <ContextMenu />
      <ToastContainer />
      {renderModal()}
      <RemoveConfirmModal />
    </div>
  );
}

export default function App() {
  return (
    <ArcusProvider>
      <ArcusShell />
    </ArcusProvider>
  );
}
