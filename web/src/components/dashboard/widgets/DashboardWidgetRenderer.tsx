import type { AccountHealthSnapshot, AccountPool, GoogleAccount } from '../../../types/accounts';
import type { ModuleTabKey } from '../../../types/common';
import type { AppConfig } from '../../../types/config';
import type { DashboardMediaResp, OverviewResp } from '../../../types/dashboard';
import type { DashboardWidgetInstance } from '../../../types/dashboardLayout';
import type { DriveRecord } from '../../../types/drives';
import type { AttentionItem, HeroStatusMeta } from '../dashboardKpiHelpers';
import { ActiveJobsWidget } from './ActiveJobsWidget';
import { AttentionWidget } from './AttentionWidget';
import { DriveChannelsWidget } from './DriveChannelsWidget';
import { HeroWidget } from './HeroWidget';
import { MergedActivityWidget } from './MergedActivityWidget';
import { MountProbeWidget } from './MountProbeWidget';
import { PoolHealthWidget } from './PoolHealthWidget';
import { PosterWallWidget } from './PosterWallWidget';
import { QuickActionsWidget } from './QuickActionsWidget';
import { RecentAddedWidget } from './RecentAddedWidget';
import { RecentDeletedWidget } from './RecentDeletedWidget';
import { SyncBatchesWidget } from './SyncBatchesWidget';

export interface DashboardWidgetDataBundle {
  overview: OverviewResp | null;
  config: AppConfig;
  mediaData: DashboardMediaResp | null;
  drives: DriveRecord[];
  accounts: GoogleAccount[];
  pools: AccountPool[];
  accountHealth: AccountHealthSnapshot[];
  loadingMedia: boolean;
  loadingOverview: boolean;
  totalSeries: number;
  totalEpisodes: number;
  totalMovies: number;
  allLibraries: string[];
  activeIntegrations: number;
  attentionItems: AttentionItem[];
  statusMeta: HeroStatusMeta;
  pendingApprovalsCount: number;
  onNavigate: (tab: ModuleTabKey) => void;
  onOpenApprovalsModal?: () => void;
}

interface DashboardWidgetRendererProps {
  widget: DashboardWidgetInstance;
  data: DashboardWidgetDataBundle;
}

export function DashboardWidgetRenderer({ widget, data }: DashboardWidgetRendererProps) {
  const showMediaSkeleton = data.loadingMedia && data.mediaData === null;
  const showOverviewSkeleton = data.loadingOverview && data.overview === null;

  switch (widget.type) {
    case 'hero':
      return (
        <HeroWidget
          variant={widget.variant}
          overview={data.overview}
          debounceSeconds={data.config.server.debounce_seconds}
          mediaData={data.mediaData}
          showMediaSkeleton={showMediaSkeleton}
          showOverviewSkeleton={showOverviewSkeleton}
          totalSeries={data.totalSeries}
          totalEpisodes={data.totalEpisodes}
          totalMovies={data.totalMovies}
          activeIntegrations={data.activeIntegrations}
          statusMeta={data.statusMeta}
          onNavigate={data.onNavigate}
        />
      );
    case 'attention':
      return (
        <AttentionWidget
          variant={widget.variant}
          attentionItems={data.attentionItems}
          totalDrives={data.overview?.total_drives ?? data.drives.length}
          enabledTasks={data.overview?.enabled_tasks ?? 0}
          activeIntegrations={data.activeIntegrations}
        />
      );
    case 'active-jobs':
      return <ActiveJobsWidget variant={widget.variant} onNavigate={data.onNavigate} />;
    case 'posters':
      return (
        <PosterWallWidget
          variant={widget.variant}
          mediaData={data.mediaData}
          loadingMedia={data.loadingMedia}
          allLibraries={data.allLibraries}
          onNavigate={data.onNavigate}
        />
      );
    case 'recent-added':
      return (
        <RecentAddedWidget
          variant={widget.variant}
          records={data.mediaData?.recent_added}
          isLoading={showMediaSkeleton}
          onNavigate={data.onNavigate}
        />
      );
    case 'recent-deleted':
      return (
        <RecentDeletedWidget
          variant={widget.variant}
          records={data.mediaData?.recent_deleted}
          isLoading={showMediaSkeleton}
          onNavigate={data.onNavigate}
        />
      );
    case 'activity-merged':
      return (
        <MergedActivityWidget
          variant={widget.variant}
          recentAdded={data.mediaData?.recent_added}
          recentDeleted={data.mediaData?.recent_deleted}
          isLoading={showMediaSkeleton}
          onNavigate={data.onNavigate}
        />
      );
    case 'drive-channels':
      return (
        <DriveChannelsWidget
          variant={widget.variant}
          drives={data.drives}
          watchAlerts={data.overview?.watch_alerts}
          onNavigate={data.onNavigate}
        />
      );
    case 'pool-health':
      return (
        <PoolHealthWidget
          variant={widget.variant}
          accounts={data.accounts}
          pools={data.pools}
          accountHealth={data.accountHealth}
          onNavigate={data.onNavigate}
        />
      );
    case 'sync-batches':
      return (
        <SyncBatchesWidget
          variant={widget.variant}
          recentHistory={data.overview?.recent_history}
          todayCompleted={data.overview?.today_completed_tasks ?? 0}
          historyCompleted={data.overview?.history_completed_tasks ?? 0}
          onNavigate={data.onNavigate}
        />
      );
    case 'mount-probe':
      return (
        <MountProbeWidget
          variant={widget.variant}
          config={data.config}
          failedMounts={data.overview?.failed_mounts}
          onNavigate={data.onNavigate}
        />
      );
    case 'quick-actions':
      return (
        <QuickActionsWidget
          variant={widget.variant}
          pendingApprovals={data.pendingApprovalsCount}
          onOpenApprovalsModal={data.onOpenApprovalsModal}
          onNavigate={data.onNavigate}
        />
      );
  }
}
