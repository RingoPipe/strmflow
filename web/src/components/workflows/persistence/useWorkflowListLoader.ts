import { useCallback, useRef, useState } from 'react';
import { isAbortError } from '../../../api/client';
import { workflowsApi } from '../../../api/workflows';
import { notify } from '../../../stores/toastStore';
import { getErrorMessage } from '../../../utils/error';
import { selectTargetWorkflow } from '../workflowPersistenceHelpers';
import type { UseWorkflowListLoaderOptions } from './types';

export function useWorkflowListLoader({
  activeIdRef,
  setActiveId,
  setWorkflows,
  resetHistory,
  loadRuns,
  resetRuns,
}: UseWorkflowListLoaderOptions) {
  const [loadingWorkflows, setLoadingWorkflows] = useState(true);
  const workflowsAbortRef = useRef<AbortController | null>(null);

  const abortWorkflowsLoad = useCallback(() => {
    workflowsAbortRef.current?.abort();
    workflowsAbortRef.current = null;
  }, []);

  const loadWorkflows = useCallback(
    async (preferId?: string) => {
      workflowsAbortRef.current?.abort();
      const ctrl = new AbortController();
      workflowsAbortRef.current = ctrl;
      setLoadingWorkflows(true);
      try {
        const list = await workflowsApi.listWorkflows({ signal: ctrl.signal });
        if (workflowsAbortRef.current !== ctrl) return;
        setWorkflows(list);
        const target = selectTargetWorkflow(list, preferId, activeIdRef.current);
        if (target) {
          activeIdRef.current = target.id;
          setActiveId(target.id);
          resetHistory(target);
          void loadRuns(target.id);
        } else {
          activeIdRef.current = '';
          setActiveId('');
          resetHistory(null);
          resetRuns();
        }
      } catch (e: unknown) {
        if (isAbortError(e) || workflowsAbortRef.current !== ctrl || ctrl.signal.aborted) return;
        notify('error', getErrorMessage(e));
      } finally {
        if (workflowsAbortRef.current === ctrl) {
          setLoadingWorkflows(false);
        }
      }
    },
    [activeIdRef, loadRuns, resetHistory, resetRuns, setActiveId, setWorkflows]
  );

  return {
    loadingWorkflows,
    loadWorkflows,
    abortWorkflowsLoad,
  };
}
