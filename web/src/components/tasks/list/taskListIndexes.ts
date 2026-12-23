import type { AccountPool, GoogleAccount } from '../../../types/accounts';
import type { ActiveJob } from '../../../types/common';
import type { DriveRecord } from '../../../types/drives';
import type { SyncTask } from '../../../types/tasks';
import { buildCarrierLookupIndex, type CarrierLookupIndex } from '../../../utils/streamCalibration';

export interface IndexedActiveJob {
  job: ActiveJob;
  order: number;
}

export interface TaskListStaticIndexes {
  drivesById: Map<string, DriveRecord>;
  carrierIndex: CarrierLookupIndex;
}

export interface TaskListJobIndexes {
  taskSyncJobByTaskId: Map<string, IndexedActiveJob>;
  driveIncrementalJobByDriveId: Map<string, IndexedActiveJob>;
}

export interface TaskListLookupIndexes extends TaskListStaticIndexes, TaskListJobIndexes {}

export function buildTaskListStaticIndexes(
  drives: DriveRecord[],
  pools: AccountPool[],
  accounts: GoogleAccount[]
): TaskListStaticIndexes {
  const drivesById = new Map<string, DriveRecord>();
  for (const drive of drives) {
    if (!drivesById.has(drive.drive_id)) {
      drivesById.set(drive.drive_id, drive);
    }
  }
  const carrierIndex = buildCarrierLookupIndex(pools, accounts);
  return { drivesById, carrierIndex };
}

export function buildTaskListJobIndexes(activeJobs: ActiveJob[]): TaskListJobIndexes {
  const taskSyncJobByTaskId = new Map<string, IndexedActiveJob>();
  const driveIncrementalJobByDriveId = new Map<string, IndexedActiveJob>();

  for (let i = 0; i < activeJobs.length; i++) {
    const job = activeJobs[i];
    if (job.kind === 'task_sync' && !taskSyncJobByTaskId.has(job.target_id)) {
      taskSyncJobByTaskId.set(job.target_id, { job, order: i });
    } else if (
      job.kind === 'drive_incremental' &&
      job.target_id &&
      !driveIncrementalJobByDriveId.has(job.target_id)
    ) {
      driveIncrementalJobByDriveId.set(job.target_id, { job, order: i });
    }
  }

  return { taskSyncJobByTaskId, driveIncrementalJobByDriveId };
}

export function buildTaskListLookupIndexes(
  drives: DriveRecord[],
  pools: AccountPool[],
  accounts: GoogleAccount[],
  activeJobs: ActiveJob[]
): TaskListLookupIndexes {
  return {
    ...buildTaskListStaticIndexes(drives, pools, accounts),
    ...buildTaskListJobIndexes(activeJobs),
  };
}

export function findActiveJobForTask(
  task: SyncTask,
  activeJobs: ActiveJob[],
  jobIndexes?: TaskListJobIndexes
): ActiveJob | undefined {
  if (jobIndexes) {
    const taskSync = jobIndexes.taskSyncJobByTaskId.get(task.id);
    const driveInc = task.drive_id
      ? jobIndexes.driveIncrementalJobByDriveId.get(task.drive_id)
      : undefined;
    if (taskSync && driveInc) {
      return taskSync.order <= driveInc.order ? taskSync.job : driveInc.job;
    }
    return taskSync?.job ?? driveInc?.job;
  }
  return activeJobs.find(
    (j) =>
      (j.kind === 'task_sync' && j.target_id === task.id) ||
      (j.kind === 'drive_incremental' && Boolean(task.drive_id) && j.target_id === task.drive_id)
  );
}
