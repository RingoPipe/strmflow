import { useEffect, useRef, useState } from 'react';
import { triggerJobPoll } from '../../stores/appDomainsStore';
import type { ActiveJob } from '../../types/common';

interface UseActiveJobPollingOptions {
  enabled: boolean;
  activeJobs: ActiveJob[];
  matchJob: (jobs: ActiveJob[]) => ActiveJob | null | undefined;
  trackElapsed?: boolean;
  pollImmediately?: boolean;
  preserveLastHit?: boolean;
}

export function useActiveJobPolling({
  enabled,
  activeJobs,
  matchJob,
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

    if (pollImmediately) {
      try {
        void Promise.resolve(triggerJobPoll()).catch(() => {});
      } catch {
        // Ignore poll trigger failures so elapsed tracking and future polls stay active
      }
    }

    if (!trackElapsed) {
      return;
    }

    const startedAt = Date.now();
    setElapsedSec(0);
    const tickTimer = window.setInterval(() => {
      setElapsedSec(Math.max(0, Math.floor((Date.now() - startedAt) / 1000)));
    }, 500);

    return () => {
      window.clearInterval(tickTimer);
    };
  }, [enabled, trackElapsed, pollImmediately]);

  useEffect(() => {
    if (!enabled) return;
    const hit = matchJobRef.current(activeJobs) ?? null;
    if (hit || !preserveLastHit) {
      setActiveJob(hit);
    }
  }, [enabled, activeJobs, preserveLastHit]);

  return { activeJob, elapsedSec };
}
