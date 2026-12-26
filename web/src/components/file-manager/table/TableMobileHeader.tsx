import { ArrowDown, ArrowUp } from 'lucide-react';
import { Checkbox } from '../../ui/FormControls';
import { useFilePaneSearch, useFilePaneSelectionContext } from '../context/filePaneContext';
import type { SortKey } from '../fileManagerTypes';
import { isAllEntriesSelected } from './tableHelpers';

const MOBILE_SORT_OPTIONS: readonly { key: SortKey; label: string }[] = [
  { key: 'name', label: '名称' },
  { key: 'size', label: '大小' },
  { key: 'modified_time', label: '修改时间' },
];

export function TableMobileHeader() {
  const { displayedEntries, sortKey, sortAsc, toggleSort } = useFilePaneSearch();
  const { selectedIds, selectedItems, toggleSelectAll } = useFilePaneSelectionContext();
  const selectedVisibleCount = selectedItems ? selectedItems.length : selectedIds.size;

  return (
    <div className="sticky top-0 z-10 flex flex-wrap items-center justify-between gap-1 px-2.5 py-0.5 bg-surface-subtle/95 border-b border-border-subtle text-[11.5px] font-medium text-ink-muted">
      <Checkbox
        aria-label="全选当前目录"
        checked={isAllEntriesSelected(displayedEntries.length, selectedVisibleCount)}
        onChange={toggleSelectAll}
        label={<span className="ml-1.5">全选</span>}
        wrapperClassName="-ml-1 shrink-0"
      />
      <div className="inline-flex items-center gap-0.5 shrink-0">
        {MOBILE_SORT_OPTIONS.map((option) => {
          const isActive = sortKey === option.key;
          const sortDirLabel = sortAsc ? '升序' : '降序';
          return (
            <button
              key={option.key}
              type="button"
              aria-pressed={isActive}
              aria-description={isActive ? `当前${sortDirLabel}` : undefined}
              title={isActive ? `${option.label}（当前${sortDirLabel}）` : `按${option.label}排序`}
              onClick={() => toggleSort(option.key)}
              className="inline-flex items-center justify-center gap-1 min-h-[44px] min-w-[44px] px-1.5 rounded hover:text-ink-primary whitespace-nowrap"
            >
              {option.label}
              {isActive &&
                (sortAsc ? (
                  <ArrowUp className="h-3 w-3" aria-hidden="true" />
                ) : (
                  <ArrowDown className="h-3 w-3" aria-hidden="true" />
                ))}
            </button>
          );
        })}
      </div>
    </div>
  );
}
