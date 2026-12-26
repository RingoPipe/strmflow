import { usePoolDeleteAction } from './usePoolDeleteAction';
import { usePoolDiagnostics } from './usePoolDiagnostics';
import { usePoolModalActions } from './usePoolModalActions';

interface UsePoolActionsParams {
  expandPool: (poolId: string) => void;
}

export function usePoolActions({ expandPool }: UsePoolActionsParams) {
  const diagnostics = usePoolDiagnostics({ expandPool });
  const modals = usePoolModalActions();
  const deletion = usePoolDeleteAction();

  return {
    testingPoolId: diagnostics.testingPoolId,
    auditingPool: modals.auditingPool,
    setAuditingPool: modals.setAuditingPool,
    probingRolesPoolId: diagnostics.probingRolesPoolId,
    resettingPoolId: diagnostics.resettingPoolId,
    selectedRoleDriveByPool: diagnostics.selectedRoleDriveByPool,
    setSelectedRoleDriveByPool: diagnostics.setSelectedRoleDriveByPool,
    copyEmailsModal: modals.copyEmailsModal,
    setCopyEmailsModal: modals.setCopyEmailsModal,
    loadingCopyPoolId: modals.loadingCopyPoolId,
    deletingPool: deletion.deletingPool,
    setDeletingPool: deletion.setDeletingPool,
    deletePoolIncludeLocalSas: deletion.deletePoolIncludeLocalSas,
    setDeletePoolIncludeLocalSas: deletion.setDeletePoolIncludeLocalSas,
    deletingPoolBusy: deletion.deletingPoolBusy,
    handleOpenCopyEmails: modals.handleOpenCopyEmails,
    handleConfirmDeletePool: deletion.handleConfirmDeletePool,
    testReports: diagnostics.testReports,
    handleTestPool: diagnostics.handleTestPool,
    handleResetPoolHealth: diagnostics.handleResetPoolHealth,
    handleProbePoolRoles: diagnostics.handleProbePoolRoles,
    authModalState: modals.authModalState,
    setAuthModalState: modals.setAuthModalState,
    handleOpenAuthModal: modals.handleOpenAuthModal,
  };
}
