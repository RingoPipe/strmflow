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
  import('../AccountMaintenanceModals').then((m) => ({ default: m.InvalidAccountAuditModal }))
);
const DirectSaCleanupModal = lazy(() =>
  import('../accounts/modals/DirectSaCleanupModal').then((m) => ({
    default: m.DirectSaCleanupModal,
  }))
);

interface OAuthStudioModalsProps {
  config: AppConfig;
  accounts: GoogleAccount[];
  pools: AccountPool[];
  drives: DriveRecord[];
  accountDriveRoles: AccountDriveRole[];
  activeJobs: ActiveJob[];
  onTriggerJobPoll?: () => void;
  discovered: DiscoveredDrivesData | null;
  editingAccount: GoogleAccount | null;
  showAddModal: boolean;
  addInitialScopeMode?: OAuthAppDraft['scope_mode'];
  showAuditModal: boolean;
  directCleanupSas: GoogleAccount[] | null;
  onCloseDiscovered: () => void;
  onCloseEdit: () => void;
  onCloseAdd: () => void;
  onCloseAudit: () => void;
  onCloseDirectCleanup: () => void;
  onDirectCleanupCompleted: () => Promise<void>;
  onRefreshAll: () => Promise<void>;
  notify: NotifyFn;
}

export function OAuthStudioModals({
  config,
  accounts,
  pools,
  drives,
  accountDriveRoles,
  activeJobs,
  onTriggerJobPoll,
  discovered,
  editingAccount,
  showAddModal,
  addInitialScopeMode,
  showAuditModal,
  directCleanupSas,
  onCloseDiscovered,
  onCloseEdit,
  onCloseAdd,
  onCloseAudit,
  onCloseDirectCleanup,
  onDirectCleanupCompleted,
  onRefreshAll,
  notify,
}: OAuthStudioModalsProps) {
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
