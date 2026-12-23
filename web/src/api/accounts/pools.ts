import type {
  AccountDriveRole,
  AccountHealthSnapshot,
  AccountPool,
  PoolSaEmailsResp,
  PoolScheduleStrategy,
} from '../../types/accounts';
import { type ApiRequestOptions, req } from '../client';

export const accountPoolsApi = {
  listPools: (opts?: ApiRequestOptions) =>
    req<{
      pools: AccountPool[];
      health: AccountHealthSnapshot[];
      drive_roles?: AccountDriveRole[];
    }>('/api/pools', { signal: opts?.signal }),
  savePool: (pool: {
    id?: string;
    name: string;
    description?: string;
    account_ids: string[];
    strategy: PoolScheduleStrategy;
    max_concurrency?: number;
    cooldown_base_secs: number;
  }) =>
    req<AccountPool>(pool.id ? `/api/pools/${pool.id}` : '/api/pools', {
      method: pool.id ? 'PUT' : 'POST',
      body: JSON.stringify(pool),
    }),
  deletePool: (id: string, deleteSaMembers = false) =>
    req<{ ok: boolean; deleted_sa_count?: number; unbound_drives?: string[] }>(
      `/api/pools/${id}${deleteSaMembers ? '?delete_sa_members=true' : ''}`,
      { method: 'DELETE' }
    ),
  resetPoolHealth: (id: string) =>
    req<{ ok: boolean; reset_count: number }>(`/api/pools/${id}/reset-health`, { method: 'POST' }),
  testPoolAccounts: (id: string, opts?: ApiRequestOptions) =>
    req<{
      pool_id: string;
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
    }>(`/api/pools/${id}/test`, { method: 'POST', signal: opts?.signal }),
  probePoolRoles: (id: string, driveId = '', opts?: ApiRequestOptions) =>
    req<{
      pool_id: string;
      drives_probed: number;
      roles: AccountDriveRole[];
      summary_by_drive: {
        drive_id: string;
        drive_name: string;
        manager: number;
        content_manager: number;
        contributor: number;
        commenter: number;
        viewer: number;
        no_access: number;
        error: number;
      }[];
    }>(`/api/pools/${id}/probe-roles`, {
      method: 'POST',
      body: JSON.stringify({ drive_id: driveId }),
      signal: opts?.signal,
    }),
  getPoolSaEmails: (id: string, opts?: ApiRequestOptions) =>
    req<PoolSaEmailsResp>(`/api/pools/${id}/sa-emails`, { signal: opts?.signal }),
};
