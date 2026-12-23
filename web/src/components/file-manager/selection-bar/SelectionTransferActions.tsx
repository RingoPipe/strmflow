import { ArrowLeftRight, Copy, FolderSync, MoveRight, Trash2, Wand2 } from 'lucide-react';
import type { FmEntry } from '../../../types/filemanager';
import { btnDangerCls, btnGhostCls } from '../../ui/styles';
import type { FilePaneModalsSlice } from '../context/filePaneContext';
import type { PaneLocation } from '../fileManagerTypes';
import { buildPeerTransferTarget } from './selectionBarHelpers';

interface SelectionTransferActionsProps {
  selectedItems: FmEntry[];
  isGdrive: boolean;
  readOnly: boolean;
  busyAction: boolean;
  canTransferToPeer: boolean;
  peerLocation: PaneLocation | null;
  onOpenSyncModal: () => void;
  onOpenBatchRename: () => void;
  onSelectTransferAction: FilePaneModalsSlice['setTransferAction'];
  onTransferSelectedTo: FilePaneModalsSlice['handleTransferSelectedTo'];
  onDelete: FilePaneModalsSlice['handleDelete'];
}

export function SelectionTransferActions({
  selectedItems,
  isGdrive,
  readOnly,
  busyAction,
  canTransferToPeer,
  peerLocation,
  onOpenSyncModal,
  onOpenBatchRename,
  onSelectTransferAction,
  onTransferSelectedTo,
  onDelete,
}: SelectionTransferActionsProps) {
  return (
    <>
      {isGdrive && (
        <button type="button" onClick={onOpenSyncModal} className={btnGhostCls}>
          <FolderSync className="h-3.5 w-3.5" aria-hidden="true" />
          同步
        </button>
      )}
      {!readOnly && (
        <button type="button" onClick={onOpenBatchRename} className={btnGhostCls}>
          <Wand2 className="h-3.5 w-3.5" aria-hidden="true" />
          批量重命名
        </button>
      )}
      <button
        type="button"
        disabled={busyAction}
        onClick={() => onSelectTransferAction('copy')}
        className={btnGhostCls}
      >
        <Copy className="h-3.5 w-3.5" aria-hidden="true" />
        复制
      </button>
      {!readOnly && (
        <button
          type="button"
          disabled={busyAction}
          onClick={() => onSelectTransferAction('move')}
          className={btnGhostCls}
        >
          <MoveRight className="h-3.5 w-3.5" aria-hidden="true" />
          移动
        </button>
      )}
      {canTransferToPeer && peerLocation && (
        <>
          <button
            type="button"
            disabled={busyAction}
            onClick={() => void onTransferSelectedTo('copy', buildPeerTransferTarget(peerLocation))}
            className={btnGhostCls}
            title={`复制到对侧目录：${peerLocation.path}`}
          >
            <ArrowLeftRight className="h-3.5 w-3.5" aria-hidden="true" />
            复制到对侧
          </button>
          {!readOnly && (
            <button
              type="button"
              disabled={busyAction}
              onClick={() =>
                void onTransferSelectedTo('move', buildPeerTransferTarget(peerLocation))
              }
              className={btnGhostCls}
              title={`移动到对侧目录：${peerLocation.path}`}
            >
              <MoveRight className="h-3.5 w-3.5" aria-hidden="true" />
              移动到对侧
            </button>
          )}
        </>
      )}
      {!readOnly && (
        <button
          type="button"
          disabled={busyAction}
          onClick={() => void onDelete(selectedItems)}
          className={btnDangerCls}
        >
          <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
          {isGdrive ? '移入回收站' : '删除'}
        </button>
      )}
    </>
  );
}
