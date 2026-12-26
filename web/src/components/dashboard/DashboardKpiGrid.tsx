import { memo, useMemo } from 'react';
import type { AccountHealthSnapshot } from '../../types/accounts';
import type { ModuleTabKey } from '../../types/common';
import type { AppConfig } from '../../types/config';
import type { DashboardMediaResp, OverviewResp } from '../../types/dashboard';
import type { DriveRecord } from '../../types/drives';
import type { PendingApprovalBatch, SyncTask } from '../../types/tasks';
import { DashboardAttentionCard } from './DashboardAttentionCard';
import { DashboardHeroCard } from './DashboardHeroCard';
import { toSafeNonNegativeInt } from './dashboardHelpers';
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

const EMPTY_DRIVES: DriveRecord[] = [];
const EMPTY_TASKS: SyncTask[] = [];
const EMPTY_APPROVALS: PendingApprovalBatch[] = [];
const EMPTY_ACCOUNT_HEALTH: AccountHealthSnapshot[] = [];

export const DashboardKpiGrid = memo(function DashboardKpiGrid({
  overview,
  config,
  mediaData,
  drives = EMPTY_DRIVES,
  tasks = EMPTY_TASKS,
  approvals = EMPTY_APPROVALS,
  accountHealth = EMPTY_ACCOUNT_HEALTH,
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

  const attentionItems = useMemo(
    () =>
      buildAttentionItems({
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
      }),
    [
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
    ]
  );

  const statusMeta = useMemo(() => getHeroStatusMeta(attentionItems), [attentionItems]);

  return (
    <section aria-label="运行状态与关键指标" className="grid grid-cols-1 xl:grid-cols-12 gap-4">
      <DashboardHeroCard
        overview={overview}
        debounceSeconds={toSafeNonNegativeInt(config?.server?.debounce_seconds)}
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
        totalDrives={toSafeNonNegativeInt(overview?.total_drives ?? drives.length)}
        enabledTasks={toSafeNonNegativeInt(overview?.enabled_tasks)}
        activeIntegrations={toSafeNonNegativeInt(activeIntegrations)}
      />
    </section>
  );
});
