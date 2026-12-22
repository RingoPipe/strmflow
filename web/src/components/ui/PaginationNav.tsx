import { ChevronLeft, ChevronRight } from 'lucide-react';

export type PaginationItem = number | 'ellipsis';

export interface PaginationNavProps {
  ariaLabel: string;
  currentPage: number;
  totalPages: number;
  visiblePages: readonly PaginationItem[];
  onPageChange: (next: number | ((prev: number) => number)) => void;
  prevLabel?: string;
  nextLabel?: string;
  className?: string;
}

export function PaginationNav({
  ariaLabel,
  currentPage,
  totalPages,
  visiblePages,
  onPageChange,
  prevLabel = '上一页',
  nextLabel = '下一页',
  className = '',
}: PaginationNavProps) {
  return (
    <nav
      aria-label={ariaLabel}
      className={`inline-flex flex-wrap items-center gap-1 ${className}`.trim()}
    >
      <button
        type="button"
        disabled={currentPage <= 1}
        onClick={() => onPageChange((p) => Math.max(1, p - 1))}
        className="inline-flex h-10 lg:h-7 shrink-0 items-center justify-center gap-1 rounded-md border border-border-default bg-surface-card px-2.5 lg:px-2 text-xs font-medium text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary transition-colors disabled:opacity-40 disabled:pointer-events-none"
        title={prevLabel}
      >
        <ChevronLeft className="h-3.5 w-3.5" aria-hidden="true" />
        {prevLabel}
      </button>

      <span className="sm:hidden px-2 font-mono text-xs tabular-nums text-ink-secondary">
        {currentPage} / {totalPages}
      </span>

      {visiblePages.map((item, idx) =>
        item === 'ellipsis' ? (
          <span
            key={`el-${idx}`}
            aria-hidden="true"
            className="hidden sm:inline px-1.5 text-ink-muted select-none"
          >
            …
          </span>
        ) : (
          <button
            key={item}
            type="button"
            aria-current={item === currentPage ? 'page' : undefined}
            onClick={() => onPageChange(item)}
            className={`hidden sm:inline-flex items-center justify-center h-7 min-w-[28px] rounded-md px-2 font-mono text-xs font-medium tabular-nums transition-colors ${
              item === currentPage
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
        disabled={currentPage >= totalPages}
        onClick={() => onPageChange((p) => Math.min(totalPages, p + 1))}
        className="inline-flex h-10 lg:h-7 shrink-0 items-center justify-center gap-1 rounded-md border border-border-default bg-surface-card px-2.5 lg:px-2 text-xs font-medium text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary transition-colors disabled:opacity-40 disabled:pointer-events-none"
        title={nextLabel}
      >
        {nextLabel}
        <ChevronRight className="h-3.5 w-3.5" aria-hidden="true" />
      </button>
    </nav>
  );
}
