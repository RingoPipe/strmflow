import { useMemo, useState } from 'react';
import { accountsApi } from '../../../api/accounts';
import { useAbortableRequest } from '../../../hooks/useAbortableRequest';
import { useFieldErrors } from '../../../hooks/useFieldErrors';
import { refreshAccountsDomain } from '../../../stores/appDomainsStore';
import { notify } from '../../../stores/toastStore';
import type {
  AccountPool,
  GcpProjectBrief,
  GoogleAccount,
  SaProvisionAuthMode,
  SaProvisionRunReport,
} from '../../../types/accounts';
import type { DriveRecord } from '../../../types/drives';
import { getErrorMessage } from '../../../utils/error';
import { isGcpApiDisabledError } from '../gcpApiHelpers';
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
}

export function useSaAutoProvision({ accounts, pools, drives }: SaAutoProvisionTabProps) {
  const oauthAccounts = useMemo(() => filterOAuthAccounts(accounts), [accounts]);
  const teamDrives = useMemo(() => filterSharedDrives(drives, true), [drives]);
  const gcpCapableAccounts = useMemo(() => filterGcpCapableAccounts(accounts), [accounts]);

  const [sourceMode, setSourceModeState] = useState<SaProvisionSourceMode>('generate');
  const [gcpAccountId, setGcpAccountId] = useState<string>(() => gcpCapableAccounts[0]?.id || '');
  const fieldErrors = useFieldErrors<
    | 'gcpAccountId'
    | 'projectId'
    | 'saCount'
    | 'existingPoolId'
    | 'orgGroupAccountId'
    | 'groupEmail'
    | 'driveAdminAccountId'
    | 'selectedDriveIds'
  >();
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
  const [createNewProject, setCreateNewProjectState] = useState(false);
  const [projectId, setProjectIdState] = useState('');
  const [newProjectName, setNewProjectName] = useState('StrmFlow SA Pool');
  const [saCount, setSaCountState] = useState(20);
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
            setProjectIdState((prev) => prev || list[0].project_id);
            fieldErrors.clearField('projectId');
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
    fieldErrors.clearField('gcpAccountId');
    setProjects([]);
    setProjectIdState('');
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
    fieldErrors.clearField('existingPoolId');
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
    const ok = fieldErrors.validate(() => ({
      gcpAccountId:
        sourceMode === 'generate' && !gcpAccountId
          ? '请选择用于创建 SA 的 GCP OAuth 账号'
          : undefined,
      projectId:
        sourceMode === 'generate' && !createNewProject && !projectId.trim()
          ? '请先读取并选择一个 GCP 项目，或勾选「新建 GCP 项目」'
          : undefined,
      saCount:
        sourceMode === 'generate' && (saCount < 1 || saCount > 100)
          ? '签发数量需在 1～100 之间'
          : undefined,
      existingPoolId:
        sourceMode === 'existing_pool' && !existingPoolId ? '请选择一个已有 SA 号池' : undefined,
      orgGroupAccountId:
        authMode === 'org_group' && !orgGroupAccountId
          ? '域名组织群组模式请选择域名群组管理员 OAuth 账号'
          : undefined,
      groupEmail:
        authMode === 'org_group' && !groupEmail.trim()
          ? '请填写目标域名群组邮箱（例如 sa-pool@your-domain.com）'
          : undefined,
      driveAdminAccountId:
        authMode === 'direct_sa' && !driveAdminAccountId
          ? '管理员直加 SA 模式必须选择共享盘管理员 OAuth 账号'
          : undefined,
      selectedDriveIds:
        authMode === 'direct_sa' && selectedDriveIds.length === 0
          ? '请至少勾选 1 个目标共享盘'
          : undefined,
    }));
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
    if (!ok || validationError) {
      if (validationError) notify('error', validationError);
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
      await refreshAccountsDomain();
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
    fieldErrors: fieldErrors.errors,
    runButtonLabel,
    handleLoadProjects,
    handleLoadExistingPoolEmails,
    handleRun,
  };
}

export type SaAutoProvisionController = ReturnType<typeof useSaAutoProvision>;
