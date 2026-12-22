import { useMemo, type ReactNode } from 'react';
import type { FilePaneController } from '../hooks/useFilePaneState';
import {
  FilePaneDndContext,
  FilePaneMetaContext,
  FilePaneModalsContext,
  FilePaneNavigationContext,
  FilePaneSearchContext,
  FilePaneSelectionContext,
  type FilePaneDndSlice,
  type FilePaneMetaSlice,
  type FilePaneModalsSlice,
  type FilePaneNavigationSlice,
  type FilePaneSearchSlice,
  type FilePaneSelectionSlice,
} from './filePaneContext';

export function FilePaneProvider({
  ctrl,
  children,
}: {
  ctrl: FilePaneController;
  children: ReactNode;
}) {
  const pane = useMemo<FilePaneMetaSlice>(
    () => ({
      paneId: ctrl.paneId,
      paneLabel: ctrl.paneLabel,
      isActivePane: ctrl.isActivePane,
      onActivatePane: ctrl.onActivatePane,
      media: ctrl.media,
      tasks: ctrl.tasks,
      compact: ctrl.compact,
      peerLocation: ctrl.peerLocation,
      onAnyPaneShouldReload: ctrl.onAnyPaneShouldReload,
      onMediaChanged: ctrl.onMediaChanged,
      onOpenAddRoot: ctrl.onOpenAddRoot,
      selectedMediumId: ctrl.selectedMediumId,
      setSelectedMediumId: ctrl.setSelectedMediumId,
      activeMedium: ctrl.activeMedium,
      readOnly: ctrl.readOnly,
      isGdrive: ctrl.isGdrive,
      localMedia: ctrl.localMedia,
      mountMedia: ctrl.mountMedia,
      gdriveMedia: ctrl.gdriveMedia,
      canTransferToPeer: ctrl.canTransferToPeer,
      suggestedLocalOutputDir: ctrl.suggestedLocalOutputDir,
      handleRemoveCustomRoot: ctrl.handleRemoveCustomRoot,
    }),
    [
      ctrl.paneId,
      ctrl.paneLabel,
      ctrl.isActivePane,
      ctrl.onActivatePane,
      ctrl.media,
      ctrl.tasks,
      ctrl.compact,
      ctrl.peerLocation,
      ctrl.onAnyPaneShouldReload,
      ctrl.onMediaChanged,
      ctrl.onOpenAddRoot,
      ctrl.selectedMediumId,
      ctrl.setSelectedMediumId,
      ctrl.activeMedium,
      ctrl.readOnly,
      ctrl.isGdrive,
      ctrl.localMedia,
      ctrl.mountMedia,
      ctrl.gdriveMedia,
      ctrl.canTransferToPeer,
      ctrl.suggestedLocalOutputDir,
      ctrl.handleRemoveCustomRoot,
    ]
  );

  const navigation = useMemo<FilePaneNavigationSlice>(
    () => ({
      listing: ctrl.listing,
      loading: ctrl.loading,
      error: ctrl.error,
      isMissingRoot: ctrl.isMissingRoot,
      initializingRoot: ctrl.initializingRoot,
      liveMode: ctrl.liveMode,
      setLiveMode: ctrl.setLiveMode,
      editingPath: ctrl.editingPath,
      setEditingPath: ctrl.setEditingPath,
      pathDraft: ctrl.pathDraft,
      setPathDraft: ctrl.setPathDraft,
      loadDirectory: ctrl.loadDirectory,
      refreshCurrent: ctrl.refreshCurrent,
      handleInitMissingRoot: ctrl.handleInitMissingRoot,
      handleGoParent: ctrl.handleGoParent,
      handleOpenEntry: ctrl.handleOpenEntry,
      handleNotifyRefresh: ctrl.handleNotifyRefresh,
    }),
    [
      ctrl.listing,
      ctrl.loading,
      ctrl.error,
      ctrl.isMissingRoot,
      ctrl.initializingRoot,
      ctrl.liveMode,
      ctrl.setLiveMode,
      ctrl.editingPath,
      ctrl.setEditingPath,
      ctrl.pathDraft,
      ctrl.setPathDraft,
      ctrl.loadDirectory,
      ctrl.refreshCurrent,
      ctrl.handleInitMissingRoot,
      ctrl.handleGoParent,
      ctrl.handleOpenEntry,
      ctrl.handleNotifyRefresh,
    ]
  );

  const search = useMemo<FilePaneSearchSlice>(
    () => ({
      searchMode: ctrl.searchMode,
      setSearchMode: ctrl.setSearchMode,
      searchInput: ctrl.searchInput,
      setSearchInput: ctrl.setSearchInput,
      deferredSearchInput: ctrl.deferredSearchInput,
      globalResults: ctrl.globalResults,
      setGlobalResults: ctrl.setGlobalResults,
      searchingGlobal: ctrl.searchingGlobal,
      handleGlobalSearch: ctrl.handleGlobalSearch,
      kindFilter: ctrl.kindFilter,
      setKindFilter: ctrl.setKindFilter,
      sortKey: ctrl.sortKey,
      sortAsc: ctrl.sortAsc,
      toggleSort: ctrl.toggleSort,
      displayedEntries: ctrl.displayedEntries,
      entryCounts: ctrl.entryCounts,
    }),
    [
      ctrl.searchMode,
      ctrl.setSearchMode,
      ctrl.searchInput,
      ctrl.setSearchInput,
      ctrl.deferredSearchInput,
      ctrl.globalResults,
      ctrl.setGlobalResults,
      ctrl.searchingGlobal,
      ctrl.handleGlobalSearch,
      ctrl.kindFilter,
      ctrl.setKindFilter,
      ctrl.sortKey,
      ctrl.sortAsc,
      ctrl.toggleSort,
      ctrl.displayedEntries,
      ctrl.entryCounts,
    ]
  );

  const selection = useMemo<FilePaneSelectionSlice>(
    () => ({
      selectedIds: ctrl.selectedIds,
      setSelectedIds: ctrl.setSelectedIds,
      selectedItems: ctrl.selectedItems,
      anchorIdxRef: ctrl.anchorIdxRef,
      ctxMenu: ctrl.ctxMenu,
      ctxMenuRef: ctrl.ctxMenuRef,
      toggleSelectAll: ctrl.toggleSelectAll,
      handleRowSelect: ctrl.handleRowSelect,
      closeContextMenu: ctrl.closeContextMenu,
      openRowContextMenu: ctrl.openRowContextMenu,
      openBlankContextMenu: ctrl.openBlankContextMenu,
      openRowContextMenuFromElement: ctrl.openRowContextMenuFromElement,
      openBlankContextMenuFromElement: ctrl.openBlankContextMenuFromElement,
    }),
    [
      ctrl.selectedIds,
      ctrl.setSelectedIds,
      ctrl.selectedItems,
      ctrl.anchorIdxRef,
      ctrl.ctxMenu,
      ctrl.ctxMenuRef,
      ctrl.toggleSelectAll,
      ctrl.handleRowSelect,
      ctrl.closeContextMenu,
      ctrl.openRowContextMenu,
      ctrl.openBlankContextMenu,
      ctrl.openRowContextMenuFromElement,
      ctrl.openBlankContextMenuFromElement,
    ]
  );

  const modals = useMemo<FilePaneModalsSlice>(
    () => ({
      showMkdir: ctrl.showMkdir,
      setShowMkdir: ctrl.setShowMkdir,
      mkdirName: ctrl.mkdirName,
      setMkdirName: ctrl.setMkdirName,
      mkdirBusy: ctrl.mkdirBusy,
      mkdirError: ctrl.mkdirError,
      setMkdirError: ctrl.setMkdirError,
      renameTarget: ctrl.renameTarget,
      setRenameTarget: ctrl.setRenameTarget,
      renameDraft: ctrl.renameDraft,
      setRenameDraft: ctrl.setRenameDraft,
      renameBusy: ctrl.renameBusy,
      renameError: ctrl.renameError,
      setRenameError: ctrl.setRenameError,
      previewTarget: ctrl.previewTarget,
      setPreviewTarget: ctrl.setPreviewTarget,
      showBatchRename: ctrl.showBatchRename,
      setShowBatchRename: ctrl.setShowBatchRename,
      transferAction: ctrl.transferAction,
      setTransferAction: ctrl.setTransferAction,
      showSyncModal: ctrl.showSyncModal,
      setShowSyncModal: ctrl.setShowSyncModal,
      showCompareStrm: ctrl.showCompareStrm,
      setShowCompareStrm: ctrl.setShowCompareStrm,
      showLocalOrganize: ctrl.showLocalOrganize,
      setShowLocalOrganize: ctrl.setShowLocalOrganize,
      busyAction: ctrl.busyAction,
      handleStartRename: ctrl.handleStartRename,
      handleMkdir: ctrl.handleMkdir,
      handleSingleRename: ctrl.handleSingleRename,
      handleDelete: ctrl.handleDelete,
      handleDownloadDirect: ctrl.handleDownloadDirect,
      handleDownloadArchive: ctrl.handleDownloadArchive,
      handleTransferSelectedTo: ctrl.handleTransferSelectedTo,
      handleCopyPath: ctrl.handleCopyPath,
    }),
    [
      ctrl.showMkdir,
      ctrl.setShowMkdir,
      ctrl.mkdirName,
      ctrl.setMkdirName,
      ctrl.mkdirBusy,
      ctrl.mkdirError,
      ctrl.setMkdirError,
      ctrl.renameTarget,
      ctrl.setRenameTarget,
      ctrl.renameDraft,
      ctrl.setRenameDraft,
      ctrl.renameBusy,
      ctrl.renameError,
      ctrl.setRenameError,
      ctrl.previewTarget,
      ctrl.setPreviewTarget,
      ctrl.showBatchRename,
      ctrl.setShowBatchRename,
      ctrl.transferAction,
      ctrl.setTransferAction,
      ctrl.showSyncModal,
      ctrl.setShowSyncModal,
      ctrl.showCompareStrm,
      ctrl.setShowCompareStrm,
      ctrl.showLocalOrganize,
      ctrl.setShowLocalOrganize,
      ctrl.busyAction,
      ctrl.handleStartRename,
      ctrl.handleMkdir,
      ctrl.handleSingleRename,
      ctrl.handleDelete,
      ctrl.handleDownloadDirect,
      ctrl.handleDownloadArchive,
      ctrl.handleTransferSelectedTo,
      ctrl.handleCopyPath,
    ]
  );

  const dnd = useMemo<FilePaneDndSlice>(
    () => ({
      dragPayload: ctrl.dragPayload,
      dropHighlight: ctrl.dropHighlight,
      setDropHighlight: ctrl.setDropHighlight,
      clearDropHighlightForKey: ctrl.clearDropHighlightForKey,
      handleRowDragStart: ctrl.handleRowDragStart,
      handleRowDragEnd: ctrl.handleRowDragEnd,
      handleDragOverTarget: ctrl.handleDragOverTarget,
      handleDropOnTarget: ctrl.handleDropOnTarget,
    }),
    [
      ctrl.dragPayload,
      ctrl.dropHighlight,
      ctrl.setDropHighlight,
      ctrl.clearDropHighlightForKey,
      ctrl.handleRowDragStart,
      ctrl.handleRowDragEnd,
      ctrl.handleDragOverTarget,
      ctrl.handleDropOnTarget,
    ]
  );

  return (
    <FilePaneMetaContext.Provider value={pane}>
      <FilePaneNavigationContext.Provider value={navigation}>
        <FilePaneSearchContext.Provider value={search}>
          <FilePaneSelectionContext.Provider value={selection}>
            <FilePaneModalsContext.Provider value={modals}>
              <FilePaneDndContext.Provider value={dnd}>{children}</FilePaneDndContext.Provider>
            </FilePaneModalsContext.Provider>
          </FilePaneSelectionContext.Provider>
        </FilePaneSearchContext.Provider>
      </FilePaneNavigationContext.Provider>
    </FilePaneMetaContext.Provider>
  );
}
