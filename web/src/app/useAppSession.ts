import { useCallback, useEffect, useRef, useState } from 'react';
import type { ModuleTabKey } from '../types/common';
import { authApi } from '../api/auth';
import {
  reloadForServerBuild,
  subscribeServerBuildChange,
  subscribeUnauthorized,
} from '../api/client';
import { clearSseLogs, syncSseConnection } from '../stores/sseLogStore';
import { getHasActiveJobs, pollActiveJobs, resetActiveJobsStore } from '../stores/activeJobsStore';
import { resetOverviewStore } from '../stores/overviewStore';
import { clearAllToasts } from '../stores/toastStore';
import { runSessionResetHandlers } from '../stores/sessionResetRegistry';
import {
  abortAppDomainRequests,
  bootstrapAll,
  domainsForCompletedJobs,
  refreshDomains,
  refreshOverview,
  registerJobPollTrigger,
  resetAppDomainsStore,
} from '../stores/appDomainsStore';
import { useVisibilityPolling } from '../hooks/useVisibilityPolling';

const OVERVIEW_POLL_INTERVAL_MS = 8000;

function getJobPollIntervalMs(): number {
  return getHasActiveJobs() ? 2000 : 4000;
}

interface UseAppSessionOptions {
  activeTab: ModuleTabKey;
  hasConfig: boolean;
  hasUnsavedChanges: boolean;
  confirmLeave: () => Promise<boolean>;
  onResetUiState: () => void;
}

export function useAppSession({
  activeTab,
  hasConfig,
  hasUnsavedChanges,
  confirmLeave,
  onResetUiState,
}: UseAppSessionOptions) {
  const [authRequired, setAuthRequired] = useState(false);
  const authRequiredRef = useRef(authRequired);
  authRequiredRef.current = authRequired;

  const [loggingOut, setLoggingOut] = useState(false);
  const loggingOutRef = useRef(false);
  const logoutInFlightRef = useRef(false);

  const [pendingServerBuild, setPendingServerBuild] = useState<string | null>(null);
  const hasUnsavedChangesRef = useRef(hasUnsavedChanges);
  hasUnsavedChangesRef.current = hasUnsavedChanges;
  const autoReloadTriggeredRef = useRef(false);

  useEffect(() => {
    return () => {
      abortAppDomainRequests();
      clearAllToasts();
    };
  }, []);

  const resetSessionState = useCallback(() => {
    syncSseConnection(false);
    clearSseLogs();
    clearAllToasts();
    resetAppDomainsStore();
    resetOverviewStore();
    resetActiveJobsStore();
    runSessionResetHandlers();
    onResetUiState();
    setPendingServerBuild(null);
  }, [onResetUiState]);

  const handleUnauthorized = useCallback(() => {
    if (authRequiredRef.current || loggingOutRef.current) return;
    authRequiredRef.current = true;
    resetSessionState();
    setAuthRequired(true);
  }, [resetSessionState]);

  useEffect(() => {
    return subscribeUnauthorized(handleUnauthorized);
  }, [handleUnauthorized]);

  useEffect(() => {
    return subscribeServerBuildChange((nextBuild) => {
      if (hasUnsavedChangesRef.current) {
        setPendingServerBuild(nextBuild);
        return;
      }
      if (autoReloadTriggeredRef.current) return;
      autoReloadTriggeredRef.current = true;
      reloadForServerBuild();
    });
  }, []);

  const loadBootstrap = useCallback(async () => {
    const result = await bootstrapAll();
    if (result.ok) {
      authRequiredRef.current = false;
      setAuthRequired(false);
    }
    return result;
  }, []);

  useEffect(() => {
    void loadBootstrap();
  }, [loadBootstrap]);

  const handleRetryBootstrap = useCallback(() => {
    void loadBootstrap();
  }, [loadBootstrap]);

  const pollingEnabled = !authRequired && hasConfig && !loggingOut;

  const handleCompletedJobs = useCallback((completedKinds: string[]) => {
    void refreshDomains(domainsForCompletedJobs(completedKinds));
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
    enabled: pollingEnabled,
    intervalMs: OVERVIEW_POLL_INTERVAL_MS,
    immediate: false,
    onPoll: refreshOverview,
  });

  const { trigger: triggerJobPoll } = useVisibilityPolling({
    enabled: pollingEnabled,
    intervalMs: getJobPollIntervalMs,
    immediate: false,
    onPoll: handleJobPoll,
  });

  useEffect(() => registerJobPollTrigger(triggerJobPoll), [triggerJobPoll]);

  useEffect(() => {
    if (pollingEnabled) {
      triggerJobPoll();
    }
  }, [activeTab, pollingEnabled, triggerJobPoll]);

  useEffect(() => {
    syncSseConnection(pollingEnabled);
    return () => {
      syncSseConnection(false);
    };
  }, [pollingEnabled]);

  const handleLoginSuccess = useCallback(async () => {
    const result = await loadBootstrap();
    if (result.ok || result.aborted) return;
    if (result.unauthorized) {
      throw new Error('登录会话未生效，请检查浏览器 Cookie 或反向代理配置后重试');
    }
    throw new Error(result.error || '登录成功但初始化数据加载失败，请稍后重试');
  }, [loadBootstrap]);

  const handleLogout = useCallback(() => {
    if (logoutInFlightRef.current) return;
    logoutInFlightRef.current = true;
    void (async () => {
      try {
        const allowed = await confirmLeave();
        if (!allowed) return;
        loggingOutRef.current = true;
        setLoggingOut(true);
        syncSseConnection(false);
        try {
          await authApi.logout();
        } catch {
          // Clear client auth state even if the session was already invalidated
        }
        authRequiredRef.current = true;
        resetSessionState();
        setAuthRequired(true);
      } finally {
        loggingOutRef.current = false;
        setLoggingOut(false);
        logoutInFlightRef.current = false;
      }
    })();
  }, [confirmLeave, resetSessionState]);

  return {
    authRequired,
    pendingServerBuild,
    handleRetryBootstrap,
    handleLoginSuccess,
    handleLogout,
  };
}
