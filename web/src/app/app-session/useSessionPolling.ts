import { useCallback, useEffect, useRef } from 'react';
import { useVisibilityPolling } from '../../hooks/useVisibilityPolling';
import { getHasActiveJobs, pollActiveJobs } from '../../stores/activeJobsStore';
import {
  domainsForCompletedJobs,
  refreshDomains,
  refreshOverview,
  registerJobPollTrigger,
} from '../../stores/appDomainsStore';
import { syncSseConnection } from '../../stores/sseLogStore';
import type { ModuleTabKey } from '../../types/common';

const OVERVIEW_POLL_INTERVAL_MS = 8000;

export function getJobPollIntervalMs(): number {
  return getHasActiveJobs() ? 2000 : 4000;
}

interface UseSessionPollingOptions {
  activeTab: ModuleTabKey;
  enabled: boolean;
}

export function useSessionPolling({ activeTab, enabled }: UseSessionPollingOptions): void {
  const enabledRef = useRef(enabled);
  enabledRef.current = enabled;
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const handleCompletedJobs = useCallback((completedKinds: string[]) => {
    if (!mountedRef.current || !enabledRef.current) return;
    const domains = domainsForCompletedJobs(completedKinds);
    if (domains.length === 0) return;
    void refreshDomains(domains);
  }, []);

  const handleJobPoll = useCallback(
    (signal: AbortSignal) =>
      pollActiveJobs({
        signal,
        onCompletedJobs: handleCompletedJobs,
      }),
    [handleCompletedJobs]
  );

  useVisibilityPolling({
    enabled,
    intervalMs: OVERVIEW_POLL_INTERVAL_MS,
    immediate: false,
    onPoll: refreshOverview,
  });

  const { trigger: triggerJobPoll } = useVisibilityPolling({
    enabled,
    intervalMs: getJobPollIntervalMs,
    immediate: false,
    onPoll: handleJobPoll,
  });

  useEffect(() => registerJobPollTrigger(triggerJobPoll), [triggerJobPoll]);

  useEffect(() => {
    if (enabled) {
      triggerJobPoll();
    }
  }, [activeTab, enabled, triggerJobPoll]);

  useEffect(() => {
    syncSseConnection(enabled);
    return () => {
      syncSseConnection(false);
    };
  }, [enabled]);
}
