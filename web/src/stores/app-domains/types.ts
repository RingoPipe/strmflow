import type {
  AccountDriveRole,
  AccountHealthSnapshot,
  AccountPool,
  GoogleAccount,
} from '../../types/accounts';
import type { AppConfig } from '../../types/config';
import type { DriveRecord } from '../../types/drives';
import type { PendingApprovalBatch, SyncTask } from '../../types/tasks';

export type AppDomainKey = 'overview' | 'config' | 'accounts' | 'drives' | 'tasks' | 'approvals';

export interface BootstrapResult {
  ok: boolean;
  error: string | null;
  unauthorized: boolean;
  aborted: boolean;
}

export interface AccountsDomainState {
  accounts: GoogleAccount[];
  pools: AccountPool[];
  accountHealth: AccountHealthSnapshot[];
  accountDriveRoles: AccountDriveRole[];
}

export interface AppBootstrapState {
  config: AppConfig | null;
  error: string | null;
  loading: boolean;
}

export interface AppDomainCounts {
  accountCount: number;
  driveCount: number;
  taskCount: number;
  approvalCount: number;
}

export interface AppDomainsStatePatch {
  config?: AppConfig | null;
  accounts?: GoogleAccount[];
  pools?: AccountPool[];
  accountHealth?: AccountHealthSnapshot[];
  accountDriveRoles?: AccountDriveRole[];
  drives?: DriveRecord[];
  tasks?: SyncTask[];
  approvals?: PendingApprovalBatch[];
  bootstrapError?: string | null;
  bootstrapping?: boolean;
}

export type RequestKey = AppDomainKey | 'bootstrap';

export const ALL_DOMAIN_KEYS: readonly AppDomainKey[] = [
  'overview',
  'config',
  'accounts',
  'drives',
  'tasks',
  'approvals',
];

export const ALL_REQUEST_KEYS: readonly RequestKey[] = [...ALL_DOMAIN_KEYS, 'bootstrap'];

export const DOMAIN_LABELS: Record<AppDomainKey, string> = {
  overview: '概览数据',
  config: '应用配置',
  accounts: '账号与账号池',
  drives: '云盘列表',
  tasks: '同步任务',
  approvals: '待确认删除',
};

export const BACKGROUND_ERROR_COOLDOWN_MS = 10_000;
export const DEFAULT_BOOTSTRAP_ERROR = '无法连接到后端服务，请检查服务状态后重试';
