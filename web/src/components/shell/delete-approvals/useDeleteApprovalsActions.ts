import { useEffect, useMemo, useRef, useState } from 'react';
import type { PendingApprovalBatch } from '../../../types/tasks';
import { tasksApi } from '../../../api/tasks';
import { getErrorMessage } from '../../../utils/error';
import {
  getActiveJobsSessionEpoch,
  isTrackedJobPending,
  trackStartedJob,
  useActiveJobsState,
} from '../../../stores/activeJobsStore';
import {
  refreshApprovalsDomain,
  triggerJobPoll,
  useApprovals,
} from '../../../stores/appDomainsStore';
import { notify } from '../../../stores/toastStore';
import { getApprovalsModalTitle } from './approvalFormatters';

interface UseDeleteApprovalsActionsOptions {
  onClose: () => void;
}

export function useDeleteApprovalsActions({ onClose }: UseDeleteApprovalsActionsOptions) {
  const approvals = useApprovals();
  const [approvalBusyId, setApprovalBusyId] = useState('');
  const [runningJobByBatch, setRunningJobByBatch] = useState<Record<string, string>>({});
  const [selectedByBatch, setSelectedByBatch] = useState<Record<string, Record<string, boolean>>>(
    {}
  );
  const { activeJobs, jobsFetchedAt } = useActiveJobsState();
  const mountedRef = useRef(true);

  const isActiveSession = (sessionEpoch: number) =>
    mountedRef.current && getActiveJobsSessionEpoch() === sessionEpoch;

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    setRunningJobByBatch((prev) => {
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
        const stillActive = activeJobIds.has(jobId) || isTrackedJobPending(jobId);
        if (stillInList && stillActive) {
          next[batchId] = jobId;
        } else {
          changed = true;
        }
      }
      return changed ? next : prev;
    });
  }, [activeJobs, jobsFetchedAt, approvals]);

  const runningBatchIds = useMemo(() => {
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
  }, [approvals, activeJobs, runningJobByBatch]);

  const hasAnyRunningApproval = runningBatchIds.size > 0;

  const hasOversized = useMemo(
    () => approvals.some((b) => b.kind === 'oversized_meta'),
    [approvals]
  );
  const hasDelete = useMemo(() => approvals.some((b) => b.kind !== 'oversized_meta'), [approvals]);
  const modalTitle = getApprovalsModalTitle(approvals.length, hasOversized, hasDelete);

  const toggleItem = (batchId: string, itemKey: string) => {
    setSelectedByBatch((prev) => {
      const cur = prev[batchId] ?? {};
      return {
        ...prev,
        [batchId]: {
          ...cur,
          [itemKey]: !cur[itemKey],
        },
      };
    });
  };

  const setBatchAll = (batchId: string, keys: string[], checked: boolean) => {
    setSelectedByBatch((prev) => {
      const nextMap: Record<string, boolean> = {};
      for (const k of keys) {
        nextMap[k] = checked;
      }
      return { ...prev, [batchId]: nextMap };
    });
  };

  const rejectAllBatches = async () => {
    const sessionEpoch = getActiveJobsSessionEpoch();
    let rejectedCount = 0;
    setApprovalBusyId('__all__');
    try {
      for (const b of approvals) {
        if (!isActiveSession(sessionEpoch)) {
          return;
        }
        await tasksApi.rejectBatch(b.id);
        rejectedCount += 1;
      }
      if (!isActiveSession(sessionEpoch)) {
        return;
      }
      notify('info', `已忽略全部 ${approvals.length} 条待办批次`);
      onClose();
      await refreshApprovalsDomain();
    } catch (e: unknown) {
      if (!isActiveSession(sessionEpoch)) {
        return;
      }
      notify('error', getErrorMessage(e));
      if (rejectedCount > 0) {
        await refreshApprovalsDomain();
      }
    } finally {
      if (mountedRef.current) {
        setApprovalBusyId('');
      }
    }
  };

  const startApproveOversizedBatch = async (
    batch: PendingApprovalBatch,
    selectedKeys: string[]
  ) => {
    const sessionEpoch = getActiveJobsSessionEpoch();
    setApprovalBusyId(batch.id);
    try {
      const rep = await tasksApi.startApproveBatch(batch.id, selectedKeys);
      if (!isActiveSession(sessionEpoch)) {
        return;
      }
      setSelectedByBatch((prev) => {
        if (!(batch.id in prev)) return prev;
        const next = { ...prev };
        delete next[batch.id];
        return next;
      });
      if (rep.started && rep.job_id) {
        trackStartedJob({
          id: rep.job_id,
          kind: 'approval_execute',
          targetName: batch.task_name,
          actionLabel: '放行拉取超大元数据',
        });
        setRunningJobByBatch((prev) => ({ ...prev, [batch.id]: rep.job_id }));
      }
      notify(
        'info',
        rep.message ||
          `已提交后台流式拉取 ${selectedKeys.length} 个超大元数据，可在顶部任务栏查看实时进度`
      );
      triggerJobPoll();
    } catch (e: unknown) {
      if (!isActiveSession(sessionEpoch)) {
        return;
      }
      notify('error', getErrorMessage(e));
    } finally {
      if (mountedRef.current) {
        setApprovalBusyId('');
      }
    }
  };

  const rejectOversizedBatch = async (
    batch: PendingApprovalBatch,
    options?: { mute?: boolean }
  ) => {
    const sessionEpoch = getActiveJobsSessionEpoch();
    setApprovalBusyId(batch.id);
    try {
      if (options?.mute) {
        await tasksApi.rejectBatch(batch.id, { mute: true });
      } else {
        await tasksApi.rejectBatch(batch.id);
      }
      if (!isActiveSession(sessionEpoch)) {
        return;
      }
      notify(
        'info',
        options?.mute
          ? `已忽略并关闭任务「${batch.task_name}」的超大元数据提醒`
          : '已全部忽略（后续不再对这些文件重复提醒）'
      );
      await refreshApprovalsDomain();
    } catch (e: unknown) {
      if (!isActiveSession(sessionEpoch)) {
        return;
      }
      notify('error', getErrorMessage(e));
    } finally {
      if (mountedRef.current) {
        setApprovalBusyId('');
      }
    }
  };

  const approveDeleteBatch = async (batch: PendingApprovalBatch) => {
    const sessionEpoch = getActiveJobsSessionEpoch();
    setApprovalBusyId(batch.id);
    try {
      const rep = await tasksApi.approveBatch(batch.id);
      if (!isActiveSession(sessionEpoch)) {
        return;
      }
      const metaDeleted = rep.meta_deleted_or_gc ?? 0;
      notify(
        'success',
        metaDeleted > 0
          ? `已放行删除 ${rep.strm_deleted} 个 STRM、${metaDeleted} 个元数据`
          : `已放行删除 ${rep.strm_deleted} 个 STRM`
      );
      await refreshApprovalsDomain();
    } catch (e: unknown) {
      if (!isActiveSession(sessionEpoch)) {
        return;
      }
      notify('error', getErrorMessage(e));
    } finally {
      if (mountedRef.current) {
        setApprovalBusyId('');
      }
    }
  };

  const rejectDeleteBatch = async (batch: PendingApprovalBatch) => {
    const sessionEpoch = getActiveJobsSessionEpoch();
    setApprovalBusyId(batch.id);
    try {
      await tasksApi.rejectBatch(batch.id);
      if (!isActiveSession(sessionEpoch)) {
        return;
      }
      notify('info', '已忽略该批次');
      await refreshApprovalsDomain();
    } catch (e: unknown) {
      if (!isActiveSession(sessionEpoch)) {
        return;
      }
      notify('error', getErrorMessage(e));
    } finally {
      if (mountedRef.current) {
        setApprovalBusyId('');
      }
    }
  };

  return {
    approvals,
    approvalBusyId,
    selectedByBatch,
    runningBatchIds,
    hasAnyRunningApproval,
    hasOversized,
    modalTitle,
    toggleItem,
    setBatchAll,
    rejectAllBatches,
    startApproveOversizedBatch,
    rejectOversizedBatch,
    approveDeleteBatch,
    rejectDeleteBatch,
  };
}
