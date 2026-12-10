import { Loader2 } from 'lucide-react';
import type { ActiveJob } from '../../../types';
import { tableTdCls } from '../../UiPrimitives';
import { DriveJobClock } from '../driveHelpers';
import type { DriveJobProgress, PendingDriveJob } from './driveListTypes';

export function DriveSyncProgressCell({
  totalNodes,
  activeJob,
  pendingJob,
  progress,
  jobsFetchedAt,
}: {
  totalNodes: number;
  activeJob?: ActiveJob;
  pendingJob?: PendingDriveJob;
  progress: DriveJobProgress;
  jobsFetchedAt: number;
}) {
  return (
    <td className={`${tableTdCls} text-xs min-w-[200px]`}>
      {activeJob ? (
        <div className="space-y-1">
          <div className="flex items-center justify-between gap-2">
            <span className="font-mono font-semibold text-blue-700 dark:text-blue-300">
              {activeJob.processed.toLocaleString()}
              {progress.hasTotal && typeof activeJob.total === 'number' && (
                <span className="font-normal text-ink-muted">
                  {' '}
                  / ~{activeJob.total.toLocaleString()}
                </span>
              )}
            </span>
            <DriveJobClock
              job={activeJob}
              fetchedAt={jobsFetchedAt}
              className="font-mono text-[10px] text-ink-muted"
            />
          </div>
          <div
            role="progressbar"
            aria-label={activeJob.action_label || activeJob.phase || '同步进度'}
            aria-valuemin={progress.percent !== null ? 0 : undefined}
            aria-valuemax={progress.percent !== null ? 100 : undefined}
            aria-valuenow={progress.percent !== null ? Math.round(progress.percent) : undefined}
            aria-valuetext={
              progress.percent !== null
                ? `${Math.round(progress.percent)}% - ${activeJob.phase}`
                : activeJob.phase || undefined
            }
            className="h-1.5 w-full overflow-hidden rounded-full bg-blue-100 dark:bg-zinc-800"
          >
            {progress.percent !== null ? (
              <div
                className="h-full rounded-full bg-blue-600 dark:bg-blue-500 transition-all duration-500"
                style={{ width: `${Math.max(4, progress.percent)}%` }}
              />
            ) : (
              <div className="h-full w-2/5 rounded-full bg-blue-500/90 animate-pulse" />
            )}
          </div>
          <div
            className="text-[11px] text-blue-700/90 dark:text-blue-300/90 truncate max-w-[240px]"
            title={activeJob.phase}
          >
            {activeJob.phase}
          </div>
        </div>
      ) : pendingJob ? (
        <div
          role="status"
          aria-live="polite"
          className="flex items-center gap-1.5 text-blue-600 dark:text-blue-400"
        >
          <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
          <span>正在启动{pendingJob.label}...</span>
        </div>
      ) : (
        <span className="font-mono font-semibold whitespace-nowrap">
          {totalNodes.toLocaleString()}
        </span>
      )}
    </td>
  );
}
