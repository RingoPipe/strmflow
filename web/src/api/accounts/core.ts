import type {
  AccountAuditResp,
  AccountDriveRoleUpdateResp,
  CleanupInvalidAccountsResp,
  GoogleAccount,
  GoogleAuthType,
} from '../../types/accounts';
import { type ApiRequestOptions, pickRequestOptions, req } from '../client';

export const accountsCoreApi = {
  listAccounts: (opts?: ApiRequestOptions) =>
    req<GoogleAccount[]>('/api/accounts', pickRequestOptions(opts)),
  saveAccount: (
    acc: {
      id?: string;
      name: string;
      auth_type?: GoogleAuthType;
      client_id: string;
      client_secret: string;
      refresh_token: string;
      sa_private_key?: string;
      qps_limit?: number | null;
      enabled?: boolean;
      read_only_lock?: boolean;
    },
    opts?: ApiRequestOptions
  ) =>
    req<GoogleAccount>('/api/accounts', {
      method: 'POST',
      body: JSON.stringify(acc),
      ...pickRequestOptions(opts),
    }),
  deleteAccount: (id: string, opts?: ApiRequestOptions) =>
    req(`/api/accounts/${encodeURIComponent(id)}`, {
      method: 'DELETE',
      ...pickRequestOptions(opts),
    }),
  discoverDrives: (id: string, opts?: ApiRequestOptions) =>
    req<{ email: string; shared_drives: { id: string; name: string }[] }>(
      `/api/accounts/${encodeURIComponent(id)}/discover-drives`,
      { method: 'POST', ...pickRequestOptions(opts) }
    ),
  updateAccountDriveRoles: (
    accountId: string,
    adminAccountId: string,
    driveIds: string[],
    role: string,
    opts?: ApiRequestOptions
  ) =>
    req<AccountDriveRoleUpdateResp>(`/api/accounts/${encodeURIComponent(accountId)}/drive-roles`, {
      method: 'POST',
      body: JSON.stringify({
        admin_account_id: adminAccountId,
        drive_ids: driveIds,
        role,
      }),
      ...pickRequestOptions(opts),
    }),
  auditAccounts: (poolId = '', opts?: ApiRequestOptions) =>
    req<AccountAuditResp>('/api/accounts/audit', {
      method: 'POST',
      body: JSON.stringify({ pool_id: poolId }),
      ...pickRequestOptions(opts),
    }),
  cleanupInvalidAccounts: (
    payload: {
      account_ids: string[];
      pool_id?: string;
      mode: 'delete_accounts' | 'remove_from_pool';
      prune_dangling_refs?: boolean;
      allow_bound_drives?: boolean;
    },
    opts?: ApiRequestOptions
  ) =>
    req<CleanupInvalidAccountsResp>('/api/accounts/cleanup-invalid', {
      method: 'POST',
      body: JSON.stringify(payload),
      ...pickRequestOptions(opts),
    }),
  resetAccountHealth: (id: string, opts?: ApiRequestOptions) =>
    req<{ ok: boolean }>(`/api/accounts/${encodeURIComponent(id)}/reset-health`, {
      method: 'POST',
      ...pickRequestOptions(opts),
    }),
};
