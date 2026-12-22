import { useCallback, useEffect, useRef } from 'react';
import { triggerJobPoll } from '../stores/appDomainsStore';

export function useJobPollTrigger() {
  const timersRef = useRef<Set<ReturnType<typeof setTimeout>>>(new Set());

  const clearPendingPolls = useCallback(() => {
    for (const timer of timersRef.current) {
      clearTimeout(timer);
    }
    timersRef.current.clear();
  }, []);

  useEffect(() => clearPendingPolls, [clearPendingPolls]);

  const triggerNow = useCallback(() => {
    triggerJobPoll();
  }, []);

  const schedulePoll = useCallback((...delaysMs: number[]) => {
    const delays = delaysMs.length > 0 ? delaysMs : [0];
    for (const delay of delays) {
      if (delay <= 0) {
        triggerJobPoll();
        continue;
      }
      const timer = setTimeout(() => {
        timersRef.current.delete(timer);
        triggerJobPoll();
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
