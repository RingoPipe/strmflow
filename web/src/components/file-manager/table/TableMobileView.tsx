import type { RefObject } from 'react';
import type { VirtualItem } from '@tanstack/react-virtual';
import { floatingDockScrollCls, stickyHeaderScrollCls } from '../../ui/styles';
import {
  FilePaneMobileRow,
  type FilePaneRowHandlers,
  type FilePaneRowViewFlags,
} from '../FilePaneRow';
import {
  useFilePaneMeta,
  useFilePaneNavigation,
  useFilePaneSearch,
  useFilePaneSelectionContext,
} from '../context/filePaneContext';
import { TableMobileHeader } from './TableMobileHeader';
import { TableMobileStates } from './TableMobileStates';
import { isEntryContextMenuOpen, resolveTableDisplayState } from './tableHelpers';

interface TableMobileViewProps {
  scrollContainerRef: RefObject<HTMLDivElement>;
  virtualItems: VirtualItem[];
  paddingTop: number;
  paddingBottom: number;
  rowViewFlags: FilePaneRowViewFlags;
  rowHandlers: FilePaneRowHandlers;
}

export function TableMobileView({
  scrollContainerRef,
  virtualItems,
  paddingTop,
  paddingBottom,
  rowViewFlags,
  rowHandlers,
}: TableMobileViewProps) {
  const { activeMedium } = useFilePaneMeta();
  const { isMissingRoot, loading, error } = useFilePaneNavigation();
  const { displayedEntries } = useFilePaneSearch();
  const { selectedIds, ctxMenu } = useFilePaneSelectionContext();

  const displayState = resolveTableDisplayState({
    loading,
    isMissingRoot,
    hasActiveMedium: Boolean(activeMedium),
    error,
    displayedCount: displayedEntries.length,
  });

  return (
    <div
      ref={scrollContainerRef}
      className={`sf-max-h-62vh min-h-[240px] overflow-y-auto overflow-x-hidden select-none ${stickyHeaderScrollCls} ${floatingDockScrollCls}`}
    >
      <TableMobileHeader />
      {displayState !== 'rows' ? (
        <TableMobileStates displayState={displayState} />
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
                  isMenuOpen={isEntryContextMenuOpen(ctxMenu, entry.id)}
                  viewFlags={rowViewFlags}
                  handlers={rowHandlers}
                />
              );
            })}
          </div>
          {paddingBottom > 0 && <div aria-hidden="true" style={{ height: `${paddingBottom}px` }} />}
        </div>
      )}
    </div>
  );
}
