import type { ModuleTabKey } from '../../types/common';
import type { DashboardMediaResp, OverviewResp } from '../../types/dashboard';
import { Skeleton } from '../ui/Status';
import { toSafeNonNegativeInt } from './dashboardHelpers';
import type { HeroStatusMeta } from './dashboardKpiHelpers';

interface DashboardHeroCardProps {
  overview: OverviewResp | null;
  debounceSeconds: number;
  mediaData: DashboardMediaResp | null;
  showMediaSkeleton: boolean;
  showOverviewSkeleton: boolean;
  totalSeries: number;
  totalEpisodes: number;
  totalMovies: number;
  activeIntegrations: number;
  statusMeta: HeroStatusMeta;
  onNavigate: (tab: ModuleTabKey) => void;
}

function KpiMetricSkeleton({ label }: { label: string }) {
  return (
    <div role="status" aria-busy="true" className="space-y-2.5">
      <span className="sr-only">{label}</span>
      <Skeleton className="h-9 w-28" />
      <Skeleton className="h-3 w-36" />
    </div>
  );
}

export function DashboardHeroCard({
  overview,
  debounceSeconds,
  mediaData,
  showMediaSkeleton,
  showOverviewSkeleton,
  totalSeries,
  totalEpisodes,
  totalMovies,
  activeIntegrations,
  statusMeta,
  onNavigate,
}: DashboardHeroCardProps) {
  const safeUptime = overview?.uptime_display?.trim() || '-';
  const safeIndexedNodes = toSafeNonNegativeInt(overview?.total_indexed_nodes);
  const safeDebounce = toSafeNonNegativeInt(debounceSeconds);
  const safeAccounts = toSafeNonNegativeInt(overview?.total_accounts);
  const safeEpisodes = toSafeNonNegativeInt(totalEpisodes);
  const safeSeries = toSafeNonNegativeInt(totalSeries);
  const safeMovies = toSafeNonNegativeInt(totalMovies);
  const safeTodayAdded = toSafeNonNegativeInt(mediaData?.today_added_count);
  const safeTodayDeleted = toSafeNonNegativeInt(mediaData?.today_deleted_count);
  const recentAddedCount = Array.isArray(mediaData?.recent_added)
    ? mediaData.recent_added.length
    : 0;
  const recentDeletedCount = Array.isArray(mediaData?.recent_deleted)
    ? mediaData.recent_deleted.length
    : 0;
  const safeActiveWatches = toSafeNonNegativeInt(overview?.active_watches);
  const safeTotalDrives = toSafeNonNegativeInt(overview?.total_drives);
  const safeEnabledTasks = toSafeNonNegativeInt(overview?.enabled_tasks);
  const safeTotalTasks = toSafeNonNegativeInt(overview?.total_tasks);
  const safeActiveIntegrations = toSafeNonNegativeInt(activeIntegrations);

  return (
    <div className="surface-hero xl:col-span-8 rounded-2xl border border-border-default p-5 sm:p-6 flex flex-col justify-between min-h-[200px]">
      <div className="relative z-10 flex flex-wrap items-center justify-between gap-2 text-[12.5px]">
        <span
          aria-live="polite"
          aria-atomic="true"
          className="inline-flex flex-wrap items-center gap-2 text-ink-secondary"
        >
          <span
            aria-hidden="true"
            className={`h-1.5 w-1.5 rounded-full shrink-0 ${statusMeta.dotClassName}`}
          />
          <span className="font-medium text-ink-primary">{statusMeta.label}</span>
          <span aria-hidden="true" className="text-ink-subtle/60">
            ·
          </span>
          <span className="tabular-nums">连续运行 {safeUptime}</span>
          <span aria-hidden="true" className="text-ink-subtle/60">
            ·
          </span>
          <span className="tabular-nums">已索引 {safeIndexedNodes.toLocaleString()} 节点</span>
        </span>
        <span className="text-xs text-ink-muted tabular-nums">
          防抖 {safeDebounce}s · 授权账号 {safeAccounts}
        </span>
      </div>

      <div className="relative z-10 grid grid-cols-1 sm:grid-cols-[repeat(auto-fit,minmax(172px,1fr))] gap-5 sm:gap-6 mt-6 sm:mt-7">
        <button
          type="button"
          onClick={() => onNavigate('emby')}
          className="group min-w-0 text-left rounded-lg -m-1.5 p-1.5 hover:bg-black/[0.025] dark:hover:bg-white/[0.03] focus-visible:outline-offset-2 transition-colors duration-150"
        >
          {showMediaSkeleton ? (
            <KpiMetricSkeleton label="加载 Emby 媒体库规模..." />
          ) : (
            <>
              <div className="flex flex-wrap items-baseline gap-1.5 tabular-nums">
                <span className="text-[28px] sm:text-[32px] 2xl:text-[38px] leading-none font-semibold tracking-[-0.04em] text-ink-primary">
                  {mediaData?.emby_connected ? safeEpisodes.toLocaleString() : '-'}
                </span>
                <span className="text-[13px] font-medium text-ink-muted">集</span>
              </div>
              <div className="mt-2.5 text-[12.5px] font-medium text-ink-secondary group-hover:text-ink-primary transition-colors">
                Emby 媒体库规模
              </div>
              <div className="mt-0.5 text-xs text-ink-muted tabular-nums">
                {mediaData?.emby_connected
                  ? `剧集 ${safeSeries} 部 · 电影 ${safeMovies} 部`
                  : '暂未接入 Emby 服务器'}
              </div>
            </>
          )}
        </button>

        <button
          type="button"
          onClick={() => onNavigate('records')}
          className="group min-w-0 text-left rounded-lg -m-1.5 p-1.5 hover:bg-black/[0.025] dark:hover:bg-white/[0.03] focus-visible:outline-offset-2 transition-colors duration-150"
        >
          {showMediaSkeleton ? (
            <KpiMetricSkeleton label="加载今日媒体变更..." />
          ) : (
            <>
              <div className="flex flex-wrap items-baseline gap-1.5 tabular-nums">
                <span className="text-[28px] sm:text-[32px] 2xl:text-[38px] leading-none font-semibold tracking-[-0.04em] text-ink-success">
                  +{safeTodayAdded}
                </span>
                <span aria-hidden="true" className="text-lg font-normal text-ink-subtle/60">
                  /
                </span>
                <span className="text-[28px] sm:text-[32px] 2xl:text-[38px] leading-none font-semibold tracking-[-0.04em] text-ink-danger">
                  -{safeTodayDeleted}
                </span>
              </div>
              <div className="mt-2.5 text-[12.5px] font-medium text-ink-secondary group-hover:text-ink-primary transition-colors">
                今日媒体变更
              </div>
              <div className="mt-0.5 text-xs text-ink-muted tabular-nums">
                近期待查：新增 {recentAddedCount} · 删除 {recentDeletedCount}
              </div>
            </>
          )}
        </button>

        <button
          type="button"
          onClick={() => onNavigate('tasks')}
          className="group min-w-0 text-left rounded-lg -m-1.5 p-1.5 hover:bg-black/[0.025] dark:hover:bg-white/[0.03] focus-visible:outline-offset-2 transition-colors duration-150"
        >
          {showOverviewSkeleton ? (
            <KpiMetricSkeleton label="加载实时推送与任务..." />
          ) : (
            <>
              <div className="flex flex-wrap items-baseline gap-1 tabular-nums">
                <span className="text-[28px] sm:text-[32px] 2xl:text-[38px] leading-none font-semibold tracking-[-0.04em] text-ink-primary">
                  {safeActiveWatches}
                </span>
                <span className="text-lg font-normal text-ink-muted">/{safeTotalDrives}</span>
                <span className="ml-1 text-[12.5px] font-medium text-ink-muted">在线</span>
              </div>
              <div className="mt-2.5 text-[12.5px] font-medium text-ink-secondary group-hover:text-ink-primary transition-colors">
                Push 通道与同步任务
              </div>
              <div className="mt-0.5 text-xs text-ink-muted tabular-nums">
                任务 {safeEnabledTasks}/{safeTotalTasks} · 联动 {safeActiveIntegrations} 项
              </div>
            </>
          )}
        </button>
      </div>
    </div>
  );
}
