import { useCallback, useState } from 'react';
import { accountsApi } from '../api/accounts';
import { authApi } from '../api/auth';
import { isAbortError } from '../api/client';
import { drivesApi } from '../api/drives';
import { logsApi } from '../api/logs';
import { tasksApi } from '../api/tasks';
import { seedSseLogs } from '../stores/sseLogStore';
import { setOverviewSnapshot } from '../stores/overviewStore';
import type {
  AccountDriveRole,
  AccountHealthSnapshot,
  AccountPool,
  AppConfig,
  DriveRecord,
  GoogleAccount,
  PendingApprovalBatch,
  SyncTask,
} from '../types';

export type AppDomainKey = 'overview' | 'config' | 'accounts' | 'drives' | 'tasks' | 'approvals';

export function domainsForCompletedJobs(jobKinds: Iterable<string>): AppDomainKey[] {
  const domains = new Set<AppDomainKey>(['overview']);
  for (const kind of jobKinds) {
    if (kind === 'task_sync') {
      domains.add('tasks');
      domains.add('approvals');
    } else if (kind === 'tree_pull' || kind === 'drive_inc' || kind === 'drive_dedupe') {
      domains.add('drives');
      if (kind === 'drive_inc') {
        domains.add('tasks');
        domains.add('approvals');
      }
    } else if (kind.startsWith('sa_') || kind.startsWith('pool_') || kind.startsWith('account_')) {
      domains.add('accounts');
    } else {
      domains.add('drives');
      domains.add('tasks');
      domains.add('approvals');
    }
  }
  return Array.from(domains);
}

export function useAppDomains(onUnauthorized: () => void) {
  const [config, setConfig] = useState<AppConfig | null>(null);
  const [accounts, setAccounts] = useState<GoogleAccount[]>([]);
  const [pools, setPools] = useState<AccountPool[]>([]);
  const [accountHealth, setAccountHealth] = useState<AccountHealthSnapshot[]>([]);
  const [accountDriveRoles, setAccountDriveRoles] = useState<AccountDriveRole[]>([]);
  const [drives, setDrives] = useState<DriveRecord[]>([]);
  const [tasks, setTasks] = useState<SyncTask[]>([]);
  const [approvals, setApprovals] = useState<PendingApprovalBatch[]>([]);
  const [bootstrapError, setBootstrapError] = useState<string | null>(null);
  const [bootstrapping, setBootstrapping] = useState<boolean>(false);

  const handleDomainError = useCallback(
    (e: unknown) => {
      if (isAbortError(e)) return;
      if ((e as { message?: string })?.message === 'UNAUTHORIZED') {
        onUnauthorized();
      }
    },
    [onUnauthorized]
  );

  const refreshOverview = useCallback(
    async (signal?: AbortSignal) => {
      try {
        const ov = await authApi.getOverview({ signal });
        setOverviewSnapshot(ov);
      } catch (e: unknown) {
        handleDomainError(e);
      }
    },
    [handleDomainError]
  );

  const refreshConfig = useCallback(async () => {
    try {
      const cfg = await authApi.getConfig();
      setConfig(cfg);
    } catch (e: unknown) {
      handleDomainError(e);
    }
  }, [handleDomainError]);

  const refreshAccountsAndPools = useCallback(async () => {
    try {
      const [accs, poolRes] = await Promise.all([
        accountsApi.listAccounts(),
        accountsApi.listPools(),
      ]);
      setAccounts(accs);
      setPools(poolRes.pools || []);
      setAccountHealth(poolRes.health || []);
      setAccountDriveRoles(poolRes.drive_roles || []);
    } catch (e: unknown) {
      handleDomainError(e);
    }
  }, [handleDomainError]);

  const refreshDrives = useCallback(async () => {
    try {
      const drvs = await drivesApi.listDrives();
      setDrives(drvs);
    } catch (e: unknown) {
      handleDomainError(e);
    }
  }, [handleDomainError]);

  const refreshTasks = useCallback(async () => {
    try {
      const tsks = await tasksApi.listTasks();
      setTasks(tsks);
    } catch (e: unknown) {
      handleDomainError(e);
    }
  }, [handleDomainError]);

  const refreshApprovals = useCallback(async () => {
    try {
      const apps = await tasksApi.listApprovals();
      setApprovals(apps);
    } catch (e: unknown) {
      handleDomainError(e);
    }
  }, [handleDomainError]);

  const refreshDomains = useCallback(
    async (domains: AppDomainKey[]) => {
      const unique = Array.from(new Set(domains));
      const runners: Promise<void>[] = [];
      for (const domain of unique) {
        if (domain === 'overview') runners.push(refreshOverview());
        else if (domain === 'config') runners.push(refreshConfig());
        else if (domain === 'accounts') runners.push(refreshAccountsAndPools());
        else if (domain === 'drives') runners.push(refreshDrives());
        else if (domain === 'tasks') runners.push(refreshTasks());
        else if (domain === 'approvals') runners.push(refreshApprovals());
      }
      await Promise.all(runners);
    },
    [
      refreshOverview,
      refreshConfig,
      refreshAccountsAndPools,
      refreshDrives,
      refreshTasks,
      refreshApprovals,
    ]
  );

  const bootstrapAll = useCallback(
    async (signal?: AbortSignal): Promise<boolean> => {
      setBootstrapping(true);
      setBootstrapError(null);
      try {
        const [ov, cfg, accs, poolRes, drvs, tsks, apps, initLogs] = await Promise.all([
          authApi.getOverview({ signal }),
          authApi.getConfig({ signal }),
          accountsApi.listAccounts({ signal }),
          accountsApi.listPools({ signal }),
          drivesApi.listDrives({ signal }),
          tasksApi.listTasks({ signal }),
          tasksApi.listApprovals({ signal }),
          logsApi.getLogs({ signal }),
        ]);
        setOverviewSnapshot(ov);
        setConfig(cfg);
        setAccounts(accs);
        setPools(poolRes.pools || []);
        setAccountHealth(poolRes.health || []);
        setAccountDriveRoles(poolRes.drive_roles || []);
        setDrives(drvs);
        setTasks(tsks);
        setApprovals(apps);
        seedSseLogs(initLogs);
        setBootstrapError(null);
        return true;
      } catch (e: unknown) {
        if (isAbortError(e)) {
          return false;
        }
        if ((e as { message?: string })?.message === 'UNAUTHORIZED') {
          setBootstrapError(null);
          onUnauthorized();
          return false;
        }
        const msg =
          e instanceof Error && e.message ? e.message : '无法连接到后端服务，请检查服务状态后重试';
        setBootstrapError(msg);
        return false;
      } finally {
        setBootstrapping(false);
      }
    },
    [onUnauthorized]
  );

  return {
    config,
    setConfig,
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
  };
}
