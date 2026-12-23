import { useCallback } from 'react';
import type { SaCleanupFlowLayoutParts, SaCleanupFlowProps } from './types';
import { useSaCleanupDerived } from './useSaCleanupDerived';
import { useSaCleanupExecution } from './useSaCleanupExecution';
import { useSaCleanupFormState } from './useSaCleanupFormState';
import { useSaCleanupGroups } from './useSaCleanupGroups';
import { useSaCleanupReconciliation } from './useSaCleanupReconciliation';

export type { SaCleanupFlowLayoutParts, SaCleanupFlowProps };

export function useSaCleanupState({
  targetMode,
  pool,
  selectedSas = [],
  accounts,
  pools = [],
  drives,
  activeJobs = [],
  onCleaned,
  onPoolDeleted,
  onBusyChange,
}: SaCleanupFlowProps) {
  const isPoolMode = targetMode === 'pool';

  const derived = useSaCleanupDerived({
    isPoolMode,
    pool,
    selectedSas,
    accounts,
    pools,
    drives,
  });

  const {
    state: form,
    rawSetters,
    fieldErrors,
  } = useSaCleanupFormState({
    isPoolMode,
    defaultDriveAdminId: derived.defaultDriveAdminId,
    defaultOrgGroupAdminId: derived.defaultOrgGroupAdminId,
    defaultGcpAccountId: derived.defaultGcpAccountId,
    initialDriveIds: derived.initialDriveIds,
  });

  const { cancelLoadOrgGroups, ...groupState } = useSaCleanupGroups({
    isPoolMode,
    driveAdminId: form.driveAdminId,
  });

  const execution = useSaCleanupExecution({
    isPoolMode,
    pool,
    selectedSas,
    activeJobs,
    revokeDrive: form.revokeDrive,
    driveAdminId: form.driveAdminId,
    selectedDriveIds: form.selectedDriveIds,
    removeOrgMembers: form.removeOrgMembers,
    deleteOrgGroup: form.deleteOrgGroup,
    groupEmail: form.groupEmail,
    isFreeGroupEmailInput: form.isFreeGroupEmailInput,
    orgGroupAdminId: form.orgGroupAdminId,
    deleteGcpSas: form.deleteGcpSas,
    gcpAccountId: form.gcpAccountId,
    deleteLocalSas: form.deleteLocalSas,
    deletePool: form.deletePool,
    validateFields: fieldErrors.validate,
    onCleaned,
    onPoolDeleted,
    onBusyChange,
  });

  useSaCleanupReconciliation({
    isPoolMode,
    poolId: pool?.id,
    oauthAccountIdsKey: derived.oauthAccountIdsKey,
    sharedDriveIdsKey: derived.sharedDriveIdsKey,
    selectedSaIdsKey: derived.selectedSaIdsKey,
    defaultDriveAdminId: derived.defaultDriveAdminId,
    defaultOrgGroupAdminId: derived.defaultOrgGroupAdminId,
    defaultGcpAccountId: derived.defaultGcpAccountId,
    initialDriveIds: derived.initialDriveIds,
    orgGroupAdminId: form.orgGroupAdminId,
    setDriveAdminIdState: rawSetters.setDriveAdminIdState,
    setOrgGroupAdminIdState: rawSetters.setOrgGroupAdminIdState,
    setGcpAccountIdState: rawSetters.setGcpAccountIdState,
    setSelectedDriveIdsState: rawSetters.setSelectedDriveIdsState,
    cancelLoadOrgGroups,
    setOrgGroups: groupState.setOrgGroups,
    setReport: execution.setReport,
  });

  const { setOrgGroupAdminIdState } = rawSetters;
  const { setOrgGroups } = groupState;
  const { setReport } = execution;

  const handleOrgGroupAdminChange = useCallback(
    (nextAdminId: string) => {
      cancelLoadOrgGroups();
      setOrgGroupAdminIdState(nextAdminId);
      fieldErrors.clearField('orgGroupAdminId');
      setOrgGroups([]);
      setReport(null);
    },
    [cancelLoadOrgGroups, fieldErrors, setOrgGroupAdminIdState, setOrgGroups, setReport]
  );

  return {
    isPoolMode,
    pool,
    selectedSas,
    oauthAccounts: derived.oauthAccounts,
    sharedDrives: derived.sharedDrives,
    affectedPools: derived.affectedPools,
    saEmailsText: derived.saEmailsText,
    ...form,
    handleOrgGroupAdminChange,
    ...groupState,
    ...execution,
    fieldErrors: fieldErrors.errors,
  };
}

export type SaCleanupController = ReturnType<typeof useSaCleanupState>;
