import type {
  AccountDriveRole,
  AccountHealthSnapshot,
  AccountPool,
  GoogleAccount,
} from '../../types/accounts';
import type { EditingPoolDraft } from '../accounts/modals/PoolEditorModal';

export const COLLAPSED_POOLS_STORAGE_KEY = 'strmflow_collapsed_pools';
export const DEFAULT_POOL_COOLDOWN_BASE_SECS = 15;
export const MIN_POOL_COOLDOWN_BASE_SECS = 5;
export const MAX_POOL_COOLDOWN_BASE_SECS = 600;

const BLOCKED_STORAGE_KEYS = new Set(['__proto__', 'constructor', 'prototype']);

function toNonNegativeInt(value: number | undefined): number {
  if (typeof value !== 'number' || !Number.isFinite(value)) return 0;
  return Math.max(0, Math.floor(value));
}

export function normalizeCooldownBaseSecs(value: number): number {
  if (!Number.isFinite(value)) return DEFAULT_POOL_COOLDOWN_BASE_SECS;
  return Math.min(
    MAX_POOL_COOLDOWN_BASE_SECS,
    Math.max(MIN_POOL_COOLDOWN_BASE_SECS, Math.round(value))
  );
}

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

interface PoolRoleProbeSummary {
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
      if (typeof value === 'boolean' && !BLOCKED_STORAGE_KEYS.has(key)) {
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
    cooldown_base_secs: DEFAULT_POOL_COOLDOWN_BASE_SECS,
  };
}

export function formatDeletePoolToast(
  poolName: string,
  includeLocalSas: boolean,
  deletedSaCount?: number
): string {
  const safeCount = toNonNegativeInt(deletedSaCount);
  const extra = includeLocalSas
    ? `，已同步删除 ${safeCount} 个本地 SA 记录`
    : '（池内账号记录已保留）';
  return `已删除号池「${poolName}」${extra}`;
}

export function formatTestPoolToast(data: Pick<PoolTestReport, 'ok_count' | 'total'>): {
  type: 'success' | 'error';
  text: string;
} {
  const total = toNonNegativeInt(data.total);
  const okCount = Math.min(total, toNonNegativeInt(data.ok_count));
  if (okCount === total) {
    return {
      type: 'success',
      text: `测活完成：${okCount} / ${total} 个账号令牌签发正常`,
    };
  }
  return {
    type: 'error',
    text: `测活完成：正常 ${okCount}，异常 ${total - okCount}`,
  };
}

export function formatProbeRolesToast(data: PoolRoleProbeSummary): string {
  const drivesProbed = toNonNegativeInt(data.drives_probed);
  const firstSum = Array.isArray(data.summary_by_drive) ? data.summary_by_drive[0] : undefined;
  const desc = firstSum
    ? `${firstSum.drive_name}：管理员 ${toNonNegativeInt(firstSum.manager)} · 内容管理员 ${toNonNegativeInt(firstSum.content_manager)} · 查看者 ${toNonNegativeInt(firstSum.viewer)}${
        toNonNegativeInt(firstSum.no_access) > 0
          ? ` · 无权限 ${toNonNegativeInt(firstSum.no_access)}`
          : ''
      }`
    : `已检测 ${drivesProbed} 个网盘`;
  return `权限检测完成（${drivesProbed} 盘）：${desc}`;
}

export function getPoolAuthModalInitialState(
  pool: AccountPool,
  initialTab: 'grant' | 'cleanup' = 'grant'
): { pool: AccountPool; initialTab: 'grant' | 'cleanup' } {
  return { pool, initialTab };
}
