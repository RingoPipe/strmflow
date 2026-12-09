import type { KeyboardEvent, RefObject } from 'react';
import { createPortal } from 'react-dom';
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
import type { ContextMenuState, PaneLocation } from './fileManagerTypes';

export interface FilePaneContextMenuProps {
  ctxMenu: ContextMenuState | null;
  menuRef: RefObject<HTMLDivElement>;
  selectedItems: FmEntry[];
  selectedCount: number;
  displayedCount: number;
  readOnly: boolean;
  isGdrive: boolean;
  canTransferToPeer: boolean;
  peerLocation: PaneLocation | null;
  onClose: (restoreFocus?: boolean) => void;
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

const defaultItemCls =
  'w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 focus:bg-slate-100 dark:focus:bg-zinc-800 focus:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-blue-500 text-left';

const defaultItemBetweenCls =
  'w-full flex items-center justify-between gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 focus:bg-slate-100 dark:focus:bg-zinc-800 focus:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-blue-500 text-left';

export function FilePaneContextMenu({
  ctxMenu,
  menuRef,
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
  if (!ctxMenu) return null;

  const handleMenuKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      e.nativeEvent.stopPropagation();
      onClose(true);
      return;
    }

    if (e.key === 'Tab') {
      onClose(false);
      return;
    }

    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp' && e.key !== 'Home' && e.key !== 'End') {
      return;
    }

    const items = Array.from(
      e.currentTarget.querySelectorAll<HTMLElement>('[role="menuitem"]:not([disabled])')
    );
    if (items.length === 0) return;

    e.preventDefault();
    const currentIdx = items.indexOf(document.activeElement as HTMLElement);

    if (e.key === 'Home') {
      items[0].focus();
    } else if (e.key === 'End') {
      items[items.length - 1].focus();
    } else if (e.key === 'ArrowDown') {
      const nextIdx = currentIdx < 0 ? 0 : (currentIdx + 1) % items.length;
      items[nextIdx].focus();
    } else if (e.key === 'ArrowUp') {
      const prevIdx =
        currentIdx < 0 ? items.length - 1 : (currentIdx - 1 + items.length) % items.length;
      items[prevIdx].focus();
    }
  };

  return createPortal(
    <div
      ref={menuRef}
      role="menu"
      aria-label={ctxMenu.kind === 'item' ? '文件操作菜单' : '目录操作菜单'}
      onKeyDown={handleMenuKeyDown}
      style={{ left: ctxMenu.x, top: ctxMenu.y }}
      className="fixed z-[90] w-52 rounded-xl border border-slate-200/90 dark:border-zinc-700/90 surface-elevated shadow-popover py-1.5 text-xs text-slate-700 dark:text-zinc-200 select-none animate-popover-in"
    >
      {ctxMenu.kind === 'item' && ctxMenu.targetEntry ? (
        <>
          {selectedItems.length <= 1 && (
            <button
              type="button"
              role="menuitem"
              tabIndex={-1}
              onClick={() => {
                const entry = ctxMenu.targetEntry!;
                onClose(false);
                onOpenEntry(entry);
              }}
              className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-blue-50 dark:hover:bg-blue-950/50 hover:text-blue-600 dark:hover:text-blue-400 focus:bg-blue-50 dark:focus:bg-blue-950/50 focus:text-blue-600 dark:focus:text-blue-400 focus:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-blue-500 text-left"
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
              tabIndex={-1}
              onClick={() => {
                onClose(false);
                onOpenSyncModal();
              }}
              className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-emerald-50 dark:hover:bg-emerald-950/40 focus:bg-emerald-50 dark:focus:bg-emerald-950/40 focus:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-emerald-500 text-emerald-700 dark:text-emerald-300 text-left font-medium"
            >
              <FolderSync className="h-3.5 w-3.5" aria-hidden="true" /> 同步到本地...
            </button>
          )}

          <div role="separator" className="my-1 border-t border-slate-100 dark:border-zinc-800" />

          <button
            type="button"
            role="menuitem"
            tabIndex={-1}
            onClick={() => {
              onClose(false);
              onOpenTransferPicker('copy');
            }}
            className={defaultItemCls}
          >
            <Copy className="h-3.5 w-3.5" aria-hidden="true" /> 复制到...
          </button>
          {!readOnly && (
            <button
              type="button"
              role="menuitem"
              tabIndex={-1}
              onClick={() => {
                onClose(false);
                onOpenTransferPicker('move');
              }}
              className={defaultItemCls}
            >
              <MoveRight className="h-3.5 w-3.5" aria-hidden="true" /> 移动到...
            </button>
          )}

          {canTransferToPeer && peerLocation && (
            <>
              <button
                type="button"
                role="menuitem"
                tabIndex={-1}
                onClick={() => {
                  onClose(true);
                  onTransferToPeer('copy', peerLocation);
                }}
                className={defaultItemCls}
              >
                <ArrowLeftRight className="h-3.5 w-3.5 text-emerald-600" aria-hidden="true" />{' '}
                复制到对侧栏
              </button>
              {!readOnly && (
                <button
                  type="button"
                  role="menuitem"
                  tabIndex={-1}
                  onClick={() => {
                    onClose(true);
                    onTransferToPeer('move', peerLocation);
                  }}
                  className={defaultItemCls}
                >
                  <MoveRight className="h-3.5 w-3.5 text-indigo-600" aria-hidden="true" />{' '}
                  移动到对侧栏
                </button>
              )}
            </>
          )}

          {!readOnly && (
            <>
              <div
                role="separator"
                className="my-1 border-t border-slate-100 dark:border-zinc-800"
              />
              {selectedItems.length <= 1 && (
                <button
                  type="button"
                  role="menuitem"
                  tabIndex={-1}
                  onClick={() => {
                    const entry = ctxMenu.targetEntry!;
                    onClose(false);
                    onStartRename(entry);
                  }}
                  className={defaultItemBetweenCls}
                >
                  <span className="flex items-center gap-2">
                    <Edit3 className="h-3.5 w-3.5" aria-hidden="true" /> 重命名
                  </span>
                  <span className="text-[10px] text-ink-muted">F2</span>
                </button>
              )}
              <button
                type="button"
                role="menuitem"
                tabIndex={-1}
                onClick={() => {
                  onClose(false);
                  onOpenBatchRename();
                }}
                className={defaultItemCls}
              >
                <Wand2
                  className="h-3.5 w-3.5 text-blue-600 dark:text-blue-400"
                  aria-hidden="true"
                />{' '}
                智能批量重命名...
              </button>
            </>
          )}

          <div role="separator" className="my-1 border-t border-slate-100 dark:border-zinc-800" />

          {isGdrive ? (
            <button
              type="button"
              role="menuitem"
              tabIndex={-1}
              onClick={() => {
                const paths = selectedItems.map((i) => i.path);
                onClose(true);
                onNotifyRefresh(true, false, paths);
              }}
              className={defaultItemCls}
            >
              <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" /> 刷 Rclone 缓存
            </button>
          ) : (
            <button
              type="button"
              role="menuitem"
              tabIndex={-1}
              onClick={() => {
                const paths = selectedItems.map((i) => i.path);
                onClose(true);
                onNotifyRefresh(false, true, paths);
              }}
              className={defaultItemCls}
            >
              <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" /> 刷 Emby 媒体库
            </button>
          )}

          <button
            type="button"
            role="menuitem"
            tabIndex={-1}
            onClick={() => {
              const p = ctxMenu.targetEntry!.path;
              onClose(true);
              onCopyPath(p);
            }}
            className={defaultItemCls}
          >
            <ClipboardCopy className="h-3.5 w-3.5" aria-hidden="true" /> 复制路径
          </button>

          {!readOnly && (
            <>
              <div
                role="separator"
                className="my-1 border-t border-slate-100 dark:border-zinc-800"
              />
              <button
                type="button"
                role="menuitem"
                tabIndex={-1}
                onClick={() => {
                  const batch = [...selectedItems];
                  onClose(false);
                  onDelete(batch);
                }}
                className="w-full flex items-center justify-between gap-2 px-3 py-1.5 hover:bg-red-50 dark:hover:bg-red-950/50 focus:bg-red-50 dark:focus:bg-red-950/50 focus:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-red-500 text-red-600 dark:text-red-400 text-left"
              >
                <span className="flex items-center gap-2">
                  <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />{' '}
                  {isGdrive ? '移入回收站' : '删除'}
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
            tabIndex={-1}
            onClick={() => {
              onClose(true);
              onRefresh(false);
            }}
            className={defaultItemCls}
          >
            <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" /> 刷新列表
          </button>
          {isGdrive && (
            <button
              type="button"
              role="menuitem"
              tabIndex={-1}
              onClick={() => {
                onClose(true);
                onRefresh(true);
              }}
              className={defaultItemCls}
            >
              <Radio className="h-3.5 w-3.5 text-blue-500" aria-hidden="true" /> 实时刷新 (API)
            </button>
          )}
          {!readOnly && (
            <button
              type="button"
              role="menuitem"
              tabIndex={-1}
              onClick={() => {
                onClose(false);
                onOpenMkdir();
              }}
              className={defaultItemCls}
            >
              <FolderPlus className="h-3.5 w-3.5" aria-hidden="true" /> 新建文件夹
            </button>
          )}
          <div role="separator" className="my-1 border-t border-slate-100 dark:border-zinc-800" />
          <button
            type="button"
            role="menuitem"
            tabIndex={-1}
            onClick={() => {
              onClose(true);
              onToggleSelectAll();
            }}
            className={defaultItemBetweenCls}
          >
            <span className="flex items-center gap-2">
              <CheckSquare className="h-3.5 w-3.5" aria-hidden="true" />
              {selectedCount === displayedCount && displayedCount > 0 ? '取消全选' : '全选当前列表'}
            </span>
            <span className="text-[10px] text-ink-muted">Ctrl+A</span>
          </button>
          <div role="separator" className="my-1 border-t border-slate-100 dark:border-zinc-800" />
          {isGdrive ? (
            <button
              type="button"
              role="menuitem"
              tabIndex={-1}
              onClick={() => {
                onClose(false);
                onOpenCompareStrm();
              }}
              className={defaultItemCls}
            >
              <GitCompare className="h-3.5 w-3.5 text-emerald-600" aria-hidden="true" /> 对照本地
              STRM
            </button>
          ) : (
            <button
              type="button"
              role="menuitem"
              tabIndex={-1}
              onClick={() => {
                onClose(false);
                onOpenLocalOrganize();
              }}
              className={defaultItemCls}
            >
              <Wrench className="h-3.5 w-3.5 text-amber-600" aria-hidden="true" /> 本地目录整理
            </button>
          )}
        </>
      )}
    </div>,
    document.body
  );
}
