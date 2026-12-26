import { useCallback, useEffect, useRef } from 'react';
import { triggerJobPoll } from '../../stores/appDomainsStore';
import { JOB_POLL_DEBOUNCE_MS } from './workflowPersistenceHelpers';

export function useWorkflowJobPollTimer(isSessionActive: (sessionEpoch: number) => boolean) {
  const jobPollTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  const clearJobPollTimer = useCallback(() => {
    if (jobPollTimerRef.current !== null) {
      clearTimeout(jobPollTimerRef.current);
      jobPollTimerRef.current = null;
    }
  }, []);

  useEffect(() => clearJobPollTimer, [clearJobPollTimer]);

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

  return {
    clearJobPollTimer,
    scheduleJobPoll,
  };
}
