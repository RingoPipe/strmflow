import { useCallback, useMemo, useRef, useState, type MutableRefObject } from 'react';
import type { WorkflowDefinition, WorkflowRunRecord } from '../../types/workflows';
import { isAbortError } from '../../api/client';
import { workflowsApi } from '../../api/workflows';
import { getActiveJobsSessionEpoch } from '../../stores/activeJobsStore';
import { triggerJobPoll } from '../../stores/appDomainsStore';
import { notify } from '../../stores/toastStore';
import { getErrorMessage } from '../../utils/error';
import {
  ASYNC_RUN_POLL_DELAYS_MS,
  buildNodeRunMap,
  formatRunCompletedNotice,
  JOB_POLL_DEBOUNCE_MS,
  selectActiveRun,
} from './workflowPersistenceHelpers';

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
  const runPollAbortRef = useRef<AbortController | null>(null);
  const pendingRunTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const jobPollTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const runPollTokenRef = useRef(0);

  const clearJobPollTimer = useCallback(() => {
    if (jobPollTimerRef.current !== null) {
      clearTimeout(jobPollTimerRef.current);
      jobPollTimerRef.current = null;
    }
  }, []);

  const scheduleJobPoll = useCallback(
    (sessionEpoch: number, delayMs: number = JOB_POLL_DEBOUNCE_MS) => {
      clearJobPollTimer();
      jobPollTimerRef.current = setTimeout(() => {
        jobPollTimerRef.current = null;
        if (!isSessionActive(sessionEpoch)) return;
        triggerJobPoll();
      }, delayMs);
    },
    [clearJobPollTimer, isSessionActive]
  );

  const cancelRunPolling = useCallback(() => {
    runPollTokenRef.current += 1;
    if (pendingRunTimerRef.current !== null) {
      clearTimeout(pendingRunTimerRef.current);
      pendingRunTimerRef.current = null;
    }
    clearJobPollTimer();
    runPollAbortRef.current?.abort();
    runPollAbortRef.current = null;
  }, [clearJobPollTimer]);

  const abortRunsLoad = useCallback(() => {
    runsAbortRef.current?.abort();
    runsAbortRef.current = null;
  }, []);

  const resetRuns = useCallback(() => {
    setRuns([]);
    setActiveRunId('');
  }, []);

  const startRunPolling = useCallback(
    (wfId: string, wfName: string, runId: string) => {
      const sessionEpoch = getActiveJobsSessionEpoch();
      const pollToken = ++runPollTokenRef.current;
      if (pendingRunTimerRef.current !== null) {
        clearTimeout(pendingRunTimerRef.current);
        pendingRunTimerRef.current = null;
      }
      runPollAbortRef.current?.abort();
      runPollAbortRef.current = null;

      const scheduleAttempt = (attempt: number) => {
        if (
          attempt >= ASYNC_RUN_POLL_DELAYS_MS.length ||
          !isSessionActive(sessionEpoch) ||
          pollToken !== runPollTokenRef.current ||
          activeIdRef.current !== wfId
        ) {
          return;
        }
        pendingRunTimerRef.current = setTimeout(() => {
          pendingRunTimerRef.current = null;
          void pollAttempt(attempt);
        }, ASYNC_RUN_POLL_DELAYS_MS[attempt]);
      };

      const pollAttempt = async (attempt: number) => {
        if (
          !isSessionActive(sessionEpoch) ||
          pollToken !== runPollTokenRef.current ||
          activeIdRef.current !== wfId
        ) {
          return;
        }
        const ctrl = new AbortController();
        runPollAbortRef.current = ctrl;
        try {
          const list = await workflowsApi.listWorkflowRuns(wfId, { signal: ctrl.signal });
          if (
            !isSessionActive(sessionEpoch) ||
            pollToken !== runPollTokenRef.current ||
            runPollAbortRef.current !== ctrl ||
            activeIdRef.current !== wfId
          ) {
            return;
          }
          const matched = list.find((r) => r.id === runId);
          if (matched) {
            runsAbortRef.current?.abort();
            runsAbortRef.current = null;
            setLoadingRuns(false);
            setRuns(list);
            if (matched.status === 'running') {
              scheduleAttempt(attempt + 1);
              return;
            }
            setActiveRunId(matched.id);
            onShowRuns();
            const notice = formatRunCompletedNotice(wfName, matched);
            notify(notice.type, notice.message);
            triggerJobPoll();
            try {
              const updatedWorkflows = await workflowsApi.listWorkflows({ signal: ctrl.signal });
              if (
                isSessionActive(sessionEpoch) &&
                pollToken === runPollTokenRef.current &&
                runPollAbortRef.current === ctrl
              ) {
                onWorkflowsRefreshed(updatedWorkflows);
              }
            } catch (refreshErr: unknown) {
              if (!isAbortError(refreshErr) && isSessionActive(sessionEpoch)) {
                notify('error', getErrorMessage(refreshErr));
              }
            }
            return;
          }
          scheduleAttempt(attempt + 1);
        } catch (e: unknown) {
          if (isAbortError(e)) return;
          if (
            isSessionActive(sessionEpoch) &&
            pollToken === runPollTokenRef.current &&
            runPollAbortRef.current === ctrl &&
            activeIdRef.current === wfId
          ) {
            scheduleAttempt(attempt + 1);
          }
        }
      };

      scheduleAttempt(0);
    },
    [activeIdRef, isSessionActive, onShowRuns, onWorkflowsRefreshed]
  );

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
