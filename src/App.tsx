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
import {
  EditSeriesModal,
  SimpleNameModal,
} from './components/EditSeriesModal';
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

const IMAGE_EXTENSIONS = new Set([
  '.png',
  '.jpg',
  '.jpeg',
  '.webp',
  '.gif',
  '.bmp',
  '.avif',
]);

const SHORTCUT_EXTENSIONS = new Set(['.lnk', '.url', '.exe']);

const MIN_POSTER_ZOOM = 76;
const MAX_POSTER_ZOOM = 300;

function getFileExtension(path: string): string {
  const idx = path.lastIndexOf('.');
  if (idx === -1) return '';
  return path.slice(idx).toLowerCase();
}

function isImagePath(path: string): boolean {
  return IMAGE_EXTENSIONS.has(getFileExtension(path));
}

function isShortcutPath(path: string): boolean {
  return SHORTCUT_EXTENSIONS.has(getFileExtension(path));
}

function findCollectionDropId(physicalX: number, physicalY: number): string | null {
  const dpr = window.devicePixelRatio || 1;
  const x = physicalX / dpr;
  const y = physicalY / dpr;
  const el = document.elementFromPoint(x, y);
  const dropTarget = el?.closest('[data-collection-drop-id]');
  return dropTarget?.getAttribute('data-collection-drop-id') || null;
}

function isEditableElement(el: Element | null): boolean {
  if (!el) return false;
  const tag = el.tagName;
  if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') return true;
  if (el instanceof HTMLElement && el.isContentEditable) return true;
  return false;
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

  const closeModal = useCallback(() => {
    setActiveModal({ type: 'none' });
  }, [setActiveModal]);

  const hasOpenModal = activeModal.type !== 'none' || removeConfirm !== null;
  const backgroundInert = hasOpenModal || settingsModalOpen;

  // Guard activeModal against deleted/missing target entities or empty lists (CONF-08)
  useEffect(() => {
    if (activeModal.type === 'edit_game' || activeModal.type === 'search_metadata') {
      if (!games.some((g) => g.id === activeModal.gameId)) {
        setActiveModal({ type: 'none' });
      }
    } else if (activeModal.type === 'edit_series') {
      if (!series.some((s) => s.id === activeModal.seriesId)) {
        setActiveModal({ type: 'none' });
      }
    } else if (activeModal.type === 'shortcut_import') {
      if (activeModal.items.length === 0) {
        setActiveModal({ type: 'none' });
      }
    } else if (
      activeModal.type === 'bulk_edit_games' ||
      activeModal.type === 'bulk_search_metadata' ||
      activeModal.type === 'merge_games'
    ) {
      if (activeModal.gameIds.length === 0) {
        setActiveModal({ type: 'none' });
      }
    }
  }, [activeModal, games, series, setActiveModal]);

  // Refs for stable listeners (drag-drop & keyboard/wheel)
  const seriesRef = useRef(series);
  seriesRef.current = series;

  const settingsRef = useRef(settings);
  settingsRef.current = settings;

  const activeViewRef = useRef(activeView);
  activeViewRef.current = activeView;

  const activeModalRef = useRef(activeModal);
  activeModalRef.current = activeModal;

  const settingsModalOpenRef = useRef(settingsModalOpen);
  settingsModalOpenRef.current = settingsModalOpen;

  const removeConfirmRef = useRef(removeConfirm);
  removeConfirmRef.current = removeConfirm;

  const contextMenuRef = useRef(contextMenu);
  contextMenuRef.current = contextMenu;

  const searchQueryRef = useRef(filters.search_query);
  searchQueryRef.current = filters.search_query;

  const selectedKeysLengthRef = useRef(selectedKeys.length);
  selectedKeysLengthRef.current = selectedKeys.length;

  const canGoBackRef = useRef(canGoBack);
  canGoBackRef.current = canGoBack;

  const draggedPathsRef = useRef<string[]>([]);
  const zoomTargetRef = useRef<number>(settings.poster_zoom);
  const zoomTimerRef = useRef<number | null>(null);

  useEffect(() => {
    if (zoomTimerRef.current === null) {
      zoomTargetRef.current = settings.poster_zoom;
    }
  }, [settings.poster_zoom]);

  // Tauri v2 Drag-and-Drop (shortcuts/exe -> import modal; image -> COLLECTIONS ONLY)
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let unlisten: (() => void) | undefined;
    let cancelled = false;

    void getCurrentWebview()
      .onDragDropEvent(async (event) => {
        const currentModal = activeModalRef.current;
        const isEditSeriesDrop =
          currentModal.type === 'edit_series' && removeConfirmRef.current === null;
        if (
          !isEditSeriesDrop &&
          (currentModal.type !== 'none' ||
            settingsModalOpenRef.current ||
            removeConfirmRef.current !== null)
        ) {
          draggedPathsRef.current = [];
          setHoveredCollectionDropId(null);
          return;
        }

        const payload = event.payload;

        if (payload.type === 'enter') {
          const paths = payload.paths ?? [];
          draggedPathsRef.current = paths;
          if (paths.some(isImagePath)) {
            const dropId = findCollectionDropId(payload.position.x, payload.position.y);
            setHoveredCollectionDropId(dropId);
          } else {
            setHoveredCollectionDropId(null);
          }
          return;
        }

        if (payload.type === 'over') {
          if (draggedPathsRef.current.some(isImagePath)) {
            const dropId = findCollectionDropId(payload.position.x, payload.position.y);
            setHoveredCollectionDropId(dropId);
          } else {
            setHoveredCollectionDropId(null);
          }
          return;
        }

        if (payload.type === 'leave') {
          draggedPathsRef.current = [];
          setHoveredCollectionDropId(null);
          return;
        }

        if (payload.type === 'drop') {
          setHoveredCollectionDropId(null);
          const paths =
            payload.paths && payload.paths.length > 0
              ? payload.paths
              : draggedPathsRef.current;
          draggedPathsRef.current = [];
          if (!paths || paths.length === 0) return;

          if (isEditSeriesDrop) {
            const imagePaths = paths.filter(isImagePath);
            if (imagePaths.length > 0) {
              window.dispatchEvent(
                new CustomEvent('arcus-edit-series-drop', {
                  detail: {
                    seriesId: currentModal.seriesId,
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
              if (
                activeModalRef.current.type !== 'none' ||
                settingsModalOpenRef.current ||
                removeConfirmRef.current !== null
              ) {
                return;
              }
              if (items.length > 0) {
                setActiveModal({ type: 'shortcut_import', items });
              } else {
                pushToast('No importable shortcuts or executables found.', 'warning');
              }
            } catch (err) {
              pushToast(`Failed to parse dropped shortcuts: ${String(err)}`, 'error');
            }
            return;
          }

          const imagePath = paths.find(isImagePath);
          if (imagePath) {
            const seriesId = findCollectionDropId(payload.position.x, payload.position.y);
            if (!seriesId) return; // Strictly COLLECTIONS ONLY
            const targetSeries = seriesRef.current.find((s) => s.id === seriesId);
            if (!targetSeries) return;
            try {
              const imported = await arcusApi.importArtworkLocal(seriesId, 'poster', imagePath);
              await arcusApi.setSeriesPoster(targetSeries.id, imported.full_path, true);
              await refreshLibrary();
              pushToast(`Updated cover for ${targetSeries.name}`, 'success');
            } catch (err) {
              pushToast(`Failed to update collection cover: ${String(err)}`, 'error');
            }
          }
        }
      })
      .then((fn) => {
        if (cancelled) {
          fn();
        } else {
          unlisten = fn;
        }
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

      if (
        activeModalRef.current.type !== 'none' ||
        settingsModalOpenRef.current ||
        removeConfirmRef.current !== null
      ) {
        return;
      }
      const view = activeViewRef.current;
      if (view !== 'library' && view !== 'series' && view !== 'series_hub') {
        return;
      }

      const direction = e.deltaY < 0 ? 1 : e.deltaY > 0 ? -1 : 0;
      if (direction === 0) return;

      const step = 12;
      const base =
        zoomTimerRef.current !== null ? zoomTargetRef.current : settingsRef.current.poster_zoom;
      const nextZoom = Math.min(MAX_POSTER_ZOOM, Math.max(MIN_POSTER_ZOOM, base + direction * step));
      if (nextZoom === base) return;

      zoomTargetRef.current = nextZoom;
      if (zoomTimerRef.current !== null) {
        window.clearTimeout(zoomTimerRef.current);
      }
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
      const mod = e.ctrlKey || e.metaKey;

      // Ctrl+S -> toggle Dev Mode (never open WebView2 Save dialog)
      if (mod && !e.altKey && e.key.toLowerCase() === 's') {
        e.preventDefault();
        if (
          activeModalRef.current.type !== 'none' ||
          removeConfirmRef.current !== null ||
          settingsModalOpenRef.current ||
          isEditableElement(document.activeElement)
        ) {
          return;
        }
        toggleDevMode();
        return;
      }

      // Ctrl+1 -> Library
      if (mod && !e.altKey && !e.shiftKey && e.key === '1') {
        if (activeModalRef.current.type !== 'none' || removeConfirmRef.current !== null) {
          return;
        }
        e.preventDefault();
        closeSettingsModal();
        navigateLibrary();
        return;
      }

      // Ctrl+2 -> Collections
      if (mod && !e.altKey && !e.shiftKey && e.key === '2') {
        if (activeModalRef.current.type !== 'none' || removeConfirmRef.current !== null) {
          return;
        }
        e.preventDefault();
        closeSettingsModal();
        navigateSeriesList();
        return;
      }

      // Ctrl+, -> Settings popup
      if (mod && !e.altKey && e.key === ',') {
        if (activeModalRef.current.type !== 'none' || removeConfirmRef.current !== null) {
          return;
        }
        e.preventDefault();
        openSettingsModal();
        return;
      }

      // Ctrl+F -> focus Top Bar search input
      if (mod && !e.altKey && e.key.toLowerCase() === 'f') {
        if (
          activeModalRef.current.type !== 'none' ||
          removeConfirmRef.current !== null ||
          settingsModalOpenRef.current
        ) {
          return;
        }
        e.preventDefault();
        const searchInput = document.querySelector<HTMLInputElement>('[data-search-input="true"]');
        if (searchInput) {
          searchInput.focus();
          searchInput.select();
        }
        return;
      }

      // Esc back-stack
      if (e.key === 'Escape') {
        if (e.defaultPrevented) return;

        // 0. Close open context menu or remove confirmation dialog first
        if (contextMenuRef.current !== null) {
          e.preventDefault();
          closeContextMenu();
          return;
        }
        if (removeConfirmRef.current !== null) {
          e.preventDefault();
          closeRemoveConfirm();
          return;
        }

        // 1. Close active modal (do not touch hidden header menus underneath)
        if (activeModalRef.current.type !== 'none') {
          e.preventDefault();
          setActiveModal({ type: 'none' });
          return;
        }

        // 2. Close Settings popup
        if (settingsModalOpenRef.current) {
          e.preventDefault();
          closeSettingsModal();
          return;
        }

        // 3. Close open header dropdown menus
        const menuCloseEvent = new CustomEvent('arcus:close-header-menus', {
          cancelable: true,
        });
        window.dispatchEvent(menuCloseEvent);
        if (menuCloseEvent.defaultPrevented) {
          e.preventDefault();
          return;
        }

        // 4. Clear search query (Library view only) or multi-selection
        const view = activeViewRef.current;
        if (view === 'library' && searchQueryRef.current.trim().length > 0) {
          e.preventDefault();
          updateFilters({ search_query: '' });
          return;
        }
        if (selectedKeysLengthRef.current > 0) {
          e.preventDefault();
          clearSelection();
          return;
        }

        // 5. Navigate back from game_detail / series_hub to previous view / library
        if (view === 'game_detail' || view === 'series_hub') {
          e.preventDefault();
          if (canGoBackRef.current) {
            goBack();
          } else {
            navigateLibrary();
          }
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

  return (
    <div className="flex h-full w-full flex-col bg-[#0E1015] text-slate-100 select-none">
      <div
        className={`flex min-h-0 flex-1 flex-col overflow-hidden ${backgroundInert ? 'pointer-events-none' : ''}`}
        inert={backgroundInert ? true : undefined}
      >
        <Header />

        <div className="relative flex min-h-0 min-w-0 flex-1 overflow-hidden">
          {(activeView === 'library' || activeView === 'home' || activeView === 'settings') && (
            <LibraryView />
          )}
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

      {/* Settings popup overlay (keeps Library/Collections/Detail mounted behind it) */}
      {settingsModalOpen && (
        <div
          className={hasOpenModal ? 'pointer-events-none' : ''}
          inert={hasOpenModal ? true : undefined}
        >
          <SettingsView />
        </div>
      )}

      {/* Interactive overlays */}
      <ContextMenu />
      <ToastContainer />

      {/* Modals */}
      {activeModal.type === 'edit_game' && (
        <EditGameModal
          key={activeModal.gameId}
          gameId={activeModal.gameId}
          onClose={closeModal}
        />
      )}

      {activeModal.type === 'bulk_edit_games' && (
        <EditGameModal
          key={activeModal.gameIds.join(',')}
          gameIds={activeModal.gameIds}
          onClose={closeModal}
        />
      )}

      {activeModal.type === 'bulk_search_metadata' && (
        <BulkMetadataModal
          key={activeModal.gameIds.join(',')}
          gameIds={activeModal.gameIds}
          fromSeries={activeModal.fromSeries}
          onClose={closeModal}
        />
      )}

      {activeModal.type === 'merge_games' && (
        <MergeGamesModal
          key={activeModal.gameIds.join(',')}
          gameIds={activeModal.gameIds}
          onClose={closeModal}
        />
      )}

      {activeModal.type === 'edit_series' && (
        <EditSeriesModal
          key={activeModal.seriesId}
          seriesId={activeModal.seriesId}
          onClose={closeModal}
        />
      )}

      {activeModal.type === 'add_manual_game' && (
        <AddManualGameModal onClose={closeModal} />
      )}

      {activeModal.type === 'create_sub_series' && (
        <SimpleNameModal
          key={activeModal.parentSeriesId || 'root'}
          title={
            activeModal.parentSeriesId
              ? 'Create Sub-Collection'
              : 'Create New Collection'
          }
          placeholder={
            activeModal.parentSeriesId
              ? 'e.g. Spin-offs & Side Stories'
              : 'e.g. Dark Souls'
          }
          confirmLabel="Create"
          onConfirm={(name) =>
            void createSeries(name, activeModal.parentSeriesId || null)
          }
          onClose={closeModal}
        />
      )}

      {activeModal.type === 'shortcut_import' && (
        <ShortcutImportModal
          key={activeModal.items.map((i) => i.source_path).join('|')}
          items={activeModal.items}
          onClose={closeModal}
        />
      )}

      {activeModal.type === 'missing_files' && (
        <MissingFilesModal onClose={closeModal} />
      )}

      {activeModal.type === 'duplicate_finder' && (
        <DuplicateFinderModal onClose={closeModal} />
      )}

      {activeModal.type === 'search_metadata' && (() => {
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
      })()}

      {/* Confirmation dialog renders above activeModal dialogs */}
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
