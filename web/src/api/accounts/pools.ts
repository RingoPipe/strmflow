import type {
  AccountDriveRole,
  AccountHealthSnapshot,
  AccountPool,
  PoolSaEmailsResp,
  PoolScheduleStrategy,
} from '../../types/accounts';
import { type ApiRequestOptions, pickRequestOptions, req } from '../client';

export const accountPoolsApi = {
  listPools: (opts?: ApiRequestOptions) =>
    req<{
      pools: AccountPool[];
      health: AccountHealthSnapshot[];
      drive_roles?: AccountDriveRole[];
    }>('/api/pools', pickRequestOptions(opts)),
  savePool: (
    pool: {
      id?: string;
      name: string;
      description?: string;
      account_ids: string[];
      strategy: PoolScheduleStrategy;
      max_concurrency?: number;
      cooldown_base_secs: number;
    },
    opts?: ApiRequestOptions
  ) =>
    req<AccountPool>(pool.id ? `/api/pools/${encodeURIComponent(pool.id)}` : '/api/pools', {
      method: pool.id ? 'PUT' : 'POST',
      body: JSON.stringify(pool),
      ...pickRequestOptions(opts),
    }),
  deletePool: (id: string, deleteSaMembers = false, opts?: ApiRequestOptions) =>
    req<{ ok: boolean; deleted_sa_count?: number; unbound_drives?: string[] }>(
      `/api/pools/${encodeURIComponent(id)}${deleteSaMembers ? '?delete_sa_members=true' : ''}`,
      { method: 'DELETE', ...pickRequestOptions(opts) }
    ),
  resetPoolHealth: (id: string, opts?: ApiRequestOptions) =>
    req<{ ok: boolean; reset_count: number }>(`/api/pools/${encodeURIComponent(id)}/reset-health`, {
      method: 'POST',
      ...pickRequestOptions(opts),
    }),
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
    }>(`/api/pools/${encodeURIComponent(id)}/test`, {
      method: 'POST',
      ...pickRequestOptions(opts),
    }),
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
    }>(`/api/pools/${encodeURIComponent(id)}/probe-roles`, {
      method: 'POST',
      body: JSON.stringify({ drive_id: driveId }),
      ...pickRequestOptions(opts),
    }),
  getPoolSaEmails: (id: string, opts?: ApiRequestOptions) =>
    req<PoolSaEmailsResp>(
      `/api/pools/${encodeURIComponent(id)}/sa-emails`,
      pickRequestOptions(opts)
    ),
};
