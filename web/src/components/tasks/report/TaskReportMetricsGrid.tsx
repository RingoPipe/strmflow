import type { SyncExecutionStats } from '../../../types/tasks';
import { buildReportMetricItems } from './taskReportHelpers';

interface TaskReportMetricsGridProps {
  report: SyncExecutionStats;
  dupSkippedCount: number;
  oversizedSkippedCount: number;
}

export function TaskReportMetricsGrid({
  report,
  dupSkippedCount,
  oversizedSkippedCount,
}: TaskReportMetricsGridProps) {
  const metrics = buildReportMetricItems(report, dupSkippedCount, oversizedSkippedCount);

  return (
    <dl
      className={`grid grid-cols-2 sm:grid-cols-4 ${
        dupSkippedCount > 0 || oversizedSkippedCount > 0 ? 'lg:grid-cols-8' : 'lg:grid-cols-7'
      } gap-2 text-center`}
    >
      {metrics.map((x) => (
        <div
          key={x.k}
          className={`rounded border p-2 ${
            x.warn ? 'border-border-warning bg-surface-warning/70' : 'border-border-default'
          }`}
        >
          <dt
            className={`text-[11px] ${
              x.warn ? 'text-amber-700 dark:text-amber-300 font-medium' : 'text-ink-muted'
            }`}
          >
            {x.k}
          </dt>
          <dd
            className={`font-mono text-sm font-semibold mt-0.5 tabular-nums ${
              x.warn ? 'text-amber-800 dark:text-amber-200' : ''
            }`}
          >
            {x.v}
          </dd>
        </div>
      ))}
    </dl>
  );
}
