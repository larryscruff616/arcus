import { useCallback, useEffect, useRef, useState } from 'react';
import type React from 'react';
import type { LibraryFilterState, Series } from '../types/arcus';
import type {
  ActiveModal,
  ActiveView,
  NavEntry,
  NavState,
  PendingViewScrollRestore,
  SettingsTab,
} from './types';

interface UseNavigationOptions {
  seriesRef: React.MutableRefObject<Series[]>;
  filtersRef: React.MutableRefObject<LibraryFilterState>;
  setFilters: React.Dispatch<React.SetStateAction<LibraryFilterState>>;
  userMutatedFiltersRef: React.MutableRefObject<boolean>;
  setSelectedKeys: React.Dispatch<React.SetStateAction<string[]>>;
  setLastSelectedKey: React.Dispatch<React.SetStateAction<string | null>>;
  lastSelectedKeyRef: React.MutableRefObject<string | null>;
  lastSelectionActionRef: React.MutableRefObject<'select' | 'deselect'>;
}

export function useNavigation({
  seriesRef,
  filtersRef,
  setFilters,
  userMutatedFiltersRef,
  setSelectedKeys,
  setLastSelectedKey,
  lastSelectedKeyRef,
  lastSelectionActionRef,
}: UseNavigationOptions) {
  // Navigation history stack (consolidated atomically — FE2-06)
  const [navState, setNavState] = useState<NavState>({
    entries: [
      {
        view: 'library',
        selectedGameId: null,
        selectedSeriesId: null,
        activeSettingsTab: 'general',
        libraryScrollTop: 0,
      },
    ],
    index: 0,
  });
  const navStateRef = useRef<NavState>(navState);
  navStateRef.current = navState;
  const [seriesListShowHidden, setSeriesListShowHidden] = useState(false);
  const libraryScrollTopRef = useRef(0);
  const [pendingLibraryScrollRestore, setPendingLibraryScrollRestore] = useState<number | null>(null);
  const viewScrollTopRef = useRef(0);
  const [pendingViewScrollRestore, setPendingViewScrollRestore] =
    useState<PendingViewScrollRestore | null>(null);

  const [activeModal, setActiveModal] = useState<ActiveModal>({ type: 'none' });
  const [settingsModalOpen, setSettingsModalOpen] = useState(false);
  const [removeConfirm, setRemoveConfirm] = useState<{ gameIds: string[] } | null>(null);

  const currentNav = navState.entries[navState.index] ?? navState.entries[0];
  const {
    view: activeView,
    selectedGameId,
    selectedSeriesId,
    activeSettingsTab,
  } = currentNav;
  const seriesHubFilters = currentNav.seriesHubFilters ?? null;
  const seriesHubShowHidden = Boolean(currentNav.seriesHubShowHidden);

  const activeViewRef = useRef<ActiveView>(activeView);
  activeViewRef.current = activeView;
  const selectedGameIdRef = useRef<string | null>(selectedGameId);
  selectedGameIdRef.current = selectedGameId;
  const selectedSeriesIdRef = useRef<string | null>(selectedSeriesId);
  selectedSeriesIdRef.current = selectedSeriesId;

  const hasOpenModal = activeModal.type !== 'none' || removeConfirm !== null || settingsModalOpen;
  const hasOpenModalRef = useRef<boolean>(hasOpenModal);
  hasOpenModalRef.current = hasOpenModal;

  const clearSelectionState = useCallback(() => {
    setSelectedKeys([]);
    setLastSelectedKey(null);
    lastSelectedKeyRef.current = null;
    lastSelectionActionRef.current = 'select';
  }, [lastSelectedKeyRef, lastSelectionActionRef, setLastSelectedKey, setSelectedKeys]);

  const stampScroll = (entry: NavEntry): NavEntry =>
    entry.view === 'library'
      ? { ...entry, libraryScrollTop: libraryScrollTopRef.current }
      : { ...entry, scrollTop: viewScrollTopRef.current };

  const patchCurrentNav = useCallback((patch: Partial<NavEntry>) => {
    setNavState((prev) => ({
      ...prev,
      entries: prev.entries.map((entry, idx) => (idx === prev.index ? { ...entry, ...patch } : entry)),
    }));
  }, []);

  // Push a new history entry while capturing current scroll position
  const pushNav = useCallback(
    (next: Omit<NavEntry, 'libraryScrollTop' | 'scrollTop'>) => {
      setNavState((prev) => {
        const sliced = prev.entries.slice(0, prev.index + 1);
        const current = sliced[sliced.length - 1];
        if (current) sliced[sliced.length - 1] = stampScroll(current);
        const entry: NavEntry = {
          ...next,
          libraryScrollTop: next.view === 'library' ? 0 : libraryScrollTopRef.current,
          scrollTop: 0,
        };
        const entries = [...sliced.slice(-49), entry];
        return { entries, index: entries.length - 1 };
      });
      if (next.view !== activeViewRef.current || next.selectedSeriesId !== selectedSeriesIdRef.current) {
        clearSelectionState();
      }
    },
    [clearSelectionState]
  );

  const canGoBack = navState.index > 0;

  const stepHistory = useCallback(
    (delta: -1 | 1) => {
      const { entries, index } = navStateRef.current;
      const targetIdx = index + delta;
      if (targetIdx < 0 || targetIdx >= entries.length) return;
      const target = entries[targetIdx];
      const outgoing = entries[index];
      setNavState((prev) => {
        const nextIdx = prev.index + delta;
        if (nextIdx < 0 || nextIdx >= prev.entries.length) return prev;
        return {
          entries: prev.entries.map((entry, idx) => (idx === prev.index ? stampScroll(entry) : entry)),
          index: nextIdx,
        };
      });
      if (
        target &&
        outgoing &&
        (target.view !== outgoing.view || target.selectedSeriesId !== outgoing.selectedSeriesId)
      ) {
        clearSelectionState();
      }
      if (target?.view === 'library') {
        setPendingLibraryScrollRestore(target.libraryScrollTop ?? 0);
      } else if (target?.view === 'series' || target?.view === 'series_hub' || target?.view === 'home') {
        setPendingViewScrollRestore({
          view: target.view,
          seriesId: target.selectedSeriesId,
          scrollTop: target.scrollTop ?? 0,
        });
      }
    },
    [clearSelectionState]
  );

  const goBack = useCallback(() => stepHistory(-1), [stepHistory]);
  const goForward = useCallback(() => stepHistory(1), [stepHistory]);

  const clearPendingLibraryScrollRestore = useCallback(() => setPendingLibraryScrollRestore(null), []);
  const clearPendingViewScrollRestore = useCallback(() => setPendingViewScrollRestore(null), []);

  // Global mouse Back/Forward buttons + Alt+ArrowLeft/Right
  useEffect(() => {
    const onMouseUp = (e: MouseEvent) => {
      if (hasOpenModalRef.current) return;
      if (e.button === 3) { e.preventDefault(); goBack(); }
      else if (e.button === 4) { e.preventDefault(); goForward(); }
    };
    const onAuxClick = (e: MouseEvent) => {
      if (e.button === 3 || e.button === 4) e.preventDefault();
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (hasOpenModalRef.current) return;
      if (e.altKey && e.key === 'ArrowLeft') { e.preventDefault(); goBack(); }
      else if (e.altKey && e.key === 'ArrowRight') { e.preventDefault(); goForward(); }
    };
    window.addEventListener('mouseup', onMouseUp);
    window.addEventListener('auxclick', onAuxClick);
    window.addEventListener('keydown', onKeyDown);
    return () => {
      window.removeEventListener('mouseup', onMouseUp);
      window.removeEventListener('auxclick', onAuxClick);
      window.removeEventListener('keydown', onKeyDown);
    };
  }, [goBack, goForward]);

  const setActiveSettingsTab = useCallback(
    (tab: SettingsTab) => patchCurrentNav({ activeSettingsTab: tab }),
    [patchCurrentNav]
  );

  const navigateLibrary = useCallback(
    (opts?: { resetSource?: boolean }) => {
      const filterViewChanged = Boolean(opts?.resetSource && filtersRef.current.sources.length > 0);
      if (opts?.resetSource) {
        userMutatedFiltersRef.current = true;
        setFilters((prev) => ({ ...prev, sources: [] }));
      }
      if (activeViewRef.current !== 'library') {
        if (filterViewChanged) {
          setPendingLibraryScrollRestore(null);
          libraryScrollTopRef.current = 0;
        } else {
          const { entries, index } = navStateRef.current;
          const lastLib = [...entries].slice(0, index).reverse().find((h) => h.view === 'library');
          if (lastLib) setPendingLibraryScrollRestore(lastLib.libraryScrollTop);
        }
        pushNav({ view: 'library', selectedGameId: null, selectedSeriesId: null, activeSettingsTab });
      } else if (filterViewChanged) {
        setPendingLibraryScrollRestore(null);
        libraryScrollTopRef.current = 0;
      }
    },
    [activeSettingsTab, filtersRef, pushNav, setFilters, userMutatedFiltersRef]
  );

  const navigateSeriesList = useCallback(() => {
    if (activeViewRef.current === 'series') return;
    const { entries, index } = navStateRef.current;
    const lastSeries = [...entries].slice(0, index + 1).reverse().find((h) => h.view === 'series');
    if (lastSeries && (lastSeries.scrollTop ?? 0) > 0) {
      setPendingViewScrollRestore({ view: 'series', seriesId: null, scrollTop: lastSeries.scrollTop ?? 0 });
    }
    pushNav({ view: 'series', selectedGameId: null, selectedSeriesId: null, activeSettingsTab });
  }, [activeSettingsTab, pushNav]);

  const navigateSeriesHub = useCallback(
    (seriesId: string, filterSnapshot?: LibraryFilterState | null, showHidden?: boolean) => {
      const { entries, index } = navStateRef.current;
      if (activeViewRef.current === 'game_detail' && filterSnapshot === undefined && showHidden === undefined) {
        const prev = entries.slice(0, index).reverse().find((e) => e.view !== 'game_detail');
        const parentId = seriesRef.current.find((s) => s.id === seriesId)?.parent_series_id;
        const matchesPrevHub =
          prev?.view === 'series_hub' &&
          (prev.selectedSeriesId === seriesId || Boolean(parentId && prev.selectedSeriesId === parentId));
        if (matchesPrevHub && prev) {
          setPendingViewScrollRestore(
            prev.selectedSeriesId === seriesId
              ? { view: 'series_hub', seriesId, scrollTop: prev.scrollTop ?? 0 }
              : null
          );
          pushNav({
            view: 'series_hub',
            selectedGameId: null,
            selectedSeriesId: seriesId,
            seriesHubFilters: prev.seriesHubFilters ?? null,
            seriesHubShowHidden: Boolean(prev.seriesHubShowHidden),
            activeSettingsTab,
          });
          return;
        }
      }
      setPendingViewScrollRestore(null);
      pushNav({
        view: 'series_hub',
        selectedGameId: null,
        selectedSeriesId: seriesId,
        seriesHubFilters: filterSnapshot ?? null,
        seriesHubShowHidden: showHidden !== undefined ? showHidden : Boolean(filterSnapshot?.show_hidden),
        activeSettingsTab,
      });
    },
    [activeSettingsTab, pushNav, seriesRef]
  );

  const clearSeriesHubFilters = useCallback(
    () => patchCurrentNav({ seriesHubFilters: null }),
    [patchCurrentNav]
  );

  const setSeriesHubShowHidden = useCallback(
    (show: boolean) => patchCurrentNav({ seriesHubShowHidden: show }),
    [patchCurrentNav]
  );

  const isPreviousViewSeriesHub = useCallback(
    (seriesId: string, parentSeriesId?: string | null) => {
      if (navState.index <= 0) return false;
      const prev = navState.entries[navState.index - 1];
      return Boolean(
        prev?.view === 'series_hub' &&
          (prev.selectedSeriesId === seriesId || (parentSeriesId && prev.selectedSeriesId === parentSeriesId))
      );
    },
    [navState]
  );

  const navigateGameDetail = useCallback(
    (gameId: string) => pushNav({ view: 'game_detail', selectedGameId: gameId, selectedSeriesId, activeSettingsTab }),
    [activeSettingsTab, pushNav, selectedSeriesId]
  );

  const openSettingsModal = useCallback(
    (tab?: SettingsTab) => {
      if (tab) setActiveSettingsTab(tab);
      setSettingsModalOpen(true);
    },
    [setActiveSettingsTab]
  );

  const closeSettingsModal = useCallback(() => setSettingsModalOpen(false), []);
  const navigateSettings = useCallback((tab?: SettingsTab) => openSettingsModal(tab), [openSettingsModal]);
  const requestRemoveGames = useCallback((gameIds: string[]) => {
    if (gameIds.length > 0) setRemoveConfirm({ gameIds });
  }, []);
  const closeRemoveConfirm = useCallback(() => setRemoveConfirm(null), []);

  const navigateLibraryRef = useRef(navigateLibrary);
  navigateLibraryRef.current = navigateLibrary;
  const navigateSeriesListRef = useRef(navigateSeriesList);
  navigateSeriesListRef.current = navigateSeriesList;

  return {
    activeView,
    selectedGameId,
    selectedSeriesId,
    seriesHubFilters,
    seriesHubShowHidden,
    setSeriesHubShowHidden,
    seriesListShowHidden,
    setSeriesListShowHidden,
    isPreviousViewSeriesHub,
    activeSettingsTab,
    setActiveSettingsTab,
    settingsModalOpen,
    openSettingsModal,
    closeSettingsModal,
    activeModal,
    setActiveModal,
    removeConfirm,
    setRemoveConfirm,
    requestRemoveGames,
    closeRemoveConfirm,
    hasOpenModal,
    canGoBack,
    goBack,
    libraryScrollTopRef,
    pendingLibraryScrollRestore,
    clearPendingLibraryScrollRestore,
    viewScrollTopRef,
    pendingViewScrollRestore,
    clearPendingViewScrollRestore,
    navigateLibrary,
    navigateSeriesList,
    navigateSeriesHub,
    clearSeriesHubFilters,
    navigateGameDetail,
    navigateSettings,
    activeViewRef,
    selectedGameIdRef,
    selectedSeriesIdRef,
    navigateLibraryRef,
    navigateSeriesListRef,
  };
}
