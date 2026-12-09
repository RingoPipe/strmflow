import { useCallback, useEffect, useRef } from 'react';

export function useJobPollTrigger(onTriggerJobPoll: () => void) {
  const callbackRef = useRef(onTriggerJobPoll);
  callbackRef.current = onTriggerJobPoll;

  const timersRef = useRef<Set<ReturnType<typeof setTimeout>>>(new Set());

  const clearPendingPolls = useCallback(() => {
    for (const timer of timersRef.current) {
      clearTimeout(timer);
    }
    timersRef.current.clear();
  }, []);

  useEffect(() => clearPendingPolls, [clearPendingPolls]);

  const triggerNow = useCallback(() => {
    callbackRef.current();
  }, []);

  const schedulePoll = useCallback((...delaysMs: number[]) => {
    const delays = delaysMs.length > 0 ? delaysMs : [0];
    for (const delay of delays) {
      if (delay <= 0) {
        callbackRef.current();
        continue;
      }
      const timer = setTimeout(() => {
        timersRef.current.delete(timer);
        callbackRef.current();
      }, delay);
      timersRef.current.add(timer);
    }
  }, []);

  return {
    triggerNow,
    schedulePoll,
    clearPendingPolls,
  };
}
