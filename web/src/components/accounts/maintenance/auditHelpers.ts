import type { AccountAuditResp, CleanupInvalidAccountsResp } from '../../../types';

export type AccountAuditItem = AccountAuditResp['items'][number];

export type AuditFilterMode = 'abnormal' | 'dead' | 'no_drive' | 'all';

export type AuditCleanupMode = 'remove_from_pool' | 'delete_accounts';

interface AuditStatusBadge {
  label: string;
  cls: string;
}

interface AuditFilterTab {
  key: AuditFilterMode;
  label: string;
  cnt: number;
}

export interface InvalidAccountAuditModalProps {
  open?: boolean;
  poolId?: string;
  poolName?: string;
  onClose: () => void;
  onCleaned: () => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}

export function auditStatusBadge(status: string): AuditStatusBadge {
  switch (status) {
    case 'ok':
      return {
        label: '正常',
        cls: 'bg-emerald-50 text-emerald-700 dark:bg-emerald-950/60 dark:text-emerald-300',
      };
    case 'dead':
      return {
        label: '确定失效',
        cls: 'bg-red-50 text-red-700 dark:bg-red-950/60 dark:text-red-300',
      };
    case 'no_drive_access':
      return {
        label: '无网盘权限',
        cls: 'bg-amber-50 text-amber-700 dark:bg-amber-950/60 dark:text-amber-300',
      };
    case 'transient_error':
      return {
        label: '临时异常',
        cls: 'bg-slate-100 text-slate-600 dark:bg-zinc-800 dark:text-zinc-300',
      };
    default:
      return {
        label: status || '未知',
        cls: 'bg-slate-100 text-slate-600 dark:bg-zinc-800 dark:text-zinc-300',
      };
  }
}

export function pickAutoSelectableDeadAccountIds(audit: AccountAuditResp): string[] {
  return audit.items
    .filter((it) => it.status === 'dead' && !it.is_drive_primary)
    .map((it) => it.account_id);
}

export function getDefaultAuditFilterMode(audit: AccountAuditResp): AuditFilterMode {
  if (audit.dead_count === 0 && audit.no_drive_count === 0 && audit.transient_count === 0) {
    return 'all';
  }
  return 'abnormal';
}

export function filterAuditItems(
  audit: AccountAuditResp | null,
  filterMode: AuditFilterMode
): AccountAuditItem[] {
  if (!audit) return [];
  return audit.items.filter((it) => {
    if (filterMode === 'abnormal') return it.status !== 'ok';
    if (filterMode === 'dead') return it.status === 'dead';
    if (filterMode === 'no_drive') return it.status === 'no_drive_access';
    return true;
  });
}

export function getAuditFilterTabs(audit: AccountAuditResp): AuditFilterTab[] {
  return [
    {
      key: 'abnormal',
      label: '仅看异常',
      cnt: audit.dead_count + audit.no_drive_count + audit.transient_count,
    },
    { key: 'dead', label: '确定失效', cnt: audit.dead_count },
    { key: 'no_drive', label: '无网盘权限', cnt: audit.no_drive_count },
    { key: 'all', label: '全部', cnt: audit.total },
  ];
}

export function buildCleanupConfirmMessage({
  cleanupMode,
  poolName,
  selectedCount,
  danglingCount,
}: {
  cleanupMode: AuditCleanupMode;
  poolName: string;
  selectedCount: number;
  danglingCount: number;
}): string {
  const actionText =
    cleanupMode === 'remove_from_pool'
      ? `从号池「${poolName}」移出所选 ${selectedCount} 个账号`
      : `彻底删除本地所选 ${selectedCount} 个账号（同时自动移出所有所属号池，不动云端文件）`;
  const danglingSuffix = danglingCount > 0 ? `（同步清理 ${danglingCount} 条悬空引用）` : '';
  return `确认${actionText}？${danglingSuffix}`;
}

export function buildCleanupSuccessMessage(
  cleanupMode: AuditCleanupMode,
  res: CleanupInvalidAccountsResp
): string {
  const danglingSuffix = res.dangling_pruned > 0 ? `，清理 ${res.dangling_pruned} 条悬空引用` : '';
  return cleanupMode === 'remove_from_pool'
    ? `已从号池移出 ${res.removed_from_pool} 个无效账号${danglingSuffix}`
    : `已删除 ${res.deleted_count} 个无效本地账号${danglingSuffix}`;
}
