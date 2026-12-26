import { ArrowDown, ArrowUp, ArrowUpDown } from 'lucide-react';
import { Checkbox } from '../../ui/FormControls';
import {
  useFilePaneMeta,
  useFilePaneSearch,
  useFilePaneSelectionContext,
} from '../context/filePaneContext';
import { isAllEntriesSelected } from './tableHelpers';

function SortArrow({
  active,
  asc,
  showIdle,
}: {
  active: boolean;
  asc: boolean;
  showIdle?: boolean;
}) {
  if (active) {
    return asc ? (
      <ArrowUp className="h-3 w-3" aria-hidden="true" />
    ) : (
      <ArrowDown className="h-3 w-3" aria-hidden="true" />
    );
  }
  if (showIdle) {
    return <ArrowUpDown className="h-3 w-3 opacity-40" aria-hidden="true" />;
  }
  return null;
}

export function TableDesktopHeader() {
  const { compact } = useFilePaneMeta();
  const { displayedEntries, sortKey, sortAsc, toggleSort } = useFilePaneSearch();
  const { selectedIds, selectedItems, toggleSelectAll } = useFilePaneSelectionContext();
  const selectedVisibleCount = selectedItems ? selectedItems.length : selectedIds.size;
  const ariaSortFor = (key: 'name' | 'size' | 'modified_time') =>
    sortKey === key ? (sortAsc ? 'ascending' : 'descending') : 'none';

  return (
    <thead className="sticky top-0 z-10 bg-surface-subtle/95 border-b border-border-subtle">
      <tr className="text-[11px] font-medium text-ink-muted">
        <th scope="col" className="w-11 lg:w-10 px-0 lg:px-2 py-0 lg:py-1.5 text-center">
          <Checkbox
            aria-label="全选当前目录"
            checked={isAllEntriesSelected(displayedEntries.length, selectedVisibleCount)}
            onChange={toggleSelectAll}
          />
        </th>
        <th scope="col" aria-sort={ariaSortFor('name')} className="w-auto px-2 py-1 lg:py-1.5">
          <button
            type="button"
            onClick={() => toggleSort('name')}
            className="inline-flex items-center gap-1 min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 hover:text-ink-primary"
          >
            名称
            <SortArrow active={sortKey === 'name'} asc={sortAsc} showIdle />
          </button>
        </th>
        <th
          scope="col"
          aria-sort={ariaSortFor('size')}
          className="w-24 px-3 py-1 lg:py-1.5 text-right whitespace-nowrap"
        >
          <button
            type="button"
            onClick={() => toggleSort('size')}
            className="inline-flex items-center justify-end gap-1 min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 hover:text-ink-primary"
          >
            大小
            <SortArrow active={sortKey === 'size'} asc={sortAsc} />
          </button>
        </th>
        {!compact && (
          <th
            scope="col"
            aria-sort={ariaSortFor('modified_time')}
            className="w-40 px-4 py-1 lg:py-1.5 text-center whitespace-nowrap"
          >
            <button
              type="button"
              onClick={() => toggleSort('modified_time')}
              className="inline-flex items-center justify-center gap-1 min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 hover:text-ink-primary"
            >
              修改时间
              <SortArrow active={sortKey === 'modified_time'} asc={sortAsc} />
            </button>
          </th>
        )}
        <th scope="col" className="w-48 px-3 py-2 text-center whitespace-nowrap">
          操作
        </th>
      </tr>
    </thead>
  );
}
