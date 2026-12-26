import { useEffect, useRef, useState } from 'react';
import type { ActiveJob } from '../types/common';
import { computeJobElapsedSec } from '../utils/format';

export function useJobElapsed(
  job: Pick<ActiveJob, 'state' | 'elapsed_seconds' | 'started_at'>,
  fetchedAt: number
): number {
  const [tick, setTick] = useState(() => Date.now());
  const isPaused = job.state === 'paused';
  const wasPausedRef = useRef(isPaused);

  useEffect(() => {
    if (isPaused) {
      wasPausedRef.current = true;
      return;
    }
    if (wasPausedRef.current) {
      wasPausedRef.current = false;
      setTick(Date.now());
    }
    const timer = setInterval(() => setTick(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [isPaused]);

  return computeJobElapsedSec(job, tick, fetchedAt);
}
