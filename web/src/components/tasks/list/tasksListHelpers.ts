import type { AccountPool, GoogleAccount } from '../../../types/accounts';
import type { ActiveJob } from '../../../types/common';
import type { DriveRecord } from '../../../types/drives';
import type { SyncTask } from '../../../types/tasks';
import {
  autoMetaDownloadStreams,
  buildCarrierLookupIndex,
  formatPerAccountLoad,
  recommendedMetaDownloadStreamCap,
  resolveCarrierSummary,
  type CarrierLookupIndex,
} from '../../../utils/streamCalibration';
import { getEffectiveMappings } from '../taskFormHelpers';
import type { StatusFilterOption, TaskRowDerivedState } from './tasksListTypes';

export function buildStatusFilterOptions(tasks: SyncTask[]): StatusFilterOption[] {
  const enabledCount = tasks.filter((x) => x.enabled).length;
  return [
    { key: 'all', label: `全部 (${tasks.length})` },
    { key: 'on', label: `启用 (${enabledCount})` },
    { key: 'off', label: `停用 (${tasks.length - enabledCount})` },
  ];
}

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

export function formatTaskShortStatus(lastStatus?: string | null): string {
  return !lastStatus || lastStatus.includes('可点击') ? '未运行' : lastStatus;
}

export function formatTaskSourceLabel(task: SyncTask, drive?: DriveRecord): string {
  return drive?.drive_name || (task.drive_id ? task.drive_id : '纯本地挂载目录');
}

export function formatTaskModeLabel(task: SyncTask): string {
  return task.strm_mode === 'local' ? '本地路径' : `${task.cloud_link_type.toUpperCase()} 直链`;
}

export function formatTaskScheduleLabel(task: SyncTask): string {
  return (
    [
      task.realtime_webhook_enabled && 'Webhook',
      task.poll_interval_seconds > 0 && `${task.poll_interval_seconds}s轮询`,
    ]
      .filter(Boolean)
      .join(' + ') || '手动触发'
  );
}

export function formatMetaDownloadTooltip({
  isAutoConc,
  isLocalMeta,
  effMetaConc,
  dlRecCap,
  accountCount,
}: {
  isAutoConc: boolean;
  isLocalMeta: boolean;
  effMetaConc: number;
  dlRecCap: number;
  accountCount: number;
}): string {
  if (isAutoConc) {
    return `元数据下载流自动适配：${
      isLocalMeta
        ? '本地挂载模式温和 4 流'
        : `Drive API 当前自动 ${effMetaConc} 流（推荐上限 ${dlRecCap} 流 · 均摊 ${formatPerAccountLoad(effMetaConc, accountCount)}）`
    }`;
  }
  return `元数据下载流手动指定为 ${effMetaConc} 流（推荐上限 ${dlRecCap} 流）`;
}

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
