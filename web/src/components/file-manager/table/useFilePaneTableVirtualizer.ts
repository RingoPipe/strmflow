import { useEffect, useMemo, useRef } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import {
  DEFAULT_VIRTUAL_INITIAL_RECT,
  measureVirtualElement,
  observeVirtualElementRect,
} from '../../../utils/virtualizer';
import type { FilePaneRowHandlers, FilePaneRowViewFlags } from '../FilePaneRow';
import {
  useFilePaneDnd,
  useFilePaneMeta,
  useFilePaneModalsContext,
  useFilePaneNavigation,
  useFilePaneSearch,
  useFilePaneSelectionContext,
} from '../context/filePaneContext';
import { computeVirtualPadding, estimateFilePaneRowSize } from './tableHelpers';

export function useFilePaneTableVirtualizer(isMobile: boolean) {
  const { compact, readOnly, isGdrive } = useFilePaneMeta();
  const { listing, handleOpenEntry } = useFilePaneNavigation();
  const { deferredSearchInput, globalResults, sortKey, sortAsc, displayedEntries, kindFilter } =
    useFilePaneSearch();
  const { handleRowSelect, closeContextMenu, openRowContextMenu, openRowContextMenuFromElement } =
    useFilePaneSelectionContext();
  const { busyAction, handleStartRename, handleDelete, handleDownloadDirect } =
    useFilePaneModalsContext();
  const {
    clearDropHighlightForKey,
    handleRowDragStart,
    handleRowDragEnd,
    handleDragOverTarget,
    handleDropOnTarget,
  } = useFilePaneDnd();

  const scrollContainerRef = useRef<HTMLDivElement | null>(null);

  const rowVirtualizer = useVirtualizer({
    count: displayedEntries.length,
    getScrollElement: () => scrollContainerRef.current,
    estimateSize: (index) => {
      const hasSubline = Boolean(globalResults || displayedEntries[index]?.strm_target);
      return estimateFilePaneRowSize(isMobile, hasSubline);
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
  const rowViewFlags = useMemo<FilePaneRowViewFlags>(
    () => ({
      compact,
      readOnly,
      isGdrive,
      busyAction,
      showGlobalPath,
    }),
    [compact, readOnly, isGdrive, busyAction, showGlobalPath]
  );

  const rowHandlers = useMemo<FilePaneRowHandlers>(
    () => ({
      measureElement: rowVirtualizer.measureElement,
      onRowSelect: handleRowSelect,
      onOpenEntry: handleOpenEntry,
      onDownloadEntry: (entry) => void handleDownloadDirect([entry]),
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
  const { paddingTop, paddingBottom } = computeVirtualPadding(
    virtualItems,
    rowVirtualizer.getTotalSize()
  );

  return {
    scrollContainerRef,
    virtualItems,
    paddingTop,
    paddingBottom,
    rowViewFlags,
    rowHandlers,
  };
}
