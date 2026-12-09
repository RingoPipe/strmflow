import type {
  AccountAuditResp,
  AccountDriveRole,
  AccountDriveRoleUpdateResp,
  AccountHealthSnapshot,
  AccountPool,
  ActiveJob,
  AlistTarget,
  AppConfig,
  CleanupInvalidAccountsResp,
  CloudNode,
  CloudStatusRule,
  DashboardMediaResp,
  DriveDedupeOptions,
  DriveDedupeReport,
  DriveDuplicatesSummary,
  DriveAdminCheckItem,
  DriveRecord,
  DuplicateStrmPolicy,
  EmbyServerConfig,
  EmbyTestResult,
  FileManagerRoot,
  FmBatchRenameItemInput,
  FmBatchRenamePreviewRow,
  FmBatchRenameRule,
  FmCompareStrmResp,
  FmEntry,
  FmListResp,
  FmLocalOrganizeResp,
  FmOpResult,
  FmPreviewResp,
  FmSearchResp,
  FmStorageMedium,
  FmSyncSelectedReq,
  FmSyncSelectedResp,
  GcpProjectBrief,
  GoogleAccount,
  GoogleAuthType,
  OAuthAppDraft,
  OrgGroupBrief,
  OutboundWebhookConfig,
  OverviewResp,
  PathRule,
  PendingApprovalBatch,
  PoolSaEmailsResp,
  PoolScheduleStrategy,
  RcloneTarget,
  RealtimeLogEvent,
  RegexMappingRule,
  SaCleanupReport,
  SaCleanupReq,
  SaProvisionRevokeReport,
  SaProvisionRevokeReq,
  SaProvisionRunReport,
  SaProvisionRunReq,
  SyncExecutionStats,
  SyncTask,
  SyncTriggerMode,
  WorkflowDefinition,
  WorkflowRunRecord,
} from './types';

const LEGACY_TOKEN_KEY = 'strmflow_token';

export function purgeLegacyStoredToken(): void {
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      window.localStorage.removeItem(LEGACY_TOKEN_KEY);
    }
  } catch {
    // Ignore storage access errors in restricted browsing contexts
  }
}

purgeLegacyStoredToken();

export interface ApiRequestOptions {
  signal?: AbortSignal;
}

export class ApiError extends Error {
  readonly status: number;
  readonly body?: unknown;

  constructor(message: string, status: number, body?: unknown) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
    this.body = body;
  }
}

export function isAbortError(err: unknown): boolean {
  if (!err || typeof err !== 'object') return false;
  return (err as { name?: string }).name === 'AbortError';
}

function summarizeNonJsonBody(text: string): string {
  const titleMatch = text.match(/<title[^>]*>([^<]+)<\/title>/i);
  const raw = titleMatch ? titleMatch[1] : text.replace(/<[^>]+>/g, ' ');
  const compact = raw.replace(/\s+/g, ' ').trim();
  if (!compact) return '';
  return compact.length > 160 ? `${compact.slice(0, 160)}...` : compact;
}

async function req<T>(path: string, init?: RequestInit): Promise<T> {
  const headers: Record<string, string> = {
    'Content-Type': 'application/json',
    ...(init?.headers as Record<string, string>),
  };
  const res = await fetch(path, {
    cache: 'no-store',
    credentials: 'same-origin',
    ...init,
    headers,
  });
  if (res.status === 401) {
    throw new ApiError('UNAUTHORIZED', 401);
  }
  const text = await res.text();
  let data: unknown = {};
  let parsedJson = false;
  if (text) {
    try {
      data = JSON.parse(text);
      parsedJson = true;
    } catch {
      parsedJson = false;
    }
  }
  if (!res.ok) {
    let message = '';
    if (parsedJson && data && typeof data === 'object') {
      const record = data as Record<string, unknown>;
      if (typeof record.error === 'string' && record.error.trim()) {
        message = record.error.trim();
      } else if (typeof record.message === 'string' && record.message.trim()) {
        message = record.message.trim();
      }
    }
    if (!message) {
      const snippet = summarizeNonJsonBody(text);
      const statusLabel = res.statusText ? `HTTP ${res.status} ${res.statusText}` : `HTTP ${res.status}`;
      message = snippet && !snippet.toLowerCase().includes(String(res.status))
        ? `${statusLabel}: ${snippet}`
        : snippet || statusLabel;
    }
    throw new ApiError(message, res.status, parsedJson ? data : text);
  }
  if (text && !parsedJson) {
    const snippet = summarizeNonJsonBody(text);
    throw new ApiError(
      snippet
        ? `服务器返回了非 JSON 响应 (HTTP ${res.status}): ${snippet}`
        : `服务器返回了非 JSON 响应 (HTTP ${res.status})`,
      res.status,
      text
    );
  }
  return data as T;
}

export const api = {
  authStatus: (opts?: ApiRequestOptions) =>
    req<{ auth_enabled: boolean; username: string }>('/api/auth/status', { signal: opts?.signal }),
  login: (username: string, password: string) => {
    purgeLegacyStoredToken();
    return req<{ ok: boolean; username: string }>('/api/auth/login', {
      method: 'POST',
      body: JSON.stringify({ username, password }),
    });
  },
  logout: () => {
    purgeLegacyStoredToken();
    return req<{ ok: boolean }>('/api/auth/logout', { method: 'POST' });
  },
  getOverview: (opts?: ApiRequestOptions) =>
    req<OverviewResp>('/api/overview', { signal: opts?.signal }),
  listActiveJobs: (opts?: ApiRequestOptions) =>
    req<ActiveJob[]>('/api/jobs/active', { signal: opts?.signal }),
  pauseJob: (id: string) => req(`/api/jobs/${id}/pause`, { method: 'POST' }),
  resumeJob: (id: string) => req(`/api/jobs/${id}/resume`, { method: 'POST' }),
  cancelJob: (id: string) => req(`/api/jobs/${id}/cancel`, { method: 'POST' }),
  getConfig: (opts?: ApiRequestOptions) =>
    req<AppConfig>('/api/config', { signal: opts?.signal }),
  saveConfig: (cfg: AppConfig) =>
    req<AppConfig>('/api/config', { method: 'PUT', body: JSON.stringify(cfg) }),

  // OAuth Studio & Rclone Conf Importer
  generateOAuthUrl: (draft: OAuthAppDraft) =>
    req<{ url: string; state: string }>('/api/oauth/url', {
      method: 'POST',
      body: JSON.stringify(draft),
    }),
  exchangeOAuthCode: (code_or_url: string, draft?: OAuthAppDraft) =>
    req<GoogleAccount>('/api/oauth/exchange', {
      method: 'POST',
      body: JSON.stringify({ code_or_url, draft }),
    }),
  importRcloneConf: (
    rclone_conf: string,
    read_only_lock = true,
    auto_add_team_drives = true
  ) =>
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
    read_only_lock: boolean;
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
  auditAccounts: (poolId = '') =>
    req<AccountAuditResp>('/api/accounts/audit', {
      method: 'POST',
      body: JSON.stringify({ pool_id: poolId }),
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
  listAccountHealth: (opts?: ApiRequestOptions) =>
    req<AccountHealthSnapshot[]>('/api/accounts/health', { signal: opts?.signal }),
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
  testPoolAccounts: (id: string) =>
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
    }>(`/api/pools/${id}/test`, { method: 'POST' }),
  probePoolRoles: (id: string, driveId = '') =>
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
  checkSaProvisionDrives: (payload: {
    drive_admin_account_id: string;
    drive_ids?: string[];
    pool_id?: string;
    candidate_emails?: string[];
  }) =>
    req<DriveAdminCheckItem[]>('/api/sa-provision/check-drives', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  runSaProvision: (payload: SaProvisionRunReq) =>
    req<SaProvisionRunReport>('/api/sa-provision/run', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  revokeSaProvision: (payload: SaProvisionRevokeReq) =>
    req<SaProvisionRevokeReport>('/api/sa-provision/revoke', {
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
    return req<
      { email: string; drive_names: string[]; source: string; manage_url: string }[]
    >(`/api/sa-provision/free-groups${suffix}`, { signal: opts?.signal });
  },
  cleanupSaProvision: (payload: SaCleanupReq) =>
    req<SaCleanupReport>('/api/sa-provision/cleanup', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),

  listDrives: (opts?: ApiRequestOptions) =>
    req<DriveRecord[]>('/api/drives', { signal: opts?.signal }),
  saveDrive: (d: {
    drive_id: string;
    account_id: string;
    watch_account_id?: string;
    pool_id?: string;
    drive_name: string;
    remark?: string;
    is_team_drive: boolean;
  }) => req<DriveRecord>('/api/drives', { method: 'POST', body: JSON.stringify(d) }),
  updateDrive: (
    id: string,
    payload: {
      account_id?: string;
      watch_account_id?: string;
      pool_id?: string;
      pull_concurrency_mode?: 'auto' | 'manual';
      pull_concurrency?: number;
      pull_stream_cap?: number;
      drive_name?: string;
      remark: string;
    }
  ) =>
    req<{ drive: DriveRecord; notice?: string | null }>(`/api/drives/${id}`, {
      method: 'PUT',
      body: JSON.stringify(payload),
    }),
  deleteDrive: (id: string) => req(`/api/drives/${id}`, { method: 'DELETE' }),
  pullTree: (
    id: string,
    opts?: boolean | { recalibrate?: boolean; continueCalibrate?: boolean }
  ) => {
    const recalibrate = typeof opts === 'boolean' ? opts : Boolean(opts?.recalibrate);
    const continueCalibrate =
      typeof opts === 'object' && opts !== null ? Boolean(opts.continueCalibrate) : false;
    const sp = new URLSearchParams();
    if (recalibrate) sp.set('recalibrate', 'true');
    if (continueCalibrate && !recalibrate) sp.set('continue_calibrate', 'true');
    const qs = sp.toString();
    return req<{ started: boolean; message: string }>(
      `/api/drives/${id}/pull-tree${qs ? `?${qs}` : ''}`,
      {
        method: 'POST',
      }
    );
  },
  recalibrateDrive: (id: string) =>
    req<DriveRecord>(`/api/drives/${id}/recalibrate`, { method: 'POST' }),
  runDriveIncremental: (id: string, dryRun = false) =>
    req<SyncExecutionStats[]>(`/api/drives/${id}/incremental?dry_run=${dryRun}`, {
      method: 'POST',
    }),
  registerWatch: (id: string) =>
    req<DriveRecord>(`/api/drives/${id}/watch`, { method: 'POST' }),
  stopWatch: (id: string) =>
    req<DriveRecord>(`/api/drives/${id}/watch`, { method: 'DELETE' }),
  browseTree: (driveId: string, parentId = '', opts?: ApiRequestOptions) =>
    req<{ parent_id: string; current_path: string; items: CloudNode[] }>(
      `/api/drives/${driveId}/browse?parent_id=${encodeURIComponent(parentId)}`,
      { signal: opts?.signal }
    ),
  inspectDuplicates: (driveId: string, opts?: ApiRequestOptions) =>
    req<DriveDuplicatesSummary>(`/api/drives/${driveId}/duplicates`, { signal: opts?.signal }),
  runDriveDedupe: (driveId: string, opts: DriveDedupeOptions) =>
    req<DriveDedupeReport>(`/api/drives/${driveId}/dedupe`, {
      method: 'POST',
      body: JSON.stringify(opts),
    }),
  startDriveDedupe: (driveId: string, opts: DriveDedupeOptions) =>
    req<{ started: boolean; message: string }>(`/api/drives/${driveId}/dedupe/start`, {
      method: 'POST',
      body: JSON.stringify({ ...opts, dry_run: false }),
    }),
  importBenchDb: (sqlite_path: string, account_id: string) =>
    req<{ drives_imported: number; nodes_imported: number }>('/api/drives/import-bench-db', {
      method: 'POST',
      body: JSON.stringify({ sqlite_path, account_id }),
    }),

  listTasks: (opts?: ApiRequestOptions) =>
    req<SyncTask[]>('/api/tasks', { signal: opts?.signal }),
  createTask: (t: SyncTask) =>
    req<SyncTask>('/api/tasks', { method: 'POST', body: JSON.stringify(t) }),
  updateTask: (id: string, t: SyncTask) =>
    req<SyncTask>(`/api/tasks/${id}`, { method: 'PUT', body: JSON.stringify(t) }),
  deleteTask: (id: string) => req(`/api/tasks/${id}`, { method: 'DELETE' }),
  runTask: (
    id: string,
    mode: SyncTriggerMode,
    refresh_tree_first = false,
    dry_run = false,
    duplicate_policy: DuplicateStrmPolicy = 'skip'
  ) =>
    req<SyncExecutionStats>(`/api/tasks/${id}/run`, {
      method: 'POST',
      body: JSON.stringify({ mode, refresh_tree_first, dry_run, duplicate_policy }),
    }),

  listApprovals: (opts?: ApiRequestOptions) =>
    req<PendingApprovalBatch[]>('/api/approvals', { signal: opts?.signal }),
  approveBatch: (id: string) =>
    req<SyncExecutionStats>(`/api/approvals/${id}/approve`, { method: 'POST' }),
  rejectBatch: (id: string) => req(`/api/approvals/${id}`, { method: 'DELETE' }),

  // Visual DAG Workflows
  listWorkflows: (opts?: ApiRequestOptions) =>
    req<WorkflowDefinition[]>('/api/workflows', { signal: opts?.signal }),
  createWorkflow: (wf: Partial<WorkflowDefinition>) =>
    req<WorkflowDefinition>('/api/workflows', { method: 'POST', body: JSON.stringify(wf) }),
  updateWorkflow: (id: string, wf: WorkflowDefinition) =>
    req<WorkflowDefinition>(`/api/workflows/${id}`, { method: 'PUT', body: JSON.stringify(wf) }),
  rotateWorkflowToken: (id: string) =>
    req<WorkflowDefinition>(`/api/workflows/${id}/rotate-token`, { method: 'POST' }),
  deleteWorkflow: (id: string) => req(`/api/workflows/${id}`, { method: 'DELETE' }),
  runWorkflow: (id: string, entry_node_ids: string[] = [], payload: Record<string, any> = {}) =>
    req<WorkflowRunRecord>(`/api/workflows/${id}/run`, {
      method: 'POST',
      body: JSON.stringify({ entry_node_ids, payload }),
    }),
  listWorkflowRuns: (id: string, opts?: ApiRequestOptions) =>
    req<WorkflowRunRecord[]>(`/api/workflows/${id}/runs`, { signal: opts?.signal }),

  // Emby Plugin & Testers
  testEmbyServer: (srv: EmbyServerConfig) =>
    req<EmbyTestResult>('/api/emby/test', {
      method: 'POST',
      body: JSON.stringify(srv),
    }),
  embyForceRefresh: (payload: {
    server_id?: string;
    target_path: string;
    replace_all_metadata: boolean;
    replace_all_images: boolean;
  }) =>
    req<{ results: string[] }>('/api/emby/force-refresh', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),

  // Notification & Downstream Testers + Quick Actions
  testRclone: (target: RcloneTarget) =>
    req<{ message: string }>('/api/test/rclone', {
      method: 'POST',
      body: JSON.stringify(target),
    }),
  actionRcloneFullRefresh: () =>
    req<{ results: string[] }>('/api/actions/rclone-full-refresh', { method: 'POST' }),
  actionSyncAllIncremental: () =>
    req<{ triggered_drives: number; message: string }>('/api/actions/sync-all-incremental', {
      method: 'POST',
    }),
  testAlist: (target: AlistTarget) =>
    req<{ message: string }>('/api/test/alist', {
      method: 'POST',
      body: JSON.stringify(target),
    }),
  testMountCheck: (rule: CloudStatusRule) =>
    req<{ message: string }>('/api/test/mount-check', {
      method: 'POST',
      body: JSON.stringify(rule),
    }),
  testMessageNotify: (channel: 'telegram' | 'wechat' | 'custom', config: AppConfig) =>
    req<{ message: string }>('/api/test/notify', {
      method: 'POST',
      body: JSON.stringify({ channel, config }),
    }),
  testOutboundWebhook: (hook: OutboundWebhookConfig, test_path: string, action = 'create') =>
    req<{ results: string[] }>('/api/test/outbound-webhook', {
      method: 'POST',
      body: JSON.stringify({ hook, test_path, action }),
    }),
  previewRegexRules: (payload: {
    sample_path: string;
    shared_rules?: RegexMappingRule[];
    rules?: RegexMappingRule[];
    prefix_rules?: PathRule[];
  }) =>
    req<{ output_path: string; matched: boolean }>('/api/test/regex-preview', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),

  // Dashboard & Emby Media Wall
  getDashboardMedia: (opts?: ApiRequestOptions) =>
    req<DashboardMediaResp>('/api/dashboard/media', { signal: opts?.signal }),

  // Logs & History
  getLogs: (opts?: ApiRequestOptions) =>
    req<RealtimeLogEvent[]>('/api/logs', { signal: opts?.signal }),
  clearMemLogs: () => req<{ ok: boolean }>('/api/logs/clear-mem', { method: 'POST' }),
  clearFileLogs: () =>
    req<{ removed_files: number }>('/api/logs/clear-files', { method: 'POST' }),
  listHistory: (opts?: ApiRequestOptions) =>
    req<[string, SyncExecutionStats][]>('/api/history', { signal: opts?.signal }),

  // Multi-Medium File Manager
  fmListMedia: (opts?: ApiRequestOptions) =>
    req<FmStorageMedium[]>('/api/fm/media', { signal: opts?.signal }),
  fmAddRoot: (name: string, path: string) =>
    req<FileManagerRoot>('/api/fm/roots', {
      method: 'POST',
      body: JSON.stringify({ name, path }),
    }),
  fmInitRoot: (path: string) =>
    req<{ ok: boolean; path: string }>('/api/fm/roots/init', {
      method: 'POST',
      body: JSON.stringify({ path }),
    }),
  fmDeleteRoot: (id: string) =>
    req<{ ok: boolean }>(`/api/fm/roots/${encodeURIComponent(id)}`, { method: 'DELETE' }),
  fmList: (
    params: {
      medium: string;
      drive_id?: string;
      path?: string;
      folder_id?: string;
      live?: boolean;
    },
    opts?: ApiRequestOptions
  ) => {
    const sp = new URLSearchParams({ medium: params.medium });
    if (params.drive_id) sp.set('drive_id', params.drive_id);
    if (params.path) sp.set('path', params.path);
    if (params.folder_id) sp.set('folder_id', params.folder_id);
    if (params.live) sp.set('live', 'true');
    return req<FmListResp>(`/api/fm/list?${sp.toString()}`, { signal: opts?.signal });
  },
  fmSearch: (
    params: {
      medium: string;
      drive_id?: string;
      root_path?: string;
      q: string;
      kind?: string;
      limit?: number;
    },
    opts?: ApiRequestOptions
  ) => {
    const sp = new URLSearchParams({ medium: params.medium, q: params.q });
    if (params.drive_id) sp.set('drive_id', params.drive_id);
    if (params.root_path) sp.set('root_path', params.root_path);
    if (params.kind) sp.set('kind', params.kind);
    if (params.limit) sp.set('limit', String(params.limit));
    return req<FmSearchResp>(`/api/fm/search?${sp.toString()}`, { signal: opts?.signal });
  },
  fmMkdir: (payload: {
    medium: string;
    drive_id?: string;
    parent_path?: string;
    parent_id?: string;
    name: string;
  }) =>
    req<FmEntry>('/api/fm/mkdir', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  fmRename: (payload: {
    medium: string;
    drive_id?: string;
    item_id: string;
    new_name: string;
  }) =>
    req<{ ok: boolean }>('/api/fm/rename', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  fmBatchRenamePreview: (payload: {
    medium: string;
    drive_id?: string;
    items: FmBatchRenameItemInput[];
    rule: FmBatchRenameRule;
  }) =>
    req<FmBatchRenamePreviewRow[]>('/api/fm/batch-rename/preview', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  fmBatchRenameExecute: (payload: {
    medium: string;
    drive_id?: string;
    items: FmBatchRenamePreviewRow[];
  }) =>
    req<FmOpResult>('/api/fm/batch-rename/execute', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  fmDelete: (payload: { medium: string; drive_id?: string; item_ids: string[] }) =>
    req<FmOpResult>('/api/fm/delete', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  fmCopy: (payload: {
    src_medium: string;
    src_drive_id?: string;
    item_ids: string[];
    dst_medium: string;
    dst_drive_id?: string;
    dst_path?: string;
    dst_folder_id?: string;
  }) =>
    req<FmOpResult>('/api/fm/copy', {
      method: 'POST',
      body: JSON.stringify({ ...payload, delete_source: false }),
    }),
  fmMove: (payload: {
    src_medium: string;
    src_drive_id?: string;
    item_ids: string[];
    dst_medium: string;
    dst_drive_id?: string;
    dst_path?: string;
    dst_folder_id?: string;
  }) =>
    req<FmOpResult>('/api/fm/move', {
      method: 'POST',
      body: JSON.stringify({ ...payload, delete_source: true }),
    }),
  fmPreview: (
    params: { medium: string; drive_id?: string; item_id: string },
    opts?: ApiRequestOptions
  ) => {
    const sp = new URLSearchParams({ medium: params.medium, item_id: params.item_id });
    if (params.drive_id) sp.set('drive_id', params.drive_id);
    return req<FmPreviewResp>(`/api/fm/preview?${sp.toString()}`, { signal: opts?.signal });
  },
  fmSaveContent: (payload: {
    medium: string;
    drive_id?: string;
    item_id: string;
    content: string;
  }) =>
    req<{ ok: boolean }>('/api/fm/file-content', {
      method: 'PUT',
      body: JSON.stringify(payload),
    }),
  fmRawUrl: (params: { medium: string; drive_id?: string; item_id: string }) => {
    const sp = new URLSearchParams({ medium: params.medium, item_id: params.item_id });
    if (params.drive_id) sp.set('drive_id', params.drive_id);
    return `/api/fm/raw?${sp.toString()}`;
  },
  fmSync: (payload: FmSyncSelectedReq) =>
    req<FmSyncSelectedResp>('/api/fm/sync', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  fmGenerateStrm: (payload: FmSyncSelectedReq) =>
    req<FmSyncSelectedResp>('/api/fm/sync', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  fmCompareStrm: (payload: {
    drive_id: string;
    folder_id?: string;
    task_id?: string;
    local_strm_dir?: string;
  }) =>
    req<FmCompareStrmResp>('/api/fm/compare-strm', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  fmNotifyRefresh: (payload: {
    medium: string;
    drive_id?: string;
    paths: string[];
    refresh_rclone?: boolean;
    refresh_emby?: boolean;
  }) =>
    req<FmOpResult>('/api/fm/notify-refresh', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  fmLocalOrganize: (payload: {
    root_path: string;
    dry_run: boolean;
    clean_empty_dirs: boolean;
    clean_orphan_metas: boolean;
    clean_zero_files: boolean;
  }) =>
    req<FmLocalOrganizeResp>('/api/fm/local-organize', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
};
