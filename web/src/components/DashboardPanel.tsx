import { useEffect, useRef, useState } from 'react';
import type { AppConfig, DriveRecord, ModuleTabKey, OverviewResp, SyncTask } from '../types';
import { integrationsApi } from '../api/integrations';
import { useOverview } from '../stores/overviewStore';
import { getErrorMessage } from '../utils/error';
import { DashboardHeaderBar } from './dashboard/DashboardHeaderBar';
import { DashboardKpiGrid } from './dashboard/DashboardKpiGrid';
import { MediaActivitySection } from './dashboard/MediaActivitySection';
import { MediaPosterWall } from './dashboard/MediaPosterWall';
import { ServiceHealthTasksPanel } from './dashboard/ServiceHealthTasksPanel';
import { computeMediaMetrics, countActiveIntegrations } from './dashboard/dashboardHelpers';
import { useDashboardMedia } from './dashboard/useDashboardMedia';

interface DashboardPanelProps {
  overview?: OverviewResp | null;
  config: AppConfig;
  drives: DriveRecord[];
  tasks: SyncTask[];
  onNavigate: (tab: ModuleTabKey) => void;
  onRefreshAll: () => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}

export function DashboardPanel({
  overview: overviewProp,
  config,
  drives,
  tasks,
  onNavigate,
  onRefreshAll,
  notify,
}: DashboardPanelProps) {
  const storeOverview = useOverview();
  const overview = overviewProp !== undefined ? overviewProp : storeOverview;
  const [busy, setBusy] = useState('');
  const postSyncTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const { mediaData, loadingMedia, triggerMediaPoll } = useDashboardMedia();

  useEffect(() => {
    return () => {
      if (postSyncTimerRef.current !== null) {
        clearTimeout(postSyncTimerRef.current);
        postSyncTimerRef.current = null;
      }
    };
  }, []);

  const runQuick = async (key: string, fn: () => Promise<void>) => {
    setBusy(key);
    try {
      await fn();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setBusy('');
    }
  };

  const handleSyncAllIncremental = () => {
    void runQuick('inc', async () => {
      const res = await integrationsApi.actionSyncAllIncremental();
      notify('success', res.message);
      if (postSyncTimerRef.current !== null) {
        clearTimeout(postSyncTimerRef.current);
      }
      postSyncTimerRef.current = setTimeout(() => {
        postSyncTimerRef.current = null;
        void onRefreshAll();
        triggerMediaPoll();
      }, 1000);
    });
  };

  const handleRcloneFullRefresh = () => {
    void runQuick('rc', async () => {
      const res = await integrationsApi.actionRcloneFullRefresh();
      notify('success', res.results.join(' | '));
    });
  };

  const handleManualRefresh = () => {
    void onRefreshAll();
    triggerMediaPoll(true);
  };

  const { totalSeries, totalEpisodes, totalMovies, allLibraries } = computeMediaMetrics(mediaData);
  const activeIntegrations = countActiveIntegrations(config);

  return (
    <div className="space-y-6">
      <div className="space-y-4">
        <DashboardHeaderBar
          overview={overview}
          busy={busy}
          loadingMedia={loadingMedia}
          onSyncAllIncremental={handleSyncAllIncremental}
          onRcloneFullRefresh={handleRcloneFullRefresh}
          onNavigate={onNavigate}
          onManualRefresh={handleManualRefresh}
        />

        <DashboardKpiGrid
          overview={overview}
          config={config}
          mediaData={mediaData}
          loadingMedia={loadingMedia}
          loadingOverview={overview === null}
          totalSeries={totalSeries}
          totalEpisodes={totalEpisodes}
          totalMovies={totalMovies}
          activeIntegrations={activeIntegrations}
          onNavigate={onNavigate}
        />
      </div>

      <MediaPosterWall
        mediaData={mediaData}
        loadingMedia={loadingMedia}
        allLibraries={allLibraries}
        onNavigate={onNavigate}
      />

      <MediaActivitySection
        mediaData={mediaData}
        loadingMedia={loadingMedia}
        onNavigate={onNavigate}
      />

      <ServiceHealthTasksPanel
        overview={overview}
        config={config}
        mediaData={mediaData}
        drives={drives}
        tasks={tasks}
        onNavigate={onNavigate}
      />
    </div>
  );
}
