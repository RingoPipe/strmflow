import type { DriveRecord, GoogleAccount, SaProvisionAuthMode } from '../../../types';

export type SaDriveRoleOption = 'reader' | 'fileOrganizer' | 'contributor';

export type SaAuthModeVariant = 'wizard' | 'pool_modal';

export interface FreeGroupCandidate {
  email: string;
  drive_names: string[];
  source: string;
  manage_url: string;
}

export type SaAuthFieldErrors = Partial<
  Record<'orgGroupAccountId' | 'groupEmail' | 'driveAdminAccountId' | 'selectedDriveIds', string>
>;

export interface SaAuthModeConfiguratorProps {
  variant: SaAuthModeVariant;
  oauthAccounts: GoogleAccount[];
  teamDrives: DriveRecord[];
  authMode: SaProvisionAuthMode;
  onAuthModeChange: (mode: SaProvisionAuthMode) => void;
  orgGroupAccountId: string;
  onOrgGroupAccountIdChange: (id: string) => void;
  groupEmail: string;
  onGroupEmailChange: (email: string) => void;
  groupName?: string;
  onGroupNameChange?: (name: string) => void;
  createGroupIfMissing?: boolean;
  onCreateGroupIfMissingChange?: (val: boolean) => void;
  driveAdminAccountId: string;
  onDriveAdminAccountIdChange: (id: string) => void;
  driveRole: SaDriveRoleOption;
  onDriveRoleChange: (role: SaDriveRoleOption) => void;
  selectedDriveIds: string[];
  onSelectedDriveIdsChange: (ids: string[]) => void;
  fallbackFreeGroupScanAccountId?: string;
  checkPoolId?: string;
  fieldErrors?: SaAuthFieldErrors;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}

export interface SaAuthValidationInput {
  authMode: SaProvisionAuthMode;
  orgGroupAccountId: string;
  groupEmail: string;
  driveAdminAccountId: string;
  selectedDriveIds: string[];
}

export interface SaAuthPayloadInput extends SaAuthValidationInput {
  groupName?: string;
  createGroupIfMissing?: boolean;
  driveRole: SaDriveRoleOption;
}

export interface SaAuthPayload {
  auth_mode: SaProvisionAuthMode;
  org_group_account_id: string;
  group_email: string;
  group_name: string;
  create_group_if_missing: boolean;
  drive_admin_account_id: string;
  drive_ids: string[];
  drive_role: SaDriveRoleOption;
  grant_group_to_drives: boolean;
}
