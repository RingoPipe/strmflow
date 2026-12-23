export type GoogleAuthType = 'oauth' | 'service_account';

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
