import * as DropdownMenu from '@radix-ui/react-dropdown-menu';
import { Eye, FolderOpen, FolderSync } from 'lucide-react';
import type { FmEntry } from '../../../types/filemanager';
import {
  useFilePaneMeta,
  useFilePaneModalsContext,
  useFilePaneNavigation,
  useFilePaneSelectionContext,
} from '../context/filePaneContext';
import { ContextMenuItem } from './ContextMenuItem';
import { ItemDownloadSection } from './ItemDownloadSection';
import { ItemRenameSection } from './ItemRenameSection';
import { ItemTransferSection } from './ItemTransferSection';
import { ItemUtilityActionsSection } from './ItemUtilityActionsSection';
import {
  CONTEXT_MENU_OPEN_ITEM_CLS,
  CONTEXT_MENU_SEPARATOR_CLS,
  CONTEXT_MENU_SYNC_ITEM_CLS,
  resolveDownloadTargets,
} from './contextMenuHelpers';

export function ItemContextMenuItems({ targetEntry }: { targetEntry: FmEntry }) {
  const { readOnly, isGdrive, canTransferToPeer, peerLocation } = useFilePaneMeta();
  const { handleOpenEntry, handleNotifyRefresh } = useFilePaneNavigation();
  const { selectedItems, closeContextMenu: onClose } = useFilePaneSelectionContext();
  const {
    busyAction,
    setShowSyncModal,
    setTransferAction,
    handleTransferSelectedTo,
    handleStartRename,
    setShowBatchRename,
    handleCopyPath,
    handleDelete,
    handleDownloadDirect,
    handleDownloadArchive,
  } = useFilePaneModalsContext();

  const { targets, canDirect } = resolveDownloadTargets(selectedItems, targetEntry);

  return (
    <>
      {selectedItems.length <= 1 && (
        <ContextMenuItem
          onSelect={() => {
            onClose(false);
            handleOpenEntry(targetEntry);
          }}
          className={CONTEXT_MENU_OPEN_ITEM_CLS}
        >
          {targetEntry.is_dir ? (
            <>
              <FolderOpen className="h-3.5 w-3.5" aria-hidden="true" /> 打开文件夹
            </>
          ) : (
            <>
              <Eye className="h-3.5 w-3.5" aria-hidden="true" /> 预览 / 编辑
            </>
          )}
        </ContextMenuItem>
      )}

      {selectedItems.length > 1 && (
        <div className="px-3 py-1 text-[11px] font-semibold text-ink-info">
          已选 {selectedItems.length} 项批量操作
        </div>
      )}

      <ItemDownloadSection
        targets={targets}
        canDirect={canDirect}
        busyAction={busyAction}
        onClose={onClose}
        onDownloadDirect={handleDownloadDirect}
        onDownloadArchive={handleDownloadArchive}
      />

      {isGdrive && (
        <ContextMenuItem
          onSelect={() => {
            onClose(false);
            setShowSyncModal(true);
          }}
          className={CONTEXT_MENU_SYNC_ITEM_CLS}
        >
          <FolderSync className="h-3.5 w-3.5" aria-hidden="true" /> 同步到本地...
        </ContextMenuItem>
      )}

      <DropdownMenu.Separator className={CONTEXT_MENU_SEPARATOR_CLS} />

      <ItemTransferSection
        readOnly={readOnly}
        canTransferToPeer={canTransferToPeer}
        peerLocation={peerLocation}
        onClose={onClose}
        onSetTransferAction={setTransferAction}
        onTransferSelectedTo={handleTransferSelectedTo}
      />

      {!readOnly && (
        <ItemRenameSection
          selectedCount={selectedItems.length}
          targetEntry={targetEntry}
          onClose={onClose}
          onStartRename={handleStartRename}
          onShowBatchRename={() => setShowBatchRename(true)}
        />
      )}

      <ItemUtilityActionsSection
        readOnly={readOnly}
        isGdrive={isGdrive}
        busyAction={busyAction}
        selectedItems={selectedItems}
        targetEntry={targetEntry}
        onClose={onClose}
        onNotifyRefresh={handleNotifyRefresh}
        onCopyPath={handleCopyPath}
        onDelete={handleDelete}
      />
    </>
  );
}
