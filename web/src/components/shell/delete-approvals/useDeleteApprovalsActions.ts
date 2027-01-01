import { useEffect, useMemo, useRef, useState } from 'react';
import { isTrackedJobPending, useActiveJobsState } from '../../../stores/activeJobsStore';
import { useApprovals } from '../../../stores/appDomainsStore';
import {
  type BatchSelectionMap,
  clearBatchSelection,
  computeRunningBatchIds,
  pruneRunningJobByBatch,
  setBatchSelection,
  toggleBatchItemSelection,
} from './approvalActionHelpers';
import { createApprovalBatchActions } from './approvalBatchMutations';
import { getApprovalsModalTitle } from './approvalFormatters';

interface UseDeleteApprovalsActionsOptions {
  onClose: () => void;
}

export function useDeleteApprovalsActions({ onClose }: UseDeleteApprovalsActionsOptions) {
  const approvals = useApprovals();
  const [approvalBusyId, setApprovalBusyId] = useState('');
  const [runningJobByBatch, setRunningJobByBatch] = useState<Record<string, string>>({});
  const [selectedByBatch, setSelectedByBatch] = useState<BatchSelectionMap>({});
  const { activeJobs, jobsFetchedAt } = useActiveJobsState();
  const mountedRef = useRef(true);
  const busyRef = useRef(false);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    setRunningJobByBatch((prev) =>
      pruneRunningJobByBatch(prev, approvals, activeJobs, isTrackedJobPending)
    );
  }, [activeJobs, jobsFetchedAt, approvals]);

  useEffect(() => {
    setSelectedByBatch((prev) => {
      const keys = Object.keys(prev);
      if (keys.length === 0) return prev;
      const validIds = new Set(approvals.map((b) => b.id));
      let changed = false;
      const next: BatchSelectionMap = {};
      for (const id of keys) {
        if (validIds.has(id)) {
          next[id] = prev[id];
        } else {
          changed = true;
        }
      }
      return changed ? next : prev;
    });
  }, [approvals]);

  const runningBatchIds = useMemo(
    () => computeRunningBatchIds(approvals, activeJobs, runningJobByBatch),
    [approvals, activeJobs, runningJobByBatch]
  );

  const hasAnyRunningApproval = runningBatchIds.size > 0;

  const hasOversized = useMemo(
    () => approvals.some((b) => b.kind === 'oversized_meta'),
    [approvals]
  );
  const hasDelete = useMemo(() => approvals.some((b) => b.kind !== 'oversized_meta'), [approvals]);
  const modalTitle = getApprovalsModalTitle(approvals.length, hasOversized, hasDelete);

  const toggleItem = (batchId: string, itemKey: string) => {
    setSelectedByBatch((prev) => toggleBatchItemSelection(prev, batchId, itemKey));
  };

  const setBatchAll = (batchId: string, keys: string[], checked: boolean) => {
    setSelectedByBatch((prev) => setBatchSelection(prev, batchId, keys, checked));
  };

  const {
    rejectAllBatches,
    startApproveOversizedBatch,
    rejectOversizedBatch,
    approveDeleteBatch,
    rejectDeleteBatch,
  } = createApprovalBatchActions({
    approvals,
    isMounted: () => mountedRef.current,
    setApprovalBusyId,
    clearBatchSelectionById: (batchId) => {
      setSelectedByBatch((prev) => clearBatchSelection(prev, batchId));
    },
    markBatchRunningJob: (batchId, jobId) => {
      setRunningJobByBatch((prev) => ({ ...prev, [batchId]: jobId }));
    },
    onClose,
    busyRef,
  });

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
