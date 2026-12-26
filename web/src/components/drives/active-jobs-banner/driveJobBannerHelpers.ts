import type { ActiveJob } from '../../../types/common';
import type { DriveRecord } from '../../../types/drives';

export interface DrivePendingJobInfo {
  label: string;
  startedAt: number;
}

export type DriveJobControlAction = 'pause' | 'resume' | 'cancel';

export interface DriveJobsBannerSnapshot {
  drives: DriveRecord[];
  driveActiveJobs: ActiveJob[];
  driveJobById: Map<string, ActiveJob>;
  pendingJobs: Record<string, DrivePendingJobInfo>;
  jobsFetchedAt: number;
}

export interface DriveJobStatusBadge {
  label: string;
  isPaused: boolean;
  isCancelling: boolean;
}

export interface UnmatchedPendingDriveJob {
  driveId: string;
  driveName: string;
  label: string;
}

export function countUniqueActiveDriveJobs(
  driveActiveJobs: ActiveJob[],
  pendingJobs: Record<string, DrivePendingJobInfo>
): number {
  return new Set([...driveActiveJobs.map((job) => job.target_id), ...Object.keys(pendingJobs)])
    .size;
}

export function getDriveJobProgressPercent(job: ActiveJob): number | null {
  if (typeof job.total !== 'number' || !Number.isFinite(job.total) || job.total <= 0) {
    return null;
  }
  const phase = typeof job.phase === 'string' ? job.phase : '';
  if (phase.includes('写入 SQLite')) {
    return 99;
  }
  const processed =
    typeof job.processed === 'number' && Number.isFinite(job.processed) ? job.processed : 0;
  return Math.max(0, Math.min(98, Math.round((processed / job.total) * 100)));
}

export function getDriveJobStatusBadge(job: ActiveJob): DriveJobStatusBadge {
  const isPaused = job.state === 'paused';
  const isCancelling = job.state === 'cancelling';
  const label = isPaused ? '已暂停' : isCancelling ? '停止中' : job.action_label;
  return { label, isPaused, isCancelling };
}

export function formatDriveJobPhaseText(job: ActiveJob): string {
  const phase = typeof job.phase === 'string' ? job.phase : '';
  return job.state === 'paused' ? `已暂停 · ${phase}` : phase;
}

export function formatDriveJobProgressCount(job: ActiveJob): string | null {
  if (typeof job.total !== 'number' || !Number.isFinite(job.total) || job.total <= 0) {
    return null;
  }
  const processed =
    typeof job.processed === 'number' && Number.isFinite(job.processed)
      ? Math.max(0, Math.floor(job.processed))
      : 0;
  return `${processed.toLocaleString()} / 预估 ${Math.floor(job.total).toLocaleString()}`;
}

export function getUnmatchedPendingJobs(
  pendingJobs: Record<string, DrivePendingJobInfo>,
  driveJobById: Map<string, ActiveJob>,
  drives: DriveRecord[]
): UnmatchedPendingDriveJob[] {
  return Object.entries(pendingJobs)
    .filter(([driveId]) => !driveJobById.has(driveId))
    .map(([driveId, info]) => {
      const drive = drives.find((item) => item.drive_id === driveId);
      return {
        driveId,
        driveName: drive?.drive_name || driveId,
        label: info.label,
      };
    });
}
