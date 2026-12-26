export function DuplicatesPagination({
  totalCount,
  startIdx,
  pageSize,
  safePage,
  totalPages,
  onPageSizeChange,
  onPrevPage,
  onNextPage,
}: {
  totalCount: number;
  startIdx: number;
  pageSize: number;
  safePage: number;
  totalPages: number;
  onPageSizeChange: (size: number) => void;
  onPrevPage: () => void;
  onNextPage: () => void;
}) {
  return (
    <nav
      aria-label="同目录重名项分页"
      className="flex flex-wrap items-center justify-between gap-2 border-t border-border-default px-4 py-2 text-xs text-ink-muted"
    >
      <div className="flex items-center gap-2">
        <span aria-live="polite">
          显示第{' '}
          <strong className="font-mono tabular-nums text-ink-primary">
            {startIdx + 1}–{Math.min(startIdx + pageSize, totalCount)}
          </strong>{' '}
          组，共 <strong className="font-mono tabular-nums text-ink-primary">{totalCount}</strong>{' '}
          组
        </span>
        <select
          aria-label="每页显示组数"
          value={pageSize}
          onChange={(e) => onPageSizeChange(Number(e.target.value) || 50)}
          className="rounded border border-control-border hover:border-control-border-hover bg-surface-card px-1.5 py-0.5 text-xs text-ink-primary"
        >
          <option value={50}>50 组/页</option>
          <option value={100}>100 组/页</option>
          <option value={200}>200 组/页</option>
        </select>
      </div>
      <div className="flex items-center gap-1.5">
        <button
          type="button"
          disabled={safePage <= 1}
          onClick={onPrevPage}
          className="rounded border border-border-default px-2 py-0.5 text-xs hover:bg-surface-subtle disabled:opacity-40"
        >
          上一页
        </button>
        <span aria-live="polite" className="font-mono tabular-nums px-1.5">
          {safePage} / {totalPages}
        </span>
        <button
          type="button"
          disabled={safePage >= totalPages}
          onClick={onNextPage}
          className="rounded border border-border-default px-2 py-0.5 text-xs hover:bg-surface-subtle disabled:opacity-40"
        >
          下一页
        </button>
      </div>
    </nav>
  );
}
