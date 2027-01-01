import { memo, useCallback, useEffect, useRef, useState } from 'react';
import { Loader2, Pause, Play, Square } from 'lucide-react';
import type { ActiveJob } from '../../types/common';
import { authApi } from '../../api/auth';
import { getErrorMessage } from '../../utils/error';
import { useActiveJobsState, useJobAnnouncement } from '../../stores/activeJobsStore';
import { triggerJobPoll } from '../../stores/appDomainsStore';
import { notify } from '../../stores/toastStore';
import { useAnimatedPresence } from '../../hooks/useAnimatedPresence';
import { useInert } from '../../hooks/useInert';
import { useJobElapsed } from '../../hooks/useJobElapsed';
import { useConfirm } from '../ui/confirmContext';

function JobElapsedSec({ job, fetchedAt }: { job: ActiveJob; fetchedAt: number }) {
  const elapsedSec = useJobElapsed(job, fetchedAt);
  return <span className="font-mono text-[11px] text-ink-muted tabular-nums">{elapsedSec}s</span>;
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

export const ActiveJobsBanner = memo(function ActiveJobsBanner() {
  const { activeJobs, jobsFetchedAt } = useActiveJobsState();
  const confirmDialog = useConfirm();
  const mountedRef = useRef(true);
  const pendingJobIdsRef = useRef<Set<string>>(new Set());
  const [pendingJobIds, setPendingJobIds] = useState<Set<string>>(() => new Set());

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const handleJobControl = useCallback(
    async (job: ActiveJob, action: 'pause' | 'resume' | 'cancel') => {
      if (pendingJobIdsRef.current.has(job.id)) {
        return;
      }
      pendingJobIdsRef.current.add(job.id);
      setPendingJobIds(new Set(pendingJobIdsRef.current));
      try {
        if (action === 'cancel') {
          const ok = await confirmDialog({
            title: '停止后台任务',
            message: `确认停止「${job.target_name}」的${job.action_label}？\n已完成的进度会保留，不会影响现有数据。`,
            confirmLabel: '确认停止',
            danger: true,
          });
          if (!ok || !mountedRef.current) {
            return;
          }
        }
        if (action === 'pause') {
          await authApi.pauseJob(job.id);
          if (!mountedRef.current) return;
          notify('info', `已暂停「${job.target_name}」`);
        } else if (action === 'resume') {
          await authApi.resumeJob(job.id);
          if (!mountedRef.current) return;
          notify('info', `已继续「${job.target_name}」`);
        } else {
          await authApi.cancelJob(job.id);
          if (!mountedRef.current) return;
          notify('info', `正在安全停止「${job.target_name}」...`);
        }
        triggerJobPoll();
      } catch (e: unknown) {
        if (mountedRef.current) {
          notify('error', getErrorMessage(e));
        }
      } finally {
        pendingJobIdsRef.current.delete(job.id);
        if (mountedRef.current) {
          setPendingJobIds(new Set(pendingJobIdsRef.current));
        }
      }
    },
    [confirmDialog]
  );

  const hasActiveJobs = activeJobs.length > 0;
  const { mounted, state, onAnimationEnd } = useAnimatedPresence(hasActiveJobs);
  const lastSnapshotRef = useRef<{ activeJobs: ActiveJob[]; jobsFetchedAt: number }>({
    activeJobs,
    jobsFetchedAt,
  });
  if (hasActiveJobs) {
    lastSnapshotRef.current = { activeJobs, jobsFetchedAt };
  }

  const isClosing = state === 'closed';
  const sectionRef = useInert(mounted && isClosing);

  if (!mounted) {
    return null;
  }

  const renderedJobs = hasActiveJobs ? activeJobs : lastSnapshotRef.current.activeJobs;
  const renderedFetchedAt = hasActiveJobs ? jobsFetchedAt : lastSnapshotRef.current.jobsFetchedAt;

  return (
    <section
      ref={sectionRef}
      aria-label="后台运行任务"
      aria-hidden={isClosing || undefined}
      data-state={state}
      onAnimationEnd={onAnimationEnd}
      className={`shrink-0 border-b border-border-default bg-surface-subtle/90 px-4 sm:px-6 py-2 data-[state=open]:animate-banner-in data-[state=closed]:animate-banner-out ${
        isClosing ? 'pointer-events-none' : ''
      }`.trim()}
    >
      <div className="flex flex-wrap items-center gap-x-5 gap-y-1.5 text-xs text-ink-secondary">
        {renderedJobs.map((job) => {
          const isPaused = job.state === 'paused';
          const isCancelling = job.state === 'cancelling';
          const isJobBusy = pendingJobIds.has(job.id);
          return (
            <div key={job.id} className="inline-flex items-center gap-2">
              {isPaused ? (
                <Pause aria-hidden="true" className="h-3.5 w-3.5 text-ink-warning shrink-0" />
              ) : (
                <Loader2
                  aria-hidden="true"
                  className="h-3.5 w-3.5 animate-spin text-ink-success shrink-0"
                />
              )}
              <span className="font-semibold text-ink-primary">{job.target_name}</span>
              <span
                className={`rounded-[5px] border px-1.5 py-0.5 font-mono text-[11px] leading-none font-medium ${
                  isPaused
                    ? 'border-border-warning bg-surface-warning text-ink-warning'
                    : 'border-border-default bg-surface-card text-ink-secondary'
                }`}
              >
                {isPaused ? '已暂停' : isCancelling ? '停止中' : job.action_label}
              </span>
              <span className="text-ink-muted">{job.phase}</span>
              <JobElapsedSec job={job} fetchedAt={renderedFetchedAt} />
              {!isCancelling && job.can_pause && (
                <button
                  type="button"
                  disabled={isClosing || isJobBusy}
                  aria-busy={isJobBusy || undefined}
                  onClick={() => void handleJobControl(job, isPaused ? 'resume' : 'pause')}
                  className="inline-flex items-center justify-center gap-1 min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 rounded-md border border-border-default bg-surface-card px-2 lg:px-1.5 py-0.5 text-[11px] font-medium text-ink-secondary hover:bg-surface-subtle hover:border-border-strong hover:text-ink-primary active:scale-[0.97] transition-all duration-150 disabled:opacity-50"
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
                  disabled={isClosing || isJobBusy}
                  aria-busy={isJobBusy || undefined}
                  onClick={() => void handleJobControl(job, 'cancel')}
                  className="inline-flex items-center justify-center gap-1 min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 rounded-md border border-border-danger bg-surface-danger px-2 lg:px-1.5 py-0.5 text-[11px] font-medium text-ink-danger hover:bg-surface-danger-hover active:scale-[0.97] transition-all duration-150 disabled:opacity-50"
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
