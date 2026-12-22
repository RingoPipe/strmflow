import type {
  AccountAuditResp,
  AccountDriveRole,
  AccountDriveRoleUpdateResp,
  AccountHealthSnapshot,
  AccountPool,
  CleanupInvalidAccountsResp,
  DriveAdminCheckItem,
  GcpProjectBrief,
  GoogleAccount,
  GoogleAuthType,
  OrgGroupBrief,
  PoolSaEmailsResp,
  PoolScheduleStrategy,
  SaCleanupReport,
  SaCleanupReq,
  SaProvisionRunReport,
  SaProvisionRunReq,
} from '../types/accounts';
import type { OAuthAppDraft } from '../types/config';
import { type ApiRequestOptions, req } from './client';

export const accountsApi = {
  // OAuth Studio & Rclone Conf Importer
  generateOAuthUrl: (draft: OAuthAppDraft) =>
    req<{ url: string; state: string }>('/api/oauth/url', {
      method: 'POST',
      body: JSON.stringify(draft),
    }),
  exchangeOAuthCode: (code_or_url: string, draft?: OAuthAppDraft, state?: string) =>
    req<GoogleAccount>('/api/oauth/exchange', {
      method: 'POST',
      body: JSON.stringify(
        state?.trim() ? { code_or_url, draft, state: state.trim() } : { code_or_url, draft }
      ),
    }),
  importRcloneConf: (rclone_conf: string, read_only_lock = true, auto_add_team_drives = true) =>
    req<{ accounts_added: number; drives_added: number }>('/api/accounts/import-rclone', {
      method: 'POST',
      body: JSON.stringify({ rclone_conf, read_only_lock, auto_add_team_drives }),
    }),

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
  importServiceAccounts: (payload: {
    sa_json_text: string;
    name_prefix?: string;
    read_only_lock?: boolean;
    qps_limit?: number | null;
    pool_id?: string;
    new_pool_name?: string;
  }) =>
    req<{ created: number; updated: number; account_ids: string[]; pool_id?: string | null }>(
      '/api/accounts/import-sa',
      { method: 'POST', body: JSON.stringify(payload) }
    ),
  resetAccountHealth: (id: string) =>
    req<{ ok: boolean }>(`/api/accounts/${id}/reset-health`, { method: 'POST' }),

  // Account Pools & API Scheduler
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

  // Auto SA Provisioning & Shared Drive Permission Manager
  listGcpProjects: (accountId: string, projectId = '', opts?: ApiRequestOptions) => {
    const qs = new URLSearchParams({ account_id: accountId });
    if (projectId) qs.set('project_id', projectId);
    return req<GcpProjectBrief[]>(`/api/sa-provision/gcp-projects?${qs.toString()}`, {
      signal: opts?.signal,
    });
  },
  checkSaProvisionDrives: (
    payload: {
      drive_admin_account_id: string;
      drive_ids?: string[];
      pool_id?: string;
      candidate_emails?: string[];
    },
    opts?: ApiRequestOptions
  ) =>
    req<DriveAdminCheckItem[]>('/api/sa-provision/check-drives', {
      method: 'POST',
      body: JSON.stringify(payload),
      signal: opts?.signal,
    }),
  runSaProvision: (payload: SaProvisionRunReq) =>
    req<SaProvisionRunReport>('/api/sa-provision/run', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  listOrgGroups: (accountId: string, opts?: ApiRequestOptions) => {
    const qs = new URLSearchParams({ account_id: accountId });
    return req<OrgGroupBrief[]>(`/api/sa-provision/org-groups?${qs.toString()}`, {
      signal: opts?.signal,
    });
  },
  listFreeGroups: (driveAdminAccountId = '', opts?: ApiRequestOptions) => {
    const qs = new URLSearchParams();
    if (driveAdminAccountId) qs.set('drive_admin_account_id', driveAdminAccountId);
    const suffix = qs.toString() ? `?${qs.toString()}` : '';
    return req<{ email: string; drive_names: string[]; source: string; manage_url: string }[]>(
      `/api/sa-provision/free-groups${suffix}`,
      { signal: opts?.signal }
    );
  },
  cleanupSaProvision: (payload: SaCleanupReq) =>
    req<SaCleanupReport>('/api/sa-provision/cleanup', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
};
