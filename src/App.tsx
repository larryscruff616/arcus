import { useEffect } from 'react';
import { ArcusProvider, useArcus } from './store/ArcusStore';
import { Header } from './components/Header';
import { Sidebar } from './components/Sidebar';
import { ContextMenu } from './components/ContextMenu';
import { BulkActionBar } from './components/BulkActionBar';
import { RemoveConfirmModal } from './components/RemoveConfirmModal';
import { EditGameModal } from './components/EditGameModal';
import { MetadataSearchModal } from './components/MetadataSearchModal';
import { BulkMetadataModal } from './components/BulkMetadataModal';
import {
  CategoryEditorModal,
  EditSeriesModal,
  SimpleNameModal,
} from './components/EditSeriesModal';
import { AddManualGameModal } from './components/AddManualGameModal';
import { MergeGamesModal } from './components/MergeGamesModal';
import { ToastContainer } from './components/ToastContainer';
import { LibraryView } from './views/LibraryView';
import { HomeView } from './views/HomeView';
import { SeriesHubView, SeriesListView } from './views/SeriesHubView';
import { GameDetailView } from './views/GameDetailView';
import { SettingsView } from './views/SettingsView';

function ArcusShell() {
  const {
    games,
    activeView,
    selectedGameId,
    selectedSeriesId,
    seriesHubCategoryId,
    seriesHubFilters,
    activeModal,
    setActiveModal,
    removeConfirm,
    isEditingSidebar,
    setIsEditingSidebar,
    sidebarCollapsed,
    createSeries,
  } = useArcus();

  const hasOpenModal = activeModal.type !== 'none' || removeConfirm !== null;

  useEffect(() => {
    const onWheel = (e: WheelEvent) => {
      if (e.ctrlKey) {
        e.preventDefault();
      }
    };
    window.addEventListener('wheel', onWheel, { passive: false });
    return () => window.removeEventListener('wheel', onWheel);
  }, []);

  return (
    <div className="flex h-full w-full flex-col bg-[#0E1015] text-slate-100 select-none">
      <div
        className={`flex min-h-0 flex-1 flex-col overflow-hidden ${hasOpenModal ? 'pointer-events-none' : ''}`}
        inert={hasOpenModal ? true : undefined}
      >
        <Header />

        <div className="flex min-h-0 flex-1 overflow-hidden">
          {activeView !== 'settings' && !sidebarCollapsed && <Sidebar />}

          <div className="relative flex min-h-0 min-w-0 flex-1 overflow-hidden">
            {activeView === 'library' && <LibraryView />}
            {activeView === 'home' && <HomeView />}
            {activeView === 'series' && <SeriesListView />}
            {activeView === 'series_hub' && selectedSeriesId && (
              <SeriesHubView
                seriesId={selectedSeriesId}
                categoryId={seriesHubCategoryId}
                libraryFilters={seriesHubFilters}
              />
            )}
            {activeView === 'game_detail' && selectedGameId && (
              <GameDetailView gameId={selectedGameId} />
            )}
            {activeView === 'settings' && <SettingsView />}

            {isEditingSidebar && activeView !== 'settings' && (
              <div
                className="absolute inset-0 z-20 cursor-pointer bg-black/35 transition-opacity"
                onClick={() => setIsEditingSidebar(false)}
                aria-label="Exit sidebar edit mode"
              />
            )}
          </div>
        </div>

        <BulkActionBar />
      </div>

      {/* Interactive overlays */}
      <ContextMenu />
      <RemoveConfirmModal />
      <ToastContainer />

      {/* Modals */}
      {activeModal.type === 'edit_game' && (
        <EditGameModal
          gameId={activeModal.gameId}
          onClose={() => setActiveModal({ type: 'none' })}
        />
      )}

      {activeModal.type === 'bulk_edit_games' && (
        <EditGameModal
          gameIds={activeModal.gameIds}
          onClose={() => setActiveModal({ type: 'none' })}
        />
      )}

      {activeModal.type === 'bulk_search_metadata' && (
        <BulkMetadataModal
          gameIds={activeModal.gameIds}
          onClose={() => setActiveModal({ type: 'none' })}
        />
      )}

      {activeModal.type === 'merge_games' && (
        <MergeGamesModal
          gameIds={activeModal.gameIds}
          onClose={() => setActiveModal({ type: 'none' })}
        />
      )}

      {activeModal.type === 'edit_series' && (
        <EditSeriesModal
          seriesId={activeModal.seriesId}
          onClose={() => setActiveModal({ type: 'none' })}
        />
      )}

      {activeModal.type === 'edit_category' && (
        <CategoryEditorModal
          categoryId={activeModal.categoryId}
          onClose={() => setActiveModal({ type: 'none' })}
        />
      )}

      {activeModal.type === 'add_manual_game' && (
        <AddManualGameModal onClose={() => setActiveModal({ type: 'none' })} />
      )}

      {activeModal.type === 'create_sub_series' && (
        <SimpleNameModal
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
          onClose={() => setActiveModal({ type: 'none' })}
        />
      )}

      {activeModal.type === 'create_category' && (
        <CategoryEditorModal
          initialRules={activeModal.initialRules}
          onClose={() => setActiveModal({ type: 'none' })}
        />
      )}

      {activeModal.type === 'search_metadata' && (() => {
        const g = games.find((item) => item.id === activeModal.gameId);
        if (!g) return null;
        return (
          <MetadataSearchModal
            gameId={g.id}
            initialTitle={g.title}
            initialSource={activeModal.initialSource}
            onClose={() => setActiveModal({ type: 'none' })}
          />
        );
      })()}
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
