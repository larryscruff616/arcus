import { ArcusProvider, useArcus } from './store/ArcusStore';
import { Header } from './components/Header';
import { Sidebar } from './components/Sidebar';
import { ContextMenu } from './components/ContextMenu';
import { BulkActionBar } from './components/BulkActionBar';
import { EditGameModal } from './components/EditGameModal';
import {
  EditCategoryModal,
  EditSeriesModal,
  SimpleNameModal,
} from './components/EditSeriesModal';
import { AddManualGameModal } from './components/AddManualGameModal';
import { ToastContainer } from './components/ToastContainer';
import { LibraryView } from './views/LibraryView';
import { HomeView } from './views/HomeView';
import { SeriesHubView, SeriesListView } from './views/SeriesHubView';
import { GameDetailView } from './views/GameDetailView';
import { SettingsView } from './views/SettingsView';

function ArcusShell() {
  const {
    activeView,
    selectedGameId,
    selectedSeriesId,
    activeModal,
    setActiveModal,
    createSeries,
    createCategory,
  } = useArcus();

  return (
    <div className="flex h-full w-full flex-col bg-[#0E1015] text-slate-100">
      <Header />

      <div className="flex min-h-0 flex-1 overflow-hidden">
        {activeView !== 'settings' && <Sidebar />}

        {activeView === 'library' && <LibraryView />}
        {activeView === 'home' && <HomeView />}
        {activeView === 'series' && <SeriesListView />}
        {activeView === 'series_hub' && selectedSeriesId && (
          <SeriesHubView seriesId={selectedSeriesId} />
        )}
        {activeView === 'game_detail' && selectedGameId && (
          <GameDetailView gameId={selectedGameId} />
        )}
        {activeView === 'settings' && <SettingsView />}
      </div>

      {/* Interactive overlays */}
      <ContextMenu />
      <BulkActionBar />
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

      {activeModal.type === 'edit_series' && (
        <EditSeriesModal
          seriesId={activeModal.seriesId}
          onClose={() => setActiveModal({ type: 'none' })}
        />
      )}

      {activeModal.type === 'edit_category' && (
        <EditCategoryModal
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
        <SimpleNameModal
          title="Create Category"
          placeholder="e.g. Weekend RPGs"
          confirmLabel="Create"
          onConfirm={(name) => void createCategory(name)}
          onClose={() => setActiveModal({ type: 'none' })}
        />
      )}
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
