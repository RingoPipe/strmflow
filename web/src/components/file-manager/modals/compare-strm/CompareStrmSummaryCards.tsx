export function CompareStrmSummaryCards({
  matchedCount,
  missingCount,
  orphanCount,
}: {
  matchedCount: number;
  missingCount: number;
  orphanCount: number;
}) {
  return (
    <div className="grid grid-cols-1 sm:grid-cols-3 gap-2.5 sm:gap-3">
      <div className="rounded-lg border border-border-success bg-surface-success px-4 py-3">
        <div className="text-xs text-ink-muted">已匹配正常</div>
        <div className="text-xl font-bold text-ink-success mt-0.5">{matchedCount}</div>
      </div>
      <div className="rounded-lg border border-border-warning bg-surface-warning px-4 py-3">
        <div className="text-xs text-ink-muted">云端有 · 本地缺失</div>
        <div className="text-xl font-bold text-ink-warning mt-0.5">{missingCount}</div>
      </div>
      <div className="rounded-lg border border-border-danger bg-surface-danger px-4 py-3">
        <div className="text-xs text-ink-muted">本地多余 · 孤儿 STRM</div>
        <div className="text-xl font-bold text-ink-danger mt-0.5">{orphanCount}</div>
      </div>
    </div>
  );
}
