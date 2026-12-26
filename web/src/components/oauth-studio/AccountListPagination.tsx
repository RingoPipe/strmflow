import { FilterSelect } from '../ui/FormControls';
import { PaginationNav } from '../ui/PaginationNav';
import { ACCOUNT_PAGE_SIZE_OPTIONS } from './accountListHelpers';
import type { AccountPageItem } from './types';

interface AccountListPaginationProps {
  totalAccountsCount: number;
  filteredCount: number;
  safePage: number;
  totalPages: number;
  pageSize: number;
  visiblePageNumbers: AccountPageItem[];
  onPageChange: (next: number | ((prev: number) => number)) => void;
  onPageSizeChange: (next: number) => void;
}

export function AccountListPagination({
  totalAccountsCount,
  filteredCount,
  safePage,
  totalPages,
  pageSize,
  visiblePageNumbers,
  onPageChange,
  onPageSizeChange,
}: AccountListPaginationProps) {
  if (filteredCount === 0) return null;

  return (
    <div className="flex flex-wrap items-center justify-between gap-3 border-t border-border-subtle px-4 py-2.5 text-xs text-ink-muted bg-surface-subtle/35">
      <div className="tabular-nums" aria-live="polite" aria-atomic="true">
        显示第 <b className="font-medium text-ink-primary">{(safePage - 1) * pageSize + 1}</b>–
        <b className="font-medium text-ink-primary">
          {Math.min(safePage * pageSize, filteredCount)}
        </b>{' '}
        条，共 <b className="font-medium text-ink-primary">{filteredCount}</b> 条
        {filteredCount !== totalAccountsCount && (
          <span className="ml-1 text-ink-muted">（全部 {totalAccountsCount} 条）</span>
        )}
      </div>

      <div className="flex flex-wrap items-center justify-between sm:justify-end gap-2 w-full sm:w-auto">
        <FilterSelect
          label="每页条数"
          size="compact"
          value={pageSize}
          onChange={(e) => onPageSizeChange(Number(e.target.value))}
          className="px-2.5 lg:px-2 text-ink-secondary"
        >
          {ACCOUNT_PAGE_SIZE_OPTIONS.map((n) => (
            <option key={n} value={n}>
              {n} 条 / 页
            </option>
          ))}
        </FilterSelect>

        <PaginationNav
          ariaLabel="账号列表分页"
          currentPage={safePage}
          totalPages={totalPages}
          visiblePages={visiblePageNumbers}
          onPageChange={onPageChange}
        />
      </div>
    </div>
  );
}
