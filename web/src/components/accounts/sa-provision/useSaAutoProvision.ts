import { useMemo, useState } from 'react';
import { useFieldErrors } from '../../../hooks/useFieldErrors';
import type { AccountPool, GoogleAccount, SaProvisionAuthMode } from '../../../types/accounts';
import type { DriveRecord } from '../../../types/drives';
import type { SaDriveRoleOption } from '../SaAuthModeConfigurator';
import {
  filterGcpCapableAccounts,
  filterOAuthAccounts,
  filterOrgGroupAccounts,
  filterSharedDrives,
} from '../accountFilters';
import type { SaProvisionFieldKey, SaProvisionSourceMode } from './saProvisionHelpers';
import { useSaExistingPoolPreview } from './useSaExistingPoolPreview';
import { useSaGcpProjects } from './useSaGcpProjects';
import { useSaProvisionExecution } from './useSaProvisionExecution';

export interface SaAutoProvisionTabProps {
  accounts: GoogleAccount[];
  pools: AccountPool[];
  drives: DriveRecord[];
  onOpenAddOAuth: (scopeMode: string) => void;
}

export function useSaAutoProvision({ accounts, pools, drives }: SaAutoProvisionTabProps) {
  const oauthAccounts = useMemo(() => filterOAuthAccounts(accounts), [accounts]);
  const teamDrives = useMemo(() => filterSharedDrives(drives, true), [drives]);
  const gcpCapableAccounts = useMemo(() => filterGcpCapableAccounts(accounts), [accounts]);

  const fieldErrors = useFieldErrors<SaProvisionFieldKey>();

  const [sourceMode, setSourceModeState] = useState<SaProvisionSourceMode>('generate');
  const [createNewProject, setCreateNewProjectState] = useState(false);
  const [projectId, setProjectIdState] = useState('');
  const [newProjectName, setNewProjectName] = useState('StrmFlow SA Pool');
  const [saCount, setSaCountState] = useState(20);
  const [saPrefix, setSaPrefix] = useState('sf-sa');
  const [readOnlyLock, setReadOnlyLock] = useState(true);
  const [targetPoolId, setTargetPoolId] = useState('');
  const [newPoolName, setNewPoolName] = useState('');

  const [authMode, setAuthModeState] = useState<SaProvisionAuthMode>('free_group');
  const [orgGroupAccountId, setOrgGroupAccountIdState] = useState<string>(
    () => filterOrgGroupAccounts(accounts)[0]?.id || ''
  );
  const [groupEmail, setGroupEmailState] = useState('');
  const [groupName, setGroupName] = useState('StrmFlow SA Pool');
  const [createGroupIfMissing, setCreateGroupIfMissing] = useState(true);

  // Drive admin is OPTIONAL for org_group / free_group (empty => manual add group to Shared Drive)
  const [driveAdminAccountId, setDriveAdminAccountIdState] = useState('');
  const [selectedDriveIds, setSelectedDriveIdsState] = useState<string[]>(() =>
    teamDrives.map((d) => d.drive_id)
  );
  const [driveRole, setDriveRole] = useState<SaDriveRoleOption>('reader');

  const setSourceMode = (next: SaProvisionSourceMode) => {
    setSourceModeState(next);
    fieldErrors.clearAll();
  };
  const setCreateNewProject = (next: boolean) => {
    setCreateNewProjectState(next);
    if (next) fieldErrors.clearField('projectId');
  };
  const setProjectId = (next: string) => {
    setProjectIdState(next);
    fieldErrors.clearField('projectId');
  };
  const setSaCount = (next: number) => {
    setSaCountState(next);
    fieldErrors.clearField('saCount');
  };
  const setAuthMode = (next: SaProvisionAuthMode) => {
    setAuthModeState(next);
    fieldErrors.clearField('orgGroupAccountId');
    fieldErrors.clearField('groupEmail');
    fieldErrors.clearField('driveAdminAccountId');
    fieldErrors.clearField('selectedDriveIds');
  };
  const setOrgGroupAccountId = (next: string) => {
    setOrgGroupAccountIdState(next);
    fieldErrors.clearField('orgGroupAccountId');
  };
  const setGroupEmail = (next: string) => {
    setGroupEmailState(next);
    fieldErrors.clearField('groupEmail');
  };
  const setDriveAdminAccountId = (next: string) => {
    setDriveAdminAccountIdState(next);
    fieldErrors.clearField('driveAdminAccountId');
  };
  const setSelectedDriveIds = (next: string[]) => {
    setSelectedDriveIdsState(next);
    fieldErrors.clearField('selectedDriveIds');
  };

  const gcpProjects = useSaGcpProjects({
    oauthAccounts,
    gcpCapableAccounts,
    createNewProject,
    projectId,
    setProjectId,
    setProjectIdState,
    saCount,
    clearField: fieldErrors.clearField,
  });

  const existingPool = useSaExistingPoolPreview({
    pools,
    clearField: fieldErrors.clearField,
  });

  const execution = useSaProvisionExecution({
    input: {
      sourceMode,
      gcpAccountId: gcpProjects.gcpAccountId,
      createNewProject,
      projectId,
      newProjectName,
      saCount,
      saPrefix,
      readOnlyLock,
      targetPoolId,
      newPoolName,
      existingPoolId: existingPool.existingPoolId,
      authMode,
      orgGroupAccountId,
      groupEmail,
      groupName,
      createGroupIfMissing,
      driveAdminAccountId,
      selectedDriveIds,
      driveRole,
    },
    validateFields: fieldErrors.validate,
    setGcpApiError: gcpProjects.setGcpApiError,
  });

  return {
    oauthAccounts,
    teamDrives,
    gcpCapableAccounts,
    sourceMode,
    setSourceMode,
    gcpAccountId: gcpProjects.gcpAccountId,
    handleGcpAccountChange: gcpProjects.handleGcpAccountChange,
    selectedGcpAccount: gcpProjects.selectedGcpAccount,
    selectedGcpHasScope: gcpProjects.selectedGcpHasScope,
    projects: gcpProjects.projects,
    loadingProjects: gcpProjects.loadingProjects,
    gcpApiError: gcpProjects.gcpApiError,
    setGcpApiError: gcpProjects.setGcpApiError,
    showHostApiLinks: gcpProjects.showHostApiLinks,
    setShowHostApiLinks: gcpProjects.setShowHostApiLinks,
    createNewProject,
    setCreateNewProject,
    projectId,
    setProjectId,
    handleProjectSelect: gcpProjects.handleProjectSelect,
    newProjectName,
    setNewProjectName,
    saCount,
    setSaCount,
    saPrefix,
    setSaPrefix,
    readOnlyLock,
    setReadOnlyLock,
    targetPoolId,
    setTargetPoolId,
    newPoolName,
    setNewPoolName,
    existingPoolId: existingPool.existingPoolId,
    handleExistingPoolChange: existingPool.handleExistingPoolChange,
    poolEmailsPreview: existingPool.poolEmailsPreview,
    loadingPoolEmails: existingPool.loadingPoolEmails,
    authMode,
    setAuthMode,
    orgGroupAccountId,
    setOrgGroupAccountId,
    groupEmail,
    setGroupEmail,
    groupName,
    setGroupName,
    createGroupIfMissing,
    setCreateGroupIfMissing,
    driveAdminAccountId,
    setDriveAdminAccountId,
    selectedDriveIds,
    setSelectedDriveIds,
    driveRole,
    setDriveRole,
    running: execution.running,
    report: execution.report,
    selectedProject: gcpProjects.selectedProject,
    projectedProjectSas: gcpProjects.projectedProjectSas,
    fieldErrors: fieldErrors.errors,
    runButtonLabel: execution.runButtonLabel,
    handleLoadProjects: gcpProjects.handleLoadProjects,
    handleLoadExistingPoolEmails: existingPool.handleLoadExistingPoolEmails,
    handleRun: execution.handleRun,
  };
}

export type SaAutoProvisionController = ReturnType<typeof useSaAutoProvision>;
