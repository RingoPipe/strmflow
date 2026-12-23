import { useMemo } from 'react';
import type { FilePaneController } from '../hooks/useFilePaneState';
import type {
  FilePaneMetaSlice,
  FilePaneNavigationSlice,
  FilePaneSearchSlice,
} from './filePaneContext';

export function useFilePaneMetaSlice(ctrl: FilePaneController): FilePaneMetaSlice {
  return useMemo<FilePaneMetaSlice>(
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
}

export function useFilePaneNavigationSlice(ctrl: FilePaneController): FilePaneNavigationSlice {
  return useMemo<FilePaneNavigationSlice>(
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
}

export function useFilePaneSearchSlice(ctrl: FilePaneController): FilePaneSearchSlice {
  return useMemo<FilePaneSearchSlice>(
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
}
