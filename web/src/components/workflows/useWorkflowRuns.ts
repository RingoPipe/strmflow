import { useCallback, useMemo, useRef, useState, type MutableRefObject } from 'react';
import type { WorkflowDefinition, WorkflowRunRecord } from '../../types/workflows';
import { isAbortError } from '../../api/client';
import { workflowsApi } from '../../api/workflows';
import { useWorkflowJobPollTimer } from './useWorkflowJobPollTimer';
import { useWorkflowRunPolling } from './useWorkflowRunPolling';
import { buildNodeRunMap, selectActiveRun } from './workflowPersistenceHelpers';

interface UseWorkflowRunsOptions {
  activeIdRef: MutableRefObject<string>;
  isSessionActive: (sessionEpoch: number) => boolean;
  onShowRuns: () => void;
  onWorkflowsRefreshed: (list: WorkflowDefinition[]) => void;
}

export function useWorkflowRuns({
  activeIdRef,
  isSessionActive,
  onShowRuns,
  onWorkflowsRefreshed,
}: UseWorkflowRunsOptions) {
  const [runs, setRuns] = useState<WorkflowRunRecord[]>([]);
  const [loadingRuns, setLoadingRuns] = useState(false);
  const [activeRunId, setActiveRunId] = useState<string>('');

  const runsAbortRef = useRef<AbortController | null>(null);

  const abortRunsLoad = useCallback(() => {
    runsAbortRef.current?.abort();
    runsAbortRef.current = null;
  }, []);

  const resetRuns = useCallback(() => {
    setRuns([]);
    setActiveRunId('');
  }, []);

  const { clearJobPollTimer, scheduleJobPoll } = useWorkflowJobPollTimer(isSessionActive);

  const { cancelRunPolling, startRunPolling } = useWorkflowRunPolling({
    activeIdRef,
    isSessionActive,
    clearJobPollTimer,
    abortRunsLoad,
    setLoadingRuns,
    setRuns,
    setActiveRunId,
    onShowRuns,
    onWorkflowsRefreshed,
  });

  const loadRuns = useCallback(
    async (wfId: string) => {
      runsAbortRef.current?.abort();
      if (!wfId) {
        runsAbortRef.current = null;
        setRuns([]);
        setLoadingRuns(false);
        return;
      }
      const ctrl = new AbortController();
      runsAbortRef.current = ctrl;
      setLoadingRuns(true);
      try {
        const list = await workflowsApi.listWorkflowRuns(wfId, { signal: ctrl.signal });
        if (runsAbortRef.current !== ctrl || activeIdRef.current !== wfId) return;
        setRuns(list);
        setActiveRunId(list[0]?.id || '');
      } catch (e: unknown) {
        if (isAbortError(e)) return;
        if (runsAbortRef.current === ctrl && activeIdRef.current === wfId) {
          setRuns([]);
        }
      } finally {
        if (runsAbortRef.current === ctrl) {
          setLoadingRuns(false);
        }
      }
    },
    [activeIdRef]
  );

  const activeRun = useMemo(() => selectActiveRun(runs, activeRunId), [runs, activeRunId]);
  const nodeRunMap = useMemo(() => buildNodeRunMap(activeRun), [activeRun]);

  return {
    runs,
    loadingRuns,
    activeRun,
    nodeRunMap,
    setActiveRunId,
    loadRuns,
    resetRuns,
    clearJobPollTimer,
    scheduleJobPoll,
    cancelRunPolling,
    startRunPolling,
    abortRunsLoad,
  };
}
