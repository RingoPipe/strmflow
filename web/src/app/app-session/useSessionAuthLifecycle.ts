import { useCallback, useEffect, useRef, useState } from 'react';
import { authApi } from '../../api/auth';
import { subscribeUnauthorized } from '../../api/client';
import { bootstrapAll } from '../../stores/appDomainsStore';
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

  useEffect(() => {
    return cleanupAppSessionOnUnmount;
  }, []);

  const resetSessionState = useCallback(() => {
    resetAppSessionStores();
    onResetUiState();
    onClearPendingServerBuild();
  }, [onResetUiState, onClearPendingServerBuild]);

  const handleUnauthorized = useCallback(() => {
    if (authRequiredRef.current || loggingOutRef.current) return;
    authRequiredRef.current = true;
    resetSessionState();
    setAuthRequired(true);
  }, [resetSessionState]);

  useEffect(() => {
    return subscribeUnauthorized(handleUnauthorized);
  }, [handleUnauthorized]);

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
    loggingOut,
    handleRetryBootstrap,
    handleLoginSuccess,
    handleLogout,
  };
}
