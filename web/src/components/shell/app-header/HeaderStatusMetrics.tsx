import { memo } from 'react';
import { useOverviewSelector } from '../../../stores/overviewStore';

export interface HeaderStatusMetricsProps {
  driveCount: number;
  taskCount: number;
}

export const HeaderStatusMetrics = memo(function HeaderStatusMetrics({
  driveCount,
  taskCount,
}: HeaderStatusMetricsProps) {
  const enabledTasks = useOverviewSelector((ov) => ov?.enabled_tasks ?? 0);
  const uptimeDisplay = useOverviewSelector((ov) => ov?.uptime_display || '-');
  return (
    <div
      role="group"
      aria-label="系统状态概览"
      className="hidden md:flex items-center gap-3 pr-1 text-xs leading-none text-ink-muted tabular-nums"
    >
      <span>
        网盘 <b className="font-medium text-ink-primary">{driveCount}</b>
      </span>
      <span aria-hidden="true" className="h-3 w-px bg-border-default" />
      <span>
        任务{' '}
        <b className="font-medium text-ink-primary">
          {enabledTasks}/{taskCount}
        </b>
      </span>
      <span aria-hidden="true" className="h-3 w-px bg-border-default" />
      <span>
        运行 <b className="font-medium text-ink-primary">{uptimeDisplay}</b>
      </span>
    </div>
  );
});
