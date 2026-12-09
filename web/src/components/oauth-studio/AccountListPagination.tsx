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
    <div className="flex flex-wrap items-center justify-between gap-3 border-t border-slate-100 dark:border-zinc-800 px-4 py-2.5 text-xs text-ink-muted bg-slate-50/40 dark:bg-zinc-900/30">
      <div className="tabular-nums">
        显示第 <b className="text-slate-700 dark:text-zinc-200">{(safePage - 1) * pageSize + 1}</b>–
        <b className="text-slate-700 dark:text-zinc-200">
          {Math.min(safePage * pageSize, filteredCount)}
        </b>{' '}
        条，共 <b className="text-slate-700 dark:text-zinc-200">{filteredCount}</b> 条
        {filteredCount !== totalAccountsCount && (
          <span className="ml-1 text-ink-muted">（全部 {totalAccountsCount} 条）</span>
        )}
      </div>

      <div className="flex flex-wrap items-center gap-2">
        <select
          value={pageSize}
          onChange={(e) => onPageSizeChange(Number(e.target.value))}
          className="h-7 shrink-0 rounded-md border border-slate-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2 text-xs text-slate-700 dark:text-zinc-200 focus:border-blue-600 focus:outline-none"
          aria-label="每页条数"
        >
          {ACCOUNT_PAGE_SIZE_OPTIONS.map((n) => (
            <option key={n} value={n}>
              {n} 条 / 页
            </option>
          ))}
        </select>

        <div className="inline-flex items-center gap-1">
          <button
            type="button"
            disabled={safePage <= 1}
            onClick={() => onPageChange((p) => Math.max(1, p - 1))}
            className="inline-flex h-7 shrink-0 items-center justify-center gap-1 rounded-md border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2 text-xs font-medium text-slate-700 dark:text-zinc-200 hover:bg-slate-50 dark:hover:bg-zinc-800 transition-colors disabled:opacity-40 disabled:pointer-events-none"
            title="上一页"
          >
            <ChevronLeft className="h-3.5 w-3.5" />
            上一页
          </button>

          {visiblePageNumbers.map((item, idx) =>
            item === 'ellipsis' ? (
              <span key={`el-${idx}`} className="px-1.5 text-ink-muted select-none">
                …
              </span>
            ) : (
              <button
                key={item}
                type="button"
                onClick={() => onPageChange(item)}
                className={`h-7 min-w-[28px] rounded-md px-2 text-xs font-medium tabular-nums transition-colors ${
                  item === safePage
                    ? 'bg-blue-600 text-white shadow-xs'
                    : 'border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-slate-700 dark:text-zinc-300 hover:bg-slate-50 dark:hover:bg-zinc-800'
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
            className="inline-flex h-7 shrink-0 items-center justify-center gap-1 rounded-md border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2 text-xs font-medium text-slate-700 dark:text-zinc-200 hover:bg-slate-50 dark:hover:bg-zinc-800 transition-colors disabled:opacity-40 disabled:pointer-events-none"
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
