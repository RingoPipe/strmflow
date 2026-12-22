import { memo } from 'react';
import { ArrowRight, Check } from 'lucide-react';
import type { AccountHealthSnapshot } from '../../types/accounts';
import type { ModuleTabKey } from '../../types/common';
import type { AppConfig } from '../../types/config';
import type { DashboardMediaResp, OverviewResp } from '../../types/dashboard';
import type { DriveRecord } from '../../types/drives';
import type { PendingApprovalBatch, SyncTask } from '../../types/tasks';
import { Skeleton } from '../ui/Status';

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

interface AttentionItem {
  key: string;
  title: string;
  detail: string;
  tone: 'bad' | 'warn' | 'neutral';
  onAction: () => void;
}

const FAILURE_STATUS_RE = /失败|错误|异常|fail|error/i;

function KpiMetricSkeleton({ label }: { label: string }) {
  return (
    <div role="status" aria-busy="true" className="space-y-2.5">
      <span className="sr-only">{label}</span>
      <Skeleton className="h-9 w-28" />
      <Skeleton className="h-3 w-36" />
    </div>
  );
}

function buildAttentionItems({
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
}: {
  overview: OverviewResp | null;
  config: AppConfig;
  mediaData: DashboardMediaResp | null;
  drives: DriveRecord[];
  tasks: SyncTask[];
  approvals: PendingApprovalBatch[];
  accountHealth: AccountHealthSnapshot[];
  loadingMedia: boolean;
  loadingOverview: boolean;
  onNavigate: (tab: ModuleTabKey) => void;
  onOpenApprovalsModal?: () => void;
}): AttentionItem[] {
  const items: AttentionItem[] = [];

  if (approvals.length > 0) {
    const oversizedCount = approvals.filter((b) => b.kind === 'oversized_meta').length;
    const deleteCount = approvals.length - oversizedCount;
    const title =
      oversizedCount > 0 && deleteCount > 0
        ? '待办审批处理'
        : oversizedCount > 0
          ? '超大元数据待办审批'
          : '防炸库熔断审批';
    const detail =
      oversizedCount > 0 && deleteCount > 0
        ? `${deleteCount} 个熔断删除 · ${oversizedCount} 个超大元数据等待处理`
        : oversizedCount > 0
          ? `${oversizedCount} 个超大元数据批次等待勾选拉取或忽略`
          : `${deleteCount} 个熔断拦截批次等待放行`;
    items.push({
      key: 'approvals',
      title,
      detail,
      tone: 'warn',
      onAction: () => {
        if (onOpenApprovalsModal) {
          onOpenApprovalsModal();
        } else {
          onNavigate('records');
        }
      },
    });
  }

  const deadAccounts = accountHealth.filter((acc) => acc.status === 'dead');
  if (deadAccounts.length > 0) {
    items.push({
      key: 'dead-accounts',
      title: 'Google 账号授权异常',
      detail: `${deadAccounts.length} 个账号已失效，可能影响同步`,
      tone: 'bad',
      onAction: () => onNavigate('accounts'),
    });
  }

  const coolingAccounts = accountHealth.filter((acc) => acc.status === 'cooling');
  if (coolingAccounts.length > 0) {
    items.push({
      key: 'cooling-accounts',
      title: '账号触发限流冷却',
      detail: `${coolingAccounts.length} 个账号正在限流冷却中`,
      tone: 'warn',
      onAction: () => onNavigate('accounts'),
    });
  }

  const restrictedAccounts = accountHealth.filter(
    (acc) =>
      acc.status === 'restricted' ||
      (acc.status === 'healthy' && (acc.denied_drives?.length ?? 0) > 0)
  );
  if (restrictedAccounts.length > 0) {
    items.push({
      key: 'restricted-accounts',
      title: '账号存在网盘访问受限',
      detail: `${restrictedAccounts.length} 个账号在部分网盘读取受限`,
      tone: 'warn',
      onAction: () => onNavigate('accounts'),
    });
  }

  const failedTasks = tasks.filter(
    (task) => task.enabled && FAILURE_STATUS_RE.test(task.last_status || '')
  );
  if (failedTasks.length > 0) {
    items.push({
      key: 'failed-tasks',
      title: '同步任务执行异常',
      detail: `${failedTasks.length} 个启用任务最近一次运行失败`,
      tone: 'bad',
      onAction: () => onNavigate('tasks'),
    });
  }

  const hasEnabledEmby = config.emby_servers.some((srv) => srv.enabled);
  if (hasEnabledEmby && !loadingMedia && mediaData !== null && !mediaData.emby_connected) {
    items.push({
      key: 'emby-offline',
      title: 'Emby 服务器未连通',
      detail: '已启用 Emby 联动，但当前连接探测失败',
      tone: 'warn',
      onAction: () => onNavigate('emby'),
    });
  }

  if (!loadingOverview && overview !== null && overview.total_drives === 0 && drives.length === 0) {
    items.push({
      key: 'no-drives',
      title: '尚未配置云盘目录树',
      detail: '添加至少一个 Google Drive 以启用实时索引与同步',
      tone: 'neutral',
      onAction: () => onNavigate('drives'),
    });
  }

  return items;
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

  const hasCritical = attentionItems.some((item) => item.tone === 'bad');
  const hasWarning = attentionItems.some((item) => item.tone === 'warn');

  return (
    <section className="grid grid-cols-1 xl:grid-cols-12 gap-4">
      <div className="surface-hero xl:col-span-8 rounded-2xl border border-border-default p-5 sm:p-6 flex flex-col justify-between min-h-[200px]">
        <div className="relative z-10 flex flex-wrap items-center justify-between gap-2 text-[12.5px]">
          <span className="inline-flex flex-wrap items-center gap-2 text-ink-secondary">
            <span
              aria-hidden="true"
              className={`h-1.5 w-1.5 rounded-full shrink-0 ${
                hasCritical
                  ? 'bg-surface-danger-solid'
                  : hasWarning
                    ? 'bg-surface-warning-solid'
                    : 'bg-surface-success-solid'
              }`}
            />
            <span className="font-medium text-ink-primary">
              {hasCritical
                ? '存在异常需处理'
                : hasWarning
                  ? `${attentionItems.length} 项待关注`
                  : '运行正常'}
            </span>
            <span aria-hidden="true" className="text-ink-subtle/60">
              ·
            </span>
            <span className="tabular-nums">连续运行 {overview?.uptime_display || '-'}</span>
            <span aria-hidden="true" className="text-ink-subtle/60">
              ·
            </span>
            <span className="tabular-nums">
              已索引 {(overview?.total_indexed_nodes ?? 0).toLocaleString()} 节点
            </span>
          </span>
          <span className="text-xs text-ink-muted tabular-nums">
            防抖 {config.server.debounce_seconds}s · 授权账号 {overview?.total_accounts ?? 0}
          </span>
        </div>

        <div className="relative z-10 grid grid-cols-1 sm:grid-cols-[repeat(auto-fit,minmax(172px,1fr))] gap-5 sm:gap-6 mt-6 sm:mt-7">
          <button
            type="button"
            onClick={() => onNavigate('emby')}
            className="group min-w-0 text-left rounded-lg -m-1.5 p-1.5 hover:bg-black/[0.025] dark:hover:bg-white/[0.03] transition-colors duration-150"
          >
            {showMediaSkeleton ? (
              <KpiMetricSkeleton label="加载 Emby 媒体库规模..." />
            ) : (
              <>
                <div className="flex flex-wrap items-baseline gap-1.5 tabular-nums">
                  <span className="text-[28px] sm:text-[32px] 2xl:text-[38px] leading-none font-semibold tracking-[-0.04em] text-ink-primary">
                    {mediaData?.emby_connected ? totalEpisodes.toLocaleString() : '-'}
                  </span>
                  <span className="text-[13px] font-medium text-ink-muted">集</span>
                </div>
                <div className="mt-2.5 text-[12.5px] font-medium text-ink-secondary group-hover:text-ink-primary transition-colors">
                  Emby 媒体库规模
                </div>
                <div className="mt-0.5 text-xs text-ink-muted">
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
            className="group min-w-0 text-left rounded-lg -m-1.5 p-1.5 hover:bg-black/[0.025] dark:hover:bg-white/[0.03] transition-colors duration-150"
          >
            {showMediaSkeleton ? (
              <KpiMetricSkeleton label="加载今日媒体变更..." />
            ) : (
              <>
                <div className="flex flex-wrap items-baseline gap-1.5 tabular-nums">
                  <span className="text-[28px] sm:text-[32px] 2xl:text-[38px] leading-none font-semibold tracking-[-0.04em] text-ink-success">
                    +{mediaData?.today_added_count ?? 0}
                  </span>
                  <span aria-hidden="true" className="text-lg font-normal text-ink-subtle/60">
                    /
                  </span>
                  <span className="text-[28px] sm:text-[32px] 2xl:text-[38px] leading-none font-semibold tracking-[-0.04em] text-ink-danger">
                    -{mediaData?.today_deleted_count ?? 0}
                  </span>
                </div>
                <div className="mt-2.5 text-[12.5px] font-medium text-ink-secondary group-hover:text-ink-primary transition-colors">
                  今日媒体变更
                </div>
                <div className="mt-0.5 text-xs text-ink-muted tabular-nums">
                  近期待查：新增 {mediaData?.recent_added.length ?? 0} · 删除{' '}
                  {mediaData?.recent_deleted.length ?? 0}
                </div>
              </>
            )}
          </button>

          <button
            type="button"
            onClick={() => onNavigate('tasks')}
            className="group min-w-0 text-left rounded-lg -m-1.5 p-1.5 hover:bg-black/[0.025] dark:hover:bg-white/[0.03] transition-colors duration-150"
          >
            {showOverviewSkeleton ? (
              <KpiMetricSkeleton label="加载实时推送与任务..." />
            ) : (
              <>
                <div className="flex flex-wrap items-baseline gap-1 tabular-nums">
                  <span className="text-[28px] sm:text-[32px] 2xl:text-[38px] leading-none font-semibold tracking-[-0.04em] text-ink-primary">
                    {overview?.active_watches ?? 0}
                  </span>
                  <span className="text-lg font-normal text-ink-muted">
                    /{overview?.total_drives ?? 0}
                  </span>
                  <span className="ml-1 text-[12.5px] font-medium text-ink-muted">在线</span>
                </div>
                <div className="mt-2.5 text-[12.5px] font-medium text-ink-secondary group-hover:text-ink-primary transition-colors">
                  Push 通道与同步任务
                </div>
                <div className="mt-0.5 text-xs text-ink-muted tabular-nums">
                  任务 {overview?.enabled_tasks ?? 0}/{overview?.total_tasks ?? 0} · 联动{' '}
                  {activeIntegrations} 项
                </div>
              </>
            )}
          </button>
        </div>
      </div>

      <div className="surface-card xl:col-span-4 rounded-2xl border border-border-default overflow-hidden flex flex-col">
        <div className="px-4 py-3 border-b border-border-subtle flex items-center justify-between">
          <h2 className="text-[12.5px] font-medium text-ink-secondary">需要处理</h2>
          {attentionItems.length > 0 ? (
            <span className="font-mono text-[11.5px] text-ink-muted tabular-nums">
              {attentionItems.length} 项
            </span>
          ) : (
            <span className="text-[11px] font-medium text-ink-success">状态平稳</span>
          )}
        </div>

        {attentionItems.length > 0 ? (
          <div className="inset-divider-list flex-1 flex flex-col justify-center">
            {attentionItems.map((item) => (
              <button
                key={item.key}
                type="button"
                onClick={item.onAction}
                className="group w-full px-4 py-3 flex items-center justify-between gap-3 text-left hover:bg-surface-subtle/70 transition-colors duration-100"
              >
                <div className="min-w-0">
                  <div className="text-[13px] font-medium text-ink-primary flex items-center gap-2">
                    <span
                      aria-hidden="true"
                      className={`h-1.5 w-1.5 rounded-full shrink-0 ${
                        item.tone === 'bad'
                          ? 'bg-surface-danger-solid'
                          : item.tone === 'warn'
                            ? 'bg-surface-warning-solid'
                            : 'bg-ink-muted'
                      }`}
                    />
                    <span className="truncate">{item.title}</span>
                  </div>
                  <div className="text-[11.5px] text-ink-muted mt-0.5 truncate">{item.detail}</div>
                </div>
                <ArrowRight
                  aria-hidden="true"
                  className="h-3.5 w-3.5 shrink-0 text-ink-muted group-hover:text-ink-primary group-hover:translate-x-0.5 transition-[transform,color] duration-150"
                />
              </button>
            ))}
          </div>
        ) : (
          <div className="sf-dot-standby flex-1 px-5 py-8 flex flex-col items-center justify-center text-center">
            <span className="sf-emblem-ring relative z-10 inline-flex h-8 w-8 items-center justify-center rounded-full bg-surface-card border border-border-default text-ink-success mb-3">
              <Check className="h-4 w-4" aria-hidden="true" />
            </span>
            <div className="relative z-10 text-[13px] font-medium text-ink-primary">
              当前没有需要处理的事项
            </div>
            <div className="relative z-10 mt-1 text-xs text-ink-muted tabular-nums">
              网盘 {overview?.total_drives ?? drives.length} · 启用任务{' '}
              {overview?.enabled_tasks ?? 0} · 联动 {activeIntegrations} 项
            </div>
          </div>
        )}
      </div>
    </section>
  );
});
