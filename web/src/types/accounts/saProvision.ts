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

export interface SaProvisionStepLog {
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

export interface OrgGroupBrief {
  email: string;
  name: string;
  direct_members_count?: number | null;
}
