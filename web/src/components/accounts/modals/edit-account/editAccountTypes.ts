import type {
  AccountDriveRole,
  AccountDriveRoleUpdateItem,
  DriveRecord,
  GoogleAccount,
  GoogleAuthType,
} from '../../../../types';
import type { DriveScopeChoice } from '../../oauthScopeHelpers';

export type EditAccountBusyAction =
  '' | 'edit' | 'edit_reauth' | 'edit_exchange' | 'edit_drive_roles';

export interface EditingAccountState {
  id: string;
  name: string;
  email: string;
  auth_type: GoogleAuthType;
  client_id: string;
  client_secret: string;
  refresh_token: string;
  sa_private_key: string;
  qps_limit: string;
  enabled: boolean;
  read_only_lock: boolean;
  origDriveScope: DriveScopeChoice;
  origGcpSaBuilder: boolean;
  origOrgGroupAdmin: boolean;
  driveScope: DriveScopeChoice;
  gcpSaBuilder: boolean;
  orgGroupAdmin: boolean;
  reauthRedirectUri: string;
  reauthUrl: string;
  reauthCallbackInput: string;
  showAdvancedReauth: boolean;
  roleAdminId: string;
  roleSelectedDriveIds: string[];
  roleTarget: string;
  roleResults: AccountDriveRoleUpdateItem[];
}

export interface EditAccountModalProps {
  open?: boolean;
  defaultOAuthRedirectUri?: string;
  account: GoogleAccount;
  accounts: GoogleAccount[];
  drives: DriveRecord[];
  accountDriveRoles: AccountDriveRole[];
  onClose: () => void;
  onRefreshAll: () => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}
