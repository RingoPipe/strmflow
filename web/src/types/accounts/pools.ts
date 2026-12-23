import type { GoogleAuthType } from './account';

export type PoolScheduleStrategy = 'least_inflight' | 'round_robin' | 'failover';

export interface PoolSaEmailsResp {
  pool_id: string;
  pool_name: string;
  count: number;
  emails: string[];
  chunks: string[][];
}

export interface AccountPool {
  id: string;
  name: string;
  description: string;
  account_ids: string[];
  strategy: PoolScheduleStrategy;
  max_concurrency: number;
  cooldown_base_secs: number;
  created_at: string;
}

export interface AccountHealthSnapshot {
  account_id: string;
  status: 'healthy' | 'restricted' | 'cooling' | 'dead' | 'disabled' | string;
  inflight: number;
  total_requests: number;
  total_errors: number;
  avg_latency_ms: number;
  consecutive_failures: number;
  cooldown_remaining_secs: number;
  dead_reason?: string | null;
  denied_drives: string[];
  write_denied_drives?: string[];
}

interface AccountAuditItem {
  account_id: string;
  name: string;
  email: string;
  auth_type: GoogleAuthType;
  sa_project_id: string;
  enabled: boolean;
  status: 'ok' | 'dead' | 'no_drive_access' | 'transient_error' | string;
  latency_ms: number;
  reason: string;
  pool_names: string[];
  bound_drives: string[];
  is_drive_primary: boolean;
}

export interface AccountAuditResp {
  pool_id: string;
  pool_name: string;
  total: number;
  ok_count: number;
  dead_count: number;
  no_drive_count: number;
  transient_count: number;
  dangling_account_ids: string[];
  items: AccountAuditItem[];
}

export interface CleanupInvalidAccountsResp {
  ok: boolean;
  mode: string;
  deleted_count: number;
  removed_from_pool: number;
  dangling_pruned: number;
  skipped_bound: { account_id: string; name: string; drives: string[] }[];
}
