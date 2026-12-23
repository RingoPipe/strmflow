import type { UseAppSessionOptions } from './app-session/types';
import { useServerBuildWatcher } from './app-session/useServerBuildWatcher';
import { useSessionAuthLifecycle } from './app-session/useSessionAuthLifecycle';
import { useSessionPolling } from './app-session/useSessionPolling';

export type { UseAppSessionOptions } from './app-session/types';

export function useAppSession({
  activeTab,
  hasConfig,
  hasUnsavedChanges,
  confirmLeave,
  onResetUiState,
}: UseAppSessionOptions) {
  const { pendingServerBuild, clearPendingServerBuild } = useServerBuildWatcher(hasUnsavedChanges);

  const { authRequired, loggingOut, handleRetryBootstrap, handleLoginSuccess, handleLogout } =
    useSessionAuthLifecycle({
      confirmLeave,
      onResetUiState,
      onClearPendingServerBuild: clearPendingServerBuild,
    });

  useSessionPolling({
    activeTab,
    enabled: !authRequired && hasConfig && !loggingOut,
  });

  return {
    authRequired,
    pendingServerBuild,
    handleRetryBootstrap,
    handleLoginSuccess,
    handleLogout,
  };
}
