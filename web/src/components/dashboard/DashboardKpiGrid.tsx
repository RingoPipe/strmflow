import { memo } from 'react';
import type { AccountHealthSnapshot } from '../../types/accounts';
import type { ModuleTabKey } from '../../types/common';
import type { AppConfig } from '../../types/config';
import type { DashboardMediaResp, OverviewResp } from '../../types/dashboard';
import type { DriveRecord } from '../../types/drives';
import type { PendingApprovalBatch, SyncTask } from '../../types/tasks';
import { DashboardAttentionCard } from './DashboardAttentionCard';
import { DashboardHeroCard } from './DashboardHeroCard';
import { buildAttentionItems, getHeroStatusMeta } from './dashboardKpiHelpers';

interface DashboardKpiGridProps {
  overview: OverviewResp | null;
  config: AppConfig;
  mediaData: DashboardMediaResp | null;
  drives?: DriveRecord[];
  tasks?: SyncTask[];
  approvals?: PendingApprovalBatch[];
  accountHealth?: AccountHealthSnapshot[];
  loadingMedia?: boolean;
  loadingOverview?: boolean;
  totalSeries: number;
  totalEpisodes: number;
  totalMovies: number;
  activeIntegrations: number;
  onNavigate: (tab: ModuleTabKey) => void;
  onOpenApprovalsModal?: () => void;
}

export const DashboardKpiGrid = memo(function DashboardKpiGrid({
  overview,
  config,
  mediaData,
  drives = [],
  tasks = [],
  approvals = [],
  accountHealth = [],
  loadingMedia = false,
  loadingOverview = false,
  totalSeries,
  totalEpisodes,
  totalMovies,
  activeIntegrations,
  onNavigate,
  onOpenApprovalsModal,
}: DashboardKpiGridProps) {
  const showMediaSkeleton = loadingMedia && mediaData === null;
  const showOverviewSkeleton = loadingOverview && overview === null;

  const attentionItems = buildAttentionItems({
    overview,
    config,
    mediaData,
    drives,
    tasks,
    approvals,
    accountHealth,
    loadingMedia,
    loadingOverview,
    onNavigate,
    onOpenApprovalsModal,
  });

  const statusMeta = getHeroStatusMeta(attentionItems);

  return (
    <section className="grid grid-cols-1 xl:grid-cols-12 gap-4">
      <DashboardHeroCard
        overview={overview}
        debounceSeconds={config.server.debounce_seconds}
        mediaData={mediaData}
        showMediaSkeleton={showMediaSkeleton}
        showOverviewSkeleton={showOverviewSkeleton}
        totalSeries={totalSeries}
        totalEpisodes={totalEpisodes}
        totalMovies={totalMovies}
        activeIntegrations={activeIntegrations}
        statusMeta={statusMeta}
        onNavigate={onNavigate}
      />

      <DashboardAttentionCard
        attentionItems={attentionItems}
        totalDrives={overview?.total_drives ?? drives.length}
        enabledTasks={overview?.enabled_tasks ?? 0}
        activeIntegrations={activeIntegrations}
      />
    </section>
  );
});
