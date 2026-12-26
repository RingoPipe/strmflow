import {
  useCallback,
  useEffect,
  useRef,
  type Dispatch,
  type MutableRefObject,
  type SetStateAction,
} from 'react';
import type { WorkflowDefinition, WorkflowRunRecord } from '../../types/workflows';
import { isAbortError } from '../../api/client';
import { workflowsApi } from '../../api/workflows';
import { getActiveJobsSessionEpoch } from '../../stores/activeJobsStore';
import { triggerJobPoll } from '../../stores/appDomainsStore';
import { notify } from '../../stores/toastStore';
import { getErrorMessage } from '../../utils/error';
import { ASYNC_RUN_POLL_DELAYS_MS, formatRunCompletedNotice } from './workflowPersistenceHelpers';

interface UseWorkflowRunPollingOptions {
  activeIdRef: MutableRefObject<string>;
  isSessionActive: (sessionEpoch: number) => boolean;
  clearJobPollTimer: () => void;
  abortRunsLoad: () => void;
  setLoadingRuns: Dispatch<SetStateAction<boolean>>;
  setRuns: Dispatch<SetStateAction<WorkflowRunRecord[]>>;
  setActiveRunId: Dispatch<SetStateAction<string>>;
  onShowRuns: () => void;
  onWorkflowsRefreshed: (list: WorkflowDefinition[]) => void;
}

export function useWorkflowRunPolling({
  activeIdRef,
  isSessionActive,
  clearJobPollTimer,
  abortRunsLoad,
  setLoadingRuns,
  setRuns,
  setActiveRunId,
  onShowRuns,
  onWorkflowsRefreshed,
}: UseWorkflowRunPollingOptions) {
  const runPollAbortRef = useRef<AbortController | null>(null);
  const pendingRunTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const runPollTokenRef = useRef(0);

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

      const isPollActive = (ctrl?: AbortController) =>
        isSessionActive(sessionEpoch) &&
        pollToken === runPollTokenRef.current &&
        (!ctrl || runPollAbortRef.current === ctrl) &&
        activeIdRef.current === wfId;

      const scheduleAttempt = (attempt: number) => {
        if (attempt >= ASYNC_RUN_POLL_DELAYS_MS.length || !isPollActive()) {
          return;
        }
        pendingRunTimerRef.current = setTimeout(() => {
          pendingRunTimerRef.current = null;
          void pollAttempt(attempt);
        }, ASYNC_RUN_POLL_DELAYS_MS[attempt]);
      };

      const pollAttempt = async (attempt: number) => {
        if (!isPollActive()) {
          return;
        }
        const ctrl = new AbortController();
        runPollAbortRef.current = ctrl;
        try {
          const list = await workflowsApi.listWorkflowRuns(wfId, { signal: ctrl.signal });
          if (!isPollActive(ctrl)) {
            return;
          }
          const matched = list.find((r) => r.id === runId);
          if (matched) {
            abortRunsLoad();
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
              if (
                !isAbortError(refreshErr) &&
                isSessionActive(sessionEpoch) &&
                pollToken === runPollTokenRef.current &&
                runPollAbortRef.current === ctrl
              ) {
                notify('error', getErrorMessage(refreshErr));
              }
            }
            return;
          }
          scheduleAttempt(attempt + 1);
        } catch (e: unknown) {
          if (isAbortError(e)) return;
          if (isPollActive(ctrl)) {
            scheduleAttempt(attempt + 1);
          }
        }
      };

      scheduleAttempt(0);
    },
    [
      abortRunsLoad,
      activeIdRef,
      isSessionActive,
      onShowRuns,
      onWorkflowsRefreshed,
      setActiveRunId,
      setLoadingRuns,
      setRuns,
    ]
  );

  useEffect(() => cancelRunPolling, [cancelRunPolling]);

  return {
    cancelRunPolling,
    startRunPolling,
  };
}
