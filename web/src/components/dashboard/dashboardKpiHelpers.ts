import type { AccountHealthSnapshot } from '../../types/accounts';
import type { ModuleTabKey } from '../../types/common';
import type { AppConfig } from '../../types/config';
import type { DashboardMediaResp, OverviewResp } from '../../types/dashboard';
import type { DriveRecord } from '../../types/drives';
import type { PendingApprovalBatch, SyncTask } from '../../types/tasks';
import { toSafeNonNegativeInt } from './dashboardHelpers';

export interface AttentionItem {
  key: string;
  title: string;
  detail: string;
  tone: 'bad' | 'warn' | 'neutral';
  onAction: () => void;
}

export interface BuildAttentionItemsParams {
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
}

export interface HeroStatusMeta {
  dotClassName: string;
  label: string;
}

const FAILURE_STATUS_RE = /失败|错误|异常|fail|error/i;

export function getHeroStatusMeta(attentionItems: AttentionItem[]): HeroStatusMeta {
  const hasCritical = attentionItems.some((item) => item.tone === 'bad');
  const hasWarning = attentionItems.some((item) => item.tone === 'warn');

  const dotClassName = hasCritical
    ? 'bg-surface-danger-solid'
    : hasWarning
      ? 'bg-surface-warning-solid'
      : 'bg-surface-success-solid';

  const label = hasCritical
    ? '存在异常需处理'
    : hasWarning
      ? `${attentionItems.length} 项待关注`
      : '运行正常';

  return { dotClassName, label };
}

export function buildAttentionItems({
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
}: BuildAttentionItemsParams): AttentionItem[] {
  const items: AttentionItem[] = [];
  const safeApprovals = Array.isArray(approvals) ? approvals : [];
  const safeDrives = Array.isArray(drives) ? drives : [];
  const safeTasks = Array.isArray(tasks) ? tasks : [];
  const safeAccountHealth = Array.isArray(accountHealth) ? accountHealth : [];

  if (safeApprovals.length > 0) {
    const oversizedCount = safeApprovals.filter((b) => b?.kind === 'oversized_meta').length;
    const migrationCount = safeApprovals.filter((b) => b?.kind === 'media_migration').length;
    const deleteCount = safeApprovals.length - oversizedCount - migrationCount;
    const activeKinds = [deleteCount > 0, oversizedCount > 0, migrationCount > 0].filter(
      Boolean
    ).length;

    let title: string;
    let detail: string;
    if (activeKinds > 1) {
      title = '待办审批处理';
      const parts: string[] = [];
      if (deleteCount > 0) parts.push(`${deleteCount} 个熔断删除`);
      if (oversizedCount > 0) parts.push(`${oversizedCount} 个超大元数据`);
      if (migrationCount > 0) parts.push(`${migrationCount} 个媒体迁移`);
      detail = `${parts.join(' · ')}等待处理`;
    } else if (oversizedCount > 0) {
      title = '超大元数据待办审批';
      detail = `${oversizedCount} 个超大元数据批次等待勾选拉取或忽略`;
    } else if (migrationCount > 0) {
      title = '媒体迁移待办审批';
      detail = `${migrationCount} 个媒体迁移批次等待审核放行`;
    } else {
      title = '防炸库熔断审批';
      detail = `${deleteCount} 个熔断拦截批次等待放行`;
    }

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

  const failedMounts = Array.isArray(overview?.failed_mounts) ? overview.failed_mounts : [];
  if (failedMounts.length > 0) {
    const names = failedMounts
      .slice(0, 2)
      .map((m) => m?.rule_name?.trim() || m?.rule_id?.trim() || '未命名挂载点')
      .join('、');
    const suffix = failedMounts.length > 2 ? ` 等 ${failedMounts.length} 个挂载点` : '';
    items.push({
      key: 'failed-mounts',
      title: '云盘挂载点掉盘异常',
      detail: `${names}${suffix}探测失败，可能影响本地同步`,
      tone: 'bad',
      onAction: () => onNavigate('storage'),
    });
  }

  const watchAlerts = Array.isArray(overview?.watch_alerts) ? overview.watch_alerts : [];
  if (watchAlerts.length > 0) {
    const criticalCount = watchAlerts.filter(
      (w) =>
        w?.status === 'expired' ||
        w?.status === 'renewal_failed' ||
        w?.status === 'non_https_skipped'
    ).length;
    const expiringCount = watchAlerts.length - criticalCount;
    const detailParts: string[] = [];
    if (criticalCount > 0) detailParts.push(`${criticalCount} 个通道失效或续期失败`);
    if (expiringCount > 0) detailParts.push(`${expiringCount} 个通道即将到期`);
    items.push({
      key: 'watch-alerts',
      title: 'Push Watch 通道告警',
      detail: detailParts.join(' · '),
      tone: criticalCount > 0 ? 'bad' : 'warn',
      onAction: () => onNavigate('drives'),
    });
  }

  const failedWorkflows = toSafeNonNegativeInt(overview?.recent_failed_workflows);
  if (failedWorkflows > 0) {
    items.push({
      key: 'failed-workflows',
      title: '工作流执行失败',
      detail: `最近 24 小时有 ${failedWorkflows} 次工作流运行失败或部分失败`,
      tone: 'warn',
      onAction: () => onNavigate('workflows'),
    });
  }

  const deadAccounts = safeAccountHealth.filter((acc) => acc?.status === 'dead');
  if (deadAccounts.length > 0) {
    items.push({
      key: 'dead-accounts',
      title: 'Google 账号授权异常',
      detail: `${deadAccounts.length} 个账号已失效，可能影响同步`,
      tone: 'bad',
      onAction: () => onNavigate('accounts'),
    });
  }

  const coolingAccounts = safeAccountHealth.filter((acc) => acc?.status === 'cooling');
  if (coolingAccounts.length > 0) {
    items.push({
      key: 'cooling-accounts',
      title: '账号触发限流冷却',
      detail: `${coolingAccounts.length} 个账号正在限流冷却中`,
      tone: 'warn',
      onAction: () => onNavigate('accounts'),
    });
  }

  const restrictedAccounts = safeAccountHealth.filter(
    (acc) =>
      acc?.status === 'restricted' ||
      (acc?.status === 'healthy' &&
        (Array.isArray(acc.denied_drives) ? acc.denied_drives.length : 0) > 0)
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

  const failedTasks = safeTasks.filter(
    (task) =>
      Boolean(task?.enabled) &&
      typeof task.last_status === 'string' &&
      FAILURE_STATUS_RE.test(task.last_status)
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

  const embyServers = Array.isArray(config?.emby_servers) ? config.emby_servers : [];
  const hasEnabledEmby = embyServers.some((srv) => Boolean(srv?.enabled));
  if (hasEnabledEmby && !loadingMedia && mediaData !== null && !mediaData.emby_connected) {
    items.push({
      key: 'emby-offline',
      title: 'Emby 服务器未连通',
      detail: '已启用 Emby 联动，但当前连接探测失败',
      tone: 'warn',
      onAction: () => onNavigate('emby'),
    });
  }

  if (
    !loadingOverview &&
    overview !== null &&
    toSafeNonNegativeInt(overview.total_drives) === 0 &&
    safeDrives.length === 0
  ) {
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
