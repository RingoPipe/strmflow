import type { AccountHealthSnapshot } from '../../types/accounts';
import type { ModuleTabKey } from '../../types/common';
import type { AppConfig } from '../../types/config';
import type { DashboardMediaResp, OverviewResp } from '../../types/dashboard';
import type { DriveRecord } from '../../types/drives';
import type { PendingApprovalBatch, SyncTask } from '../../types/tasks';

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
