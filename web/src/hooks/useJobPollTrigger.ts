import { useCallback, useEffect, useRef } from 'react';
import { triggerJobPoll } from '../stores/appDomainsStore';

export function useJobPollTrigger() {
  const timersRef = useRef<Set<ReturnType<typeof setTimeout>>>(new Set());
  const mountedRef = useRef(true);

  const clearPendingPolls = useCallback(() => {
    for (const timer of timersRef.current) {
      clearTimeout(timer);
    }
    timersRef.current.clear();
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      clearPendingPolls();
    };
  }, [clearPendingPolls]);

  const triggerNow = useCallback(() => {
    if (!mountedRef.current) {
      return;
    }
    triggerJobPoll();
  }, []);

  const schedulePoll = useCallback((...delaysMs: number[]) => {
    if (!mountedRef.current) {
      return;
    }
    const delays = delaysMs.length > 0 ? delaysMs : [0];
    for (const delay of delays) {
      if (!Number.isFinite(delay)) {
        continue;
      }
      if (delay <= 0) {
        triggerJobPoll();
        continue;
      }
      const timer = setTimeout(() => {
        timersRef.current.delete(timer);
        if (!mountedRef.current) {
          return;
        }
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
