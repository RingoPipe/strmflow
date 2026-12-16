import { useMemo, useState } from 'react';
import { accountsApi } from '../../../api/accounts';
import { useAbortableRequest } from '../../../hooks/useAbortableRequest';
import type {
  AccountPool,
  DriveRecord,
  GcpProjectBrief,
  GoogleAccount,
  SaProvisionAuthMode,
  SaProvisionRunReport,
} from '../../../types';
import { getErrorMessage } from '../../../utils/error';
import { isGcpApiDisabledError } from '../GcpApiEnableCard';
import type { SaDriveRoleOption } from '../SaAuthModeConfigurator';
import {
  filterGcpCapableAccounts,
  filterOAuthAccounts,
  filterOrgGroupAccounts,
  filterSharedDrives,
  hasGcpScope,
} from '../accountFilters';
import {
  buildSaProvisionRequest,
  formatRunButtonLabel,
  getProjectedProjectSaCount,
  validateSaProvisionInput,
  type SaProvisionSourceMode,
} from './saProvisionHelpers';

export interface SaAutoProvisionTabProps {
  accounts: GoogleAccount[];
  pools: AccountPool[];
  drives: DriveRecord[];
  onOpenAddOAuth: (scopeMode: string) => void;
  onRefreshAll: () => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}

export function useSaAutoProvision({
  accounts,
  pools,
  drives,
  onRefreshAll,
  notify,
}: SaAutoProvisionTabProps) {
  const oauthAccounts = useMemo(() => filterOAuthAccounts(accounts), [accounts]);
  const teamDrives = useMemo(() => filterSharedDrives(drives, true), [drives]);
  const gcpCapableAccounts = useMemo(() => filterGcpCapableAccounts(accounts), [accounts]);

  const [sourceMode, setSourceMode] = useState<SaProvisionSourceMode>('generate');
  const [gcpAccountId, setGcpAccountId] = useState<string>(() => gcpCapableAccounts[0]?.id || '');
  const selectedGcpAccount = useMemo(
    () => oauthAccounts.find((a) => a.id === gcpAccountId),
    [oauthAccounts, gcpAccountId]
  );
  const selectedGcpHasScope = Boolean(selectedGcpAccount && hasGcpScope(selectedGcpAccount));
  const [projects, setProjects] = useState<GcpProjectBrief[]>([]);
  const {
    loading: loadingProjects,
    run: runLoadProjects,
    cancel: cancelLoadProjects,
  } = useAbortableRequest();
  const [gcpApiError, setGcpApiError] = useState('');
  const [showHostApiLinks, setShowHostApiLinks] = useState(false);
  const [createNewProject, setCreateNewProject] = useState(false);
  const [projectId, setProjectId] = useState('');
  const [newProjectName, setNewProjectName] = useState('StrmFlow SA Pool');
  const [saCount, setSaCount] = useState(20);
  const [saPrefix, setSaPrefix] = useState('sf-sa');
  const [readOnlyLock, setReadOnlyLock] = useState(true);
  const [targetPoolId, setTargetPoolId] = useState('');
  const [newPoolName, setNewPoolName] = useState('');

  // Existing pool mode
  const [existingPoolId, setExistingPoolId] = useState(pools[0]?.id || '');
  const [poolEmailsPreview, setPoolEmailsPreview] = useState<string[] | null>(null);
  const {
    loading: loadingPoolEmails,
    run: runLoadPoolEmails,
    cancel: cancelLoadPoolEmails,
  } = useAbortableRequest();

  const [authMode, setAuthMode] = useState<SaProvisionAuthMode>('free_group');
  const [orgGroupAccountId, setOrgGroupAccountId] = useState<string>(
    () => filterOrgGroupAccounts(accounts)[0]?.id || ''
  );
  const [groupEmail, setGroupEmail] = useState('');
  const [groupName, setGroupName] = useState('StrmFlow SA Pool');
  const [createGroupIfMissing, setCreateGroupIfMissing] = useState(true);

  // Drive admin is OPTIONAL for org_group / free_group (empty => manual add group to Shared Drive)
  const [driveAdminAccountId, setDriveAdminAccountId] = useState('');
  const [selectedDriveIds, setSelectedDriveIds] = useState<string[]>(() =>
    teamDrives.map((d) => d.drive_id)
  );
  const [driveRole, setDriveRole] = useState<SaDriveRoleOption>('reader');

  // Execution state
  const [running, setRunning] = useState(false);
  const [report, setReport] = useState<SaProvisionRunReport | null>(null);

  const selectedProject = useMemo(
    () => projects.find((p) => p.project_id === projectId),
    [projects, projectId]
  );
  const existingSaInProject = selectedProject?.existing_sa_count ?? 0;
  const projectedProjectSas = getProjectedProjectSaCount(
    createNewProject,
    existingSaInProject,
    saCount
  );

  const handleLoadProjects = async (inspectPid = '') => {
    if (!gcpAccountId) {
      notify('error', '请先选择一个 GCP OAuth 账号');
      return;
    }
    setGcpApiError('');
    const targetAccountId = gcpAccountId;
    await runLoadProjects(
      (signal) => accountsApi.listGcpProjects(targetAccountId, inspectPid, { signal }),
      {
        onSuccess: (list) => {
          setProjects(list);
          if (!inspectPid && list.length > 0) {
            setProjectId((prev) => prev || list[0].project_id);
          }
          notify('success', `已读取 ${list.length} 个活跃 GCP 项目`);
        },
        onError: (e) => {
          const msg = getErrorMessage(e, '读取 GCP 项目失败');
          if (isGcpApiDisabledError(msg)) {
            setGcpApiError(msg);
          }
          notify('error', msg);
        },
      }
    );
  };

  const handleGcpAccountChange = (nextAccountId: string) => {
    cancelLoadProjects();
    setGcpAccountId(nextAccountId);
    setProjects([]);
    setProjectId('');
  };

  const handleProjectSelect = (pid: string) => {
    setProjectId(pid);
    const found = projects.find((p) => p.project_id === pid);
    if (found && found.existing_sa_count == null) {
      void handleLoadProjects(pid);
    }
  };

  const handleExistingPoolChange = (nextPoolId: string) => {
    cancelLoadPoolEmails();
    setExistingPoolId(nextPoolId);
    setPoolEmailsPreview(null);
  };

  const handleLoadExistingPoolEmails = async (pid: string) => {
    if (!pid) return;
    await runLoadPoolEmails((signal) => accountsApi.getPoolSaEmails(pid, { signal }), {
      onSuccess: (res) => {
        setPoolEmailsPreview(res.emails);
      },
      onError: (e) => {
        notify('error', getErrorMessage(e));
      },
    });
  };

  const handleRun = async () => {
    const validationError = validateSaProvisionInput({
      sourceMode,
      gcpAccountId,
      createNewProject,
      projectId,
      existingPoolId,
      authMode,
      orgGroupAccountId,
      groupEmail,
      driveAdminAccountId,
      selectedDriveIds,
    });
    if (validationError) {
      notify('error', validationError);
      return;
    }

    setRunning(true);
    setReport(null);
    try {
      const payload = buildSaProvisionRequest({
        sourceMode,
        gcpAccountId,
        createNewProject,
        projectId,
        newProjectName,
        saCount,
        saPrefix,
        readOnlyLock,
        targetPoolId,
        newPoolName,
        existingPoolId,
        authMode,
        orgGroupAccountId,
        groupEmail,
        groupName,
        createGroupIfMissing,
        driveAdminAccountId,
        selectedDriveIds,
        driveRole,
      });
      const res = await accountsApi.runSaProvision(payload);
      setReport(res);
      const disabledErr = res.errors.find((err) => isGcpApiDisabledError(err));
      if (disabledErr) {
        setGcpApiError(disabledErr);
      }
      await onRefreshAll();
      if (res.errors.length === 0) {
        notify('success', '全自动 SA 签发/授权流程执行完成');
      } else {
        notify('info', `任务已结束，共 ${res.errors.length} 条告警或错误，请查看下方回执`);
      }
    } catch (e: unknown) {
      const msg = getErrorMessage(e, '执行失败');
      if (isGcpApiDisabledError(msg)) {
        setGcpApiError(msg);
      }
      notify('error', msg);
    } finally {
      setRunning(false);
    }
  };

  const runButtonLabel = useMemo(
    () =>
      formatRunButtonLabel({
        running,
        sourceMode,
        saCount,
        authMode,
        driveAdminAccountId,
        selectedDriveCount: selectedDriveIds.length,
      }),
    [running, sourceMode, saCount, authMode, driveAdminAccountId, selectedDriveIds.length]
  );

  return {
    oauthAccounts,
    teamDrives,
    gcpCapableAccounts,
    sourceMode,
    setSourceMode,
    gcpAccountId,
    handleGcpAccountChange,
    selectedGcpAccount,
    selectedGcpHasScope,
    projects,
    loadingProjects,
    gcpApiError,
    setGcpApiError,
    showHostApiLinks,
    setShowHostApiLinks,
    createNewProject,
    setCreateNewProject,
    projectId,
    setProjectId,
    handleProjectSelect,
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
    existingPoolId,
    handleExistingPoolChange,
    poolEmailsPreview,
    loadingPoolEmails,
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
    running,
    report,
    selectedProject,
    projectedProjectSas,
    runButtonLabel,
    handleLoadProjects,
    handleLoadExistingPoolEmails,
    handleRun,
  };
}

export type SaAutoProvisionController = ReturnType<typeof useSaAutoProvision>;
