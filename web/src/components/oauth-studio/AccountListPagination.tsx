import { ChevronLeft, ChevronRight } from 'lucide-react';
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
      <div className="tabular-nums">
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
        <select
          value={pageSize}
          onChange={(e) => onPageSizeChange(Number(e.target.value))}
          className="h-10 lg:h-7 shrink-0 rounded-md border border-border-default hover:border-border-strong bg-surface-card px-2.5 lg:px-2 text-base lg:text-xs text-ink-secondary focus:border-ink-success"
          aria-label="每页条数"
        >
          {ACCOUNT_PAGE_SIZE_OPTIONS.map((n) => (
            <option key={n} value={n}>
              {n} 条 / 页
            </option>
          ))}
        </select>

        <div className="inline-flex flex-wrap items-center gap-1">
          <button
            type="button"
            disabled={safePage <= 1}
            onClick={() => onPageChange((p) => Math.max(1, p - 1))}
            className="inline-flex h-10 lg:h-7 shrink-0 items-center justify-center gap-1 rounded-md border border-border-default bg-surface-card px-2.5 lg:px-2 text-xs font-medium text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary transition-colors disabled:opacity-40 disabled:pointer-events-none"
            title="上一页"
          >
            <ChevronLeft className="h-3.5 w-3.5" />
            上一页
          </button>

          <span className="sm:hidden px-2 font-mono text-xs tabular-nums text-ink-secondary">
            {safePage} / {totalPages}
          </span>

          {visiblePageNumbers.map((item, idx) =>
            item === 'ellipsis' ? (
              <span
                key={`el-${idx}`}
                className="hidden sm:inline px-1.5 text-ink-muted select-none"
              >
                …
              </span>
            ) : (
              <button
                key={item}
                type="button"
                onClick={() => onPageChange(item)}
                className={`hidden sm:inline-flex items-center justify-center h-7 min-w-[28px] rounded-md px-2 font-mono text-xs font-medium tabular-nums transition-colors ${
                  item === safePage
                    ? 'bg-surface-accent text-ink-accent'
                    : 'border border-border-default bg-surface-card text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary'
                }`}
              >
                {item}
              </button>
            )
          )}

          <button
            type="button"
            disabled={safePage >= totalPages}
            onClick={() => onPageChange((p) => Math.min(totalPages, p + 1))}
            className="inline-flex h-10 lg:h-7 shrink-0 items-center justify-center gap-1 rounded-md border border-border-default bg-surface-card px-2.5 lg:px-2 text-xs font-medium text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary transition-colors disabled:opacity-40 disabled:pointer-events-none"
            title="下一页"
          >
            下一页
            <ChevronRight className="h-3.5 w-3.5" />
          </button>
        </div>
      </div>
    </div>
  );
}
