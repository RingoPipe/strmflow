import { useMemo, useState, type Dispatch, type SetStateAction } from 'react';
import { accountsApi } from '../../../api/accounts';
import { useAbortableRequest } from '../../../hooks/useAbortableRequest';
import { notify } from '../../../stores/toastStore';
import type { GcpProjectBrief, GoogleAccount } from '../../../types/accounts';
import { getErrorMessage } from '../../../utils/error';
import { hasGcpScope } from '../accountFilters';
import { isGcpApiDisabledError } from '../gcpApiHelpers';
import { getProjectedProjectSaCount, type SaProvisionFieldKey } from './saProvisionHelpers';

interface UseSaGcpProjectsParams {
  oauthAccounts: GoogleAccount[];
  gcpCapableAccounts: GoogleAccount[];
  createNewProject: boolean;
  projectId: string;
  setProjectId: (next: string) => void;
  setProjectIdState: Dispatch<SetStateAction<string>>;
  saCount: number;
  clearField: (field: SaProvisionFieldKey) => void;
}

export function useSaGcpProjects({
  oauthAccounts,
  gcpCapableAccounts,
  createNewProject,
  projectId,
  setProjectId,
  setProjectIdState,
  saCount,
  clearField,
}: UseSaGcpProjectsParams) {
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
            clearField('projectId');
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
    clearField('gcpAccountId');
    setGcpApiError('');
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

  return {
    gcpAccountId,
    selectedGcpAccount,
    selectedGcpHasScope,
    projects,
    loadingProjects,
    gcpApiError,
    setGcpApiError,
    showHostApiLinks,
    setShowHostApiLinks,
    selectedProject,
    projectedProjectSas,
    handleLoadProjects,
    handleGcpAccountChange,
    handleProjectSelect,
  };
}
