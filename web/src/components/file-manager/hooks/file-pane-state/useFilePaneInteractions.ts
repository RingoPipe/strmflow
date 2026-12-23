import { useState } from 'react';
import type { FmEntry, FmListResp, FmStorageMedium } from '../../../../types/filemanager';
import type { FmDragPayload, PaneLocation } from '../../fileManagerTypes';
import { canTransferToPeerLocation, getSuggestedLocalOutputDir } from '../filePaneEntries';
import { useDragDropController } from '../useDragDropController';
import { useFilePaneActions } from '../useFilePaneActions';
import { useFilePaneKeyboard } from '../useFilePaneKeyboard';
import type { useFilePaneModals } from '../useFilePaneModals';
import type { useFilePaneSelection } from '../useFilePaneSelection';

type FilePaneModalsState = ReturnType<typeof useFilePaneModals>;
type FilePaneSelectionState = ReturnType<typeof useFilePaneSelection>;

export interface UseFilePaneInteractionsParams {
  paneId: string;
  isActivePane: boolean;
  onActivatePane: () => void;
  activeMedium: FmStorageMedium | null;
  listing: FmListResp | null;
  displayedEntries: FmEntry[];
  readOnly: boolean;
  selectedItems: FmEntry[];
  selection: FilePaneSelectionState;
  modals: FilePaneModalsState;
  peerLocation: PaneLocation | null;
  dragPayload: FmDragPayload | null;
  onDragPayloadChange: (payload: FmDragPayload | null) => void;
  onAnyPaneShouldReload: () => void;
  onMediaChanged: () => Promise<void>;
}

export function useFilePaneInteractions({
  paneId,
  isActivePane,
  onActivatePane,
  activeMedium,
  listing,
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
}: UseFilePaneInteractionsParams) {
  const [busyAction, setBusyAction] = useState(false);
  const { publicState: modalState, setMkdirBusy, setRenameBusy, anyModalOpen } = modals;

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
    listing,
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
    listing,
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
    listing?.current_path,
    selectedItems.length
  );

  // Determine default output dir for SyncCloudModal if peer pane is local
  const suggestedLocalOutputDir = getSuggestedLocalOutputDir(peerLocation);

  return {
    busyAction,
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
