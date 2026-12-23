import type { AccountPool, GoogleAccount } from '../../../types/accounts';
import type { ActiveJob } from '../../../types/common';
import type { DriveRecord } from '../../../types/drives';
import type { SyncTask } from '../../../types/tasks';
import {
  autoMetaDownloadStreams,
  recommendedMetaDownloadStreamCap,
  resolveCarrierSummary,
} from '../../../utils/streamCalibration';
import { getEffectiveMappings } from '../taskFormHelpers';
import {
  formatMetaDownloadTooltip,
  formatTaskModeLabel,
  formatTaskScheduleLabel,
  formatTaskShortStatus,
  formatTaskSourceLabel,
} from './taskListFormatters';
import { findActiveJobForTask, type TaskListLookupIndexes } from './taskListIndexes';
import type { TaskRowDerivedState } from './tasksListTypes';

export function deriveTaskRowState({
  task,
  drives,
  pools,
  accounts,
  activeJobs,
  runningTaskId,
  indexes,
}: {
  task: SyncTask;
  drives: DriveRecord[];
  pools: AccountPool[];
  accounts: GoogleAccount[];
  activeJobs: ActiveJob[];
  runningTaskId: string;
  indexes?: TaskListLookupIndexes;
}): TaskRowDerivedState {
  const drive = indexes
    ? indexes.drivesById.get(task.drive_id)
    : drives.find((d) => d.drive_id === task.drive_id);
  const boundPool = drive?.pool_id
    ? indexes
      ? indexes.carrierIndex.poolsById.get(drive.pool_id)
      : pools.find((p) => p.id === drive.pool_id)
    : undefined;
  const carrier = resolveCarrierSummary(
    drive?.pool_id,
    drive?.account_id,
    pools,
    accounts,
    indexes?.carrierIndex
  );
  const poolSize = carrier.accountCount;
  const isLocalMeta = task.meta_download_source === 'local_mount';
  const isAutoConc = !task.num_threads || task.num_threads <= 0;
  const dlRecCap = recommendedMetaDownloadStreamCap(carrier.accountCount, carrier.projectCount);
  const effMetaConc = isAutoConc
    ? autoMetaDownloadStreams(
        carrier.accountCount,
        carrier.projectCount,
        isLocalMeta,
        task.meta_download_cap || 0
      )
    : task.num_threads;
  const metaDownloadTooltip = formatMetaDownloadTooltip({
    isAutoConc,
    isLocalMeta,
    effMetaConc,
    dlRecCap,
    accountCount: carrier.accountCount,
  });
  const mappings = getEffectiveMappings(task);
  const shortStatus = formatTaskShortStatus(task.last_status);
  const activeJob = findActiveJobForTask(task, activeJobs, indexes);
  const isTaskBusy = Boolean(activeJob) || runningTaskId === task.id;

  return {
    drive,
    boundPool,
    carrier,
    poolSize,
    isLocalMeta,
    isAutoConc,
    dlRecCap,
    effMetaConc,
    metaDownloadTooltip,
    mappings,
    shortStatus,
    activeJob,
    isTaskBusy,
    sourceLabel: formatTaskSourceLabel(task, drive),
    modeLabel: formatTaskModeLabel(task),
    scheduleLabel: formatTaskScheduleLabel(task),
  };
}
