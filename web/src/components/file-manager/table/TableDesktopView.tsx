import type { RefObject } from 'react';
import type { VirtualItem } from '@tanstack/react-virtual';
import { ScrollableTable } from '../../ui/ScrollableTable';
import { floatingDockScrollCls } from '../../ui/styles';
import { FilePaneRow, type FilePaneRowHandlers, type FilePaneRowViewFlags } from '../FilePaneRow';
import {
  useFilePaneDnd,
  useFilePaneMeta,
  useFilePaneNavigation,
  useFilePaneSearch,
  useFilePaneSelectionContext,
} from '../context/filePaneContext';
import { TableDesktopHeader } from './TableDesktopHeader';
import { TableDesktopStates } from './TableDesktopStates';
import {
  getTableColSpan,
  isContextMenuShortcut,
  isEntryContextMenuOpen,
  isExternalPaneDrag,
  resolveTableDisplayState,
} from './tableHelpers';

interface TableDesktopViewProps {
  scrollContainerRef: RefObject<HTMLDivElement>;
  virtualItems: VirtualItem[];
  paddingTop: number;
  paddingBottom: number;
  rowViewFlags: FilePaneRowViewFlags;
  rowHandlers: FilePaneRowHandlers;
}

export function TableDesktopView({
  scrollContainerRef,
  virtualItems,
  paddingTop,
  paddingBottom,
  rowViewFlags,
  rowHandlers,
}: TableDesktopViewProps) {
  const { paneId, compact, activeMedium } = useFilePaneMeta();
  const { isMissingRoot, listing, loading, error } = useFilePaneNavigation();
  const { displayedEntries } = useFilePaneSearch();
  const { selectedIds, ctxMenu, openBlankContextMenu, openBlankContextMenuFromElement } =
    useFilePaneSelectionContext();
  const {
    dragPayload,
    dropHighlight,
    clearDropHighlightForKey,
    handleDragOverTarget,
    handleDropOnTarget,
  } = useFilePaneDnd();

  const colSpan = getTableColSpan(compact);
  const displayState = resolveTableDisplayState({
    loading,
    isMissingRoot,
    hasActiveMedium: Boolean(activeMedium),
    error,
    displayedCount: displayedEntries.length,
  });

  return (
    <ScrollableTable
      ref={scrollContainerRef}
      label="文件列表"
      hasStickyHeader
      tableClassName="w-full min-w-[580px] table-fixed border-collapse text-left"
      onContextMenu={openBlankContextMenu}
      onKeyDown={(e) => {
        if (isContextMenuShortcut(e)) {
          e.preventDefault();
          const trigger = e.target instanceof HTMLElement ? e.target : e.currentTarget;
          openBlankContextMenuFromElement(trigger);
        }
      }}
      onDragOver={(e) => {
        if (listing && isExternalPaneDrag(listing, dragPayload, paneId)) {
          handleDragOverTarget(e, '__pane__', listing.current_path, listing.current_id);
        }
      }}
      onDragLeave={(e) => {
        if (!(e.relatedTarget instanceof Node && e.currentTarget.contains(e.relatedTarget))) {
          clearDropHighlightForKey('__pane__');
        }
      }}
      onDrop={(e) => {
        if (listing && isExternalPaneDrag(listing, dragPayload, paneId)) {
          handleDropOnTarget(e, listing.current_path, listing.current_id);
        }
      }}
      className={`sf-max-h-62vh min-h-[260px] overflow-y-auto select-none ${floatingDockScrollCls}`}
    >
      <TableDesktopHeader />
      <tbody className="sf-tbody text-[13px]">
        {displayState !== 'rows' ? (
          <TableDesktopStates displayState={displayState} />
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
                  isMenuOpen={isEntryContextMenuOpen(ctxMenu, entry.id)}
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
  );
}
