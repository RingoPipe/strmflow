import { useEffect, useRef, useState } from 'react';
import { api } from '../../api';
import type { ActiveJob } from '../../types';

export interface UseActiveJobPollingOptions {
  enabled: boolean;
  matchJob: (jobs: ActiveJob[]) => ActiveJob | null | undefined;
  intervalMs: number;
  trackElapsed?: boolean;
  pollImmediately?: boolean;
  preserveLastHit?: boolean;
}

export function useActiveJobPolling({
  enabled,
  matchJob,
  intervalMs,
  trackElapsed = false,
  pollImmediately = true,
  preserveLastHit = false,
}: UseActiveJobPollingOptions): {
  activeJob: ActiveJob | null;
  elapsedSec: number;
} {
  const [activeJob, setActiveJob] = useState<ActiveJob | null>(null);
  const [elapsedSec, setElapsedSec] = useState(0);
  const matchJobRef = useRef(matchJob);
  matchJobRef.current = matchJob;

  useEffect(() => {
    if (!enabled) {
      setActiveJob(null);
      return;
    }

    let tickTimer: number | undefined;
    if (trackElapsed) {
      const startedAt = Date.now();
      setElapsedSec(0);
      tickTimer = window.setInterval(() => {
        setElapsedSec(Math.max(0, Math.floor((Date.now() - startedAt) / 1000)));
      }, 500);
    }

    let cancelled = false;
    const pollJob = async () => {
      try {
        const jobs = await api.listActiveJobs();
        if (cancelled) return;
        const hit = matchJobRef.current(jobs) ?? null;
        if (hit || !preserveLastHit) {
          setActiveJob(hit);
        }
      } catch {
        // ignore transient poll errors
      }
    };

    if (pollImmediately) {
      void pollJob();
    }
    const pollTimer = window.setInterval(() => {
      void pollJob();
    }, intervalMs);

    return () => {
      cancelled = true;
      if (tickTimer !== undefined) {
        window.clearInterval(tickTimer);
      }
      window.clearInterval(pollTimer);
    };
  }, [enabled, intervalMs, trackElapsed, pollImmediately, preserveLastHit]);

  return { activeJob, elapsedSec };
}
