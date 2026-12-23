import { useCallback, useDeferredValue, useMemo, useRef, useState } from 'react';
import type { FmEntry } from '../../../types/filemanager';
import { useTasks } from '../../../stores/appDomainsStore';
import type { FilePaneProps, SortKey } from '../fileManagerTypes';
import {
  canTransferToPeerLocation,
  countFmEntries,
  filterAndSortFmEntries,
  getSuggestedLocalOutputDir,
} from './filePaneEntries';
import { useDragDropController } from './useDragDropController';
import { useFilePaneActions } from './useFilePaneActions';
import { useFilePaneKeyboard } from './useFilePaneKeyboard';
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
  const [sortKey, setSortKey] = useState<SortKey>('name');
  const [sortAsc, setSortAsc] = useState(true);
  const [editingPath, setEditingPath] = useState(false);
  const [busyAction, setBusyAction] = useState(false);

  const modals = useFilePaneModals();
  const { publicState: modalState, setMkdirBusy, setRenameBusy, anyModalOpen } = modals;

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

  const deferredSearchInput = useDeferredValue(loader.searchInput);

  const displayedEntries = useMemo(() => {
    const raw = loader.globalResults ? loader.globalResults.entries : loader.listing?.entries || [];
    const localQuery =
      !loader.globalResults && loader.searchMode === 'local'
        ? deferredSearchInput.trim().toLowerCase()
        : '';
    return filterAndSortFmEntries(raw, { kindFilter, localQuery, sortKey, sortAsc });
  }, [
    loader.globalResults,
    loader.listing,
    loader.searchMode,
    deferredSearchInput,
    kindFilter,
    sortKey,
    sortAsc,
  ]);

  const displayedEntriesRef = useRef<FmEntry[]>(displayedEntries);
  displayedEntriesRef.current = displayedEntries;

  const entryCounts = useMemo(() => countFmEntries(displayedEntries), [displayedEntries]);

  const selection = useFilePaneSelection({
    displayedEntries,
    displayedEntriesRef,
    onActivatePane,
  });

  resetSelectionRef.current = () => {
    selection.setSelectedIds(new Set());
    selection.anchorIdxRef.current = null;
  };

  const selectedItems = useMemo(
    () => displayedEntries.filter((e) => selection.selectedIds.has(e.id)),
    [displayedEntries, selection.selectedIds]
  );

  const readOnly = Boolean(loader.listing?.read_only || activeMedium?.read_only);
  const isGdrive = activeMedium?.medium === 'gdrive';

  const toggleSort = (key: SortKey) => {
    if (sortKey === key) setSortAsc(!sortAsc);
    else {
      setSortKey(key);
      setSortAsc(key === 'name');
    }
  };

  const { loadDirectory } = loader;
  const { setPreviewTarget } = modalState;

  const handleOpenEntry = useCallback(
    (entry: FmEntry) => {
      if (!activeMedium) return;
      if (entry.is_dir) {
        void loadDirectory(activeMedium, {
          path: entry.path,
          folderId: entry.id,
        });
      } else {
        setPreviewTarget(entry);
      }
    },
    [activeMedium, loadDirectory, setPreviewTarget]
  );

  const handleGoParent = () => {
    if (!activeMedium || !loader.listing || loader.listing.breadcrumbs.length <= 1) return;
    const parent = loader.listing.breadcrumbs[loader.listing.breadcrumbs.length - 2];
    void loader.loadDirectory(activeMedium, {
      path: parent.path,
      folderId: parent.id,
    });
  };

  const {
    handleMkdir,
    handleSingleRename,
    handleDelete,
    handleDownloadDirect,
    handleDownloadArchive,
    executeTransfer,
    handleTransferSelectedTo,
    handleNotifyRefresh,
    handleRemoveCustomRoot,
    handleCopyPath,
  } = useFilePaneActions({
    activeMedium,
    listing: loader.listing,
    selectedItems,
    mkdirName: modalState.mkdirName,
    setMkdirName: modalState.setMkdirName,
    setMkdirBusy,
    setMkdirError: modalState.setMkdirError,
    setShowMkdir: modalState.setShowMkdir,
    renameTarget: modalState.renameTarget,
    renameDraft: modalState.renameDraft,
    setRenameTarget: modalState.setRenameTarget,
    setRenameBusy,
    setRenameError: modalState.setRenameError,
    setBusyAction,
    onAnyPaneShouldReload,
    onMediaChanged,
  });

  useFilePaneKeyboard({
    isActivePane,
    anyModalOpen,
    displayedEntries,
    readOnly,
    selectedItems,
    selectedIdsSize: selection.selectedIds.size,
    busyAction,
    ctxMenu: selection.ctxMenu,
    anchorIdxRef: selection.anchorIdxRef,
    setSelectedIds: selection.setSelectedIds,
    setRenameTarget: modalState.setRenameTarget,
    setRenameDraft: modalState.setRenameDraft,
    closeContextMenu: selection.closeContextMenu,
    handleDelete,
  });

  const dnd = useDragDropController({
    paneId,
    onActivatePane,
    activeMedium,
    listing: loader.listing,
    readOnly,
    busyAction,
    selectedIds: selection.selectedIds,
    setSelectedIds: selection.setSelectedIds,
    anchorIdxRef: selection.anchorIdxRef,
    selectedItems,
    dragPayload,
    onDragPayloadChange,
    executeTransfer,
  });

  const canTransferToPeer = canTransferToPeerLocation(
    peerLocation,
    activeMedium,
    loader.listing?.current_path,
    selectedItems.length
  );

  // Determine default output dir for SyncCloudModal if peer pane is local
  const suggestedLocalOutputDir = getSuggestedLocalOutputDir(peerLocation);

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
    editingPath,
    setEditingPath,
    ...selection,
    ...modalState,
    busyAction,
    displayedEntries,
    entryCounts,
    selectedItems,
    readOnly,
    isGdrive,
    toggleSort,
    handleOpenEntry,
    handleGoParent,
    handleMkdir,
    handleSingleRename,
    handleDelete,
    handleDownloadDirect,
    handleDownloadArchive,
    handleTransferSelectedTo,
    handleNotifyRefresh,
    handleRemoveCustomRoot,
    handleCopyPath,
    canTransferToPeer,
    suggestedLocalOutputDir,
    ...dnd,
  };
}

export type FilePaneController = ReturnType<typeof useFilePaneState>;
