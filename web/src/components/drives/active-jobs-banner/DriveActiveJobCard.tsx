import { Pause, Play, Square } from 'lucide-react';
import type { ActiveJob } from '../../../types/common';
import { ProgressBar } from '../../ui/ProgressBar';
import { DriveJobClock } from '../DriveJobClock';
import {
  formatDriveJobPhaseText,
  formatDriveJobProgressCount,
  getDriveJobProgressPercent,
  getDriveJobStatusBadge,
  type DriveJobControlAction,
} from './driveJobBannerHelpers';

interface DriveActiveJobCardProps {
  job: ActiveJob;
  jobsFetchedAt: number;
  isClosing: boolean;
  controlDriveJob: (job: ActiveJob, action: DriveJobControlAction) => Promise<void>;
}

export function DriveActiveJobCard({
  job,
  jobsFetchedAt,
  isClosing,
  controlDriveJob,
}: DriveActiveJobCardProps) {
  const { label: badgeLabel, isPaused, isCancelling } = getDriveJobStatusBadge(job);
  const pct = getDriveJobProgressPercent(job);
  const phaseText = formatDriveJobPhaseText(job);
  const progressCount = formatDriveJobProgressCount(job);

  return (
    <div
      className={`rounded-lg border surface-card p-3 space-y-2 transition-colors duration-150 ${
        isPaused ? 'border-amber-500/40' : 'border-border-default'
      }`}
    >
      <div className="flex items-center justify-between gap-2 text-xs">
        <div className="flex items-center gap-1.5 min-w-0">
          <span className="font-semibold text-slate-900 dark:text-zinc-100 truncate">
            {job.target_name}
          </span>
          <span
            className={`shrink-0 rounded px-1.5 py-0.5 text-[10px] font-medium ${
              isPaused ? 'bg-surface-warning text-ink-warning' : 'bg-surface-info text-ink-info'
            }`}
          >
            {badgeLabel}
          </span>
        </div>
        <div className="flex items-center gap-2 shrink-0">
          <div className="flex items-center gap-1.5 font-mono text-[11px] text-ink-muted">
            <DriveJobClock job={job} fetchedAt={jobsFetchedAt} showSpeed />
            {pct !== null && (
              <span className={`font-semibold ${isPaused ? 'text-ink-warning' : 'text-ink-info'}`}>
                ~{pct}%
              </span>
            )}
          </div>
          {!isCancelling && job.can_pause && (
            <button
              type="button"
              disabled={isClosing}
              onClick={() => void controlDriveJob(job, isPaused ? 'resume' : 'pause')}
              className="inline-flex items-center gap-1 rounded border border-border-default bg-surface-subtle px-1.5 py-0.5 text-[11px] font-medium text-ink-secondary hover:border-border-strong hover:text-ink-primary transition-colors"
            >
              {isPaused ? (
                <>
                  <Play className="h-2.5 w-2.5" aria-hidden="true" /> 继续
                  <span className="sr-only"> {job.target_name}</span>
                </>
              ) : (
                <>
                  <Pause className="h-2.5 w-2.5" aria-hidden="true" /> 暂停
                  <span className="sr-only"> {job.target_name}</span>
                </>
              )}
            </button>
          )}
          {!isCancelling && job.can_cancel && (
            <button
              type="button"
              disabled={isClosing}
              onClick={() => void controlDriveJob(job, 'cancel')}
              className="inline-flex items-center gap-1 rounded border border-border-danger bg-surface-danger px-1.5 py-0.5 text-[11px] font-medium text-ink-danger hover:bg-surface-danger-hover transition-colors"
            >
              <Square className="h-2.5 w-2.5" aria-hidden="true" /> 停止
              <span className="sr-only"> {job.target_name}</span>
            </button>
          )}
        </div>
      </div>
      <div className="flex items-center justify-between gap-2 text-[11px] text-slate-600 dark:text-zinc-300">
        <span className="truncate">{phaseText}</span>
        {progressCount && (
          <span className="shrink-0 font-mono text-[10px] text-ink-muted">{progressCount}</span>
        )}
      </div>
      <ProgressBar
        label={`${job.target_name} ${job.action_label}进度`}
        value={pct}
        valueText={pct !== null ? `${pct}% · ${job.phase}` : job.phase}
        minFillPercent={4}
        tone={isPaused ? 'warn' : 'good'}
        trackClassName={`h-1.5 w-full overflow-hidden rounded-full ${
          isPaused ? 'bg-surface-warning' : 'bg-surface-subtle'
        }`}
        indeterminateClassName={
          isPaused ? 'h-full w-2/5 rounded-full bg-indicator-warn' : undefined
        }
      />
    </div>
  );
}
