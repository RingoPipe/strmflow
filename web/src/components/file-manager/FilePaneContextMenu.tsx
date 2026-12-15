import { useEffect, useRef, type ReactNode } from 'react';
import * as DropdownMenu from '@radix-ui/react-dropdown-menu';
import {
  Archive,
  ArrowLeftRight,
  CheckSquare,
  ChevronRight,
  ClipboardCopy,
  Copy,
  Download,
  Edit3,
  Eye,
  ExternalLink,
  FolderOpen,
  FolderPlus,
  FolderSync,
  GitCompare,
  Link2,
  MoveRight,
  Radio,
  RefreshCw,
  Trash2,
  Wand2,
  Wrench,
} from 'lucide-react';
import { FM_ARCHIVE_FORMATS } from '../../api/filemanager';
import type { ContextMenuState } from './fileManagerTypes';
import type { FilePaneController } from './hooks/useFilePaneState';

interface FilePaneContextMenuProps {
  ctrl: FilePaneController;
}

const defaultItemCls =
  'w-full flex items-center gap-2 px-3 py-1.5 cursor-pointer hover:bg-slate-100 dark:hover:bg-zinc-800 focus:bg-slate-100 dark:focus:bg-zinc-800 data-[highlighted]:bg-slate-100 dark:data-[highlighted]:bg-zinc-800 focus-visible:outline-offset-[-2px] text-left';

const defaultItemBetweenCls =
  'w-full flex items-center justify-between gap-2 px-3 py-1.5 cursor-pointer hover:bg-slate-100 dark:hover:bg-zinc-800 focus:bg-slate-100 dark:focus:bg-zinc-800 data-[highlighted]:bg-slate-100 dark:data-[highlighted]:bg-zinc-800 focus-visible:outline-offset-[-2px] text-left';

const separatorCls = 'my-1 border-t border-slate-100 dark:border-zinc-800';

function MenuItem({
  onSelect,
  className,
  children,
}: {
  onSelect: () => void;
  className: string;
  children: ReactNode;
}) {
  return (
    <DropdownMenu.Item onSelect={onSelect} className={className}>
      {children}
    </DropdownMenu.Item>
  );
}

export function FilePaneContextMenu({ ctrl }: FilePaneContextMenuProps) {
  const {
    ctxMenu,
    ctxMenuRef: menuRef,
    selectedItems,
    selectedIds,
    displayedEntries,
    readOnly,
    isGdrive,
    canTransferToPeer,
    peerLocation,
    closeContextMenu: onClose,
    handleOpenEntry,
    setShowSyncModal,
    setTransferAction,
    handleTransferSelectedTo,
    handleStartRename,
    setShowBatchRename,
    handleNotifyRefresh,
    handleCopyPath,
    handleDelete,
    handleDownloadDirect,
    handleCopyDirectLink,
    handleDownloadArchive,
    refreshCurrent,
    setMkdirName,
    setShowMkdir,
    toggleSelectAll,
    setShowCompareStrm,
    setShowLocalOrganize,
  } = ctrl;
  const selectedCount = selectedIds.size;
  const displayedCount = displayedEntries.length;

  const lastMenuRef = useRef<ContextMenuState | null>(null);
  if (ctxMenu) {
    lastMenuRef.current = ctxMenu;
  }
  const activeMenu = ctxMenu ?? lastMenuRef.current;

  useEffect(() => {
    if (!ctxMenu) return;
    const firstItem = menuRef.current?.querySelector<HTMLElement>(
      '[role="menuitem"]:not([data-disabled])'
    );
    (firstItem ?? menuRef.current)?.focus();
  }, [ctxMenu, menuRef]);

  if (!activeMenu) return null;

  return (
    <DropdownMenu.Root
      open={Boolean(ctxMenu)}
      modal={false}
      onOpenChange={(nextOpen) => {
        if (!nextOpen && ctxMenu) {
          onClose(false);
        }
      }}
    >
      <DropdownMenu.Trigger asChild>
        <span
          aria-hidden="true"
          style={{
            position: 'fixed',
            left: activeMenu.x,
            top: activeMenu.y,
            width: 1,
            height: 1,
            pointerEvents: 'none',
          }}
        />
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content
          ref={menuRef}
          side="bottom"
          align="start"
          sideOffset={0}
          collisionPadding={8}
          loop
          aria-label={activeMenu.kind === 'item' ? '文件操作菜单' : '目录操作菜单'}
          aria-labelledby={undefined}
          onFocus={(e) => {
            if (e.target === e.currentTarget) {
              const firstItem = e.currentTarget.querySelector<HTMLElement>(
                '[role="menuitem"]:not([data-disabled])'
              );
              firstItem?.focus();
            }
          }}
          onCloseAutoFocus={(e) => {
            e.preventDefault();
          }}
          onEscapeKeyDown={(e) => {
            e.preventDefault();
            e.stopPropagation();
            onClose(true);
          }}
          onPointerDownOutside={(e) => {
            const target = e.target as HTMLElement | null;
            if (target?.closest('[data-ctx-menu-trigger="true"]')) {
              e.preventDefault();
              return;
            }
            onClose(false);
          }}
          onKeyDown={(e) => {
            if (e.key === 'Tab') {
              onClose(false);
            }
          }}
          className="z-[90] w-52 rounded-xl border border-slate-200/90 dark:border-zinc-700/90 surface-elevated shadow-popover py-1.5 text-xs text-slate-700 dark:text-zinc-200 select-none focus:outline-none data-[state=open]:animate-popover-in data-[state=closed]:animate-popover-out"
        >
          {activeMenu.kind === 'item' && activeMenu.targetEntry ? (
            <>
              {selectedItems.length <= 1 && (
                <MenuItem
                  onSelect={() => {
                    const entry = activeMenu.targetEntry!;
                    onClose(false);
                    handleOpenEntry(entry);
                  }}
                  className="w-full flex items-center gap-2 px-3 py-1.5 cursor-pointer hover:bg-blue-50 dark:hover:bg-blue-950/50 hover:text-blue-600 dark:hover:text-blue-400 focus:bg-blue-50 dark:focus:bg-blue-950/50 focus:text-blue-600 dark:focus:text-blue-400 data-[highlighted]:bg-blue-50 dark:data-[highlighted]:bg-blue-950/50 data-[highlighted]:text-blue-600 dark:data-[highlighted]:text-blue-400 focus-visible:outline-offset-[-2px] text-left"
                >
                  {activeMenu.targetEntry.is_dir ? (
                    <>
                      <FolderOpen className="h-3.5 w-3.5" aria-hidden="true" /> 打开文件夹
                    </>
                  ) : (
                    <>
                      <Eye className="h-3.5 w-3.5" aria-hidden="true" /> 预览 / 编辑
                    </>
                  )}
                </MenuItem>
              )}

              {selectedItems.length > 1 && (
                <div className="px-3 py-1 text-[11px] font-semibold text-ink-info">
                  已选 {selectedItems.length} 项批量操作
                </div>
              )}

              {(() => {
                const targets = selectedItems.length > 0 ? selectedItems : [activeMenu.targetEntry];
                const canDirect = targets.length <= 5 && targets.every((item) => !item.is_dir);
                return (
                  <>
                    {canDirect && (
                      <>
                        <MenuItem
                          onSelect={() => {
                            onClose(false);
                            void handleDownloadDirect(targets);
                          }}
                          className={defaultItemCls}
                        >
                          <Download
                            className="h-3.5 w-3.5 text-emerald-600 dark:text-emerald-400"
                            aria-hidden="true"
                          />
                          {targets.length === 1 ? '下载文件' : `直接下载 (${targets.length} 个)`}
                        </MenuItem>
                        {isGdrive && (
                          <MenuItem
                            onSelect={() => {
                              onClose(false);
                              void handleDownloadDirect(targets, { direct: true });
                            }}
                            className={defaultItemCls}
                          >
                            <ExternalLink
                              className="h-3.5 w-3.5 text-blue-600 dark:text-sky-400"
                              aria-hidden="true"
                            />
                            {targets.length === 1
                              ? '谷歌直链下载（省流量）'
                              : `谷歌直链下载 (${targets.length} 个)`}
                          </MenuItem>
                        )}
                        {isGdrive && targets.length === 1 && (
                          <MenuItem
                            onSelect={() => {
                              onClose(false);
                              void handleCopyDirectLink(targets[0]);
                            }}
                            className={defaultItemCls}
                          >
                            <Link2 className="h-3.5 w-3.5 text-ink-info" aria-hidden="true" />
                            复制谷歌直链（约 40 分钟）
                          </MenuItem>
                        )}
                      </>
                    )}
                    <DropdownMenu.Sub>
                      <DropdownMenu.SubTrigger className={defaultItemBetweenCls}>
                        <span className="inline-flex items-center gap-2">
                          <Archive
                            className="h-3.5 w-3.5 text-blue-600 dark:text-sky-400"
                            aria-hidden="true"
                          />
                          打包下载
                        </span>
                        <ChevronRight className="h-3.5 w-3.5 opacity-60" aria-hidden="true" />
                      </DropdownMenu.SubTrigger>
                      <DropdownMenu.Portal>
                        <DropdownMenu.SubContent
                          sideOffset={4}
                          className="z-[95] w-52 rounded-xl border border-border-subtle surface-elevated shadow-popover py-1.5 text-xs text-ink-primary"
                        >
                          {FM_ARCHIVE_FORMATS.map((fmt) => (
                            <DropdownMenu.Item
                              key={fmt.value}
                              onSelect={() => {
                                onClose(false);
                                void handleDownloadArchive(targets, fmt.value);
                              }}
                              className={defaultItemBetweenCls}
                            >
                              <span>{fmt.label}</span>
                              <code className="text-[10px] text-ink-muted">{fmt.ext}</code>
                            </DropdownMenu.Item>
                          ))}
                        </DropdownMenu.SubContent>
                      </DropdownMenu.Portal>
                    </DropdownMenu.Sub>
                  </>
                );
              })()}

              {isGdrive && (
                <MenuItem
                  onSelect={() => {
                    onClose(false);
                    setShowSyncModal(true);
                  }}
                  className="w-full flex items-center gap-2 px-3 py-1.5 cursor-pointer hover:bg-emerald-50 dark:hover:bg-emerald-950/40 focus:bg-emerald-50 dark:focus:bg-emerald-950/40 data-[highlighted]:bg-emerald-50 dark:data-[highlighted]:bg-emerald-950/40 focus-visible:outline-offset-[-2px] text-emerald-700 dark:text-emerald-300 text-left font-medium"
                >
                  <FolderSync className="h-3.5 w-3.5" aria-hidden="true" /> 同步到本地...
                </MenuItem>
              )}

              <DropdownMenu.Separator className={separatorCls} />

              <MenuItem
                onSelect={() => {
                  onClose(false);
                  setTransferAction('copy');
                }}
                className={defaultItemCls}
              >
                <Copy className="h-3.5 w-3.5" aria-hidden="true" /> 复制到...
              </MenuItem>
              {!readOnly && (
                <MenuItem
                  onSelect={() => {
                    onClose(false);
                    setTransferAction('move');
                  }}
                  className={defaultItemCls}
                >
                  <MoveRight className="h-3.5 w-3.5" aria-hidden="true" /> 移动到...
                </MenuItem>
              )}

              {canTransferToPeer && peerLocation && (
                <>
                  <MenuItem
                    onSelect={() => {
                      onClose(true);
                      void handleTransferSelectedTo('copy', {
                        medium: peerLocation.medium,
                        drive_id: peerLocation.driveId,
                        path: peerLocation.path,
                        folder_id: peerLocation.folderId,
                      });
                    }}
                    className={defaultItemCls}
                  >
                    <ArrowLeftRight className="h-3.5 w-3.5 text-emerald-600" aria-hidden="true" />{' '}
                    复制到对侧栏
                  </MenuItem>
                  {!readOnly && (
                    <MenuItem
                      onSelect={() => {
                        onClose(true);
                        void handleTransferSelectedTo('move', {
                          medium: peerLocation.medium,
                          drive_id: peerLocation.driveId,
                          path: peerLocation.path,
                          folder_id: peerLocation.folderId,
                        });
                      }}
                      className={defaultItemCls}
                    >
                      <MoveRight className="h-3.5 w-3.5 text-indigo-600" aria-hidden="true" />{' '}
                      移动到对侧栏
                    </MenuItem>
                  )}
                </>
              )}

              {!readOnly && (
                <>
                  <DropdownMenu.Separator className={separatorCls} />
                  {selectedItems.length <= 1 && (
                    <MenuItem
                      onSelect={() => {
                        const entry = activeMenu.targetEntry!;
                        onClose(false);
                        handleStartRename(entry);
                      }}
                      className={defaultItemBetweenCls}
                    >
                      <span className="flex items-center gap-2">
                        <Edit3 className="h-3.5 w-3.5" aria-hidden="true" /> 重命名
                      </span>
                      <span className="text-[10px] text-ink-muted">F2</span>
                    </MenuItem>
                  )}
                  <MenuItem
                    onSelect={() => {
                      onClose(false);
                      setShowBatchRename(true);
                    }}
                    className={defaultItemCls}
                  >
                    <Wand2
                      className="h-3.5 w-3.5 text-blue-600 dark:text-blue-400"
                      aria-hidden="true"
                    />{' '}
                    智能批量重命名...
                  </MenuItem>
                </>
              )}

              <DropdownMenu.Separator className={separatorCls} />

              {isGdrive ? (
                <MenuItem
                  onSelect={() => {
                    const paths = selectedItems.map((i) => i.path);
                    onClose(true);
                    void handleNotifyRefresh(true, false, paths);
                  }}
                  className={defaultItemCls}
                >
                  <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" /> 刷 Rclone 缓存
                </MenuItem>
              ) : (
                <MenuItem
                  onSelect={() => {
                    const paths = selectedItems.map((i) => i.path);
                    onClose(true);
                    void handleNotifyRefresh(false, true, paths);
                  }}
                  className={defaultItemCls}
                >
                  <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" /> 刷 Emby 媒体库
                </MenuItem>
              )}

              <MenuItem
                onSelect={() => {
                  const p = activeMenu.targetEntry!.path;
                  onClose(true);
                  void handleCopyPath(p);
                }}
                className={defaultItemCls}
              >
                <ClipboardCopy className="h-3.5 w-3.5" aria-hidden="true" /> 复制路径
              </MenuItem>

              {!readOnly && (
                <>
                  <DropdownMenu.Separator className={separatorCls} />
                  <MenuItem
                    onSelect={() => {
                      const batch = [...selectedItems];
                      onClose(false);
                      void handleDelete(batch);
                    }}
                    className="w-full flex items-center justify-between gap-2 px-3 py-1.5 cursor-pointer hover:bg-surface-danger focus:bg-surface-danger data-[highlighted]:bg-surface-danger focus-visible:outline-focus-ring-danger focus-visible:outline-offset-[-2px] text-ink-danger text-left"
                  >
                    <span className="flex items-center gap-2">
                      <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />{' '}
                      {isGdrive ? '移入回收站' : '删除'}
                    </span>
                    <span className="text-[10px] opacity-70">Del</span>
                  </MenuItem>
                </>
              )}
            </>
          ) : (
            /* Blank area context menu */
            <>
              <MenuItem
                onSelect={() => {
                  onClose(true);
                  void refreshCurrent(false);
                }}
                className={defaultItemCls}
              >
                <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" /> 刷新列表
              </MenuItem>
              {isGdrive && (
                <MenuItem
                  onSelect={() => {
                    onClose(true);
                    void refreshCurrent(true);
                  }}
                  className={defaultItemCls}
                >
                  <Radio className="h-3.5 w-3.5 text-blue-500" aria-hidden="true" /> 实时刷新 (API)
                </MenuItem>
              )}
              {!readOnly && (
                <MenuItem
                  onSelect={() => {
                    onClose(false);
                    setMkdirName('');
                    setShowMkdir(true);
                  }}
                  className={defaultItemCls}
                >
                  <FolderPlus className="h-3.5 w-3.5" aria-hidden="true" /> 新建文件夹
                </MenuItem>
              )}
              <DropdownMenu.Separator className={separatorCls} />
              <MenuItem
                onSelect={() => {
                  onClose(true);
                  toggleSelectAll();
                }}
                className={defaultItemBetweenCls}
              >
                <span className="flex items-center gap-2">
                  <CheckSquare className="h-3.5 w-3.5" aria-hidden="true" />
                  {selectedCount === displayedCount && displayedCount > 0
                    ? '取消全选'
                    : '全选当前列表'}
                </span>
                <span className="text-[10px] text-ink-muted">Ctrl+A</span>
              </MenuItem>
              <DropdownMenu.Separator className={separatorCls} />
              {isGdrive ? (
                <MenuItem
                  onSelect={() => {
                    onClose(false);
                    setShowCompareStrm(true);
                  }}
                  className={defaultItemCls}
                >
                  <GitCompare className="h-3.5 w-3.5 text-emerald-600" aria-hidden="true" />{' '}
                  对照本地 STRM
                </MenuItem>
              ) : (
                <MenuItem
                  onSelect={() => {
                    onClose(false);
                    setShowLocalOrganize(true);
                  }}
                  className={defaultItemCls}
                >
                  <Wrench className="h-3.5 w-3.5 text-amber-600" aria-hidden="true" /> 本地目录整理
                </MenuItem>
              )}
            </>
          )}
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}
