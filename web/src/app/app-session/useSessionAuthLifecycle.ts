import { useCallback, useEffect, useRef, useState } from 'react';
import { authApi } from '../../api/auth';
import { subscribeUnauthorized } from '../../api/client';
import { abortAppDomainRequests, bootstrapAll } from '../../stores/appDomainsStore';
import { syncSseConnection } from '../../stores/sseLogStore';
import { cleanupAppSessionOnUnmount, resetAppSessionStores } from './sessionReset';

interface UseSessionAuthLifecycleOptions {
  confirmLeave: () => Promise<boolean>;
  onResetUiState: () => void;
  onClearPendingServerBuild: () => void;
}

export function useSessionAuthLifecycle({
  confirmLeave,
  onResetUiState,
  onClearPendingServerBuild,
}: UseSessionAuthLifecycleOptions) {
  const [authRequired, setAuthRequired] = useState(false);
  const authRequiredRef = useRef(authRequired);
  authRequiredRef.current = authRequired;

  const [loggingOut, setLoggingOut] = useState(false);
  const loggingOutRef = useRef(false);
  const logoutInFlightRef = useRef(false);
  const mountedRef = useRef(true);
  const sessionEpochRef = useRef(0);
  const bootstrapSeqRef = useRef(0);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      sessionEpochRef.current += 1;
      bootstrapSeqRef.current += 1;
      cleanupAppSessionOnUnmount();
    };
  }, []);

  const resetSessionState = useCallback(() => {
    resetAppSessionStores();
    onResetUiState();
    onClearPendingServerBuild();
  }, [onResetUiState, onClearPendingServerBuild]);

  const handleUnauthorized = useCallback(() => {
    if (authRequiredRef.current || loggingOutRef.current) return;
    sessionEpochRef.current += 1;
    bootstrapSeqRef.current += 1;
    authRequiredRef.current = true;
    resetSessionState();
    if (mountedRef.current) {
      setAuthRequired(true);
    }
  }, [resetSessionState]);

  useEffect(() => {
    return subscribeUnauthorized(handleUnauthorized);
  }, [handleUnauthorized]);

  const loadBootstrap = useCallback(async () => {
    const epoch = sessionEpochRef.current;
    const seq = ++bootstrapSeqRef.current;
    const result = await bootstrapAll();
    if (
      result.ok &&
      mountedRef.current &&
      sessionEpochRef.current === epoch &&
      bootstrapSeqRef.current === seq &&
      !loggingOutRef.current
    ) {
      authRequiredRef.current = false;
      setAuthRequired(false);
    }
    return result;
  }, []);

  useEffect(() => {
    void loadBootstrap();
  }, [loadBootstrap]);

  const handleRetryBootstrap = useCallback(() => {
    if (loggingOutRef.current) return;
    void loadBootstrap();
  }, [loadBootstrap]);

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
        let allowed = false;
        try {
          allowed = await confirmLeave();
        } catch {
          return;
        }
        if (!allowed || !mountedRef.current) return;
        sessionEpochRef.current += 1;
        bootstrapSeqRef.current += 1;
        loggingOutRef.current = true;
        setLoggingOut(true);
        syncSseConnection(false);
        abortAppDomainRequests();
        try {
          await authApi.logout();
        } catch {
          // Clear client auth state even if the session was already invalidated
        }
        if (!mountedRef.current) return;
        authRequiredRef.current = true;
        resetSessionState();
        setAuthRequired(true);
      } finally {
        loggingOutRef.current = false;
        if (mountedRef.current) {
          setLoggingOut(false);
        }
        logoutInFlightRef.current = false;
      }
    })();
  }, [confirmLeave, resetSessionState]);

  return {
    authRequired,
    loggingOut,
    handleRetryBootstrap,
    handleLoginSuccess,
    handleLogout,
  };
}
