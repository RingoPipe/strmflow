import { useMemo } from 'react';
import type {
  AccountDriveRole,
  AccountHealthSnapshot,
  AccountPool,
  GoogleAccount,
} from '../../types/accounts';
import type { DriveRecord } from '../../types/drives';
import { refreshAccountsDomain } from '../../stores/appDomainsStore';
import { notify } from '../../stores/toastStore';
import { buildAccountMap, buildHealthMap, buildRoleMap } from './accountPoolHelpers';
import { useCollapsedPools } from './useCollapsedPools';
import { usePoolActions } from './usePoolActions';
import { usePoolEditor } from './usePoolEditor';

export interface UseAccountPoolsParams {
  accounts: GoogleAccount[];
  pools: AccountPool[];
  healthList: AccountHealthSnapshot[];
  driveRoles?: AccountDriveRole[];
  drives?: DriveRecord[];
}

export function useAccountPools({
  accounts,
  pools,
  healthList,
  driveRoles = [],
  drives = [],
}: UseAccountPoolsParams) {
  const healthMap = useMemo(() => buildHealthMap(healthList), [healthList]);
  const roleMap = useMemo(() => buildRoleMap(driveRoles), [driveRoles]);
  const accountMap = useMemo(() => buildAccountMap(accounts), [accounts]);

  const editor = usePoolEditor(accounts);
  const { collapsedPools, togglePoolCollapsed, expandPool, allCollapsed, toggleAllPoolsCollapsed } =
    useCollapsedPools(pools);
  const actions = usePoolActions({ expandPool });

  return {
    accounts,
    pools,
    drives,
    onRefreshAll: refreshAccountsDomain,
    notify,
    healthMap,
    roleMap,
    accountMap,
    editingPool: editor.editingPool,
    setEditingPool: editor.setEditingPool,
    isEditingPoolDirty: editor.isEditingPoolDirty,
    poolFieldErrors: editor.poolFieldErrors,
    saving: editor.saving,
    testingPoolId: actions.testingPoolId,
    auditingPool: actions.auditingPool,
    setAuditingPool: actions.setAuditingPool,
    probingRolesPoolId: actions.probingRolesPoolId,
    selectedRoleDriveByPool: actions.selectedRoleDriveByPool,
    setSelectedRoleDriveByPool: actions.setSelectedRoleDriveByPool,
    collapsedPools,
    togglePoolCollapsed,
    allCollapsed,
    toggleAllPoolsCollapsed,
    copyEmailsModal: actions.copyEmailsModal,
    setCopyEmailsModal: actions.setCopyEmailsModal,
    loadingCopyPoolId: actions.loadingCopyPoolId,
    deletingPool: actions.deletingPool,
    setDeletingPool: actions.setDeletingPool,
    deletePoolIncludeLocalSas: actions.deletePoolIncludeLocalSas,
    setDeletePoolIncludeLocalSas: actions.setDeletePoolIncludeLocalSas,
    deletingPoolBusy: actions.deletingPoolBusy,
    handleOpenCopyEmails: actions.handleOpenCopyEmails,
    handleConfirmDeletePool: actions.handleConfirmDeletePool,
    testReports: actions.testReports,
    openNewPool: editor.openNewPool,
    handleSavePool: editor.handleSavePool,
    handleTestPool: actions.handleTestPool,
    handleResetPoolHealth: actions.handleResetPoolHealth,
    handleProbePoolRoles: actions.handleProbePoolRoles,
    toggleMember: editor.toggleMember,
    authModalState: actions.authModalState,
    setAuthModalState: actions.setAuthModalState,
    handleOpenAuthModal: actions.handleOpenAuthModal,
  };
}

export type AccountPoolsController = ReturnType<typeof useAccountPools>;
