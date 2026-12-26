export interface ActivityPulseBucket {
  count: number;
  hasError?: boolean;
}

export interface ActivityPulseStripProps {
  buckets: ActivityPulseBucket[];
  label?: string;
}

function normalizeCount(count: number): number {
  return Number.isFinite(count) && count > 0 ? count : 0;
}

export function ActivityPulseStrip({ buckets, label }: ActivityPulseStripProps) {
  const normalized = buckets.map((b) => ({
    count: normalizeCount(b.count),
    hasError: Boolean(b.hasError),
  }));
  const max = Math.max(...normalized.map((b) => b.count), 1);
  const activeCount = normalized.filter((b) => b.count > 0 || b.hasError).length;
  const errorCount = normalized.filter((b) => b.hasError).length;
  const summary = `共 ${normalized.length} 个时段，活跃 ${activeCount}，异常 ${errorCount}`;
  const accessibleLabel = label ? `${label}：${summary}` : `同步活动节拍：${summary}`;

  return (
    <div
      title={accessibleLabel}
      role="img"
      aria-label={accessibleLabel}
      className="inline-flex items-end gap-[2px] h-4"
      data-testid="activity-pulse-strip"
    >
      {normalized.map((bucket, idx) => {
        const isError = bucket.hasError;
        const isEmpty = bucket.count === 0 && !isError;
        const rawPct = isEmpty ? 18 : Math.max(25, Math.round((bucket.count / max) * 100));
        const pct = isError ? Math.min(rawPct, 75) : rawPct;
        return (
          <span
            key={idx}
            aria-hidden="true"
            data-bucket-state={isEmpty ? 'empty' : isError ? 'error' : 'active'}
            className="inline-flex h-full flex-col items-center justify-end gap-[1px]"
          >
            {isError && (
              <span
                data-error-cue="true"
                className="h-[3px] w-[3px] rotate-45 bg-indicator-bad shrink-0"
              />
            )}
            <span
              className={`w-[2.5px] rounded-[1px] transition-all duration-200 ${
                isEmpty ? 'bg-indicator-neutral' : isError ? 'bg-indicator-bad' : 'bg-ink-secondary'
              }`}
              style={{ height: `${pct}%` }}
            />
          </span>
        );
      })}
    </div>
  );
}
