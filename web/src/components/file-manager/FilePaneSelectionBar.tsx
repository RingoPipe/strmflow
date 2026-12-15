import * as DropdownMenu from '@radix-ui/react-dropdown-menu';
import {
  Archive,
  ArrowLeftRight,
  ChevronDown,
  Copy,
  Download,
  ExternalLink,
  FolderSync,
  MoveRight,
  Trash2,
  Wand2,
} from 'lucide-react';
import { FM_ARCHIVE_FORMATS } from '../../api/filemanager';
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
    handleDownloadDirect,
    handleDownloadArchive,
    handleTransferSelectedTo,
    canTransferToPeer,
  } = ctrl;

  const canDirectDownload =
    selectedItems.length > 0 && selectedItems.length <= 5 && selectedItems.every((i) => !i.is_dir);

  return (
    <>
      {selectedItems.length > 0 && (
        <div className="flex flex-wrap items-center justify-between gap-2.5 px-3.5 py-2 border-t border-blue-200/80 dark:border-blue-900/60 bg-blue-50/75 dark:bg-blue-950/35">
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
          <div className="flex flex-wrap items-center gap-2">
            {canDirectDownload && (
              <>
                <button
                  type="button"
                  disabled={busyAction}
                  onClick={() => void handleDownloadDirect(selectedItems)}
                  className={btnGhostCls}
                >
                  <Download className="h-3.5 w-3.5 text-emerald-600 dark:text-emerald-400" />
                  {selectedItems.length === 1 ? '下载' : '直接下载'}
                </button>
                {isGdrive && (
                  <button
                    type="button"
                    disabled={busyAction}
                    onClick={() => void handleDownloadDirect(selectedItems, { direct: true })}
                    title="通过 302 跳转直连 Google CDN 下载，不消耗服务器流量"
                    className={btnGhostCls}
                  >
                    <ExternalLink className="h-3.5 w-3.5 text-blue-600 dark:text-sky-400" />
                    谷歌直链
                  </button>
                )}
              </>
            )}
            <DropdownMenu.Root>
              <DropdownMenu.Trigger asChild>
                <button type="button" disabled={busyAction} className={btnGhostCls}>
                  <Archive className="h-3.5 w-3.5 text-blue-600 dark:text-sky-400" />
                  打包下载
                  <ChevronDown className="h-3 w-3 opacity-70" />
                </button>
              </DropdownMenu.Trigger>
              <DropdownMenu.Portal>
                <DropdownMenu.Content
                  side="top"
                  align="end"
                  sideOffset={6}
                  className="z-[95] w-56 rounded-xl border border-border-subtle surface-elevated shadow-popover p-1.5 text-xs text-ink-primary"
                >
                  <div className="px-2.5 py-1 text-[10.5px] font-semibold text-ink-muted">
                    选择压缩打包格式（{selectedItems.length} 项）
                  </div>
                  {FM_ARCHIVE_FORMATS.map((fmt) => (
                    <DropdownMenu.Item
                      key={fmt.value}
                      onSelect={() => void handleDownloadArchive(selectedItems, fmt.value)}
                      className="flex flex-col gap-0.5 rounded-lg px-2.5 py-1.5 cursor-pointer hover:bg-surface-subtle focus:bg-surface-subtle focus:outline-none"
                    >
                      <div className="flex items-center justify-between gap-2 font-medium">
                        <span>{fmt.label}</span>
                        <code className="text-[10px] text-ink-muted">{fmt.ext}</code>
                      </div>
                      <span className="text-[10.5px] text-ink-muted">{fmt.hint}</span>
                    </DropdownMenu.Item>
                  ))}
                </DropdownMenu.Content>
              </DropdownMenu.Portal>
            </DropdownMenu.Root>
            {isGdrive && (
              <button type="button" onClick={() => setShowSyncModal(true)} className={btnGhostCls}>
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

      <div className="flex items-center justify-between gap-2 px-3.5 py-1.5 border-t border-border-subtle bg-surface-subtle/50 text-[11px] text-ink-muted">
        <span className="truncate">
          共 {entryCounts.total} 项（文件夹 {entryCounts.folders}，文件 {entryCounts.files}）
          {!compact && ' · Ctrl/Shift 多选 · 双击打开 · 右键菜单 · 支持拖拽'}
        </span>
        <span
          className="font-mono truncate max-w-[45%] shrink-0"
          title={listing?.current_path || ''}
        >
          {listing?.current_path || '-'}
        </span>
      </div>
    </>
  );
}
