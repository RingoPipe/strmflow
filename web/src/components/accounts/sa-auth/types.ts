import type { GoogleAccount, SaProvisionAuthMode } from '../../../types/accounts';
import type { DriveRecord } from '../../../types/drives';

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

export interface SaAuthFormValue {
  authMode: SaProvisionAuthMode;
  orgGroupAccountId: string;
  groupEmail: string;
  groupName?: string;
  createGroupIfMissing?: boolean;
  driveAdminAccountId: string;
  driveRole: SaDriveRoleOption;
  selectedDriveIds: string[];
}

export interface SaAuthModeConfiguratorProps {
  variant: SaAuthModeVariant;
  oauthAccounts: GoogleAccount[];
  teamDrives: DriveRecord[];
  value: SaAuthFormValue;
  onChange: (patch: Partial<SaAuthFormValue>) => void;
  fallbackFreeGroupScanAccountId?: string;
  checkPoolId?: string;
  fieldErrors?: SaAuthFieldErrors;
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
