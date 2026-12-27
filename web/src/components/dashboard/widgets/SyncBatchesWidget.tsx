import { memo, useId, useMemo } from 'react';
import { ArrowRight, History } from 'lucide-react';
import type { ModuleTabKey } from '../../../types/common';
import type { OverviewResp } from '../../../types/dashboard';
import { formatDuration, formatShortTime } from '../../../utils/format';
import { ActivityPulseStrip } from '../../ui/ActivityPulseStrip';
import { toSafeNonNegativeInt } from '../dashboardHelpers';

export interface SyncBatchesWidgetProps {
  variant: string;
  recentHistory: OverviewResp['recent_history'] | undefined;
  todayCompleted: number;
  historyCompleted: number;
  onNavigate: (tab: ModuleTabKey) => void;
}

export const SyncBatchesWidget = memo(function SyncBatchesWidget({
  variant,
  recentHistory,
  todayCompleted,
  historyCompleted,
  onNavigate,
}: SyncBatchesWidgetProps) {
  const headingId = useId();
  const entries = useMemo(
    () => (Array.isArray(recentHistory) ? recentHistory.slice(0, 12) : []),
    [recentHistory]
  );

  const pulseBuckets = useMemo(() => {
    const padded = entries.slice(0, 10).reverse();
    return padded.map(([, stats]) => ({
      count:
        toSafeNonNegativeInt(stats?.strm_created) +
        toSafeNonNegativeInt(stats?.strm_updated) +
        toSafeNonNegativeInt(stats?.strm_deleted),
      hasError:
        (Array.isArray(stats?.errors) && stats.errors.length > 0) ||
        Boolean(stats?.circuit_breaker_triggered),
    }));
  }, [entries]);

  const avgDurationMs = useMemo(() => {
    if (entries.length === 0) return 0;
    const total = entries.reduce((sum, [, stats]) => sum + Math.max(0, stats?.duration_ms || 0), 0);
    return Math.round(total / entries.length);
  }, [entries]);

  return (
    <section
      aria-labelledby={headingId}
      className="surface-card rounded-2xl border border-border-default overflow-hidden h-full flex flex-col"
    >
      <div className="px-4 py-3 border-b border-border-subtle flex items-center justify-between gap-2">
        <div className="flex items-center gap-2 min-w-0">
          <h2 id={headingId} className="text-[12.5px] font-medium text-ink-secondary truncate">
            同步批次节拍
          </h2>
          <span className="rounded-full bg-surface-subtle px-2 py-0.5 font-mono text-[11px] text-ink-secondary tabular-nums">
            今日 {toSafeNonNegativeInt(todayCompleted)}
          </span>
        </div>
        <button
          type="button"
          onClick={() => onNavigate('records')}
          className="inline-flex items-center gap-1 min-h-6 text-xs font-medium text-ink-secondary hover:text-ink-primary transition-colors"
        >
          <span>完整记录</span>
          <ArrowRight className="h-3.5 w-3.5" aria-hidden="true" />
        </button>
      </div>

      {entries.length === 0 ? (
        <div className="flex-1 px-4 py-8 flex flex-col items-center justify-center text-center gap-1.5">
          <History className="h-4 w-4 text-ink-muted" aria-hidden="true" />
          <div className="text-[12.5px] font-medium text-ink-primary">暂无同步执行历史</div>
          <div className="text-[11.5px] text-ink-muted">
            累计完成 {toSafeNonNegativeInt(historyCompleted)} 次同步任务
          </div>
        </div>
      ) : variant === 'list' ? (
        <ul className="inset-divider-list flex-1 overflow-y-auto max-h-[280px] sf-no-scrollbar">
          {entries.slice(0, 6).map(([ts, stats], idx) => {
            const hasErr =
              (Array.isArray(stats?.errors) && stats.errors.length > 0) ||
              Boolean(stats?.circuit_breaker_triggered);
            const added =
              toSafeNonNegativeInt(stats?.strm_created) + toSafeNonNegativeInt(stats?.strm_updated);
            const deleted = toSafeNonNegativeInt(stats?.strm_deleted);
            return (
              <li
                key={`${ts}-${stats?.task_id ?? idx}`}
                className="px-4 py-2.5 flex items-center justify-between gap-3 text-xs"
              >
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5">
                    <span
                      aria-hidden="true"
                      className={`h-1.5 w-1.5 rounded-full shrink-0 ${
                        hasErr ? 'bg-surface-danger-solid' : 'bg-surface-success-solid'
                      }`}
                    />
                    <span className="font-medium text-ink-primary truncate">
                      {stats?.task_name || stats?.task_id || '同步批次'}
                    </span>
                  </div>
                  <div className="mt-0.5 text-[11px] text-ink-muted tabular-nums">
                    {formatShortTime(ts)} · {formatDuration(stats?.duration_ms || 0)}
                  </div>
                </div>
                <div className="shrink-0 font-mono text-[11.5px] tabular-nums flex items-center gap-1.5">
                  <span className="text-ink-success">+{added}</span>
                  <span className="text-ink-danger">-{deleted}</span>
                </div>
              </li>
            );
          })}
        </ul>
      ) : (
        <div className="p-4 flex-1 flex flex-col justify-between gap-3.5">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div>
              <div className="text-[11.5px] text-ink-muted">近 {entries.length} 次批次变动</div>
              <div className="mt-1 flex items-baseline gap-2 font-mono tabular-nums">
                <span className="text-[20px] leading-none font-semibold text-ink-primary">
                  {toSafeNonNegativeInt(todayCompleted)}
                </span>
                <span className="text-[11.5px] text-ink-muted">
                  今日 · 累计 {toSafeNonNegativeInt(historyCompleted)} · 均耗{' '}
                  {formatDuration(avgDurationMs)}
                </span>
              </div>
            </div>
            <ActivityPulseStrip buckets={pulseBuckets} label="近期同步批次" />
          </div>

          <ul className="space-y-1.5">
            {entries.slice(0, 3).map(([ts, stats], idx) => {
              const hasErr =
                (Array.isArray(stats?.errors) && stats.errors.length > 0) ||
                Boolean(stats?.circuit_breaker_triggered);
              const added =
                toSafeNonNegativeInt(stats?.strm_created) +
                toSafeNonNegativeInt(stats?.strm_updated);
              const deleted = toSafeNonNegativeInt(stats?.strm_deleted);
              return (
                <li
                  key={`${ts}-${stats?.task_id ?? idx}`}
                  className="rounded-lg bg-surface-subtle/50 px-3 py-1.5 flex items-center justify-between gap-2 text-xs"
                >
                  <span className="min-w-0 flex items-center gap-1.5">
                    <span
                      aria-hidden="true"
                      className={`h-1.5 w-1.5 rounded-full shrink-0 ${
                        hasErr ? 'bg-surface-danger-solid' : 'bg-surface-success-solid'
                      }`}
                    />
                    <span className="font-medium text-ink-primary truncate">
                      {stats?.task_name || '同步批次'}
                    </span>
                  </span>
                  <span className="shrink-0 font-mono text-[11px] tabular-nums text-ink-muted">
                    <span className="text-ink-success">+{added}</span> /{' '}
                    <span className="text-ink-danger">-{deleted}</span> · {formatShortTime(ts)}
                  </span>
                </li>
              );
            })}
          </ul>
        </div>
      )}
    </section>
  );
});
