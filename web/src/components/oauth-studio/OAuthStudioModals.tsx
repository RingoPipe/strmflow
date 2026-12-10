import { Suspense, lazy } from 'react';
import type {
  AccountDriveRole,
  AccountPool,
  ActiveJob,
  AppConfig,
  DriveRecord,
  GoogleAccount,
  OAuthAppDraft,
} from '../../types';
import type { DiscoveredDrivesData } from '../accounts/modals/DiscoveredDrivesModal';
import type { NotifyFn } from './types';

const AddAccountModal = lazy(() =>
  import('../accounts/modals/AddAccountModal').then((m) => ({ default: m.AddAccountModal }))
);
const EditAccountModal = lazy(() =>
  import('../accounts/modals/EditAccountModal').then((m) => ({ default: m.EditAccountModal }))
);
const DiscoveredDrivesModal = lazy(() =>
  import('../accounts/modals/DiscoveredDrivesModal').then((m) => ({
    default: m.DiscoveredDrivesModal,
  }))
);
const InvalidAccountAuditModal = lazy(() =>
  import('../accounts/maintenance/InvalidAccountAuditModal').then((m) => ({
    default: m.InvalidAccountAuditModal,
  }))
);
const DirectSaCleanupModal = lazy(() =>
  import('../accounts/modals/DirectSaCleanupModal').then((m) => ({
    default: m.DirectSaCleanupModal,
  }))
);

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
  showAuditModal: boolean;
  directCleanupSas: GoogleAccount[] | null;
}

export interface OAuthStudioModalsActions {
  onTriggerJobPoll?: () => void;
  onCloseDiscovered: () => void;
  onCloseEdit: () => void;
  onCloseAdd: () => void;
  onCloseAudit: () => void;
  onCloseDirectCleanup: () => void;
  onDirectCleanupCompleted: () => Promise<void>;
  onRefreshAll: () => Promise<void>;
  notify: NotifyFn;
}

export interface OAuthStudioModalsProps {
  domain: OAuthStudioModalsDomain;
  modalState: OAuthStudioModalsState;
  actions: OAuthStudioModalsActions;
}

export function OAuthStudioModals({ domain, modalState, actions }: OAuthStudioModalsProps) {
  const { config, accounts, pools, drives, accountDriveRoles, activeJobs } = domain;
  const {
    discovered,
    editingAccount,
    showAddModal,
    addInitialScopeMode,
    showAuditModal,
    directCleanupSas,
  } = modalState;
  const {
    onTriggerJobPoll,
    onCloseDiscovered,
    onCloseEdit,
    onCloseAdd,
    onCloseAudit,
    onCloseDirectCleanup,
    onDirectCleanupCompleted,
    onRefreshAll,
    notify,
  } = actions;
  return (
    <Suspense fallback={null}>
      {discovered && (
        <DiscoveredDrivesModal
          discovered={discovered}
          drives={drives}
          onClose={onCloseDiscovered}
          onRefreshAll={onRefreshAll}
          notify={notify}
        />
      )}

      {editingAccount && (
        <EditAccountModal
          key={editingAccount.id}
          account={editingAccount}
          accounts={accounts}
          drives={drives}
          accountDriveRoles={accountDriveRoles}
          onClose={onCloseEdit}
          onRefreshAll={onRefreshAll}
          notify={notify}
        />
      )}

      {showAddModal && (
        <AddAccountModal
          config={config}
          accounts={accounts}
          initialScopeMode={addInitialScopeMode}
          onClose={onCloseAdd}
          onRefreshAll={onRefreshAll}
          notify={notify}
        />
      )}

      {showAuditModal && (
        <InvalidAccountAuditModal onClose={onCloseAudit} onCleaned={onRefreshAll} notify={notify} />
      )}

      {directCleanupSas && directCleanupSas.length > 0 && (
        <DirectSaCleanupModal
          selectedSas={directCleanupSas}
          accounts={accounts}
          pools={pools}
          drives={drives}
          activeJobs={activeJobs}
          onTriggerJobPoll={onTriggerJobPoll}
          onClose={onCloseDirectCleanup}
          onCleaned={onDirectCleanupCompleted}
          notify={notify}
        />
      )}
    </Suspense>
  );
}
