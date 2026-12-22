import { useCallback, useDeferredValue, useEffect, useMemo, useRef, useState } from 'react';
import type { FmEntry } from '../../../types/filemanager';
import { useTasks } from '../../../stores/appDomainsStore';
import { useDragDropController } from './useDragDropController';
import { useFilePaneActions } from './useFilePaneActions';
import { useFilePaneKeyboard } from './useFilePaneKeyboard';
import { useFilePaneLoader } from './useFilePaneLoader';
import { useFilePaneSelection } from './useFilePaneSelection';
import type { FilePaneProps, SortKey } from '../fileManagerTypes';

export const FILE_NAME_COLLATOR = new Intl.Collator('zh-Hans-CN', {
  numeric: true,
  sensitivity: 'base',
});

export function compareFmEntries(
  a: FmEntry,
  b: FmEntry,
  sortKey: SortKey,
  sortAsc: boolean
): number {
  if (a.is_dir !== b.is_dir) return a.is_dir ? -1 : 1;
  let cmp = 0;
  if (sortKey === 'name') {
    cmp = FILE_NAME_COLLATOR.compare(a.name, b.name);
  } else if (sortKey === 'size') {
    cmp = a.size - b.size;
  } else {
    cmp = a.modified_time - b.modified_time;
  }
  return sortAsc ? cmp : -cmp;
}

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

  const [selectedMediumId, setSelectedMediumId] = useState(initialMediumId);
  const activeMedium = useMemo(
    () => media.find((m) => m.id === selectedMediumId) || media[0] || null,
    [media, selectedMediumId]
  );

  useEffect(() => {
    if (!selectedMediumId && media.length > 0) {
      setSelectedMediumId(initialMediumId || media[0].id);
    } else if (
      selectedMediumId &&
      media.length > 0 &&
      !media.some((m) => m.id === selectedMediumId)
    ) {
      setSelectedMediumId(media[0].id);
    }
  }, [media, selectedMediumId, initialMediumId]);

  const [kindFilter, setKindFilter] = useState('all');
  const [sortKey, setSortKey] = useState<SortKey>('name');
  const [sortAsc, setSortAsc] = useState(true);
  const [editingPath, setEditingPath] = useState(false);

  // Modals state
  const [showMkdir, setShowMkdir] = useState(false);
  const [mkdirName, setMkdirName] = useState('');
  const [mkdirBusy, setMkdirBusy] = useState(false);
  const [mkdirError, setMkdirError] = useState('');

  const [renameTarget, setRenameTarget] = useState<FmEntry | null>(null);
  const [renameDraft, setRenameDraft] = useState('');
  const [renameBusy, setRenameBusy] = useState(false);
  const [renameError, setRenameError] = useState('');

  const [previewTarget, setPreviewTarget] = useState<FmEntry | null>(null);
  const [showBatchRename, setShowBatchRename] = useState(false);
  const [transferAction, setTransferAction] = useState<'copy' | 'move' | null>(null);
  const [showSyncModal, setShowSyncModal] = useState(false);
  const [showCompareStrm, setShowCompareStrm] = useState(false);
  const [showLocalOrganize, setShowLocalOrganize] = useState(false);
  const [busyAction, setBusyAction] = useState(false);

  const anyModalOpen = Boolean(
    showMkdir ||
    renameTarget ||
    previewTarget ||
    showBatchRename ||
    transferAction ||
    showSyncModal ||
    showCompareStrm ||
    showLocalOrganize
  );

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
    const q =
      !loader.globalResults && loader.searchMode === 'local'
        ? deferredSearchInput.trim().toLowerCase()
        : '';
    const filtered = raw.filter((it) => {
      if (kindFilter !== 'all' && it.media_kind !== kindFilter) return false;
      if (q && !it.name.toLowerCase().includes(q) && !it.path.toLowerCase().includes(q)) {
        return false;
      }
      return true;
    });
    return [...filtered].sort((a, b) => compareFmEntries(a, b, sortKey, sortAsc));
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

  const entryCounts = useMemo(() => {
    let folders = 0;
    let files = 0;
    for (const entry of displayedEntries) {
      if (entry.is_dir) folders += 1;
      else files += 1;
    }
    return {
      total: displayedEntries.length,
      folders,
      files,
    };
  }, [displayedEntries]);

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

  const handleStartRename = useCallback((entry: FmEntry) => {
    setRenameTarget(entry);
    setRenameDraft(entry.name);
    setRenameError('');
  }, []);

  const { loadDirectory } = loader;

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
    [activeMedium, loadDirectory]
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
    mkdirName,
    setMkdirName,
    setMkdirBusy,
    setMkdirError,
    setShowMkdir,
    renameTarget,
    renameDraft,
    setRenameTarget,
    setRenameBusy,
    setRenameError,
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
    setRenameTarget,
    setRenameDraft,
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

  const localMedia = media.filter((m) => m.group === 'local');
  const mountMedia = media.filter((m) => m.group === 'mount');
  const gdriveMedia = media.filter((m) => m.group === 'gdrive');

  const canTransferToPeer = Boolean(
    peerLocation &&
    !peerLocation.readOnly &&
    selectedItems.length > 0 &&
    !(
      peerLocation.medium === activeMedium?.medium &&
      peerLocation.driveId === activeMedium?.drive_id &&
      peerLocation.path === loader.listing?.current_path
    )
  );

  // Determine default output dir for SyncCloudModal if peer pane is local
  const suggestedLocalOutputDir =
    peerLocation && peerLocation.medium === 'local' ? peerLocation.path : undefined;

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
    selectedMediumId,
    setSelectedMediumId,
    activeMedium,
    ...loader,
    deferredSearchInput,
    kindFilter,
    setKindFilter,
    sortKey,
    sortAsc,
    editingPath,
    setEditingPath,
    ...selection,
    showMkdir,
    setShowMkdir,
    mkdirName,
    setMkdirName,
    mkdirBusy,
    mkdirError,
    setMkdirError,
    renameTarget,
    setRenameTarget,
    renameDraft,
    setRenameDraft,
    renameBusy,
    renameError,
    setRenameError,
    previewTarget,
    setPreviewTarget,
    showBatchRename,
    setShowBatchRename,
    transferAction,
    setTransferAction,
    showSyncModal,
    setShowSyncModal,
    showCompareStrm,
    setShowCompareStrm,
    showLocalOrganize,
    setShowLocalOrganize,
    busyAction,
    displayedEntries,
    entryCounts,
    selectedItems,
    readOnly,
    isGdrive,
    toggleSort,
    handleStartRename,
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
    localMedia,
    mountMedia,
    gdriveMedia,
    canTransferToPeer,
    suggestedLocalOutputDir,
    ...dnd,
  };
}

export type FilePaneController = ReturnType<typeof useFilePaneState>;
