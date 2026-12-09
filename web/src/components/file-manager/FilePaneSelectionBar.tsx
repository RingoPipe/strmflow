import {
  ArrowLeftRight,
  Copy,
  FolderSync,
  MoveRight,
  Trash2,
  Wand2,
} from 'lucide-react';
import { btnDangerCls, btnGhostCls } from '../UiPrimitives';
import type { FilePaneController } from './hooks/useFilePaneState';

export function FilePaneSelectionBar({ ctrl }: { ctrl: FilePaneController }) {
  const {
    compact,
    peerLocation,
    anchorIdxRef,
    listing,
    setSelectedIds,
    setShowBatchRename,
    setTransferAction,
    setShowSyncModal,
    busyAction,
    entryCounts,
    selectedItems,
    readOnly,
    isGdrive,
    handleDelete,
    handleTransferSelectedTo,
    canTransferToPeer,
  } = ctrl;

  return (
    <>
      {/* Multi-Select Batch Action Bar (anchored below table so clicking/double-clicking never shifts rows!) */}
      {selectedItems.length > 0 && (
        <div className="flex flex-wrap items-center justify-between gap-2 px-3.5 py-2 border-t border-blue-200/80 dark:border-blue-900/60 bg-blue-50/75 dark:bg-blue-950/35">
          <div className="flex items-center gap-2 text-xs font-medium text-blue-700 dark:text-blue-300">
            <span>已选 {selectedItems.length} 项</span>
            <button
              type="button"
              onClick={() => {
                setSelectedIds(new Set());
                anchorIdxRef.current = null;
              }}
              className="text-[11px] underline hover:no-underline"
            >
              取消全选
            </button>
          </div>
          <div className="flex flex-wrap items-center gap-1.5">
            {isGdrive && (
              <button
                type="button"
                onClick={() => setShowSyncModal(true)}
                className={btnGhostCls}
              >
                <FolderSync className="h-3.5 w-3.5 text-emerald-600 dark:text-emerald-400" />
                同步
              </button>
            )}
            {!readOnly && (
              <button
                type="button"
                onClick={() => setShowBatchRename(true)}
                className={btnGhostCls}
              >
                <Wand2 className="h-3.5 w-3.5 text-blue-600 dark:text-blue-400" />
                智能重命名
              </button>
            )}
            <button
              type="button"
              disabled={busyAction}
              onClick={() => setTransferAction('copy')}
              className={btnGhostCls}
            >
              <Copy className="h-3.5 w-3.5" />
              复制
            </button>
            {!readOnly && (
              <button
                type="button"
                disabled={busyAction}
                onClick={() => setTransferAction('move')}
                className={btnGhostCls}
              >
                <MoveRight className="h-3.5 w-3.5" />
                移动
              </button>
            )}
            {canTransferToPeer && peerLocation && (
              <>
                <button
                  type="button"
                  disabled={busyAction}
                  onClick={() =>
                    void handleTransferSelectedTo('copy', {
                      medium: peerLocation.medium,
                      drive_id: peerLocation.driveId,
                      path: peerLocation.path,
                      folder_id: peerLocation.folderId,
                    })
                  }
                  className={btnGhostCls}
                  title={`复制到对侧目录：${peerLocation.path}`}
                >
                  <ArrowLeftRight className="h-3.5 w-3.5 text-emerald-600" />
                  复制到对侧
                </button>
                {!readOnly && (
                  <button
                    type="button"
                    disabled={busyAction}
                    onClick={() =>
                      void handleTransferSelectedTo('move', {
                        medium: peerLocation.medium,
                        drive_id: peerLocation.driveId,
                        path: peerLocation.path,
                        folder_id: peerLocation.folderId,
                      })
                    }
                    className={btnGhostCls}
                    title={`移动到对侧目录：${peerLocation.path}`}
                  >
                    <MoveRight className="h-3.5 w-3.5 text-indigo-600" />
                    移动到对侧
                  </button>
                )}
              </>
            )}
            {!readOnly && (
              <button
                type="button"
                disabled={busyAction}
                onClick={() => void handleDelete(selectedItems)}
                className={btnDangerCls}
              >
                <Trash2 className="h-3.5 w-3.5" />
                {isGdrive ? '移入回收站' : '删除'}
              </button>
            )}
          </div>
        </div>
      )}

      {/* Footer Status Bar */}
      <div className="flex items-center justify-between gap-2 px-3.5 py-1.5 border-t border-slate-100 dark:border-zinc-800/80 bg-slate-50/60 dark:bg-zinc-950/40 text-[11px] text-ink-muted">
        <span className="truncate">
          共 {entryCounts.total} 项（文件夹 {entryCounts.folders}，文件 {entryCounts.files}）
          {!compact && ' · Ctrl/Shift 多选 · 双击打开 · 右键菜单 · 支持拖拽'}
        </span>
        <span className="font-mono truncate max-w-[45%] shrink-0" title={listing?.current_path || ''}>
          {listing?.current_path || '-'}
        </span>
      </div>
    </>
  );
}
