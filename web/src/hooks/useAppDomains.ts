import { useEffect } from 'react';
import {
  abortAppDomainRequests,
  bootstrapAll,
  domainsForCompletedJobs,
  refreshAccountsAndPools,
  refreshApprovals,
  refreshConfig,
  refreshDomains,
  refreshDrives,
  refreshOverview,
  refreshTasks,
  resetAppDomainsStore,
  setAppConfig,
  useAccountsDomain,
  useApprovals,
  useBootstrapState,
  useDrives,
  useTasks,
  type AppDomainKey,
  type BootstrapResult,
} from '../stores/appDomainsStore';

export { domainsForCompletedJobs };
export type { AppDomainKey, BootstrapResult };

export function useAppDomains() {
  const { config, error: bootstrapError, loading: bootstrapping } = useBootstrapState();
  const { accounts, pools, accountHealth, accountDriveRoles } = useAccountsDomain();
  const drives = useDrives();
  const tasks = useTasks();
  const approvals = useApprovals();

  useEffect(() => {
    return () => {
      abortAppDomainRequests();
    };
  }, []);

  return {
    config,
    setConfig: setAppConfig,
    accounts,
    pools,
    accountHealth,
    accountDriveRoles,
    drives,
    tasks,
    approvals,
    bootstrapError,
    bootstrapping,
    refreshOverview,
    refreshConfig,
    refreshAccountsAndPools,
    refreshDrives,
    refreshTasks,
    refreshApprovals,
    refreshDomains,
    bootstrapAll,
    resetDomains: resetAppDomainsStore,
  };
}
