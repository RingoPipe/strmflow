import { memo } from 'react';
import { Activity, FolderSync, Radio, Tv } from 'lucide-react';
import type { AppConfig, DashboardMediaResp, ModuleTabKey, OverviewResp } from '../../types';
import { Skeleton } from '../UiPrimitives';

interface DashboardKpiGridProps {
  overview: OverviewResp | null;
  config: AppConfig;
  mediaData: DashboardMediaResp | null;
  loadingMedia?: boolean;
  loadingOverview?: boolean;
  totalSeries: number;
  totalEpisodes: number;
  totalMovies: number;
  activeIntegrations: number;
  onNavigate: (tab: ModuleTabKey) => void;
}

function KpiMetricSkeleton({ label }: { label: string }) {
  return (
    <div role="status" aria-busy="true" className="mt-3 space-y-2.5">
      <span className="sr-only">{label}</span>
      <Skeleton className="h-7 w-24" />
      <Skeleton className="h-3 w-36" />
    </div>
  );
}

export const DashboardKpiGrid = memo(function DashboardKpiGrid({
  overview,
  config,
  mediaData,
  loadingMedia = false,
  loadingOverview = false,
  totalSeries,
  totalEpisodes,
  totalMovies,
  activeIntegrations,
  onNavigate,
}: DashboardKpiGridProps) {
  const showMediaSkeleton = loadingMedia && mediaData === null;
  const showOverviewSkeleton = loadingOverview && overview === null;

  return (
    <div className="grid grid-cols-1 sm:grid-cols-2 xl:grid-cols-4 gap-4">
      <button
        type="button"
        onClick={() => onNavigate('emby')}
        className="group text-left cursor-pointer rounded-xl border border-slate-200/85 dark:border-zinc-800/90 surface-card hover:border-blue-400/75 dark:hover:border-blue-500/60 hover:shadow-card-hover hover:-translate-y-0.5 active:translate-y-0 p-5 transition-all duration-200"
      >
        <div className="flex items-center justify-between">
          <span className="text-[13px] font-medium text-ink-muted">Emby 媒体库规模</span>
          <span className="flex h-8 w-8 items-center justify-center rounded-lg bg-blue-50 dark:bg-blue-950/50 text-blue-600 dark:text-blue-400 ring-1 ring-inset ring-blue-500/15 transition-transform duration-200 group-hover:scale-105">
            <Tv className="h-4 w-4" />
          </span>
        </div>
        {showMediaSkeleton ? (
          <KpiMetricSkeleton label="加载 Emby 媒体库规模..." />
        ) : (
          <>
            <div className="mt-3 flex items-baseline gap-2 tabular-nums">
              <span className="text-2xl font-bold font-mono tracking-tight text-slate-900 dark:text-ink-primary">
                {mediaData?.emby_connected ? totalEpisodes.toLocaleString() : '-'}
              </span>
              <span className="text-xs text-ink-muted">集</span>
            </div>
            <div className="mt-2 text-xs text-ink-muted">
              {mediaData?.emby_connected
                ? `剧集 ${totalSeries} 部 · 电影 ${totalMovies} 部`
                : '暂未接入 Emby 服务器'}
            </div>
          </>
        )}
      </button>

      <button
        type="button"
        onClick={() => onNavigate('records')}
        className="group text-left cursor-pointer rounded-xl border border-slate-200/85 dark:border-zinc-800/90 surface-card hover:border-emerald-400/75 dark:hover:border-emerald-500/60 hover:shadow-card-hover hover:-translate-y-0.5 active:translate-y-0 p-5 transition-all duration-200"
      >
        <div className="flex items-center justify-between">
          <span className="text-[13px] font-medium text-ink-muted">今日媒体变更</span>
          <span className="flex h-8 w-8 items-center justify-center rounded-lg bg-emerald-50 dark:bg-emerald-950/50 text-emerald-700 dark:text-emerald-400 ring-1 ring-inset ring-emerald-500/15 transition-transform duration-200 group-hover:scale-105">
            <Activity className="h-4 w-4" />
          </span>
        </div>
        {showMediaSkeleton ? (
          <KpiMetricSkeleton label="加载今日媒体变更..." />
        ) : (
          <>
            <div className="mt-3 flex items-baseline gap-3 font-mono text-2xl font-bold tracking-tight tabular-nums">
              <span className="text-emerald-700 dark:text-emerald-400">
                +{mediaData?.today_added_count ?? 0}
              </span>
              <span aria-hidden="true" className="text-ink-subtle text-lg">
                /
              </span>
              <span className="text-rose-600 dark:text-rose-400">
                -{mediaData?.today_deleted_count ?? 0}
              </span>
            </div>
            <div className="mt-2 text-xs text-ink-muted tabular-nums">
              近期待查：新增 {mediaData?.recent_added.length ?? 0} · 删除{' '}
              {mediaData?.recent_deleted.length ?? 0}
            </div>
          </>
        )}
      </button>

      <button
        type="button"
        onClick={() => onNavigate('drives')}
        className="group text-left cursor-pointer rounded-xl border border-slate-200/85 dark:border-zinc-800/90 surface-card hover:border-amber-400/75 dark:hover:border-amber-500/60 hover:shadow-card-hover hover:-translate-y-0.5 active:translate-y-0 p-5 transition-all duration-200"
      >
        <div className="flex items-center justify-between">
          <span className="text-[13px] font-medium text-ink-muted">实时推送与网盘</span>
          <span className="flex h-8 w-8 items-center justify-center rounded-lg bg-amber-50 dark:bg-amber-950/50 text-amber-700 dark:text-amber-400 ring-1 ring-inset ring-amber-500/15 transition-transform duration-200 group-hover:scale-105">
            <Radio className="h-4 w-4" />
          </span>
        </div>
        {showOverviewSkeleton ? (
          <KpiMetricSkeleton label="加载实时推送与网盘..." />
        ) : (
          <>
            <div className="mt-3 flex items-baseline gap-2 tabular-nums">
              <span className="text-2xl font-bold font-mono tracking-tight text-slate-900 dark:text-ink-primary">
                {overview?.active_watches ?? 0} / {overview?.total_drives ?? 0}
              </span>
              <span className="text-xs text-ink-muted">Push 在线</span>
            </div>
            <div className="mt-2 text-xs text-ink-muted tabular-nums">
              授权账号 {overview?.total_accounts ?? 0} · 防抖 {config.server.debounce_seconds}s
            </div>
          </>
        )}
      </button>

      <button
        type="button"
        onClick={() => onNavigate('tasks')}
        className="group text-left cursor-pointer rounded-xl border border-slate-200/85 dark:border-zinc-800/90 surface-card hover:border-violet-400/75 dark:hover:border-violet-500/60 hover:shadow-card-hover hover:-translate-y-0.5 active:translate-y-0 p-5 transition-all duration-200"
      >
        <div className="flex items-center justify-between">
          <span className="text-[13px] font-medium text-ink-muted">同步任务与联动</span>
          <span className="flex h-8 w-8 items-center justify-center rounded-lg bg-violet-50 dark:bg-violet-950/50 text-violet-600 dark:text-violet-400 ring-1 ring-inset ring-violet-500/15 transition-transform duration-200 group-hover:scale-105">
            <FolderSync className="h-4 w-4" />
          </span>
        </div>
        {showOverviewSkeleton ? (
          <KpiMetricSkeleton label="加载同步任务与联动..." />
        ) : (
          <>
            <div className="mt-3 flex items-baseline gap-2 tabular-nums">
              <span className="text-2xl font-bold font-mono tracking-tight text-slate-900 dark:text-ink-primary">
                {overview?.enabled_tasks ?? 0} / {overview?.total_tasks ?? 0}
              </span>
              <span className="text-xs text-ink-muted">任务启用</span>
            </div>
            <div className="mt-2 text-xs text-ink-muted tabular-nums">
              联动组件 {activeIntegrations} 项（Emby {config.emby_servers.length} · Rclone{' '}
              {config.rclone_targets.length}）
            </div>
          </>
        )}
      </button>
    </div>
  );
});
