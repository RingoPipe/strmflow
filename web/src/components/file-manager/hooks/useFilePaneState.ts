import { useCallback, useMemo, useRef, useState } from 'react';
import { useTasks } from '../../../stores/appDomainsStore';
import type { FilePaneProps } from '../fileManagerTypes';
import { useFilePaneEntriesView } from './file-pane-state/useFilePaneEntriesView';
import { useFilePaneInteractions } from './file-pane-state/useFilePaneInteractions';
import { useFilePaneNavigation } from './file-pane-state/useFilePaneNavigation';
import { useFilePaneLoader } from './useFilePaneLoader';
import { useFilePaneMedium } from './useFilePaneMedium';
import { useFilePaneModals } from './useFilePaneModals';
import { useFilePaneSelection } from './useFilePaneSelection';

export { compareFmEntries, FILE_NAME_COLLATOR } from './filePaneEntries';

export function useFilePaneState(props: FilePaneProps) {
  const {
    paneId,
    paneLabel,
    isActivePane,
    onActivatePane,
    media,
    initialMediumId,
    compact,
    peerLocation,
    dragPayload,
    onDragPayloadChange,
    reloadSignal,
    onLocationChange,
    onAnyPaneShouldReload,
    onMediaChanged,
    onOpenAddRoot,
  } = props;
  const tasks = useTasks();

  const mediumState = useFilePaneMedium(media, initialMediumId);
  const { activeMedium } = mediumState;

  const [kindFilter, setKindFilter] = useState('all');

  const modals = useFilePaneModals();
  const { publicState: modalState } = modals;

  const resetSelectionRef = useRef<() => void>(() => {});
  const onResetSelection = useCallback(() => {
    resetSelectionRef.current();
  }, []);

  const loader = useFilePaneLoader({
    activeMedium,
    reloadSignal,
    kindFilter,
    onLocationChange,
    onMediaChanged,
    onResetSelection,
  });

  const {
    sortKey,
    sortAsc,
    toggleSort,
    deferredSearchInput,
    displayedEntries,
    displayedEntriesRef,
    entryCounts,
  } = useFilePaneEntriesView({
    globalResults: loader.globalResults,
    listing: loader.listing,
    searchMode: loader.searchMode,
    searchInput: loader.searchInput,
    kindFilter,
  });

  const selection = useFilePaneSelection({
    displayedEntries,
    displayedEntriesRef,
    onActivatePane,
  });

  resetSelectionRef.current = () => {
    selection.setSelectedIds(new Set());
    selection.anchorIdxRef.current = null;
    selection.closeContextMenu(false);
  };

  const selectedItems = useMemo(
    () => displayedEntries.filter((e) => selection.selectedIds.has(e.id)),
    [displayedEntries, selection.selectedIds]
  );

  const readOnly = Boolean(loader.listing?.read_only || activeMedium?.read_only);
  const isGdrive = activeMedium?.medium === 'gdrive';

  const navigation = useFilePaneNavigation({
    activeMedium,
    listing: loader.listing,
    loadDirectory: loader.loadDirectory,
    setPreviewTarget: modalState.setPreviewTarget,
  });

  const interactions = useFilePaneInteractions({
    paneId,
    isActivePane,
    onActivatePane,
    activeMedium,
    listing: loader.listing,
    displayedEntries,
    readOnly,
    selectedItems,
    selection,
    modals,
    peerLocation,
    dragPayload,
    onDragPayloadChange,
    onAnyPaneShouldReload,
    onMediaChanged,
  });

  return {
    paneId,
    paneLabel,
    isActivePane,
    onActivatePane,
    media,
    tasks,
    compact,
    peerLocation,
    dragPayload,
    onAnyPaneShouldReload,
    onMediaChanged,
    onOpenAddRoot,
    ...mediumState,
    ...loader,
    deferredSearchInput,
    kindFilter,
    setKindFilter,
    sortKey,
    sortAsc,
    ...navigation,
    ...selection,
    ...modalState,
    displayedEntries,
    entryCounts,
    selectedItems,
    readOnly,
    isGdrive,
    toggleSort,
    ...interactions,
  };
}

export type FilePaneController = ReturnType<typeof useFilePaneState>;
