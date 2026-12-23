import type { AccountDriveRole, AccountPool, GoogleAccount } from '../../../types/accounts';
import type { ActiveJob } from '../../../types/common';
import type { AppConfig, OAuthAppDraft } from '../../../types/config';
import type { DriveRecord } from '../../../types/drives';
import type { DiscoveredDrivesData } from '../../accounts/modals/DiscoveredDrivesModal';
import type { AddOAuthSessionState } from '../../accounts/modals/add-account/types';
import type { EditReauthSessionState } from '../../accounts/modals/edit-account/editAccountTypes';

export interface OAuthStudioModalsDomain {
  config: AppConfig;
  accounts: GoogleAccount[];
  pools: AccountPool[];
  drives: DriveRecord[];
  accountDriveRoles: AccountDriveRole[];
  activeJobs: ActiveJob[];
}

export interface OAuthStudioModalsState {
  discovered: DiscoveredDrivesData | null;
  editingAccount: GoogleAccount | null;
  showAddModal: boolean;
  addInitialScopeMode?: OAuthAppDraft['scope_mode'];
  addOAuthSession: AddOAuthSessionState | null;
  editReauthSession: EditReauthSessionState | null;
  showAuditModal: boolean;
  directCleanupSas: GoogleAccount[] | null;
}

export interface OAuthStudioModalsActions {
  onCloseDiscovered: () => void;
  onCloseEdit: () => void;
  onCloseAdd: () => void;
  onAddOAuthSessionChange: (session: AddOAuthSessionState) => void;
  onClearAddOAuthSession: () => void;
  onEditReauthSessionChange: (session: EditReauthSessionState) => void;
  onClearEditReauthSession: () => void;
  onCloseAudit: () => void;
  onCloseDirectCleanup: () => void;
  onDirectCleanupCompleted: () => Promise<void>;
}

export interface OAuthStudioModalsProps {
  domain: OAuthStudioModalsDomain;
  modalState: OAuthStudioModalsState;
  actions: OAuthStudioModalsActions;
}
