import type {
  AccountAuditResp,
  AccountDriveRoleUpdateResp,
  CleanupInvalidAccountsResp,
  GoogleAccount,
  GoogleAuthType,
} from '../../types/accounts';
import { type ApiRequestOptions, req } from '../client';

export const accountsCoreApi = {
  listAccounts: (opts?: ApiRequestOptions) =>
    req<GoogleAccount[]>('/api/accounts', { signal: opts?.signal }),
  saveAccount: (acc: {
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
  }) => req<GoogleAccount>('/api/accounts', { method: 'POST', body: JSON.stringify(acc) }),
  deleteAccount: (id: string) => req(`/api/accounts/${id}`, { method: 'DELETE' }),
  discoverDrives: (id: string) =>
    req<{ email: string; shared_drives: { id: string; name: string }[] }>(
      `/api/accounts/${id}/discover-drives`,
      { method: 'POST' }
    ),
  updateAccountDriveRoles: (
    accountId: string,
    adminAccountId: string,
    driveIds: string[],
    role: string
  ) =>
    req<AccountDriveRoleUpdateResp>(`/api/accounts/${accountId}/drive-roles`, {
      method: 'POST',
      body: JSON.stringify({
        admin_account_id: adminAccountId,
        drive_ids: driveIds,
        role,
      }),
    }),
  auditAccounts: (poolId = '', opts?: ApiRequestOptions) =>
    req<AccountAuditResp>('/api/accounts/audit', {
      method: 'POST',
      body: JSON.stringify({ pool_id: poolId }),
      signal: opts?.signal,
    }),
  cleanupInvalidAccounts: (payload: {
    account_ids: string[];
    pool_id?: string;
    mode: 'delete_accounts' | 'remove_from_pool';
    prune_dangling_refs?: boolean;
    allow_bound_drives?: boolean;
  }) =>
    req<CleanupInvalidAccountsResp>('/api/accounts/cleanup-invalid', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  resetAccountHealth: (id: string) =>
    req<{ ok: boolean }>(`/api/accounts/${id}/reset-health`, { method: 'POST' }),
};
