import type { ActiveJob } from '../../../types/common';
import type { PendingApprovalBatch } from '../../../types/tasks';

export type BatchSelectionMap = Record<string, Record<string, boolean>>;

export function pruneRunningJobByBatch(
  prev: Record<string, string>,
  approvals: PendingApprovalBatch[],
  activeJobs: ActiveJob[],
  isPendingJob: (jobId: string) => boolean
): Record<string, string> {
  const entries = Object.entries(prev);
  if (entries.length === 0) {
    return prev;
  }
  const approvalIds = new Set(approvals.map((b) => b.id));
  const activeJobIds = new Set(activeJobs.map((j) => j.id));
  let changed = false;
  const next: Record<string, string> = {};
  for (const [batchId, jobId] of entries) {
    const stillInList = approvalIds.has(batchId);
    const stillActive = activeJobIds.has(jobId) || isPendingJob(jobId);
    if (stillInList && stillActive) {
      next[batchId] = jobId;
    } else {
      changed = true;
    }
  }
  return changed ? next : prev;
}

export function computeRunningBatchIds(
  approvals: PendingApprovalBatch[],
  activeJobs: ActiveJob[],
  runningJobByBatch: Record<string, string>
): Set<string> {
  const set = new Set<string>();
  for (const b of approvals) {
    const trackedJobId = runningJobByBatch[b.id];
    const hasMatchingActiveJob = activeJobs.some(
      (j) =>
        j.kind === 'approval_execute' &&
        (j.id === trackedJobId || (Boolean(b.task_id) && j.target_id === b.task_id))
    );
    if (trackedJobId || hasMatchingActiveJob) {
      set.add(b.id);
    }
  }
  return set;
}

export function toggleBatchItemSelection(
  prev: BatchSelectionMap,
  batchId: string,
  itemKey: string
): BatchSelectionMap {
  const cur = prev[batchId] ?? {};
  return {
    ...prev,
    [batchId]: {
      ...cur,
      [itemKey]: !cur[itemKey],
    },
  };
}

export function setBatchSelection(
  prev: BatchSelectionMap,
  batchId: string,
  keys: string[],
  checked: boolean
): BatchSelectionMap {
  const nextMap: Record<string, boolean> = {};
  for (const k of keys) {
    nextMap[k] = checked;
  }
  return { ...prev, [batchId]: nextMap };
}

export function clearBatchSelection(prev: BatchSelectionMap, batchId: string): BatchSelectionMap {
  if (!(batchId in prev)) return prev;
  const next = { ...prev };
  delete next[batchId];
  return next;
}

export function formatRejectAllMessage(count: number): string {
  return `已忽略全部 ${count} 条待办批次`;
}

export function formatStartApproveOversizedMessage(
  message: string | undefined,
  selectedCount: number
): string {
  return message || `已提交后台流式拉取 ${selectedCount} 个超大元数据，可在顶部任务栏查看实时进度`;
}

export function formatRejectOversizedMessage(taskName: string, mute?: boolean): string {
  return mute
    ? `已忽略并关闭任务「${taskName}」的超大元数据提醒`
    : '已全部忽略（后续不再对这些文件重复提醒）';
}

export function formatApproveDeleteMessage(strmDeleted: number, metaDeletedOrGc?: number): string {
  const metaDeleted = metaDeletedOrGc ?? 0;
  return metaDeleted > 0
    ? `已放行删除 ${strmDeleted} 个 STRM、${metaDeleted} 个元数据`
    : `已放行删除 ${strmDeleted} 个 STRM`;
}
