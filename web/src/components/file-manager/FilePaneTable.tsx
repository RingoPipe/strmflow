import { useEffect, useMemo, useRef } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import { ArrowDown, ArrowUp, ArrowUpDown, FolderPlus, Loader2, RefreshCw } from 'lucide-react';
import { AlertBanner } from '../ui/AlertBanner';
import { Checkbox } from '../ui/FormControls';
import { ScrollableTable } from '../ui/ScrollableTable';
import { Skeleton } from '../ui/Status';
import { btnPrimaryCls, btnSecondaryCls } from '../ui/styles';
import { useIsMobile } from '../../hooks/useMediaQuery';
import { floatingDockScrollCls, stickyHeaderScrollCls } from '../ui/styles';
import { FilePaneMobileRow, FilePaneRow } from './FilePaneRow';
import { FilePaneSelectionBar } from './FilePaneSelectionBar';
import {
  useFilePaneDnd,
  useFilePaneMeta,
  useFilePaneModalsContext,
  useFilePaneNavigation,
  useFilePaneSearch,
  useFilePaneSelectionContext,
} from './context/filePaneContext';
import {
  DEFAULT_VIRTUAL_INITIAL_RECT,
  measureVirtualElement,
  observeVirtualElementRect,
} from '../../utils/virtualizer';

export function FilePaneTable() {
  const { paneId, compact, activeMedium, onOpenAddRoot, readOnly, isGdrive } = useFilePaneMeta();
  const {
    isMissingRoot,
    initializingRoot,
    handleInitMissingRoot,
    refreshCurrent,
    listing,
    loading,
    error,
    handleOpenEntry,
  } = useFilePaneNavigation();
  const {
    searchInput,
    deferredSearchInput,
    globalResults,
    sortKey,
    sortAsc,
    displayedEntries,
    kindFilter,
    toggleSort,
  } = useFilePaneSearch();
  const {
    selectedIds,
    toggleSelectAll,
    handleRowSelect,
    ctxMenu,
    closeContextMenu,
    openRowContextMenu,
    openBlankContextMenu,
    openRowContextMenuFromElement,
    openBlankContextMenuFromElement,
  } = useFilePaneSelectionContext();
  const { busyAction, handleStartRename, handleDelete, handleDownloadDirect } =
    useFilePaneModalsContext();
  const {
    dragPayload,
    dropHighlight,
    clearDropHighlightForKey,
    handleRowDragStart,
    handleRowDragEnd,
    handleDragOverTarget,
    handleDropOnTarget,
  } = useFilePaneDnd();

  const scrollContainerRef = useRef<HTMLDivElement | null>(null);
  const colSpan = compact ? 4 : 5;
  const isMobile = useIsMobile();

  const rowVirtualizer = useVirtualizer({
    count: displayedEntries.length,
    getScrollElement: () => scrollContainerRef.current,
    estimateSize: (index) => {
      const hasSubline = Boolean(globalResults || displayedEntries[index]?.strm_target);
      if (isMobile) {
        return hasSubline ? 80 : 64;
      }
      return hasSubline ? 52 : 40;
    },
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
  }, [
    listing?.current_path,
    listing?.current_id,
    sortKey,
    sortAsc,
    kindFilter,
    deferredSearchInput,
    globalResults,
  ]);

  const showGlobalPath = Boolean(globalResults);
  const rowViewFlags = useMemo(
    () => ({
      compact,
      readOnly,
      isGdrive,
      busyAction,
      showGlobalPath,
    }),
    [compact, readOnly, isGdrive, busyAction, showGlobalPath]
  );

  const rowHandlers = useMemo(
    () => ({
      measureElement: rowVirtualizer.measureElement,
      onRowSelect: handleRowSelect,
      onOpenEntry: handleOpenEntry,
      onDownloadEntry: (entry: (typeof displayedEntries)[number]) =>
        void handleDownloadDirect([entry]),
      onStartRename: handleStartRename,
      onDeleteEntry: handleDelete,
      onOpenRowContextMenu: openRowContextMenu,
      onOpenRowContextMenuFromElement: openRowContextMenuFromElement,
      onCloseContextMenu: closeContextMenu,
      onRowDragStart: handleRowDragStart,
      onRowDragEnd: handleRowDragEnd,
      onDragOverTarget: handleDragOverTarget,
      onClearDropHighlight: clearDropHighlightForKey,
      onDropOnTarget: handleDropOnTarget,
    }),
    [
      rowVirtualizer.measureElement,
      handleRowSelect,
      handleOpenEntry,
      handleDownloadDirect,
      handleStartRename,
      handleDelete,
      openRowContextMenu,
      openRowContextMenuFromElement,
      closeContextMenu,
      handleRowDragStart,
      handleRowDragEnd,
      handleDragOverTarget,
      clearDropHighlightForKey,
      handleDropOnTarget,
    ]
  );

  const virtualItems = rowVirtualizer.getVirtualItems();
  const paddingTop = virtualItems.length > 0 ? virtualItems[0].start : 0;
  const paddingBottom =
    virtualItems.length > 0
      ? Math.max(0, rowVirtualizer.getTotalSize() - virtualItems[virtualItems.length - 1].end)
      : 0;

  return (
    <>
      <div className="relative flex-1 min-w-0">
        {dropHighlight && (
          <div
            className={`pointer-events-none absolute top-0 inset-x-0 z-20 px-3.5 py-1.5 text-xs font-medium shadow-sm flex items-center justify-between gap-2 ${
              dropHighlight.forbidden
                ? 'bg-surface-warning-solid text-white'
                : 'bg-surface-info-solid text-white'
            }`}
          >
            <span className="truncate">{dropHighlight.label}</span>
          </div>
        )}
        {isMobile ? (
          <div
            ref={scrollContainerRef}
            className={`sf-max-h-62vh min-h-[240px] overflow-y-auto overflow-x-hidden select-none ${stickyHeaderScrollCls} ${floatingDockScrollCls}`}
          >
            <div className="sticky top-0 z-10 flex flex-wrap items-center justify-between gap-1 px-2.5 py-0.5 bg-surface-subtle/95 border-b border-border-subtle text-[11.5px] font-medium text-ink-muted">
              <Checkbox
                aria-label="全选当前目录"
                checked={
                  displayedEntries.length > 0 && selectedIds.size === displayedEntries.length
                }
                onChange={toggleSelectAll}
                label={<span className="ml-1.5">全选</span>}
                wrapperClassName="-ml-1 shrink-0"
              />
              <div className="inline-flex items-center gap-0.5 shrink-0">
                <button
                  type="button"
                  onClick={() => toggleSort('name')}
                  className="inline-flex items-center justify-center gap-1 min-h-[44px] min-w-[44px] px-1.5 rounded hover:text-ink-primary whitespace-nowrap"
                >
                  名称
                  {sortKey === 'name' &&
                    (sortAsc ? <ArrowUp className="h-3 w-3" /> : <ArrowDown className="h-3 w-3" />)}
                </button>
                <button
                  type="button"
                  onClick={() => toggleSort('size')}
                  className="inline-flex items-center justify-center gap-1 min-h-[44px] min-w-[44px] px-1.5 rounded hover:text-ink-primary whitespace-nowrap"
                >
                  大小
                  {sortKey === 'size' &&
                    (sortAsc ? <ArrowUp className="h-3 w-3" /> : <ArrowDown className="h-3 w-3" />)}
                </button>
                <button
                  type="button"
                  onClick={() => toggleSort('modified_time')}
                  className="inline-flex items-center justify-center gap-1 min-h-[44px] min-w-[44px] px-1.5 rounded hover:text-ink-primary whitespace-nowrap"
                >
                  修改时间
                  {sortKey === 'modified_time' &&
                    (sortAsc ? <ArrowUp className="h-3 w-3" /> : <ArrowDown className="h-3 w-3" />)}
                </button>
              </div>
            </div>
            {loading && displayedEntries.length === 0 ? (
              <div className="p-3 space-y-2.5">
                {[0, 1, 2, 3].map((idx) => (
                  <Skeleton key={`m-skel-${idx}`} className="h-12 w-full rounded-lg" />
                ))}
              </div>
            ) : isMissingRoot && activeMedium ? (
              <div className="py-10 px-4 text-center space-y-3">
                <div className="mx-auto flex h-10 w-10 items-center justify-center rounded-xl bg-surface-warning border border-border-warning text-ink-warning">
                  <FolderPlus className="h-5 w-5" />
                </div>
                <div className="text-sm font-semibold text-ink-primary">本地目录尚未创建</div>
                <p className="text-xs text-ink-muted leading-relaxed break-all">
                  {activeMedium.root_path}
                </p>
                <div className="flex flex-wrap items-center justify-center gap-2">
                  <button
                    type="button"
                    disabled={initializingRoot}
                    onClick={() => void handleInitMissingRoot()}
                    className={btnPrimaryCls}
                  >
                    {initializingRoot ? '正在创建...' : '初始化并创建目录'}
                  </button>
                  {onOpenAddRoot && (
                    <button type="button" onClick={onOpenAddRoot} className={btnSecondaryCls}>
                      选择其他本地目录
                    </button>
                  )}
                </div>
              </div>
            ) : error && displayedEntries.length === 0 ? (
              <div className="py-10 px-4">
                <AlertBanner
                  variant="danger"
                  className="mx-auto max-w-md text-left"
                  action={
                    <button
                      type="button"
                      onClick={() => void refreshCurrent(false)}
                      className={btnSecondaryCls}
                    >
                      <RefreshCw className="h-3.5 w-3.5" />
                      重新加载
                    </button>
                  }
                >
                  目录列表加载失败，请重试。
                </AlertBanner>
              </div>
            ) : displayedEntries.length === 0 ? (
              <div className="py-12 px-4 text-center text-xs text-ink-muted">
                {searchInput.trim() ? '没有匹配的文件或文件夹' : '当前目录为空'}
              </div>
            ) : (
              <div>
                {paddingTop > 0 && <div aria-hidden="true" style={{ height: `${paddingTop}px` }} />}
                <div className="divide-y divide-border-subtle">
                  {virtualItems.map((virtualRow) => {
                    const idx = virtualRow.index;
                    const entry = displayedEntries[idx];
                    if (!entry) return null;
                    return (
                      <FilePaneMobileRow
                        key={virtualRow.key}
                        idx={idx}
                        entry={entry}
                        checked={selectedIds.has(entry.id)}
                        isMenuOpen={
                          ctxMenu?.kind === 'item' && ctxMenu.targetEntry?.id === entry.id
                        }
                        viewFlags={rowViewFlags}
                        handlers={rowHandlers}
                      />
                    );
                  })}
                </div>
                {paddingBottom > 0 && (
                  <div aria-hidden="true" style={{ height: `${paddingBottom}px` }} />
                )}
              </div>
            )}
          </div>
        ) : (
          <ScrollableTable
            ref={scrollContainerRef}
            label="文件列表"
            hasStickyHeader
            tableClassName="w-full min-w-[580px] table-fixed border-collapse text-left"
            onContextMenu={openBlankContextMenu}
            onKeyDown={(e) => {
              if ((e.shiftKey && e.key === 'F10') || e.key === 'ContextMenu') {
                e.preventDefault();
                const trigger = e.target instanceof HTMLElement ? e.target : e.currentTarget;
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
                clearDropHighlightForKey('__pane__');
              }
            }}
            onDrop={(e) => {
              if (listing && dragPayload && dragPayload.srcPaneId !== paneId) {
                handleDropOnTarget(e, listing.current_path, listing.current_id);
              }
            }}
            className={`sf-max-h-62vh min-h-[260px] overflow-y-auto select-none ${floatingDockScrollCls}`}
          >
            <thead className="sticky top-0 z-10 bg-surface-subtle/95 border-b border-border-subtle">
              <tr className="text-[11px] font-medium text-ink-muted">
                <th scope="col" className="w-11 lg:w-10 px-0 lg:px-2 py-0 lg:py-1.5 text-center">
                  <Checkbox
                    aria-label="全选当前目录"
                    checked={
                      displayedEntries.length > 0 && selectedIds.size === displayedEntries.length
                    }
                    onChange={toggleSelectAll}
                  />
                </th>
                <th scope="col" className="w-auto px-2 py-1 lg:py-1.5">
                  <button
                    type="button"
                    onClick={() => toggleSort('name')}
                    className="inline-flex items-center gap-1 min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 hover:text-ink-primary"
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
                <th scope="col" className="w-24 px-3 py-1 lg:py-1.5 text-right whitespace-nowrap">
                  <button
                    type="button"
                    onClick={() => toggleSort('size')}
                    className="inline-flex items-center justify-end gap-1 min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 hover:text-ink-primary"
                  >
                    大小
                    {sortKey === 'size' &&
                      (sortAsc ? (
                        <ArrowUp className="h-3 w-3" />
                      ) : (
                        <ArrowDown className="h-3 w-3" />
                      ))}
                  </button>
                </th>
                {!compact && (
                  <th
                    scope="col"
                    className="w-40 px-4 py-1 lg:py-1.5 text-center whitespace-nowrap"
                  >
                    <button
                      type="button"
                      onClick={() => toggleSort('modified_time')}
                      className="inline-flex items-center justify-center gap-1 min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 hover:text-ink-primary"
                    >
                      修改时间
                      {sortKey === 'modified_time' &&
                        (sortAsc ? (
                          <ArrowUp className="h-3 w-3" />
                        ) : (
                          <ArrowDown className="h-3 w-3" />
                        ))}
                    </button>
                  </th>
                )}
                <th scope="col" className="w-48 px-3 py-2 text-center whitespace-nowrap">
                  操作
                </th>
              </tr>
            </thead>
            <tbody className="sf-tbody text-[13px]">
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
                      <td className="px-3 py-2.5">
                        <Skeleton className="h-3 w-12 ml-auto" />
                      </td>
                      {!compact && (
                        <td className="px-4 py-2.5">
                          <Skeleton className="h-3 w-24 mx-auto" />
                        </td>
                      )}
                      <td className="px-3 py-2.5">
                        <Skeleton className="h-5 w-28 mx-auto rounded-md" />
                      </td>
                    </tr>
                  ))}
                </>
              ) : isMissingRoot && activeMedium ? (
                <tr>
                  <td colSpan={compact ? 4 : 5} className="py-12 px-4 text-center">
                    <div className="mx-auto max-w-md space-y-3">
                      <div className="mx-auto flex h-10 w-10 items-center justify-center rounded-xl bg-surface-warning border border-border-warning text-ink-warning">
                        <FolderPlus className="h-5 w-5" />
                      </div>
                      <div className="space-y-1">
                        <div className="text-sm font-semibold text-ink-primary">
                          本地目录尚未创建
                        </div>
                        <p className="text-xs text-ink-muted leading-relaxed">
                          当前根目录{' '}
                          <code className="rounded bg-surface-subtle border border-border-subtle px-1.5 py-0.5 font-mono text-[11px] text-ink-secondary">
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
                  <td colSpan={compact ? 4 : 5} className="py-12 px-4">
                    <AlertBanner
                      variant="danger"
                      className="mx-auto max-w-md text-left"
                      action={
                        <button
                          type="button"
                          onClick={() => void refreshCurrent(false)}
                          className={`${btnSecondaryCls} h-7 text-xs`}
                        >
                          <RefreshCw className="h-3 w-3" />
                          重新加载
                        </button>
                      }
                    >
                      目录列表加载失败，请检查权限或目录状态后重试。
                    </AlertBanner>
                  </td>
                </tr>
              ) : displayedEntries.length === 0 ? (
                <tr>
                  <td
                    colSpan={compact ? 4 : 5}
                    className="py-14 text-center text-xs text-ink-muted"
                  >
                    {searchInput.trim()
                      ? '没有匹配的文件或文件夹'
                      : '当前目录为空（右键可新建文件夹）'}
                  </td>
                </tr>
              ) : (
                <>
                  {paddingTop > 0 && (
                    <tr aria-hidden="true">
                      <td
                        colSpan={colSpan}
                        style={{ height: `${paddingTop}px`, padding: 0, border: 0 }}
                      />
                    </tr>
                  )}
                  {virtualItems.map((virtualRow) => {
                    const idx = virtualRow.index;
                    const entry = displayedEntries[idx];
                    if (!entry) return null;
                    const rowKey = `dir:${entry.id}`;
                    return (
                      <FilePaneRow
                        key={virtualRow.key}
                        idx={idx}
                        entry={entry}
                        checked={selectedIds.has(entry.id)}
                        isDropFolder={entry.is_dir && dropHighlight?.targetKey === rowKey}
                        isMenuOpen={
                          ctxMenu?.kind === 'item' && ctxMenu.targetEntry?.id === entry.id
                        }
                        viewFlags={rowViewFlags}
                        handlers={rowHandlers}
                      />
                    );
                  })}
                  {paddingBottom > 0 && (
                    <tr aria-hidden="true">
                      <td
                        colSpan={colSpan}
                        style={{ height: `${paddingBottom}px`, padding: 0, border: 0 }}
                      />
                    </tr>
                  )}
                </>
              )}
            </tbody>
          </ScrollableTable>
        )}
      </div>

      <FilePaneSelectionBar />
    </>
  );
}
