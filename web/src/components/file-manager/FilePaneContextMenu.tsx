import {
  ArrowLeftRight,
  CheckSquare,
  ClipboardCopy,
  Copy,
  Edit3,
  Eye,
  FolderOpen,
  FolderPlus,
  FolderSync,
  GitCompare,
  MoveRight,
  Radio,
  RefreshCw,
  Trash2,
  Wand2,
  Wrench,
} from 'lucide-react';
import type { FmEntry } from '../../types';
import { PopoverMenu } from '../UiPrimitives';
import type { ContextMenuState, PaneLocation } from './fileManagerTypes';

export interface FilePaneContextMenuProps {
  ctxMenu: ContextMenuState | null;
  selectedItems: FmEntry[];
  selectedCount: number;
  displayedCount: number;
  readOnly: boolean;
  isGdrive: boolean;
  canTransferToPeer: boolean;
  peerLocation: PaneLocation | null;
  onClose: () => void;
  // Item menu actions
  onOpenEntry: (entry: FmEntry) => void;
  onOpenSyncModal: () => void;
  onOpenTransferPicker: (action: 'copy' | 'move') => void;
  onTransferToPeer: (action: 'copy' | 'move', peer: PaneLocation) => void;
  onStartRename: (entry: FmEntry) => void;
  onOpenBatchRename: () => void;
  onNotifyRefresh: (refreshRclone: boolean, refreshEmby: boolean, paths: string[]) => void;
  onCopyPath: (path: string) => void;
  onDelete: (items: FmEntry[]) => void;
  // Blank menu actions
  onRefresh: (live: boolean) => void;
  onOpenMkdir: () => void;
  onToggleSelectAll: () => void;
  onOpenCompareStrm: () => void;
  onOpenLocalOrganize: () => void;
}

const menuItemFocusCls =
  'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-blue-500/50';

export function FilePaneContextMenu({
  ctxMenu,
  selectedItems,
  selectedCount,
  displayedCount,
  readOnly,
  isGdrive,
  canTransferToPeer,
  peerLocation,
  onClose,
  onOpenEntry,
  onOpenSyncModal,
  onOpenTransferPicker,
  onTransferToPeer,
  onStartRename,
  onOpenBatchRename,
  onNotifyRefresh,
  onCopyPath,
  onDelete,
  onRefresh,
  onOpenMkdir,
  onToggleSelectAll,
  onOpenCompareStrm,
  onOpenLocalOrganize,
}: FilePaneContextMenuProps) {
  return (
    <PopoverMenu
      open={Boolean(ctxMenu)}
      onClose={onClose}
      top={ctxMenu?.y ?? 0}
      left={ctxMenu?.x ?? 0}
      triggerEl={ctxMenu?.triggerEl}
      ariaLabel={
        ctxMenu?.kind === 'item' && ctxMenu.targetEntry
          ? `${ctxMenu.targetEntry.name} 操作菜单`
          : '目录操作菜单'
      }
      className="w-52 rounded-xl border border-slate-200/90 dark:border-zinc-700/90 surface-elevated shadow-popover py-1.5 text-xs text-slate-700 dark:text-zinc-200 select-none animate-popover-in"
    >
      {ctxMenu?.kind === 'item' && ctxMenu.targetEntry ? (
        <>
          {selectedItems.length <= 1 && (
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                const entry = ctxMenu.targetEntry!;
                onClose();
                onOpenEntry(entry);
              }}
              className={`w-full flex items-center gap-2 px-3 py-1.5 hover:bg-blue-50 dark:hover:bg-blue-950/50 hover:text-blue-600 dark:hover:text-blue-400 text-left ${menuItemFocusCls}`}
            >
              {ctxMenu.targetEntry.is_dir ? (
                <>
                  <FolderOpen className="h-3.5 w-3.5" aria-hidden="true" /> 打开文件夹
                </>
              ) : (
                <>
                  <Eye className="h-3.5 w-3.5" aria-hidden="true" /> 预览 / 编辑
                </>
              )}
            </button>
          )}

          {selectedItems.length > 1 && (
            <div className="px-3 py-1 text-[11px] font-semibold text-blue-600 dark:text-blue-400">
              已选 {selectedItems.length} 项批量操作
            </div>
          )}

          {isGdrive && (
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                onClose();
                onOpenSyncModal();
              }}
              className={`w-full flex items-center gap-2 px-3 py-1.5 hover:bg-emerald-50 dark:hover:bg-emerald-950/40 text-emerald-700 dark:text-emerald-300 text-left font-medium ${menuItemFocusCls}`}
            >
              <FolderSync className="h-3.5 w-3.5" aria-hidden="true" /> 同步到本地...
            </button>
          )}

          <div role="separator" className="my-1 border-t border-slate-100 dark:border-zinc-800" />

          <button
            type="button"
            role="menuitem"
            onClick={() => {
              onClose();
              onOpenTransferPicker('copy');
            }}
            className={`w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left ${menuItemFocusCls}`}
          >
            <Copy className="h-3.5 w-3.5" aria-hidden="true" /> 复制到...
          </button>
          {!readOnly && (
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                onClose();
                onOpenTransferPicker('move');
              }}
              className={`w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left ${menuItemFocusCls}`}
            >
              <MoveRight className="h-3.5 w-3.5" aria-hidden="true" /> 移动到...
            </button>
          )}

          {canTransferToPeer && peerLocation && (
            <>
              <button
                type="button"
                role="menuitem"
                onClick={() => {
                  onClose();
                  onTransferToPeer('copy', peerLocation);
                }}
                className={`w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left ${menuItemFocusCls}`}
              >
                <ArrowLeftRight className="h-3.5 w-3.5 text-emerald-600" aria-hidden="true" /> 复制到对侧栏
              </button>
              {!readOnly && (
                <button
                  type="button"
                  role="menuitem"
                  onClick={() => {
                    onClose();
                    onTransferToPeer('move', peerLocation);
                  }}
                  className={`w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left ${menuItemFocusCls}`}
                >
                  <MoveRight className="h-3.5 w-3.5 text-indigo-600" aria-hidden="true" /> 移动到对侧栏
                </button>
              )}
            </>
          )}

          {!readOnly && (
            <>
              <div role="separator" className="my-1 border-t border-slate-100 dark:border-zinc-800" />
              {selectedItems.length <= 1 && (
                <button
                  type="button"
                  role="menuitem"
                  onClick={() => {
                    const entry = ctxMenu.targetEntry!;
                    onClose();
                    onStartRename(entry);
                  }}
                  className={`w-full flex items-center justify-between gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left ${menuItemFocusCls}`}
                >
                  <span className="flex items-center gap-2">
                    <Edit3 className="h-3.5 w-3.5" aria-hidden="true" /> 重命名
                  </span>
                  <span className="text-[10px] text-slate-400">F2</span>
                </button>
              )}
              <button
                type="button"
                role="menuitem"
                onClick={() => {
                  onClose();
                  onOpenBatchRename();
                }}
                className={`w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left ${menuItemFocusCls}`}
              >
                <Wand2 className="h-3.5 w-3.5 text-blue-600 dark:text-blue-400" aria-hidden="true" /> 智能批量重命名...
              </button>
            </>
          )}

          <div role="separator" className="my-1 border-t border-slate-100 dark:border-zinc-800" />

          {isGdrive ? (
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                const paths = selectedItems.map((i) => i.path);
                onClose();
                onNotifyRefresh(true, false, paths);
              }}
              className={`w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left ${menuItemFocusCls}`}
            >
              <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" /> 刷 Rclone 缓存
            </button>
          ) : (
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                const paths = selectedItems.map((i) => i.path);
                onClose();
                onNotifyRefresh(false, true, paths);
              }}
              className={`w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left ${menuItemFocusCls}`}
            >
              <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" /> 刷 Emby 媒体库
            </button>
          )}

          <button
            type="button"
            role="menuitem"
            onClick={() => {
              const p = ctxMenu.targetEntry!.path;
              onClose();
              onCopyPath(p);
            }}
            className={`w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left ${menuItemFocusCls}`}
          >
            <ClipboardCopy className="h-3.5 w-3.5" aria-hidden="true" /> 复制路径
          </button>

          {!readOnly && (
            <>
              <div role="separator" className="my-1 border-t border-slate-100 dark:border-zinc-800" />
              <button
                type="button"
                role="menuitem"
                onClick={() => {
                  const batch = [...selectedItems];
                  onClose();
                  onDelete(batch);
                }}
                className={`w-full flex items-center justify-between gap-2 px-3 py-1.5 hover:bg-red-50 dark:hover:bg-red-950/50 text-red-600 dark:text-red-400 text-left ${menuItemFocusCls}`}
              >
                <span className="flex items-center gap-2">
                  <Trash2 className="h-3.5 w-3.5" aria-hidden="true" /> {isGdrive ? '移入回收站' : '删除'}
                </span>
                <span className="text-[10px] opacity-70">Del</span>
              </button>
            </>
          )}
        </>
      ) : (
        /* Blank area context menu */
        <>
          <button
            type="button"
            role="menuitem"
            onClick={() => {
              onClose();
              onRefresh(false);
            }}
            className={`w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left ${menuItemFocusCls}`}
          >
            <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" /> 刷新列表
          </button>
          {isGdrive && (
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                onClose();
                onRefresh(true);
              }}
              className={`w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left ${menuItemFocusCls}`}
            >
              <Radio className="h-3.5 w-3.5 text-blue-500" aria-hidden="true" /> 实时刷新 (API)
            </button>
          )}
          {!readOnly && (
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                onClose();
                onOpenMkdir();
              }}
              className={`w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left ${menuItemFocusCls}`}
            >
              <FolderPlus className="h-3.5 w-3.5" aria-hidden="true" /> 新建文件夹
            </button>
          )}
          <div role="separator" className="my-1 border-t border-slate-100 dark:border-zinc-800" />
          <button
            type="button"
            role="menuitem"
            onClick={() => {
              onClose();
              onToggleSelectAll();
            }}
            className={`w-full flex items-center justify-between gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left ${menuItemFocusCls}`}
          >
            <span className="flex items-center gap-2">
              <CheckSquare className="h-3.5 w-3.5" aria-hidden="true" />
              {selectedCount === displayedCount && displayedCount > 0
                ? '取消全选'
                : '全选当前列表'}
            </span>
            <span className="text-[10px] text-slate-400">Ctrl+A</span>
          </button>
          <div role="separator" className="my-1 border-t border-slate-100 dark:border-zinc-800" />
          {isGdrive ? (
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                onClose();
                onOpenCompareStrm();
              }}
              className={`w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left ${menuItemFocusCls}`}
            >
              <GitCompare className="h-3.5 w-3.5 text-emerald-600" aria-hidden="true" /> 对照本地 STRM
            </button>
          ) : (
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                onClose();
                onOpenLocalOrganize();
              }}
              className={`w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left ${menuItemFocusCls}`}
            >
              <Wrench className="h-3.5 w-3.5 text-amber-600" aria-hidden="true" /> 本地目录整理
            </button>
          )}
        </>
      )}
    </PopoverMenu>
  );
}
