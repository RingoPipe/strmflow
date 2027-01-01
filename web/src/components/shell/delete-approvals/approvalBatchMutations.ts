import type { PendingApprovalBatch } from '../../../types/tasks';
import { tasksApi } from '../../../api/tasks';
import { getErrorMessage } from '../../../utils/error';
import { getActiveJobsSessionEpoch, trackStartedJob } from '../../../stores/activeJobsStore';
import { refreshApprovalsDomain, triggerJobPoll } from '../../../stores/appDomainsStore';
import { notify } from '../../../stores/toastStore';
import {
  formatApproveDeleteMessage,
  formatRejectAllMessage,
  formatRejectOversizedMessage,
  formatStartApproveOversizedMessage,
} from './approvalActionHelpers';

export interface ApprovalBatchActionDeps {
  approvals: PendingApprovalBatch[];
  isMounted: () => boolean;
  setApprovalBusyId: (busyId: string) => void;
  clearBatchSelectionById: (batchId: string) => void;
  markBatchRunningJob: (batchId: string, jobId: string) => void;
  onClose: () => void;
  busyRef?: { current: boolean };
}

export function createApprovalBatchActions({
  approvals,
  isMounted,
  setApprovalBusyId,
  clearBatchSelectionById,
  markBatchRunningJob,
  onClose,
  busyRef: externalBusyRef,
}: ApprovalBatchActionDeps) {
  const busyRef = externalBusyRef ?? { current: false };

  const isActiveSession = (sessionEpoch: number) =>
    isMounted() && getActiveJobsSessionEpoch() === sessionEpoch;

  const runWithBusy = async (
    busyId: string,
    task: (sessionEpoch: number) => Promise<void>,
    onErrorAfterNotify?: () => Promise<void>
  ) => {
    if (busyRef.current) {
      return;
    }
    busyRef.current = true;
    const sessionEpoch = getActiveJobsSessionEpoch();
    setApprovalBusyId(busyId);
    try {
      await task(sessionEpoch);
    } catch (e: unknown) {
      if (!isActiveSession(sessionEpoch)) {
        return;
      }
      notify('error', getErrorMessage(e));
      if (onErrorAfterNotify && isActiveSession(sessionEpoch)) {
        try {
          await onErrorAfterNotify();
        } catch {
          // Avoid unhandled rejections when follow-up refresh fails after an error toast.
        }
      }
    } finally {
      busyRef.current = false;
      if (isMounted()) {
        setApprovalBusyId('');
      }
    }
  };

  const rejectAllBatches = async () => {
    if (approvals.length === 0) {
      return;
    }
    let rejectedCount = 0;
    await runWithBusy(
      '__all__',
      async (sessionEpoch) => {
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
        notify('info', formatRejectAllMessage(approvals.length));
        onClose();
        await refreshApprovalsDomain();
      },
      async () => {
        if (rejectedCount > 0) {
          await refreshApprovalsDomain();
        }
      }
    );
  };

  const startApproveOversizedBatch = async (
    batch: PendingApprovalBatch,
    selectedKeys: string[],
    mergeTargetOverrides?: Record<string, string>
  ) => {
    const normalizedKeys = Array.from(
      new Set(selectedKeys.filter((key) => typeof key === 'string' && key.trim().length > 0))
    );
    if (!batch?.id || normalizedKeys.length === 0) {
      return;
    }
    await runWithBusy(batch.id, async (sessionEpoch) => {
      const hasOverrides =
        mergeTargetOverrides !== undefined && Object.keys(mergeTargetOverrides).length > 0;
      const rep = hasOverrides
        ? await tasksApi.startApproveBatch(batch.id, normalizedKeys, mergeTargetOverrides)
        : await tasksApi.startApproveBatch(batch.id, normalizedKeys);
      if (!isActiveSession(sessionEpoch)) {
        return;
      }
      clearBatchSelectionById(batch.id);
      if (rep?.started && rep.job_id) {
        trackStartedJob({
          id: rep.job_id,
          kind: 'approval_execute',
          targetName: batch.task_name,
          actionLabel: batch.kind === 'media_migration' ? '放行自动归档迁移' : '放行拉取超大元数据',
        });
        markBatchRunningJob(batch.id, rep.job_id);
      }
      notify('info', formatStartApproveOversizedMessage(rep?.message, normalizedKeys.length));
      triggerJobPoll();
    });
  };

  const rejectOversizedBatch = async (
    batch: PendingApprovalBatch,
    options?: { mute?: boolean }
  ) => {
    if (!batch?.id) {
      return;
    }
    await runWithBusy(batch.id, async (sessionEpoch) => {
      if (options?.mute) {
        await tasksApi.rejectBatch(batch.id, { mute: true });
      } else {
        await tasksApi.rejectBatch(batch.id);
      }
      if (!isActiveSession(sessionEpoch)) {
        return;
      }
      notify('info', formatRejectOversizedMessage(batch.task_name, options?.mute));
      await refreshApprovalsDomain();
    });
  };

  const approveDeleteBatch = async (batch: PendingApprovalBatch) => {
    if (!batch?.id) {
      return;
    }
    await runWithBusy(batch.id, async (sessionEpoch) => {
      const rep = await tasksApi.approveBatch(batch.id);
      if (!isActiveSession(sessionEpoch)) {
        return;
      }
      notify(
        'success',
        formatApproveDeleteMessage(rep?.strm_deleted ?? 0, rep?.meta_deleted_or_gc)
      );
      await refreshApprovalsDomain();
    });
  };

  const rejectDeleteBatch = async (batch: PendingApprovalBatch) => {
    if (!batch?.id) {
      return;
    }
    await runWithBusy(batch.id, async (sessionEpoch) => {
      await tasksApi.rejectBatch(batch.id);
      if (!isActiveSession(sessionEpoch)) {
        return;
      }
      notify('info', '已忽略该批次');
      await refreshApprovalsDomain();
    });
  };

  return {
    rejectAllBatches,
    startApproveOversizedBatch,
    rejectOversizedBatch,
    approveDeleteBatch,
    rejectDeleteBatch,
  };
}
