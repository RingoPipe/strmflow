import { useMemo } from 'react';
import { useFieldErrors } from '../../../hooks/useFieldErrors';
import {
  filterGcpCapableAccounts,
  filterOAuthAccounts,
  filterSharedDrives,
} from '../accountFilters';
import type { SaAutoProvisionTabProps } from './auto-provision/types';
import { useSaProvisionAuthState } from './auto-provision/useSaProvisionAuthState';
import { useSaProvisionSourceState } from './auto-provision/useSaProvisionSourceState';
import type { SaProvisionFieldKey } from './saProvisionHelpers';
import { useSaExistingPoolPreview } from './useSaExistingPoolPreview';
import { useSaGcpProjects } from './useSaGcpProjects';
import { useSaProvisionExecution } from './useSaProvisionExecution';

export type { SaAutoProvisionTabProps } from './auto-provision/types';

export function useSaAutoProvision({ accounts, pools, drives }: SaAutoProvisionTabProps) {
  const oauthAccounts = useMemo(() => filterOAuthAccounts(accounts), [accounts]);
  const teamDrives = useMemo(() => filterSharedDrives(drives, true), [drives]);
  const gcpCapableAccounts = useMemo(() => filterGcpCapableAccounts(accounts), [accounts]);

  const fieldErrors = useFieldErrors<SaProvisionFieldKey>();

  const { setProjectIdState, ...sourceState } = useSaProvisionSourceState({
    clearField: fieldErrors.clearField,
    clearAll: fieldErrors.clearAll,
  });

  const authState = useSaProvisionAuthState({
    accounts,
    teamDrives,
    clearField: fieldErrors.clearField,
  });

  const gcpProjects = useSaGcpProjects({
    oauthAccounts,
    gcpCapableAccounts,
    createNewProject: sourceState.createNewProject,
    projectId: sourceState.projectId,
    setProjectId: sourceState.setProjectId,
    setProjectIdState,
    saCount: sourceState.saCount,
    clearField: fieldErrors.clearField,
  });

  const existingPool = useSaExistingPoolPreview({
    pools,
    clearField: fieldErrors.clearField,
  });

  const execution = useSaProvisionExecution({
    input: {
      sourceMode: sourceState.sourceMode,
      gcpAccountId: gcpProjects.gcpAccountId,
      createNewProject: sourceState.createNewProject,
      projectId: sourceState.projectId,
      newProjectName: sourceState.newProjectName,
      saCount: sourceState.saCount,
      saPrefix: sourceState.saPrefix,
      readOnlyLock: sourceState.readOnlyLock,
      targetPoolId: sourceState.targetPoolId,
      newPoolName: sourceState.newPoolName,
      existingPoolId: existingPool.existingPoolId,
      authMode: authState.authMode,
      orgGroupAccountId: authState.orgGroupAccountId,
      groupEmail: authState.groupEmail,
      groupName: authState.groupName,
      createGroupIfMissing: authState.createGroupIfMissing,
      driveAdminAccountId: authState.driveAdminAccountId,
      selectedDriveIds: authState.selectedDriveIds,
      driveRole: authState.driveRole,
    },
    validateFields: fieldErrors.validate,
    setGcpApiError: gcpProjects.setGcpApiError,
  });

  return {
    oauthAccounts,
    teamDrives,
    gcpCapableAccounts,
    ...sourceState,
    ...authState,
    ...gcpProjects,
    ...existingPool,
    ...execution,
    fieldErrors: fieldErrors.errors,
  };
}

export type SaAutoProvisionController = ReturnType<typeof useSaAutoProvision>;
