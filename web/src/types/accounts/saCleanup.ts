import type { SaProvisionStepLog } from './saProvision';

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
