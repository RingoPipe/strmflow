import { useEffect, useRef } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import {
  AlertCircle,
  ArrowDown,
  ArrowLeftRight,
  ArrowUp,
  ArrowUpDown,
  Copy,
  Edit3,
  Eye,
  FolderOpen,
  FolderPlus,
  FolderSync,
  Loader2,
  MoreVertical,
  MoveRight,
  RefreshCw,
  Trash2,
  Wand2,
} from 'lucide-react';
import { formatBytes } from './formatBytes';
import {
  Skeleton,
  btnDangerCls,
  btnGhostCls,
  btnPrimaryCls,
  btnSecondaryCls,
} from '../UiPrimitives';
import { EntryIcon, formatUnixTime } from './fileManagerTypes';
import type { FilePaneController } from './hooks/useFilePaneState';
import {
  DEFAULT_VIRTUAL_INITIAL_RECT,
  measureVirtualElement,
  observeVirtualElementRect,
} from '../../utils/virtualizer';

export function FilePaneTable({ ctrl }: { ctrl: FilePaneController }) {
  const {
    paneId,
    compact,
    peerLocation,
    dragPayload,
    anchorIdxRef,
    searchInput,
    activeMedium,
    isMissingRoot,
    initializingRoot,
    handleInitMissingRoot,
    onOpenAddRoot,
    refreshCurrent,
    listing,
    loading,
    error,
    selectedIds,
    setSelectedIds,
    globalResults,
    sortKey,
    sortAsc,
    setRenameTarget,
    setRenameDraft,
    setShowBatchRename,
    setTransferAction,
    setShowSyncModal,
    busyAction,
    displayedEntries,
    entryCounts,
    selectedItems,
    kindFilter,
    readOnly,
    isGdrive,
    toggleSort,
    toggleSelectAll,
    handleRowSelect,
    handleOpenEntry,
    handleDelete,
    handleTransferSelectedTo,
    ctxMenu,
    closeContextMenu,
    openRowContextMenu,
    openBlankContextMenu,
    openRowContextMenuFromElement,
    openBlankContextMenuFromElement,
    canTransferToPeer,
    dropHighlight,
    setDropHighlight,
    handleRowDragStart,
    handleRowDragEnd,
    handleDragOverTarget,
    handleDropOnTarget,
  } = ctrl;

  const scrollContainerRef = useRef<HTMLDivElement | null>(null);
  const colSpan = compact ? 4 : 5;

  const rowVirtualizer = useVirtualizer({
    count: displayedEntries.length,
    getScrollElement: () => scrollContainerRef.current,
    estimateSize: () => (globalResults ? 52 : 40),
    overscan: 10,
    initialRect: DEFAULT_VIRTUAL_INITIAL_RECT,
    observeElementRect: observeVirtualElementRect,
    measureElement: measureVirtualElement,
    getItemKey: (index) => displayedEntries[index]?.id ?? index,
  });

  useEffect(() => {
    const el = scrollContainerRef.current;
    if (el) {
      el.scrollTop = 0;
    }
  }, [listing?.current_path, listing?.current_id, sortKey, sortAsc, kindFilter, searchInput, globalResults]);

  const virtualItems = rowVirtualizer.getVirtualItems();
  const paddingTop = virtualItems.length > 0 ? virtualItems[0].start : 0;
  const paddingBottom =
    virtualItems.length > 0
      ? Math.max(0, rowVirtualizer.getTotalSize() - virtualItems[virtualItems.length - 1].end)
      : 0;

  return (
    <>
      {/* Main File Table (supports Blank-Area Right-Click & Cross-Pane Drop, zero layout-shift!) */}
      <div className="relative flex-1 min-w-0">
        {dropHighlight && (
          <div
            className={`pointer-events-none absolute top-0 inset-x-0 z-20 px-3.5 py-1.5 text-xs font-medium shadow-sm flex items-center justify-between gap-2 ${
              dropHighlight.forbidden
                ? 'bg-amber-500/95 text-white'
                : 'bg-blue-600/95 text-white'
            }`}
          >
            <span className="truncate">{dropHighlight.label}</span>
          </div>
        )}
        <div
          ref={scrollContainerRef}
          onContextMenu={openBlankContextMenu}
          onKeyDown={(e) => {
            if ((e.shiftKey && e.key === 'F10') || e.key === 'ContextMenu') {
              e.preventDefault();
              const trigger =
                e.target instanceof HTMLElement ? e.target : e.currentTarget;
              openBlankContextMenuFromElement(trigger);
            }
          }}
          onDragOver={(e) => {
            if (listing && dragPayload && dragPayload.srcPaneId !== paneId) {
              handleDragOverTarget(e, '__pane__', listing.current_path, listing.current_id);
            }
          }}
          onDragLeave={(e) => {
            if (!e.currentTarget.contains(e.relatedTarget as Node)) {
              setDropHighlight((cur) => (cur?.targetKey === '__pane__' ? null : cur));
            }
          }}
          onDrop={(e) => {
            if (listing && dragPayload && dragPayload.srcPaneId !== paneId) {
              handleDropOnTarget(e, listing.current_path, listing.current_id);
            }
          }}
          className="overflow-x-auto max-h-[62vh] min-h-[260px] overflow-y-auto select-none"
        >
        <table className="w-full table-fixed border-collapse text-left">
          <thead className="sticky top-0 z-10 bg-slate-50/95 dark:bg-zinc-900/95 border-b border-slate-200 dark:border-zinc-800">
            <tr className="text-[11px] font-semibold text-ink-muted">
              <th className="w-9 px-3 py-2.5">
                <input
                  type="checkbox"
                  aria-label="全选当前目录"
                  checked={displayedEntries.length > 0 && selectedIds.size === displayedEntries.length}
                  onChange={toggleSelectAll}
                  className="rounded border-slate-300 text-blue-600"
                />
              </th>
              <th className="w-auto px-2 py-1 lg:py-2.5">
                <button
                  type="button"
                  onClick={() => toggleSort('name')}
                  className="inline-flex items-center gap-1 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 hover:text-slate-800 dark:hover:text-zinc-200"
                >
                  名称
                  {sortKey === 'name' ? (
                    sortAsc ? (
                      <ArrowUp className="h-3 w-3" />
                    ) : (
                      <ArrowDown className="h-3 w-3" />
                    )
                  ) : (
                    <ArrowUpDown className="h-3 w-3 opacity-40" />
                  )}
                </button>
              </th>
              <th className="w-20 px-2 py-1 lg:py-2.5 text-right whitespace-nowrap">
                <button
                  type="button"
                  onClick={() => toggleSort('size')}
                  className="inline-flex items-center justify-end gap-1 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 hover:text-slate-800 dark:hover:text-zinc-200"
                >
                  大小
                  {sortKey === 'size' &&
                    (sortAsc ? <ArrowUp className="h-3 w-3" /> : <ArrowDown className="h-3 w-3" />)}
                </button>
              </th>
              {!compact && (
                <th className="w-36 px-2 py-1 lg:py-2.5 whitespace-nowrap">
                  <button
                    type="button"
                    onClick={() => toggleSort('modified_time')}
                    className="inline-flex items-center gap-1 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 hover:text-slate-800 dark:hover:text-zinc-200"
                  >
                    修改时间
                    {sortKey === 'modified_time' &&
                      (sortAsc ? <ArrowUp className="h-3 w-3" /> : <ArrowDown className="h-3 w-3" />)}
                  </button>
                </th>
              )}
              <th className="w-28 px-2.5 py-2.5 text-right whitespace-nowrap">操作</th>
            </tr>
          </thead>
          <tbody className="text-[13px]">
            {loading && displayedEntries.length === 0 ? (
              <>
                {[0, 1, 2, 3, 4].map((idx) => (
                  <tr key={`skel-${idx}`}>
                    <td className="px-3 py-2.5">
                      <Skeleton className="h-3.5 w-3.5 rounded" />
                    </td>
                    <td className="px-2 py-2.5">
                      <div className="flex items-center gap-2">
                        <Skeleton className="h-4 w-4 rounded shrink-0" />
                        <Skeleton className={`h-3.5 ${idx % 2 === 0 ? 'w-48' : 'w-36'}`} />
                      </div>
                    </td>
                    <td className="px-2 py-2.5">
                      <Skeleton className="h-3 w-12 ml-auto" />
                    </td>
                    {!compact && (
                      <td className="px-2 py-2.5">
                        <Skeleton className="h-3 w-24" />
                      </td>
                    )}
                    <td className="px-2.5 py-2.5">
                      <Skeleton className="h-5 w-14 ml-auto rounded-md" />
                    </td>
                  </tr>
                ))}
              </>
            ) : isMissingRoot && activeMedium ? (
              <tr>
                <td colSpan={compact ? 4 : 5} className="py-12 px-4 text-center">
                  <div className="mx-auto max-w-md space-y-3">
                    <div className="mx-auto flex h-10 w-10 items-center justify-center rounded-xl bg-amber-50 dark:bg-amber-950/50 border border-amber-200/80 dark:border-amber-800/60 text-amber-600 dark:text-amber-400">
                      <FolderPlus className="h-5 w-5" />
                    </div>
                    <div className="space-y-1">
                      <div className="text-sm font-semibold text-slate-800 dark:text-zinc-100">
                        本地目录尚未创建
                      </div>
                      <p className="text-xs text-ink-muted leading-relaxed">
                        当前根目录{' '}
                        <code className="rounded bg-slate-100 dark:bg-zinc-800 px-1.5 py-0.5 font-mono text-[11px] text-slate-700 dark:text-zinc-200">
                          {activeMedium.root_path}
                        </code>{' '}
                        在磁盘上不存在。您可以立即初始化该目录，或选择添加其他本地目录。
                      </p>
                    </div>
                    <div className="flex flex-wrap items-center justify-center gap-2 pt-1">
                      <button
                        type="button"
                        disabled={initializingRoot}
                        onClick={() => void handleInitMissingRoot()}
                        className={`${btnPrimaryCls} h-8 text-xs`}
                      >
                        {initializingRoot ? (
                          <Loader2 className="h-3.5 w-3.5 animate-spin" />
                        ) : (
                          <FolderPlus className="h-3.5 w-3.5" />
                        )}
                        {initializingRoot ? '正在创建...' : '初始化并创建目录'}
                      </button>
                      {onOpenAddRoot && (
                        <button
                          type="button"
                          onClick={onOpenAddRoot}
                          className={`${btnSecondaryCls} h-8 text-xs`}
                        >
                          选择其他本地目录
                        </button>
                      )}
                    </div>
                  </div>
                </td>
              </tr>
            ) : error && displayedEntries.length === 0 ? (
              <tr>
                <td colSpan={compact ? 4 : 5} className="py-12 px-4 text-center">
                  <div className="mx-auto max-w-md space-y-2.5">
                    <div className="mx-auto flex h-9 w-9 items-center justify-center rounded-xl bg-red-50 dark:bg-red-950/50 text-red-500 dark:text-red-400">
                      <AlertCircle className="h-4.5 w-4.5" />
                    </div>
                    <div className="text-xs text-slate-600 dark:text-zinc-300">
                      目录列表加载失败，请检查权限或目录状态后重试。
                    </div>
                    <div>
                      <button
                        type="button"
                        onClick={() => void refreshCurrent(false)}
                        className={`${btnSecondaryCls} h-7 text-xs`}
                      >
                        <RefreshCw className="h-3 w-3" />
                        重新加载
                      </button>
                    </div>
                  </div>
                </td>
              </tr>
            ) : displayedEntries.length === 0 ? (
              <tr>
                <td colSpan={compact ? 4 : 5} className="py-14 text-center text-xs text-ink-muted">
                  {searchInput.trim() ? '没有匹配的文件或文件夹' : '当前目录为空（右键可新建文件夹）'}
                </td>
              </tr>
            ) : (
              <>
                {paddingTop > 0 && (
                  <tr aria-hidden="true">
                    <td colSpan={colSpan} style={{ height: `${paddingTop}px`, padding: 0, border: 0 }} />
                  </tr>
                )}
                {virtualItems.map((virtualRow) => {
                  const idx = virtualRow.index;
                  const entry = displayedEntries[idx];
                  if (!entry) return null;
                  const checked = selectedIds.has(entry.id);
                  const rowKey = `dir:${entry.id}`;
                  const isDropFolder = entry.is_dir && dropHighlight?.targetKey === rowKey;
                  const isMenuOpen =
                    ctxMenu?.kind === 'item' && ctxMenu.targetEntry?.id === entry.id;
                  return (
                    <tr
                      key={virtualRow.key}
                      data-index={idx}
                      ref={rowVirtualizer.measureElement}
                      tabIndex={0}
                      aria-selected={checked}
                      draggable={!busyAction}
                      onClick={(e) => handleRowSelect(idx, entry, e, false)}
                      onDoubleClick={() => handleOpenEntry(entry)}
                      onContextMenu={(e) => openRowContextMenu(e, idx, entry)}
                      onKeyDown={(e) => {
                        if ((e.shiftKey && e.key === 'F10') || e.key === 'ContextMenu') {
                          e.preventDefault();
                          e.stopPropagation();
                          const trigger =
                            e.target instanceof HTMLElement ? e.target : e.currentTarget;
                          openRowContextMenuFromElement(trigger, idx, entry);
                          return;
                        }
                        if (e.target !== e.currentTarget) return;
                        if (e.key === 'Enter') {
                          e.preventDefault();
                          handleOpenEntry(entry);
                        } else if (e.key === ' ') {
                          e.preventDefault();
                          handleRowSelect(idx, entry, e, true);
                        }
                      }}
                      onDragStart={(e) => handleRowDragStart(e, idx, entry)}
                      onDragEnd={handleRowDragEnd}
                      onDragOver={(e) => {
                        if (entry.is_dir && dragPayload) {
                          handleDragOverTarget(e, rowKey, entry.path, entry.id);
                        }
                      }}
                      onDragLeave={(e) => {
                        if (entry.is_dir && !e.currentTarget.contains(e.relatedTarget as Node)) {
                          setDropHighlight((cur) => (cur?.targetKey === rowKey ? null : cur));
                        }
                      }}
                      onDrop={(e) => {
                        if (entry.is_dir && dragPayload) {
                          handleDropOnTarget(e, entry.path, entry.id);
                        }
                      }}
                      className={`group/row cursor-pointer border-b border-slate-100 dark:border-zinc-800/70 transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-blue-500/60 ${
                        isDropFolder
                          ? 'bg-blue-100/80 dark:bg-blue-900/50 outline outline-2 -outline-offset-2 outline-blue-500'
                          : checked
                            ? 'bg-blue-50/70 dark:bg-blue-950/35'
                            : 'hover:bg-slate-50/80 dark:hover:bg-zinc-800/50'
                      }`}
                    >
                      <td
                        className="px-3 py-2 align-middle"
                        onClick={(e) => {
                          e.stopPropagation();
                          if (e.target === e.currentTarget) {
                            handleRowSelect(idx, entry, e, true);
                          }
                        }}
                        onDoubleClick={(e) => e.stopPropagation()}
                      >
                        <input
                          type="checkbox"
                          aria-label={`选择 ${entry.name}`}
                          checked={checked}
                          onClick={(e) => e.stopPropagation()}
                          onChange={(e) => {
                            const nativeEv = e.nativeEvent as MouseEvent | KeyboardEvent;
                            handleRowSelect(
                              idx,
                              entry,
                              {
                                ctrlKey: false,
                                metaKey: false,
                                shiftKey: Boolean('shiftKey' in nativeEv && nativeEv.shiftKey),
                              },
                              true
                            );
                          }}
                          className="rounded border-slate-300 text-blue-600 cursor-pointer focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/50"
                        />
                      </td>
                      <td className="px-2 py-2 align-middle min-w-0 overflow-hidden">
                        <div className="flex items-start gap-2 text-left min-w-0 w-full">
                          <span className="mt-0.5 shrink-0" aria-hidden="true">
                            <EntryIcon kind={entry.media_kind} isDir={entry.is_dir} />
                          </span>
                          <span className="min-w-0 flex-1 overflow-hidden">
                            <span
                              className={`block truncate font-medium transition-colors ${
                                checked
                                  ? 'text-blue-700 dark:text-blue-300'
                                  : 'text-slate-800 dark:text-zinc-200 group-hover/row:text-blue-600 dark:group-hover/row:text-blue-400'
                              }`}
                              title={`${entry.name}（双击或聚焦行按 Enter ${entry.is_dir ? '进入' : '预览'} · 右键更多操作）`}
                            >
                              {entry.name}
                            </span>
                            {globalResults && (
                              <span
                                className="block truncate text-[11px] font-mono text-ink-muted"
                                title={entry.path}
                              >
                                {entry.path}
                              </span>
                            )}
                            {!globalResults && entry.strm_target && (
                              <span
                                className="block truncate text-[11px] font-mono text-emerald-600/80 dark:text-emerald-400/75"
                                title={entry.strm_target}
                              >
                                → {entry.strm_target}
                              </span>
                            )}
                          </span>
                        </div>
                      </td>
                      <td className="px-2 py-2 align-middle text-right font-mono text-xs text-ink-muted whitespace-nowrap">
                        {entry.is_dir ? '-' : formatBytes(entry.size)}
                      </td>
                      {!compact && (
                        <td className="px-2 py-2 align-middle font-mono text-[11px] text-ink-muted whitespace-nowrap">
                          {formatUnixTime(entry.modified_time)}
                        </td>
                      )}
                      <td
                        className="px-2.5 py-2 align-middle text-right whitespace-nowrap"
                        onClick={(e) => e.stopPropagation()}
                        onDoubleClick={(e) => e.stopPropagation()}
                      >
                        <div className="inline-flex items-center justify-end gap-1">
                          <button
                            type="button"
                            onClick={() => handleOpenEntry(entry)}
                            title={entry.is_dir ? '进入文件夹' : '预览 / 编辑'}
                            aria-label={entry.is_dir ? `进入文件夹 ${entry.name}` : `预览或编辑 ${entry.name}`}
                            className="h-6 w-6 inline-flex items-center justify-center rounded border border-transparent hover:border-slate-200 dark:hover:border-zinc-700 hover:bg-white dark:hover:bg-zinc-800 text-ink-muted hover:text-blue-600 dark:text-zinc-400 dark:hover:text-blue-400 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/50"
                          >
                            {entry.is_dir ? (
                              <FolderOpen className="h-3.5 w-3.5" aria-hidden="true" />
                            ) : (
                              <Eye className="h-3.5 w-3.5" aria-hidden="true" />
                            )}
                          </button>
                          {!readOnly && (
                            <>
                              <button
                                type="button"
                                onClick={() => {
                                  setRenameTarget(entry);
                                  setRenameDraft(entry.name);
                                }}
                                title="重命名 (F2)"
                                aria-label={`重命名 ${entry.name}`}
                                className="h-6 w-6 inline-flex items-center justify-center rounded border border-transparent hover:border-slate-200 dark:hover:border-zinc-700 hover:bg-white dark:hover:bg-zinc-800 text-ink-muted hover:text-blue-600 dark:text-zinc-400 dark:hover:text-blue-400 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/50"
                              >
                                <Edit3 className="h-3.5 w-3.5" aria-hidden="true" />
                              </button>
                              <button
                                type="button"
                                onClick={() => void handleDelete([entry])}
                                title={isGdrive ? '移入回收站 (Del)' : '删除 (Del)'}
                                aria-label={isGdrive ? `将 ${entry.name} 移入回收站` : `删除 ${entry.name}`}
                                className="h-6 w-6 inline-flex items-center justify-center rounded border border-transparent hover:border-red-200 dark:hover:border-red-900 hover:bg-red-50 dark:hover:bg-red-950/40 text-ink-muted hover:text-red-600 dark:text-zinc-400 dark:hover:text-red-400 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-red-500/50"
                              >
                                <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                              </button>
                            </>
                          )}
                          <button
                            type="button"
                            data-ctx-menu-trigger="true"
                            aria-label={`更多操作 ${entry.name}`}
                            title="更多操作 (Shift+F10)"
                            aria-haspopup="menu"
                            aria-expanded={isMenuOpen}
                            onClick={(e) => {
                              e.stopPropagation();
                              if (isMenuOpen) {
                                closeContextMenu(true);
                              } else {
                                openRowContextMenuFromElement(e.currentTarget, idx, entry);
                              }
                            }}
                            className="h-6 w-6 inline-flex items-center justify-center rounded border border-transparent hover:border-slate-200 dark:hover:border-zinc-700 hover:bg-white dark:hover:bg-zinc-800 text-ink-muted hover:text-blue-600 dark:text-zinc-400 dark:hover:text-blue-400"
                          >
                            <MoreVertical className="h-3.5 w-3.5" aria-hidden="true" />
                          </button>
                        </div>
                      </td>
                    </tr>
                  );
                })}
                {paddingBottom > 0 && (
                  <tr aria-hidden="true">
                    <td colSpan={colSpan} style={{ height: `${paddingBottom}px`, padding: 0, border: 0 }} />
                  </tr>
                )}
              </>
            )}
          </tbody>
        </table>
        </div>
      </div>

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
