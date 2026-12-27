import { memo, useId } from 'react';
import type { ModuleTabKey } from '../../../types/common';
import type { DashboardMediaResp, OverviewResp } from '../../../types/dashboard';
import { Skeleton } from '../../ui/Status';
import { DashboardHeroCard } from '../DashboardHeroCard';
import { toSafeNonNegativeInt } from '../dashboardHelpers';
import type { HeroStatusMeta } from '../dashboardKpiHelpers';

export interface HeroWidgetProps {
  variant: string;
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

export const HeroWidget = memo(function HeroWidget({
  variant,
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
}: HeroWidgetProps) {
  const headingId = useId();

  if (variant === 'aura') {
    return (
      <section aria-labelledby={headingId} className="h-full flex flex-col">
        <h2 id={headingId} className="sr-only">
          核心指标概览
        </h2>
        <div className="flex-1 flex flex-col [&>.surface-hero]:flex-1">
          <DashboardHeroCard
            overview={overview}
            debounceSeconds={debounceSeconds}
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
        </div>
      </section>
    );
  }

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

  if (variant === 'strip') {
    return (
      <section
        aria-labelledby={headingId}
        className="surface-card rounded-2xl border border-border-default overflow-hidden h-full flex flex-col justify-center"
      >
        <h2 id={headingId} className="sr-only">
          核心指标概览
        </h2>
        <div className="sf-hero-strip-grid">
          <div className="sf-hero-strip-cell px-4 py-3.5 text-left">
            <div className="flex items-center justify-between gap-2 text-[11.5px] font-medium text-ink-muted">
              <span className="inline-flex items-center gap-1.5 min-w-0">
                <span
                  aria-hidden="true"
                  className={`h-1.5 w-1.5 rounded-full shrink-0 ${statusMeta.dotClassName}`}
                />
                <span className="truncate text-ink-primary">{statusMeta.label}</span>
              </span>
              <span className="text-[11px] tabular-nums shrink-0">防抖 {safeDebounce}s</span>
            </div>
            <div className="mt-1.5 flex items-baseline gap-1.5 tabular-nums min-w-0">
              {showOverviewSkeleton ? (
                <Skeleton className="h-5 w-20" />
              ) : (
                <>
                  <span className="text-[19px] leading-none font-semibold tracking-[-0.03em] text-ink-primary truncate">
                    {safeUptime}
                  </span>
                  <span className="text-[11.5px] text-ink-muted shrink-0">连续运行</span>
                </>
              )}
            </div>
            <div className="mt-1 text-[11.5px] text-ink-muted tabular-nums truncate">
              索引 {safeIndexedNodes.toLocaleString()} · 账号 {safeAccounts}
            </div>
          </div>

          <button
            type="button"
            onClick={() => onNavigate('emby')}
            className="sf-hero-strip-cell px-4 py-3.5 text-left hover:bg-surface-subtle/60 focus-visible:outline-offset-[-2px] transition-colors"
          >
            <div className="text-[11.5px] font-medium text-ink-muted truncate">Emby 媒体库规模</div>
            <div className="mt-1.5 flex items-baseline gap-1 tabular-nums">
              {showMediaSkeleton ? (
                <Skeleton className="h-5 w-20" />
              ) : (
                <>
                  <span className="text-[19px] leading-none font-semibold tracking-[-0.03em] text-ink-primary">
                    {mediaData?.emby_connected ? safeEpisodes.toLocaleString() : '-'}
                  </span>
                  <span className="text-[11.5px] text-ink-muted">集</span>
                </>
              )}
            </div>
            <div className="mt-1 text-[11.5px] text-ink-muted tabular-nums truncate">
              {mediaData?.emby_connected
                ? `剧集 ${safeSeries} · 电影 ${safeMovies}`
                : '暂未接入 Emby'}
            </div>
          </button>

          <button
            type="button"
            onClick={() => onNavigate('records')}
            className="sf-hero-strip-cell px-4 py-3.5 text-left hover:bg-surface-subtle/60 focus-visible:outline-offset-[-2px] transition-colors"
          >
            <div className="text-[11.5px] font-medium text-ink-muted truncate">今日媒体变更</div>
            <div className="mt-1.5 flex items-baseline gap-1 tabular-nums">
              {showMediaSkeleton ? (
                <Skeleton className="h-5 w-20" />
              ) : (
                <>
                  <span className="text-[19px] leading-none font-semibold tracking-[-0.03em] text-ink-success">
                    +{safeTodayAdded}
                  </span>
                  <span aria-hidden="true" className="text-xs text-ink-subtle">
                    /
                  </span>
                  <span className="text-[19px] leading-none font-semibold tracking-[-0.03em] text-ink-danger">
                    -{safeTodayDeleted}
                  </span>
                </>
              )}
            </div>
            <div className="mt-1 text-[11.5px] text-ink-muted tabular-nums truncate">
              近期 新增 {recentAddedCount} · 删除 {recentDeletedCount}
            </div>
          </button>

          <button
            type="button"
            onClick={() => onNavigate('tasks')}
            className="sf-hero-strip-cell px-4 py-3.5 text-left hover:bg-surface-subtle/60 focus-visible:outline-offset-[-2px] transition-colors"
          >
            <div className="text-[11.5px] font-medium text-ink-muted truncate">
              Push 通道与同步任务
            </div>
            <div className="mt-1.5 flex items-baseline gap-1 tabular-nums">
              {showOverviewSkeleton ? (
                <Skeleton className="h-5 w-20" />
              ) : (
                <>
                  <span className="text-[19px] leading-none font-semibold tracking-[-0.03em] text-ink-primary">
                    {safeActiveWatches}
                  </span>
                  <span className="text-xs text-ink-muted">/{safeTotalDrives} 在线</span>
                </>
              )}
            </div>
            <div className="mt-1 text-[11.5px] text-ink-muted tabular-nums truncate">
              任务 {safeEnabledTasks}/{safeTotalTasks} · 联动 {safeActiveIntegrations} 项
            </div>
          </button>
        </div>
      </section>
    );
  }

  return (
    <section aria-labelledby={headingId} className="h-full flex flex-col gap-3">
      <div className="flex flex-wrap items-center justify-between gap-2 px-0.5 text-xs">
        <div className="inline-flex items-center gap-2 text-ink-secondary">
          <span
            aria-hidden="true"
            className={`h-1.5 w-1.5 rounded-full shrink-0 ${statusMeta.dotClassName}`}
          />
          <h2 id={headingId} className="font-medium text-ink-primary">
            {statusMeta.label}
          </h2>
          <span aria-hidden="true" className="text-ink-subtle/60">
            ·
          </span>
          <span className="tabular-nums">连续运行 {safeUptime}</span>
        </div>
        <span className="text-ink-muted tabular-nums">
          已索引 {safeIndexedNodes.toLocaleString()} 节点 · 授权账号 {safeAccounts}
        </span>
      </div>

      <div className="sf-hero-cards-grid flex-1">
        <button
          type="button"
          onClick={() => onNavigate('emby')}
          className="surface-card rounded-2xl border border-border-default p-4 text-left hover:border-border-strong focus-visible:outline-offset-2 transition-colors flex flex-col justify-between"
        >
          <span className="text-xs font-medium text-ink-muted">Emby 媒体库规模</span>
          {showMediaSkeleton ? (
            <Skeleton className="h-7 w-24 mt-3" />
          ) : (
            <div className="mt-3 flex items-baseline gap-1 tabular-nums">
              <span className="text-[26px] leading-none font-semibold tracking-[-0.03em] text-ink-primary">
                {mediaData?.emby_connected ? safeEpisodes.toLocaleString() : '-'}
              </span>
              <span className="text-xs text-ink-muted">集</span>
            </div>
          )}
          <span className="mt-2 text-[11.5px] text-ink-muted tabular-nums">
            {mediaData?.emby_connected
              ? `剧集 ${safeSeries} 部 · 电影 ${safeMovies} 部`
              : '暂未接入 Emby 服务器'}
          </span>
        </button>

        <button
          type="button"
          onClick={() => onNavigate('records')}
          className="surface-card rounded-2xl border border-border-default p-4 text-left hover:border-border-strong focus-visible:outline-offset-2 transition-colors flex flex-col justify-between"
        >
          <span className="text-xs font-medium text-ink-muted">今日媒体变更</span>
          {showMediaSkeleton ? (
            <Skeleton className="h-7 w-24 mt-3" />
          ) : (
            <div className="mt-3 flex items-baseline gap-1.5 tabular-nums">
              <span className="text-[26px] leading-none font-semibold tracking-[-0.03em] text-ink-success">
                +{safeTodayAdded}
              </span>
              <span aria-hidden="true" className="text-sm text-ink-subtle">
                /
              </span>
              <span className="text-[26px] leading-none font-semibold tracking-[-0.03em] text-ink-danger">
                -{safeTodayDeleted}
              </span>
            </div>
          )}
          <span className="mt-2 text-[11.5px] text-ink-muted tabular-nums">
            近期待查：新增 {recentAddedCount} · 删除 {recentDeletedCount}
          </span>
        </button>

        <button
          type="button"
          onClick={() => onNavigate('tasks')}
          className="surface-card rounded-2xl border border-border-default p-4 text-left hover:border-border-strong focus-visible:outline-offset-2 transition-colors flex flex-col justify-between"
        >
          <span className="text-xs font-medium text-ink-muted">Push 通道与同步任务</span>
          {showOverviewSkeleton ? (
            <Skeleton className="h-7 w-24 mt-3" />
          ) : (
            <div className="mt-3 flex items-baseline gap-1 tabular-nums">
              <span className="text-[26px] leading-none font-semibold tracking-[-0.03em] text-ink-primary">
                {safeActiveWatches}
              </span>
              <span className="text-sm text-ink-muted">/{safeTotalDrives} 在线</span>
            </div>
          )}
          <span className="mt-2 text-[11.5px] text-ink-muted tabular-nums">
            任务 {safeEnabledTasks}/{safeTotalTasks} · 联动 {safeActiveIntegrations} 项
          </span>
        </button>
      </div>
    </section>
  );
});
