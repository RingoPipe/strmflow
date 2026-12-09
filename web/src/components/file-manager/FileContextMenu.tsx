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
import type { FilePaneController } from './useFilePane';

export function FileContextMenu({ ctrl }: { ctrl: FilePaneController }) {
  const {
    peerLocation,
    activeMedium,
    listing,
    ctxMenu,
    setCtxMenu,
    ctxMenuRef,
    setShowMkdir,
    setMkdirName,
    setRenameTarget,
    setRenameDraft,
    setPreviewTarget,
    setShowBatchRename,
    setTransferAction,
    setShowSyncModal,
    setShowCompareStrm,
    setShowLocalOrganize,
    selectedIds,
    displayedEntries,
    selectedItems,
    toggleSelectAll,
    readOnly,
    isGdrive,
    refreshCurrent,
    handleOpenEntry,
    handleDelete,
    handleTransferSelectedTo,
    handleNotifyRefresh,
    handleCopyPath,
    canTransferToPeer,
  } = ctrl;

  if (!ctxMenu) return null;

  return (
    <>
      {/* Portal Right-Click Context Menu */}
      {ctxMenu &&
        createPortal(
          <div
            ref={ctxMenuRef}
            style={{ left: ctxMenu.x, top: ctxMenu.y }}
            className="fixed z-[90] w-52 rounded-xl border border-slate-200/90 dark:border-zinc-700/90 surface-elevated shadow-popover py-1.5 text-xs text-slate-700 dark:text-zinc-200 select-none animate-popover-in"
          >
            {ctxMenu.kind === 'item' && ctxMenu.targetEntry ? (
              <>
                {selectedItems.length <= 1 && (
                  <button
                    type="button"
                    onClick={() => {
                      const entry = ctxMenu.targetEntry!;
                      setCtxMenu(null);
                      handleOpenEntry(entry);
                    }}
                    className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-blue-50 dark:hover:bg-blue-950/50 hover:text-blue-600 dark:hover:text-blue-400 text-left"
                  >
                    {ctxMenu.targetEntry.is_dir ? (
                      <>
                        <FolderOpen className="h-3.5 w-3.5" /> 打开文件夹
                      </>
                    ) : (
                      <>
                        <Eye className="h-3.5 w-3.5" /> 预览 / 编辑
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
                    onClick={() => {
                      setCtxMenu(null);
                      setShowSyncModal(true);
                    }}
                    className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-emerald-50 dark:hover:bg-emerald-950/40 text-emerald-700 dark:text-emerald-300 text-left font-medium"
                  >
                    <FolderSync className="h-3.5 w-3.5" /> 同步到本地...
                  </button>
                )}

                <div className="my-1 border-t border-slate-100 dark:border-zinc-800" />

                <button
                  type="button"
                  onClick={() => {
                    setCtxMenu(null);
                    setTransferAction('copy');
                  }}
                  className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left"
                >
                  <Copy className="h-3.5 w-3.5" /> 复制到...
                </button>
                {!readOnly && (
                  <button
                    type="button"
                    onClick={() => {
                      setCtxMenu(null);
                      setTransferAction('move');
                    }}
                    className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left"
                  >
                    <MoveRight className="h-3.5 w-3.5" /> 移动到...
                  </button>
                )}

                {canTransferToPeer && peerLocation && (
                  <>
                    <button
                      type="button"
                      onClick={() => {
                        setCtxMenu(null);
                        void handleTransferSelectedTo('copy', {
                          medium: peerLocation.medium,
                          drive_id: peerLocation.driveId,
                          path: peerLocation.path,
                          folder_id: peerLocation.folderId,
                        });
                      }}
                      className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left"
                    >
                      <ArrowLeftRight className="h-3.5 w-3.5 text-emerald-600" /> 复制到对侧栏
                    </button>
                    {!readOnly && (
                      <button
                        type="button"
                        onClick={() => {
                          setCtxMenu(null);
                          void handleTransferSelectedTo('move', {
                            medium: peerLocation.medium,
                            drive_id: peerLocation.driveId,
                            path: peerLocation.path,
                            folder_id: peerLocation.folderId,
                          });
                        }}
                        className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left"
                      >
                        <MoveRight className="h-3.5 w-3.5 text-indigo-600" /> 移动到对侧栏
                      </button>
                    )}
                  </>
                )}

                {!readOnly && (
                  <>
                    <div className="my-1 border-t border-slate-100 dark:border-zinc-800" />
                    {selectedItems.length <= 1 && (
                      <button
                        type="button"
                        onClick={() => {
                          const entry = ctxMenu.targetEntry!;
                          setCtxMenu(null);
                          setRenameTarget(entry);
                          setRenameDraft(entry.name);
                        }}
                        className="w-full flex items-center justify-between gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left"
                      >
                        <span className="flex items-center gap-2">
                          <Edit3 className="h-3.5 w-3.5" /> 重命名
                        </span>
                        <span className="text-[10px] text-slate-400">F2</span>
                      </button>
                    )}
                    <button
                      type="button"
                      onClick={() => {
                        setCtxMenu(null);
                        setShowBatchRename(true);
                      }}
                      className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left"
                    >
                      <Wand2 className="h-3.5 w-3.5 text-blue-600 dark:text-blue-400" /> 智能批量重命名...
                    </button>
                  </>
                )}

                <div className="my-1 border-t border-slate-100 dark:border-zinc-800" />

                {isGdrive ? (
                  <button
                    type="button"
                    onClick={() => {
                      const paths = selectedItems.map((i) => i.path);
                      setCtxMenu(null);
                      void handleNotifyRefresh(true, false, paths);
                    }}
                    className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left"
                  >
                    <RefreshCw className="h-3.5 w-3.5" /> 刷 Rclone 缓存
                  </button>
                ) : (
                  <button
                    type="button"
                    onClick={() => {
                      const paths = selectedItems.map((i) => i.path);
                      setCtxMenu(null);
                      void handleNotifyRefresh(false, true, paths);
                    }}
                    className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left"
                  >
                    <RefreshCw className="h-3.5 w-3.5" /> 刷 Emby 媒体库
                  </button>
                )}

                <button
                  type="button"
                  onClick={() => {
                    const p = ctxMenu.targetEntry!.path;
                    setCtxMenu(null);
                    void handleCopyPath(p);
                  }}
                  className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left"
                >
                  <ClipboardCopy className="h-3.5 w-3.5" /> 复制路径
                </button>

                {!readOnly && (
                  <>
                    <div className="my-1 border-t border-slate-100 dark:border-zinc-800" />
                    <button
                      type="button"
                      onClick={() => {
                        const batch = [...selectedItems];
                        setCtxMenu(null);
                        void handleDelete(batch);
                      }}
                      className="w-full flex items-center justify-between gap-2 px-3 py-1.5 hover:bg-red-50 dark:hover:bg-red-950/50 text-red-600 dark:text-red-400 text-left"
                    >
                      <span className="flex items-center gap-2">
                        <Trash2 className="h-3.5 w-3.5" /> {isGdrive ? '移入回收站' : '删除'}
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
                  onClick={() => {
                    setCtxMenu(null);
                    void refreshCurrent(false);
                  }}
                  className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left"
                >
                  <RefreshCw className="h-3.5 w-3.5" /> 刷新列表
                </button>
                {isGdrive && (
                  <button
                    type="button"
                    onClick={() => {
                      setCtxMenu(null);
                      void refreshCurrent(true);
                    }}
                    className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left"
                  >
                    <Radio className="h-3.5 w-3.5 text-blue-500" /> 实时刷新 (API)
                  </button>
                )}
                {!readOnly && (
                  <button
                    type="button"
                    onClick={() => {
                      setCtxMenu(null);
                      setMkdirName('');
                      setShowMkdir(true);
                    }}
                    className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left"
                  >
                    <FolderPlus className="h-3.5 w-3.5" /> 新建文件夹
                  </button>
                )}
                <div className="my-1 border-t border-slate-100 dark:border-zinc-800" />
                <button
                  type="button"
                  onClick={() => {
                    setCtxMenu(null);
                    toggleSelectAll();
                  }}
                  className="w-full flex items-center justify-between gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left"
                >
                  <span className="flex items-center gap-2">
                    <CheckSquare className="h-3.5 w-3.5" />
                    {selectedIds.size === displayedEntries.length && displayedEntries.length > 0
                      ? '取消全选'
                      : '全选当前列表'}
                  </span>
                  <span className="text-[10px] text-slate-400">Ctrl+A</span>
                </button>
                <div className="my-1 border-t border-slate-100 dark:border-zinc-800" />
                {isGdrive ? (
                  <button
                    type="button"
                    onClick={() => {
                      setCtxMenu(null);
                      setShowCompareStrm(true);
                    }}
                    className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left"
                  >
                    <GitCompare className="h-3.5 w-3.5 text-emerald-600" /> 对照本地 STRM
                  </button>
                ) : (
                  <button
                    type="button"
                    onClick={() => {
                      setCtxMenu(null);
                      setShowLocalOrganize(true);
                    }}
                    className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left"
                  >
                    <Wrench className="h-3.5 w-3.5 text-amber-600" /> 本地目录整理
                  </button>
                )}
              </>
            )}
          </div>,
          document.body
        )}

    </>
  );
}
