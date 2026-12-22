export type GoogleAuthType = 'oauth' | 'service_account';
export type PoolScheduleStrategy = 'least_inflight' | 'round_robin' | 'failover';

export interface GoogleAccount {
  id: string;
  name: string;
  email: string;
  auth_type?: GoogleAuthType;
  client_id: string;
  client_secret: string;
  refresh_token: string;
  sa_private_key?: string;
  sa_project_id?: string;
  sa_token_uri?: string;
  oauth_scopes?: string;
  qps_limit?: number | null;
  enabled?: boolean;
  read_only_lock: boolean;
  created_at: string;
}

export interface GcpProjectBrief {
  project_id: string;
  name: string;
  lifecycle_state: string;
  existing_sa_count?: number | null;
  drive_api_enabled?: boolean | null;
}

export interface DriveAdminCheckItem {
  drive_id: string;
  drive_name: string;
  can_manage_members: boolean;
  domain_users_only: boolean;
  total_members: number;
  group_members: number;
  direct_sa_members: number;
  remaining_slots: number;
  already_present_count: number;
  error: string;
}

export type SaProvisionAuthMode = 'org_group' | 'free_group' | 'direct_sa' | 'generate_only';

export interface SaProvisionRunReq {
  generate_sas: boolean;
  gcp_account_id?: string;
  project_id?: string;
  create_new_project?: boolean;
  new_project_name?: string;
  sa_count?: number;
  sa_name_prefix?: string;
  read_only_lock?: boolean;
  qps_limit?: number | null;
  pool_id?: string;
  new_pool_name?: string;
  account_ids?: string[];
  auth_mode: SaProvisionAuthMode;
  org_group_account_id?: string;
  group_email?: string;
  group_name?: string;
  create_group_if_missing?: boolean;
  drive_admin_account_id?: string;
  drive_ids?: string[];
  drive_role?: 'reader' | 'fileOrganizer' | 'contributor' | string;
  grant_group_to_drives?: boolean;
}

interface SaProvisionStepLog {
  stage: string;
  ok: boolean;
  message: string;
}

export interface SaProvisionRunReport {
  project_id: string;
  pool_id: string;
  auth_mode: string;
  created_sa_count: number;
  created_sa_emails: string[];
  target_sa_emails: string[];
  group_email: string;
  group_members_added: number;
  group_members_skipped: number;
  drive_perms_created: number;
  drive_perms_updated: number;
  drive_perms_skipped: number;
  cancelled: boolean;
  duration_ms: number;
  steps: SaProvisionStepLog[];
  errors: string[];
}

interface SaRevokeItem {
  drive_id: string;
  drive_name: string;
  permission_id: string;
  perm_type: string;
  email: string;
  role: string;
  revoked: boolean;
  error: string;
}

export interface OrgGroupBrief {
  email: string;
  name: string;
  direct_members_count?: number | null;
}

export interface SaCleanupReq {
  dry_run: boolean;
  pool_id?: string;
  account_ids?: string[];
  revoke_drive_permissions: boolean;
  drive_admin_account_id?: string;
  drive_ids?: string[];
  group_email?: string;
  remove_from_org_group: boolean;
  delete_org_group: boolean;
  org_group_account_id?: string;
  delete_gcp_sas: boolean;
  gcp_account_id?: string;
  delete_local_sas: boolean;
  delete_pool: boolean;
}

interface OrgGroupCleanupMemberItem {
  group_email: string;
  member_email: string;
  removed: boolean;
  error: string;
}

interface GcpSaCleanupItem {
  project_id: string;
  sa_email: string;
  exists_in_gcp: boolean;
  deleted: boolean;
  error: string;
}

interface LocalSaCleanupItem {
  account_id: string;
  name: string;
  email: string;
  shared_with_other_pools: boolean;
  used_as_drive_primary: boolean;
  will_delete: boolean;
  deleted: boolean;
}

export interface SaCleanupReport {
  dry_run: boolean;
  cancelled: boolean;
  duration_ms: number;
  total_matched: number;
  total_executed: number;
  drive_matched: number;
  drive_revoked: number;
  drive_items: SaRevokeItem[];
  is_free_google_group: boolean;
  free_group_manage_url: string;
  org_group_email: string;
  org_group_members_matched: number;
  org_group_members_removed: number;
  org_group_members: OrgGroupCleanupMemberItem[];
  org_group_will_delete: boolean;
  org_group_deleted: boolean;
  gcp_sas_matched: number;
  gcp_sas_deleted: number;
  gcp_sas: GcpSaCleanupItem[];
  local_sas_matched: number;
  local_sas_deleted: number;
  local_sas: LocalSaCleanupItem[];
  pool_will_delete: boolean;
  pool_deleted: boolean;
  unbound_drives: string[];
  steps: SaProvisionStepLog[];
  errors: string[];
}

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

type DriveRoleKind =
  | 'manager'
  | 'content_manager'
  | 'contributor'
  | 'commenter'
  | 'viewer'
  | 'no_access'
  | 'error'
  | string;

export interface AccountDriveRole {
  account_id: string;
  drive_id: string;
  role: DriveRoleKind;
  can_read: boolean;
  can_upload: boolean;
  can_trash_move: boolean;
  error: string;
  checked_at: string;
}

export interface AccountDriveRoleUpdateItem {
  drive_id: string;
  drive_name: string;
  ok: boolean;
  action: 'created' | 'updated' | 'unchanged' | 'removed' | 'not_direct' | 'error' | string;
  effective_role: string;
  note: string;
  error: string;
}

export interface AccountDriveRoleUpdateResp {
  target_account_id: string;
  target_email: string;
  role: string;
  results: AccountDriveRoleUpdateItem[];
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
