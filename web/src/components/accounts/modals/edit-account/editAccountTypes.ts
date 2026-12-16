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

export interface EditReauthSessionState {
  accountId: string;
  driveScope: DriveScopeChoice;
  gcpSaBuilder: boolean;
  orgGroupAdmin: boolean;
  reauthRedirectUri: string;
  reauthUrl: string;
  reauthState: string;
  reauthCallbackInput: string;
  showAdvancedReauth: boolean;
}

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
  readOnlyLockTouched: boolean;
  origDriveScope: DriveScopeChoice;
  origGcpSaBuilder: boolean;
  origOrgGroupAdmin: boolean;
  driveScope: DriveScopeChoice;
  gcpSaBuilder: boolean;
  orgGroupAdmin: boolean;
  reauthRedirectUri: string;
  reauthUrl: string;
  reauthState: string;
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
  reauthSession?: EditReauthSessionState | null;
  onReauthSessionChange?: (session: EditReauthSessionState) => void;
  onClearReauthSession?: () => void;
  onClose: () => void;
  onRefreshAll: () => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}
