import { useMemo } from 'react';
import type {
  AccountHealthSnapshot,
  AppConfig,
  PendingApprovalBatch,
  DriveRecord,
  ModuleTabKey,
  OverviewResp,
  SyncTask,
} from '../types';
import { useOverview } from '../stores/overviewStore';
import { PageHeader } from './UiPrimitives';
import { DashboardKpiGrid } from './dashboard/DashboardKpiGrid';
import { MediaActivitySection } from './dashboard/MediaActivitySection';
import { MediaPosterWall } from './dashboard/MediaPosterWall';
import { ServiceHealthTasksPanel } from './dashboard/ServiceHealthTasksPanel';
import { computeMediaMetrics, countActiveIntegrations } from './dashboard/dashboardHelpers';
import { useDashboardMedia } from './dashboard/useDashboardMedia';

const EMPTY_APPROVALS: PendingApprovalBatch[] = [];
const EMPTY_ACCOUNT_HEALTH: AccountHealthSnapshot[] = [];

interface DashboardPanelProps {
  overview?: OverviewResp | null;
  config: AppConfig;
  drives: DriveRecord[];
  tasks: SyncTask[];
  approvals?: PendingApprovalBatch[];
  accountHealth?: AccountHealthSnapshot[];
  onOpenApprovalsModal?: () => void;
  onNavigate: (tab: ModuleTabKey) => void;
  onRefreshAll: () => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}

export function DashboardPanel({
  overview: overviewProp,
  config,
  drives,
  tasks,
  approvals = EMPTY_APPROVALS,
  accountHealth = EMPTY_ACCOUNT_HEALTH,
  onOpenApprovalsModal,
  onNavigate,
}: DashboardPanelProps) {
  const storeOverview = useOverview();
  const overview = overviewProp !== undefined ? overviewProp : storeOverview;
  const { mediaData, loadingMedia } = useDashboardMedia();

  const { totalSeries, totalEpisodes, totalMovies, allLibraries } = useMemo(
    () => computeMediaMetrics(mediaData),
    [mediaData]
  );
  const activeIntegrations = useMemo(() => countActiveIntegrations(config), [config]);

  return (
    <div className="space-y-7">
      <PageHeader
        title="仪表盘"
        description="实时监控云盘目录树索引、STRM 编排任务与 Emby 媒体入库动态"
      />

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
