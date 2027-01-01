import { Suspense, memo, useCallback, useState } from 'react';
import { useBootstrapState } from '../../stores/appDomainsStore';
import { PanelErrorBoundary } from './PanelErrorBoundary';
import { MODULE_TAB_LABELS } from './navConfig';
import { ActiveWorkspacePanel } from './workspace-panel-router/ActiveWorkspacePanel';
import { BootstrapErrorCard } from './workspace-panel-router/BootstrapErrorCard';
import { ViewSkeleton } from './workspace-panel-router/ViewSkeleton';
import { resetPanelLoader } from './workspace-panel-router/panelLoaders';
import type { WorkspacePanelRouterProps } from './workspace-panel-router/types';

export { ViewSkeleton };

export const WorkspacePanelRouter = memo(function WorkspacePanelRouter({
  activeTab,
  presets,
  actions,
}: WorkspacePanelRouterProps) {
  const { config, error: bootstrapError, loading: bootstrapping } = useBootstrapState();
  const { onRetryBootstrap, onNavigate } = actions;
  const [retryNonce, setRetryNonce] = useState(0);

  const handlePanelError = useCallback(() => {
    resetPanelLoader(activeTab);
  }, [activeTab]);

  const handlePanelRetry = useCallback(() => {
    resetPanelLoader(activeTab);
    setRetryNonce((n) => n + 1);
  }, [activeTab]);

  const handleGoDashboard = useCallback(() => {
    onNavigate('dashboard');
  }, [onNavigate]);

  if (!config) {
    if (bootstrapError) {
      return (
        <BootstrapErrorCard
          error={bootstrapError}
          bootstrapping={bootstrapping}
          onRetry={onRetryBootstrap}
        />
      );
    }
    return <ViewSkeleton />;
  }

  return (
    <PanelErrorBoundary
      key={activeTab}
      activeTab={activeTab}
      panelLabel={MODULE_TAB_LABELS[activeTab] ?? '当前模块'}
      onError={handlePanelError}
      onRetry={handlePanelRetry}
      onGoDashboard={handleGoDashboard}
    >
      <Suspense fallback={<ViewSkeleton />}>
        <div
          key={`${activeTab}-${retryNonce}`}
          className="w-full max-w-full min-w-0 flex-1 min-h-0 flex flex-col animate-view-enter"
        >
          <ActiveWorkspacePanel activeTab={activeTab} presets={presets} actions={actions} />
        </div>
      </Suspense>
    </PanelErrorBoundary>
  );
});
