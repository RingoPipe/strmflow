import { useCallback, useState } from 'react';
import { api } from '../api';
import { seedSseLogs } from '../stores/sseLogStore';
import type {
  AccountDriveRole,
  AccountHealthSnapshot,
  AccountPool,
  AppConfig,
  DriveRecord,
  GoogleAccount,
  OverviewResp,
  PendingApprovalBatch,
  SyncTask,
} from '../types';

export type AppDomainKey =
  | 'overview'
  | 'config'
  | 'accounts'
  | 'drives'
  | 'tasks'
  | 'approvals';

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
  const [overview, setOverview] = useState<OverviewResp | null>(null);
  const [config, setConfig] = useState<AppConfig | null>(null);
  const [accounts, setAccounts] = useState<GoogleAccount[]>([]);
  const [pools, setPools] = useState<AccountPool[]>([]);
  const [accountHealth, setAccountHealth] = useState<AccountHealthSnapshot[]>([]);
  const [accountDriveRoles, setAccountDriveRoles] = useState<AccountDriveRole[]>([]);
  const [drives, setDrives] = useState<DriveRecord[]>([]);
  const [tasks, setTasks] = useState<SyncTask[]>([]);
  const [approvals, setApprovals] = useState<PendingApprovalBatch[]>([]);

  const handleDomainError = useCallback(
    (e: any) => {
      if (e?.message === 'UNAUTHORIZED') {
        onUnauthorized();
      }
    },
    [onUnauthorized]
  );

  const refreshOverview = useCallback(async () => {
    try {
      const ov = await api.getOverview();
      setOverview(ov);
    } catch (e: any) {
      handleDomainError(e);
    }
  }, [handleDomainError]);

  const refreshConfig = useCallback(async () => {
    try {
      const cfg = await api.getConfig();
      setConfig(cfg);
    } catch (e: any) {
      handleDomainError(e);
    }
  }, [handleDomainError]);

  const refreshAccountsAndPools = useCallback(async () => {
    try {
      const [accs, poolRes] = await Promise.all([api.listAccounts(), api.listPools()]);
      setAccounts(accs);
      setPools(poolRes.pools || []);
      setAccountHealth(poolRes.health || []);
      setAccountDriveRoles(poolRes.drive_roles || []);
    } catch (e: any) {
      handleDomainError(e);
    }
  }, [handleDomainError]);

  const refreshDrives = useCallback(async () => {
    try {
      const drvs = await api.listDrives();
      setDrives(drvs);
    } catch (e: any) {
      handleDomainError(e);
    }
  }, [handleDomainError]);

  const refreshTasks = useCallback(async () => {
    try {
      const tsks = await api.listTasks();
      setTasks(tsks);
    } catch (e: any) {
      handleDomainError(e);
    }
  }, [handleDomainError]);

  const refreshApprovals = useCallback(async () => {
    try {
      const apps = await api.listApprovals();
      setApprovals(apps);
    } catch (e: any) {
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

  const bootstrapAll = useCallback(async (): Promise<boolean> => {
    try {
      const [ov, cfg, accs, poolRes, drvs, tsks, apps, initLogs] = await Promise.all([
        api.getOverview(),
        api.getConfig(),
        api.listAccounts(),
        api.listPools(),
        api.listDrives(),
        api.listTasks(),
        api.listApprovals(),
        api.getLogs(),
      ]);
      setOverview(ov);
      setConfig(cfg);
      setAccounts(accs);
      setPools(poolRes.pools || []);
      setAccountHealth(poolRes.health || []);
      setAccountDriveRoles(poolRes.drive_roles || []);
      setDrives(drvs);
      setTasks(tsks);
      setApprovals(apps);
      seedSseLogs(initLogs);
      return true;
    } catch (e: any) {
      handleDomainError(e);
      return false;
    }
  }, [handleDomainError]);

  return {
    overview,
    config,
    setConfig,
    accounts,
    pools,
    accountHealth,
    accountDriveRoles,
    drives,
    tasks,
    approvals,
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
