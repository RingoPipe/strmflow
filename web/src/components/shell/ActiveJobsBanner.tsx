import { memo, useCallback, useEffect, useState } from 'react';
import { Loader2, Pause, Play, Square } from 'lucide-react';
import type { ActiveJob } from '../../types';
import { api } from '../../api';
import { getErrorMessage } from '../../utils/error';
import { useActiveJobsState, useJobAnnouncement } from '../../stores/activeJobsStore';
import { notify } from '../../stores/toastStore';
import { useConfirm } from '../UiPrimitives';

function JobElapsedSec({ job, fetchedAt }: { job: ActiveJob; fetchedAt: number }) {
  const [tick, setTick] = useState(() => Date.now());
  const isPaused = job.state === 'paused';
  useEffect(() => {
    if (isPaused) return;
    const t = setInterval(() => setTick(Date.now()), 1000);
    return () => clearInterval(t);
  }, [isPaused]);
  const deltaSincePoll = isPaused ? 0 : Math.max(0, Math.floor((tick - fetchedAt) / 1000));
  const elapsedSec =
    typeof job.elapsed_seconds === 'number'
      ? job.elapsed_seconds + deltaSincePoll
      : Math.max(0, Math.floor((tick - new Date(job.started_at).getTime()) / 1000));
  return (
    <span className="font-mono text-[11px] text-blue-600/80 dark:text-blue-400/80">
      {elapsedSec}s
    </span>
  );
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
          message: `确认停止「${job.target_name}」的${job.action_label}吗？\n\n已完成的进度会安全保留，不会破坏现有数据。`,
          confirmLabel: '确认停止',
          danger: true,
        });
        if (!ok) {
          return;
        }
      }
      try {
        if (action === 'pause') {
          await api.pauseJob(job.id);
          notify('info', `已暂停「${job.target_name}」`);
        } else if (action === 'resume') {
          await api.resumeJob(job.id);
          notify('info', `已继续「${job.target_name}」`);
        } else {
          await api.cancelJob(job.id);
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
      className="shrink-0 border-b border-blue-200/80 dark:border-blue-900/60 bg-blue-50/85 dark:bg-blue-950/45 px-4 sm:px-6 py-2 animate-tab-enter"
    >
      <div className="flex flex-wrap items-center gap-x-5 gap-y-1.5 text-xs text-blue-800 dark:text-blue-200">
        {activeJobs.map((job) => {
          const isPaused = job.state === 'paused';
          const isCancelling = job.state === 'cancelling';
          return (
            <div key={job.id} className="inline-flex items-center gap-2">
              {isPaused ? (
                <Pause
                  aria-hidden="true"
                  className="h-3.5 w-3.5 text-amber-600 dark:text-amber-400 shrink-0"
                />
              ) : (
                <Loader2
                  aria-hidden="true"
                  className="h-3.5 w-3.5 animate-spin text-blue-600 dark:text-blue-400 shrink-0"
                />
              )}
              <span className="font-semibold">{job.target_name}</span>
              <span
                className={`rounded-md px-1.5 py-0.5 text-[11px] font-medium ${
                  isPaused
                    ? 'bg-amber-100 dark:bg-amber-900/70 text-amber-800 dark:text-amber-200'
                    : 'bg-blue-100/90 dark:bg-blue-900/80 text-blue-700 dark:text-blue-200'
                }`}
              >
                {isPaused ? '已暂停' : isCancelling ? '停止中' : job.action_label}
              </span>
              <span className="text-blue-700/90 dark:text-blue-300/90">{job.phase}</span>
              <JobElapsedSec job={job} fetchedAt={jobsFetchedAt} />
              {!isCancelling && job.can_pause && (
                <button
                  type="button"
                  onClick={() => void handleJobControl(job, isPaused ? 'resume' : 'pause')}
                  className="inline-flex items-center justify-center gap-1 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 rounded-md border border-blue-300/90 dark:border-blue-700 bg-white/85 dark:bg-zinc-900/85 px-2 lg:px-1.5 py-0.5 text-[11px] font-medium text-blue-700 dark:text-blue-300 hover:bg-white dark:hover:bg-zinc-800 active:scale-[0.97] transition-all duration-150"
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
                  className="inline-flex items-center justify-center gap-1 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 rounded-md border border-red-200 dark:border-red-800/80 bg-white/85 dark:bg-zinc-900/85 px-2 lg:px-1.5 py-0.5 text-[11px] font-medium text-red-600 dark:text-red-300 hover:bg-red-50 dark:hover:bg-red-950/60 active:scale-[0.97] transition-all duration-150"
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
