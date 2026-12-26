import { useMemo } from 'react';
import type { ModuleTabKey } from '../types/common';
import type { OverviewResp } from '../types/dashboard';
import {
  useAccountsDomain,
  useAppConfig,
  useApprovals,
  useDrives,
  useTasks,
} from '../stores/appDomainsStore';
import { useOverview } from '../stores/overviewStore';
import { PageHeader } from './ui/PageHeader';
import { btnSecondaryCls } from './ui/styles';
import { DashboardKpiGrid } from './dashboard/DashboardKpiGrid';
import { MediaActivitySection } from './dashboard/MediaActivitySection';
import { MediaPosterWall } from './dashboard/MediaPosterWall';
import { computeMediaMetrics, countActiveIntegrations } from './dashboard/dashboardHelpers';
import { useDashboardMedia } from './dashboard/useDashboardMedia';

interface DashboardPanelProps {
  overview?: OverviewResp | null;
  onOpenApprovalsModal?: () => void;
  onNavigate: (tab: ModuleTabKey) => void;
}

export function DashboardPanel({
  overview: overviewProp,
  onOpenApprovalsModal,
  onNavigate,
}: DashboardPanelProps) {
  const storeOverview = useOverview();
  const overview = overviewProp !== undefined ? overviewProp : storeOverview;
  const config = useAppConfig();
  const drives = useDrives();
  const tasks = useTasks();
  const approvals = useApprovals();
  const { accountHealth } = useAccountsDomain();
  const { mediaData, loadingMedia, mediaError, triggerMediaPoll } = useDashboardMedia();

  const { totalSeries, totalEpisodes, totalMovies, allLibraries } = useMemo(
    () => computeMediaMetrics(mediaData),
    [mediaData]
  );
  const activeIntegrations = useMemo(
    () => (config ? countActiveIntegrations(config) : 0),
    [config]
  );

  if (!config) return null;

  return (
    <div className="space-y-7 pb-6 sm:pb-8">
      <PageHeader
        title="仪表盘"
        description="实时监控云盘目录树索引、STRM 编排任务与 Emby 媒体入库动态"
      />

      {mediaError && (
        <div
          role="alert"
          aria-live="assertive"
          className="rounded-xl border border-border-default bg-surface-card px-4 py-3 flex flex-wrap items-center justify-between gap-3 text-xs text-ink-secondary"
        >
          <div className="min-w-0 flex items-center gap-2">
            <span
              aria-hidden="true"
              className="h-1.5 w-1.5 rounded-full shrink-0 bg-surface-danger-solid"
            />
            <span className="truncate" title={mediaError}>
              媒体数据加载失败：{mediaError}
            </span>
          </div>
          <button
            type="button"
            onClick={() => triggerMediaPoll(true)}
            className={`${btnSecondaryCls} shrink-0`}
          >
            重试
          </button>
        </div>
      )}

      <DashboardKpiGrid
        overview={overview}
        config={config}
        mediaData={mediaData}
        drives={drives}
        tasks={tasks}
        approvals={approvals}
        accountHealth={accountHealth}
        loadingMedia={loadingMedia}
        loadingOverview={overview === null}
        totalSeries={totalSeries}
        totalEpisodes={totalEpisodes}
        totalMovies={totalMovies}
        activeIntegrations={activeIntegrations}
        onNavigate={onNavigate}
        onOpenApprovalsModal={onOpenApprovalsModal}
      />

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
    </div>
  );
}
