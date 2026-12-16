import { Loader2 } from 'lucide-react';
import type { ActiveJob } from '../../../types';
import { ProgressBar, tableTdCls } from '../../UiPrimitives';
import { DriveJobClock } from '../driveHelpers';
import type { DriveJobProgress, PendingDriveJob } from './driveListTypes';

export function DriveSyncProgressContent({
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
  if (activeJob) {
    return (
      <div className="space-y-1 min-w-0">
        <div className="flex items-center justify-between gap-2">
          <span className="font-mono font-semibold text-ink-success">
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
        <ProgressBar
          label={activeJob.action_label || activeJob.phase || '同步进度'}
          value={progress.percent}
          valueText={
            progress.percent !== null
              ? `${Math.round(progress.percent)}% - ${activeJob.phase}`
              : activeJob.phase || undefined
          }
          minFillPercent={4}
          fillClassName={
            activeJob.state === 'paused'
              ? 'h-full rounded-full bg-amber-500 transition-all duration-500'
              : undefined
          }
          indeterminateClassName={
            activeJob.state === 'paused' ? 'h-full w-2/5 rounded-full bg-amber-500/80' : undefined
          }
        />
        <div
          className="text-[11px] text-ink-secondary truncate max-w-full md:max-w-[240px]"
          title={activeJob.phase}
        >
          {activeJob.phase}
        </div>
      </div>
    );
  }

  if (pendingJob) {
    return (
      <div role="status" aria-live="polite" className="flex items-center gap-1.5 text-ink-info">
        <Loader2 className="h-3.5 w-3.5 animate-spin shrink-0" aria-hidden="true" />
        <span>正在启动{pendingJob.label}...</span>
      </div>
    );
  }

  return (
    <span className="font-mono font-semibold whitespace-nowrap">{totalNodes.toLocaleString()}</span>
  );
}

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
      <DriveSyncProgressContent
        totalNodes={totalNodes}
        activeJob={activeJob}
        pendingJob={pendingJob}
        progress={progress}
        jobsFetchedAt={jobsFetchedAt}
      />
    </td>
  );
}
