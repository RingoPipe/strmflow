import { memo, useCallback } from 'react';
import { Loader2, Pause, Play, Square } from 'lucide-react';
import type { ActiveJob } from '../../types';
import { authApi } from '../../api/auth';
import { getErrorMessage } from '../../utils/error';
import { useActiveJobsState, useJobAnnouncement } from '../../stores/activeJobsStore';
import { notify } from '../../stores/toastStore';
import { useJobElapsed } from '../../hooks/useJobElapsed';
import { useConfirm } from '../UiPrimitives';

function JobElapsedSec({ job, fetchedAt }: { job: ActiveJob; fetchedAt: number }) {
  const elapsedSec = useJobElapsed(job, fetchedAt);
  return <span className="font-mono text-[11px] text-ink-info">{elapsedSec}s</span>;
}

export const JobStatusAnnouncer = memo(function JobStatusAnnouncer() {
  const jobAnnouncement = useJobAnnouncement();
  return (
    <div
      role="status"
      aria-live="polite"
      aria-atomic="true"
      data-testid="job-status-announcer"
      className="sr-only"
    >
      {jobAnnouncement}
    </div>
  );
});

interface ActiveJobsBannerProps {
  onTriggerJobPoll: () => void;
}

export const ActiveJobsBanner = memo(function ActiveJobsBanner({
  onTriggerJobPoll,
}: ActiveJobsBannerProps) {
  const { activeJobs, jobsFetchedAt } = useActiveJobsState();
  const confirmDialog = useConfirm();

  const handleJobControl = useCallback(
    async (job: ActiveJob, action: 'pause' | 'resume' | 'cancel') => {
      if (action === 'cancel') {
        const ok = await confirmDialog({
          title: '停止后台任务',
          message: `确认停止「${job.target_name}」的${job.action_label}？\n已完成的进度会保留，不会影响现有数据。`,
          confirmLabel: '确认停止',
          danger: true,
        });
        if (!ok) {
          return;
        }
      }
      try {
        if (action === 'pause') {
          await authApi.pauseJob(job.id);
          notify('info', `已暂停「${job.target_name}」`);
        } else if (action === 'resume') {
          await authApi.resumeJob(job.id);
          notify('info', `已继续「${job.target_name}」`);
        } else {
          await authApi.cancelJob(job.id);
          notify('info', `正在安全停止「${job.target_name}」...`);
        }
        onTriggerJobPoll();
      } catch (e: unknown) {
        notify('error', getErrorMessage(e));
      }
    },
    [confirmDialog, onTriggerJobPoll]
  );

  if (activeJobs.length === 0) {
    return null;
  }

  return (
    <section
      aria-label="后台运行任务"
      className="shrink-0 border-b border-border-info bg-surface-info px-4 sm:px-6 py-2 animate-tab-enter"
    >
      <div className="flex flex-wrap items-center gap-x-5 gap-y-1.5 text-xs text-ink-info">
        {activeJobs.map((job) => {
          const isPaused = job.state === 'paused';
          const isCancelling = job.state === 'cancelling';
          return (
            <div key={job.id} className="inline-flex items-center gap-2">
              {isPaused ? (
                <Pause aria-hidden="true" className="h-3.5 w-3.5 text-ink-warning shrink-0" />
              ) : (
                <Loader2
                  aria-hidden="true"
                  className="h-3.5 w-3.5 animate-spin text-ink-info shrink-0"
                />
              )}
              <span className="font-semibold">{job.target_name}</span>
              <span
                className={`rounded-md px-1.5 py-0.5 text-[11px] font-medium ${
                  isPaused
                    ? 'bg-surface-warning-hover text-ink-warning'
                    : 'bg-surface-info-hover text-ink-info'
                }`}
              >
                {isPaused ? '已暂停' : isCancelling ? '停止中' : job.action_label}
              </span>
              <span className="text-ink-info">{job.phase}</span>
              <JobElapsedSec job={job} fetchedAt={jobsFetchedAt} />
              {!isCancelling && job.can_pause && (
                <button
                  type="button"
                  onClick={() => void handleJobControl(job, isPaused ? 'resume' : 'pause')}
                  className="inline-flex items-center justify-center gap-1 min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 rounded-md border border-border-info bg-white dark:bg-zinc-900 px-2 lg:px-1.5 py-0.5 text-[11px] font-medium text-ink-info hover:bg-surface-info-hover active:scale-[0.97] transition-all duration-150"
                >
                  {isPaused ? (
                    <>
                      <Play className="h-2.5 w-2.5" aria-hidden="true" /> 继续
                    </>
                  ) : (
                    <>
                      <Pause className="h-2.5 w-2.5" aria-hidden="true" /> 暂停
                    </>
                  )}
                </button>
              )}
              {!isCancelling && job.can_cancel && (
                <button
                  type="button"
                  onClick={() => void handleJobControl(job, 'cancel')}
                  className="inline-flex items-center justify-center gap-1 min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 rounded-md border border-border-danger bg-surface-danger px-2 lg:px-1.5 py-0.5 text-[11px] font-medium text-ink-danger hover:bg-surface-danger-hover active:scale-[0.97] transition-all duration-150"
                >
                  <Square className="h-2.5 w-2.5" aria-hidden="true" /> 停止
                </button>
              )}
            </div>
          );
        })}
      </div>
    </section>
  );
});
