import { createContext, useContext } from 'react';
import type { FilePaneController } from '../hooks/useFilePaneState';

export type FilePaneMetaSlice = Pick<
  FilePaneController,
  | 'paneId'
  | 'paneLabel'
  | 'isActivePane'
  | 'onActivatePane'
  | 'media'
  | 'tasks'
  | 'compact'
  | 'peerLocation'
  | 'onAnyPaneShouldReload'
  | 'onMediaChanged'
  | 'onOpenAddRoot'
  | 'selectedMediumId'
  | 'setSelectedMediumId'
  | 'activeMedium'
  | 'readOnly'
  | 'isGdrive'
  | 'localMedia'
  | 'mountMedia'
  | 'gdriveMedia'
  | 'canTransferToPeer'
  | 'suggestedLocalOutputDir'
  | 'handleRemoveCustomRoot'
>;

export type FilePaneNavigationSlice = Pick<
  FilePaneController,
  | 'listing'
  | 'loading'
  | 'error'
  | 'isMissingRoot'
  | 'initializingRoot'
  | 'liveMode'
  | 'setLiveMode'
  | 'editingPath'
  | 'setEditingPath'
  | 'pathDraft'
  | 'setPathDraft'
  | 'loadDirectory'
  | 'refreshCurrent'
  | 'handleInitMissingRoot'
  | 'handleGoParent'
  | 'handleOpenEntry'
  | 'handleNotifyRefresh'
>;

export type FilePaneSearchSlice = Pick<
  FilePaneController,
  | 'searchMode'
  | 'setSearchMode'
  | 'searchInput'
  | 'setSearchInput'
  | 'deferredSearchInput'
  | 'globalResults'
  | 'setGlobalResults'
  | 'searchingGlobal'
  | 'cancelGlobalSearch'
  | 'handleGlobalSearch'
  | 'kindFilter'
  | 'setKindFilter'
  | 'sortKey'
  | 'sortAsc'
  | 'toggleSort'
  | 'displayedEntries'
  | 'entryCounts'
>;

export type FilePaneSelectionSlice = Pick<
  FilePaneController,
  | 'selectedIds'
  | 'setSelectedIds'
  | 'selectedItems'
  | 'anchorIdxRef'
  | 'ctxMenu'
  | 'ctxMenuRef'
  | 'toggleSelectAll'
  | 'handleRowSelect'
  | 'closeContextMenu'
  | 'openRowContextMenu'
  | 'openBlankContextMenu'
  | 'openRowContextMenuFromElement'
  | 'openBlankContextMenuFromElement'
>;

export type FilePaneModalsSlice = Pick<
  FilePaneController,
  | 'showMkdir'
  | 'setShowMkdir'
  | 'mkdirName'
  | 'setMkdirName'
  | 'mkdirBusy'
  | 'mkdirError'
  | 'setMkdirError'
  | 'renameTarget'
  | 'setRenameTarget'
  | 'renameDraft'
  | 'setRenameDraft'
  | 'renameBusy'
  | 'renameError'
  | 'setRenameError'
  | 'previewTarget'
  | 'setPreviewTarget'
  | 'showBatchRename'
  | 'setShowBatchRename'
  | 'transferAction'
  | 'setTransferAction'
  | 'showSyncModal'
  | 'setShowSyncModal'
  | 'showCompareStrm'
  | 'setShowCompareStrm'
  | 'showLocalOrganize'
  | 'setShowLocalOrganize'
  | 'busyAction'
  | 'handleStartRename'
  | 'handleMkdir'
  | 'handleSingleRename'
  | 'handleDelete'
  | 'handleDownloadDirect'
  | 'handleDownloadArchive'
  | 'handleTransferSelectedTo'
  | 'handleCopyPath'
>;

export type FilePaneDndSlice = Pick<
  FilePaneController,
  | 'dragPayload'
  | 'dropHighlight'
  | 'setDropHighlight'
  | 'clearDropHighlightForKey'
  | 'handleRowDragStart'
  | 'handleRowDragEnd'
  | 'handleDragOverTarget'
  | 'handleDropOnTarget'
>;

export const FilePaneMetaContext = createContext<FilePaneMetaSlice | null>(null);
export const FilePaneNavigationContext = createContext<FilePaneNavigationSlice | null>(null);
export const FilePaneSearchContext = createContext<FilePaneSearchSlice | null>(null);
export const FilePaneSelectionContext = createContext<FilePaneSelectionSlice | null>(null);
export const FilePaneModalsContext = createContext<FilePaneModalsSlice | null>(null);
export const FilePaneDndContext = createContext<FilePaneDndSlice | null>(null);

function useRequiredSlice<T>(ctx: React.Context<T | null>, name: string): T {
  const value = useContext(ctx);
  if (!value) {
    throw new Error(`${name} must be used within FilePaneProvider`);
  }
  return value;
}

export function useFilePaneMeta(): FilePaneMetaSlice {
  return useRequiredSlice(FilePaneMetaContext, 'useFilePaneMeta');
}

export function useFilePaneNavigation(): FilePaneNavigationSlice {
  return useRequiredSlice(FilePaneNavigationContext, 'useFilePaneNavigation');
}

export function useFilePaneSearch(): FilePaneSearchSlice {
  return useRequiredSlice(FilePaneSearchContext, 'useFilePaneSearch');
}

export function useFilePaneSelectionContext(): FilePaneSelectionSlice {
  return useRequiredSlice(FilePaneSelectionContext, 'useFilePaneSelectionContext');
}

export function useFilePaneModalsContext(): FilePaneModalsSlice {
  return useRequiredSlice(FilePaneModalsContext, 'useFilePaneModalsContext');
}

export function useFilePaneDnd(): FilePaneDndSlice {
  return useRequiredSlice(FilePaneDndContext, 'useFilePaneDnd');
}
