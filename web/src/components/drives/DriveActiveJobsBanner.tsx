import { useEffect, useRef } from 'react';
import { Loader2 } from 'lucide-react';
import type { ActiveJob } from '../../types/common';
import type { DriveRecord } from '../../types/drives';
import { useAnimatedPresence } from '../../hooks/useAnimatedPresence';
import { DriveActiveJobCard } from './active-jobs-banner/DriveActiveJobCard';
import { DrivePendingJobCard } from './active-jobs-banner/DrivePendingJobCard';
import {
  countUniqueActiveDriveJobs,
  getUnmatchedPendingJobs,
  type DriveJobControlAction,
  type DriveJobsBannerSnapshot,
  type DrivePendingJobInfo,
} from './active-jobs-banner/driveJobBannerHelpers';

export function DriveActiveJobsBanner({
  drives,
  driveActiveJobs,
  driveJobById,
  pendingJobs,
  jobsFetchedAt,
  controlDriveJob,
}: {
  drives: DriveRecord[];
  driveActiveJobs: ActiveJob[];
  driveJobById: Map<string, ActiveJob>;
  pendingJobs: Record<string, DrivePendingJobInfo>;
  jobsFetchedAt: number;
  controlDriveJob: (job: ActiveJob, action: DriveJobControlAction) => Promise<void>;
}) {
  const hasJobs = driveActiveJobs.length > 0 || Object.keys(pendingJobs).length > 0;
  const { mounted, state, onAnimationEnd } = useAnimatedPresence(hasJobs);
  const bannerRef = useRef<HTMLDivElement | null>(null);
  const lastSnapshotRef = useRef<DriveJobsBannerSnapshot>({
    drives,
    driveActiveJobs,
    driveJobById,
    pendingJobs,
    jobsFetchedAt,
  });
  if (hasJobs) {
    lastSnapshotRef.current = {
      drives,
      driveActiveJobs,
      driveJobById,
      pendingJobs,
      jobsFetchedAt,
    };
  }

  const isClosing = state === 'closed';

  useEffect(() => {
    if (!isClosing) return;
    const container = bannerRef.current;
    const active = document.activeElement;
    if (container && active instanceof HTMLElement && container.contains(active)) {
      active.blur();
    }
  }, [isClosing]);

  if (!mounted) {
    return null;
  }

  const snapshot: DriveJobsBannerSnapshot = hasJobs
    ? { drives, driveActiveJobs, driveJobById, pendingJobs, jobsFetchedAt }
    : lastSnapshotRef.current;

  const uniqueJobCount = countUniqueActiveDriveJobs(snapshot.driveActiveJobs, snapshot.pendingJobs);
  const unmatchedPendingJobs = getUnmatchedPendingJobs(
    snapshot.pendingJobs,
    snapshot.driveJobById,
    snapshot.drives
  );

  return (
    <div
      ref={bannerRef}
      role="region"
      aria-label="网盘同步进行中"
      aria-hidden={isClosing || undefined}
      data-state={state}
      onAnimationEnd={onAnimationEnd}
      className={`rounded-xl border border-border-default bg-surface-subtle/60 p-3.5 space-y-2.5 data-[state=open]:animate-banner-in data-[state=closed]:animate-banner-out ${
        isClosing ? 'pointer-events-none' : ''
      }`.trim()}
    >
      <div className="flex items-center justify-between gap-2 text-xs">
        <div aria-live="polite" className="flex items-center gap-2 font-semibold text-ink-primary">
          <Loader2 className="h-3.5 w-3.5 animate-spin text-ink-success" aria-hidden="true" />
          <span>网盘同步进行中（{uniqueJobCount} 个活跃任务）</span>
        </div>
        <span className="text-[11px] text-ink-muted">
          每页实时刷新 · 完成后自动更新节点数与游标
        </span>
      </div>

      <div className="grid grid-cols-1 lg:grid-cols-2 gap-2.5">
        {snapshot.driveActiveJobs.map((job) => (
          <DriveActiveJobCard
            key={job.id}
            job={job}
            jobsFetchedAt={snapshot.jobsFetchedAt}
            isClosing={isClosing}
            controlDriveJob={controlDriveJob}
          />
        ))}
        {unmatchedPendingJobs.map((pending) => (
          <DrivePendingJobCard
            key={`pending-${pending.driveId}`}
            driveName={pending.driveName}
            label={pending.label}
          />
        ))}
      </div>
    </div>
  );
}
