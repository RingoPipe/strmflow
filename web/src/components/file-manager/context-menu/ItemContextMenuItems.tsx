import * as DropdownMenu from '@radix-ui/react-dropdown-menu';
import {
  ArrowLeftRight,
  ClipboardCopy,
  Copy,
  Edit3,
  Eye,
  FolderOpen,
  FolderSync,
  MoveRight,
  RefreshCw,
  Trash2,
  Wand2,
} from 'lucide-react';
import type { FmEntry } from '../../../types/filemanager';
import {
  useFilePaneMeta,
  useFilePaneModalsContext,
  useFilePaneNavigation,
  useFilePaneSelectionContext,
} from '../context/filePaneContext';
import { ContextMenuItem } from './ContextMenuItem';
import { ItemDownloadSection } from './ItemDownloadSection';
import {
  CONTEXT_MENU_DANGER_ITEM_CLS,
  CONTEXT_MENU_ITEM_BETWEEN_CLS,
  CONTEXT_MENU_ITEM_CLS,
  CONTEXT_MENU_OPEN_ITEM_CLS,
  CONTEXT_MENU_SEPARATOR_CLS,
  CONTEXT_MENU_SYNC_ITEM_CLS,
  buildPeerTransferTarget,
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

      <ContextMenuItem
        onSelect={() => {
          onClose(false);
          setTransferAction('copy');
        }}
        className={CONTEXT_MENU_ITEM_CLS}
      >
        <Copy className="h-3.5 w-3.5" aria-hidden="true" /> 复制到...
      </ContextMenuItem>
      {!readOnly && (
        <ContextMenuItem
          onSelect={() => {
            onClose(false);
            setTransferAction('move');
          }}
          className={CONTEXT_MENU_ITEM_CLS}
        >
          <MoveRight className="h-3.5 w-3.5" aria-hidden="true" /> 移动到...
        </ContextMenuItem>
      )}

      {canTransferToPeer && peerLocation && (
        <>
          <ContextMenuItem
            onSelect={() => {
              onClose(true);
              void handleTransferSelectedTo('copy', buildPeerTransferTarget(peerLocation));
            }}
            className={CONTEXT_MENU_ITEM_CLS}
          >
            <ArrowLeftRight className="h-3.5 w-3.5 text-emerald-600" aria-hidden="true" />{' '}
            复制到对侧栏
          </ContextMenuItem>
          {!readOnly && (
            <ContextMenuItem
              onSelect={() => {
                onClose(true);
                void handleTransferSelectedTo('move', buildPeerTransferTarget(peerLocation));
              }}
              className={CONTEXT_MENU_ITEM_CLS}
            >
              <MoveRight className="h-3.5 w-3.5 text-ink-secondary" aria-hidden="true" />{' '}
              移动到对侧栏
            </ContextMenuItem>
          )}
        </>
      )}

      {!readOnly && (
        <>
          <DropdownMenu.Separator className={CONTEXT_MENU_SEPARATOR_CLS} />
          {selectedItems.length <= 1 && (
            <ContextMenuItem
              onSelect={() => {
                onClose(false);
                handleStartRename(targetEntry);
              }}
              className={CONTEXT_MENU_ITEM_BETWEEN_CLS}
            >
              <span className="flex items-center gap-2">
                <Edit3 className="h-3.5 w-3.5" aria-hidden="true" /> 重命名
              </span>
              <span className="text-[10px] text-ink-muted">F2</span>
            </ContextMenuItem>
          )}
          <ContextMenuItem
            onSelect={() => {
              onClose(false);
              setShowBatchRename(true);
            }}
            className={CONTEXT_MENU_ITEM_CLS}
          >
            <Wand2 className="h-3.5 w-3.5 text-ink-secondary" aria-hidden="true" /> 批量重命名...
          </ContextMenuItem>
        </>
      )}

      <DropdownMenu.Separator className={CONTEXT_MENU_SEPARATOR_CLS} />

      {isGdrive ? (
        <ContextMenuItem
          onSelect={() => {
            const paths = selectedItems.map((i) => i.path);
            onClose(true);
            void handleNotifyRefresh(true, false, paths);
          }}
          className={CONTEXT_MENU_ITEM_CLS}
        >
          <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" /> 刷 Rclone 缓存
        </ContextMenuItem>
      ) : (
        <ContextMenuItem
          onSelect={() => {
            const paths = selectedItems.map((i) => i.path);
            onClose(true);
            void handleNotifyRefresh(false, true, paths);
          }}
          className={CONTEXT_MENU_ITEM_CLS}
        >
          <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" /> 刷 Emby 媒体库
        </ContextMenuItem>
      )}

      <ContextMenuItem
        onSelect={() => {
          onClose(true);
          void handleCopyPath(targetEntry.path);
        }}
        className={CONTEXT_MENU_ITEM_CLS}
      >
        <ClipboardCopy className="h-3.5 w-3.5" aria-hidden="true" /> 复制路径
      </ContextMenuItem>

      {!readOnly && (
        <>
          <DropdownMenu.Separator className={CONTEXT_MENU_SEPARATOR_CLS} />
          <ContextMenuItem
            onSelect={() => {
              const batch = [...selectedItems];
              onClose(false);
              void handleDelete(batch);
            }}
            className={CONTEXT_MENU_DANGER_ITEM_CLS}
          >
            <span className="flex items-center gap-2">
              <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />{' '}
              {isGdrive ? '移入回收站' : '删除'}
            </span>
            <span className="text-[10px] opacity-70">Del</span>
          </ContextMenuItem>
        </>
      )}
    </>
  );
}
