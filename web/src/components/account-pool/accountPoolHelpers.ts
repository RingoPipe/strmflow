import type {
  AccountDriveRole,
  AccountHealthSnapshot,
  AccountPool,
  GoogleAccount,
} from '../../types/accounts';
import type { EditingPoolDraft } from '../accounts/modals/PoolEditorModal';

export const COLLAPSED_POOLS_STORAGE_KEY = 'strmflow_collapsed_pools';

export interface PoolTestReport {
  total: number;
  ok_count: number;
  results: {
    account_id: string;
    name: string;
    email: string;
    ok: boolean;
    latency_ms: number;
    message: string;
  }[];
}

export interface PoolRoleProbeSummary {
  drives_probed: number;
  summary_by_drive: {
    drive_name: string;
    manager: number;
    content_manager: number;
    viewer: number;
    no_access: number;
  }[];
}

export function buildHealthMap(
  healthList: AccountHealthSnapshot[]
): Map<string, AccountHealthSnapshot> {
  const map = new Map<string, AccountHealthSnapshot>();
  healthList.forEach((h) => map.set(h.account_id, h));
  return map;
}

export function buildRoleMap(driveRoles: AccountDriveRole[]): Map<string, AccountDriveRole> {
  const map = new Map<string, AccountDriveRole>();
  driveRoles.forEach((r) => map.set(`${r.account_id}::${r.drive_id}`, r));
  return map;
}

export function buildAccountMap(accounts: GoogleAccount[]): Map<string, GoogleAccount> {
  const map = new Map<string, GoogleAccount>();
  accounts.forEach((a) => map.set(a.id, a));
  return map;
}

export function readCollapsedPoolsStorage(): Record<string, boolean> {
  try {
    const raw = localStorage.getItem(COLLAPSED_POOLS_STORAGE_KEY);
    if (!raw) return {};
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
      return {};
    }
    const result: Record<string, boolean> = {};
    for (const [key, value] of Object.entries(parsed)) {
      if (typeof value === 'boolean') {
        result[key] = value;
      }
    }
    return result;
  } catch {
    return {};
  }
}

export function writeCollapsedPoolsStorage(next: Record<string, boolean>): void {
  try {
    localStorage.setItem(COLLAPSED_POOLS_STORAGE_KEY, JSON.stringify(next));
  } catch {
    // ignore storage quota errors
  }
}

export function createNewPoolDraft(accounts: GoogleAccount[]): EditingPoolDraft {
  return {
    name: '',
    description: '',
    account_ids: accounts.filter((a) => a.enabled !== false).map((a) => a.id),
    strategy: 'least_inflight',
    cooldown_base_secs: 15,
  };
}

export function formatDeletePoolToast(
  poolName: string,
  includeLocalSas: boolean,
  deletedSaCount?: number
): string {
  const extra = includeLocalSas
    ? `，已同步删除 ${deletedSaCount ?? 0} 个本地 SA 记录`
    : '（池内账号记录已保留）';
  return `已删除号池「${poolName}」${extra}`;
}

export function formatTestPoolToast(data: Pick<PoolTestReport, 'ok_count' | 'total'>): {
  type: 'success' | 'error';
  text: string;
} {
  if (data.ok_count === data.total) {
    return {
      type: 'success',
      text: `测活完成：${data.ok_count} / ${data.total} 个账号令牌签发正常`,
    };
  }
  return {
    type: 'error',
    text: `测活完成：正常 ${data.ok_count}，异常 ${data.total - data.ok_count}`,
  };
}

export function formatProbeRolesToast(data: PoolRoleProbeSummary): string {
  const firstSum = data.summary_by_drive[0];
  const desc = firstSum
    ? `${firstSum.drive_name}：管理员 ${firstSum.manager} · 内容管理员 ${firstSum.content_manager} · 查看者 ${firstSum.viewer}${
        firstSum.no_access > 0 ? ` · 无权限 ${firstSum.no_access}` : ''
      }`
    : `已检测 ${data.drives_probed} 个网盘`;
  return `权限检测完成（${data.drives_probed} 盘）：${desc}`;
}

export function getPoolAuthModalInitialState(
  pool: AccountPool,
  initialTab: 'grant' | 'cleanup' = 'grant'
): { pool: AccountPool; initialTab: 'grant' | 'cleanup' } {
  return { pool, initialTab };
}
