import { useCallback, useEffect, useRef, useState } from 'react';
import { accountsApi } from '../api/accounts';
import { authApi } from '../api/auth';
import { isAbortError, isUnauthorizedError } from '../api/client';
import { drivesApi } from '../api/drives';
import { logsApi } from '../api/logs';
import { tasksApi } from '../api/tasks';
import { seedSseLogs } from '../stores/sseLogStore';
import { setOverviewSnapshot } from '../stores/overviewStore';
import { notify } from '../stores/toastStore';
import { getErrorMessage } from '../utils/error';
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

export interface BootstrapResult {
  ok: boolean;
  error: string | null;
  unauthorized: boolean;
  aborted: boolean;
}

type RequestKey = AppDomainKey | 'bootstrap';

const ALL_DOMAIN_KEYS: readonly AppDomainKey[] = [
  'overview',
  'config',
  'accounts',
  'drives',
  'tasks',
  'approvals',
];

const ALL_REQUEST_KEYS: readonly RequestKey[] = [...ALL_DOMAIN_KEYS, 'bootstrap'];

const DOMAIN_LABELS: Record<AppDomainKey, string> = {
  overview: '概览数据',
  config: '应用配置',
  accounts: '账号与账号池',
  drives: '云盘列表',
  tasks: '同步任务',
  approvals: '待确认删除',
};

const BACKGROUND_ERROR_COOLDOWN_MS = 10_000;
const DEFAULT_BOOTSTRAP_ERROR = '无法连接到后端服务，请检查服务状态后重试';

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

function linkExternalSignal(ctrl: AbortController, externalSignal?: AbortSignal): () => void {
  if (!externalSignal) return () => {};
  if (externalSignal.aborted) {
    ctrl.abort();
    return () => {};
  }
  const onAbort = () => {
    ctrl.abort();
  };
  externalSignal.addEventListener('abort', onAbort, { once: true });
  return () => {
    externalSignal.removeEventListener('abort', onAbort);
  };
}

export function useAppDomains() {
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

  const controllersRef = useRef<Map<RequestKey, AbortController>>(new Map());
  const reqSeqRef = useRef<Record<RequestKey, number>>({
    overview: 0,
    config: 0,
    accounts: 0,
    drives: 0,
    tasks: 0,
    approvals: 0,
    bootstrap: 0,
  });
  const lastErrorToastAtRef = useRef<Partial<Record<AppDomainKey, number>>>({});

  const abortAllControllers = useCallback(() => {
    for (const ctrl of controllersRef.current.values()) {
      ctrl.abort();
    }
    controllersRef.current.clear();
  }, []);

  useEffect(() => {
    return () => {
      abortAllControllers();
    };
  }, [abortAllControllers]);

  const startDomainRequest = useCallback((domain: AppDomainKey, externalSignal?: AbortSignal) => {
    controllersRef.current.get(domain)?.abort();
    const ctrl = new AbortController();
    controllersRef.current.set(domain, ctrl);
    const seq = ++reqSeqRef.current[domain];
    const unlink = linkExternalSignal(ctrl, externalSignal);

    const cleanup = () => {
      unlink();
      if (controllersRef.current.get(domain) === ctrl) {
        controllersRef.current.delete(domain);
      }
    };

    const isStale = () => seq !== reqSeqRef.current[domain] || ctrl.signal.aborted;

    return { ctrl, seq, cleanup, isStale };
  }, []);

  const handleDomainError = useCallback(
    (domain: AppDomainKey, e: unknown, options?: { throttle?: boolean }) => {
      if (isAbortError(e) || isUnauthorizedError(e)) return;
      if (options?.throttle) {
        const now = Date.now();
        const lastAt = lastErrorToastAtRef.current[domain];
        if (lastAt !== undefined && now - lastAt < BACKGROUND_ERROR_COOLDOWN_MS) {
          return;
        }
        lastErrorToastAtRef.current[domain] = now;
      }
      const detail = getErrorMessage(e, '请稍后重试');
      notify('error', `刷新${DOMAIN_LABELS[domain]}失败: ${detail}`);
    },
    []
  );

  const refreshOverview = useCallback(
    async (signal?: AbortSignal) => {
      const { ctrl, cleanup, isStale } = startDomainRequest('overview', signal);
      try {
        const ov = await authApi.getOverview({ signal: ctrl.signal });
        if (isStale()) return;
        delete lastErrorToastAtRef.current.overview;
        setOverviewSnapshot(ov);
      } catch (e: unknown) {
        if (isStale()) return;
        handleDomainError('overview', e, { throttle: true });
      } finally {
        cleanup();
      }
    },
    [startDomainRequest, handleDomainError]
  );

  const refreshConfig = useCallback(async () => {
    const { ctrl, cleanup, isStale } = startDomainRequest('config');
    try {
      const cfg = await authApi.getConfig({ signal: ctrl.signal });
      if (isStale()) return;
      delete lastErrorToastAtRef.current.config;
      setConfig(cfg);
    } catch (e: unknown) {
      if (isStale()) return;
      handleDomainError('config', e);
    } finally {
      cleanup();
    }
  }, [startDomainRequest, handleDomainError]);

  const refreshAccountsAndPools = useCallback(async () => {
    const { ctrl, cleanup, isStale } = startDomainRequest('accounts');
    try {
      const [accs, poolRes] = await Promise.all([
        accountsApi.listAccounts({ signal: ctrl.signal }),
        accountsApi.listPools({ signal: ctrl.signal }),
      ]);
      if (isStale()) return;
      delete lastErrorToastAtRef.current.accounts;
      setAccounts(accs);
      setPools(poolRes.pools || []);
      setAccountHealth(poolRes.health || []);
      setAccountDriveRoles(poolRes.drive_roles || []);
    } catch (e: unknown) {
      if (isStale()) return;
      handleDomainError('accounts', e);
    } finally {
      cleanup();
    }
  }, [startDomainRequest, handleDomainError]);

  const refreshDrives = useCallback(async () => {
    const { ctrl, cleanup, isStale } = startDomainRequest('drives');
    try {
      const drvs = await drivesApi.listDrives({ signal: ctrl.signal });
      if (isStale()) return;
      delete lastErrorToastAtRef.current.drives;
      setDrives(drvs);
    } catch (e: unknown) {
      if (isStale()) return;
      handleDomainError('drives', e);
    } finally {
      cleanup();
    }
  }, [startDomainRequest, handleDomainError]);

  const refreshTasks = useCallback(async () => {
    const { ctrl, cleanup, isStale } = startDomainRequest('tasks');
    try {
      const tsks = await tasksApi.listTasks({ signal: ctrl.signal });
      if (isStale()) return;
      delete lastErrorToastAtRef.current.tasks;
      setTasks(tsks);
    } catch (e: unknown) {
      if (isStale()) return;
      handleDomainError('tasks', e);
    } finally {
      cleanup();
    }
  }, [startDomainRequest, handleDomainError]);

  const refreshApprovals = useCallback(async () => {
    const { ctrl, cleanup, isStale } = startDomainRequest('approvals');
    try {
      const apps = await tasksApi.listApprovals({ signal: ctrl.signal });
      if (isStale()) return;
      delete lastErrorToastAtRef.current.approvals;
      setApprovals(apps);
    } catch (e: unknown) {
      if (isStale()) return;
      handleDomainError('approvals', e);
    } finally {
      cleanup();
    }
  }, [startDomainRequest, handleDomainError]);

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

  const bootstrapAll = useCallback(async (signal?: AbortSignal): Promise<BootstrapResult> => {
    for (const key of ALL_REQUEST_KEYS) {
      controllersRef.current.get(key)?.abort();
      controllersRef.current.delete(key);
    }

    const ctrl = new AbortController();
    controllersRef.current.set('bootstrap', ctrl);
    const unlink = linkExternalSignal(ctrl, signal);

    const bootSeq = ++reqSeqRef.current.bootstrap;
    const domainSeqs: Record<AppDomainKey, number> = {
      overview: ++reqSeqRef.current.overview,
      config: ++reqSeqRef.current.config,
      accounts: ++reqSeqRef.current.accounts,
      drives: ++reqSeqRef.current.drives,
      tasks: ++reqSeqRef.current.tasks,
      approvals: ++reqSeqRef.current.approvals,
    };

    setBootstrapping(true);
    setBootstrapError(null);
    try {
      const settled = await Promise.allSettled([
        authApi.getOverview({ signal: ctrl.signal }),
        authApi.getConfig({ signal: ctrl.signal }),
        accountsApi.listAccounts({ signal: ctrl.signal }),
        accountsApi.listPools({ signal: ctrl.signal }),
        drivesApi.listDrives({ signal: ctrl.signal }),
        tasksApi.listTasks({ signal: ctrl.signal }),
        tasksApi.listApprovals({ signal: ctrl.signal }),
        logsApi.getLogs({ signal: ctrl.signal }),
      ]);

      if (bootSeq !== reqSeqRef.current.bootstrap || ctrl.signal.aborted) {
        return { ok: false, error: null, unauthorized: false, aborted: true };
      }

      if (settled.some((r) => r.status === 'rejected' && isUnauthorizedError(r.reason))) {
        setBootstrapError(null);
        return { ok: false, error: null, unauthorized: true, aborted: false };
      }

      const [ovRes, cfgRes, accsRes, poolRes, drvsRes, tsksRes, appsRes, logsRes] = settled;

      if (cfgRes.status === 'rejected') {
        if (isAbortError(cfgRes.reason)) {
          return { ok: false, error: null, unauthorized: false, aborted: true };
        }
        const message = getErrorMessage(cfgRes.reason, DEFAULT_BOOTSTRAP_ERROR);
        setBootstrapError(message);
        return { ok: false, error: message, unauthorized: false, aborted: false };
      }

      if (reqSeqRef.current.config === domainSeqs.config) {
        setConfig(cfgRes.value);
      }

      const degradedDomains: string[] = [];
      const recordDegraded = (label: string, reason: unknown) => {
        if (isAbortError(reason) || isUnauthorizedError(reason)) return;
        degradedDomains.push(label);
      };

      if (ovRes.status === 'fulfilled') {
        if (reqSeqRef.current.overview === domainSeqs.overview) {
          setOverviewSnapshot(ovRes.value);
        }
      } else {
        recordDegraded('概览', ovRes.reason);
      }

      if (accsRes.status === 'fulfilled') {
        if (reqSeqRef.current.accounts === domainSeqs.accounts) {
          setAccounts(accsRes.value);
        }
      } else {
        recordDegraded('账号', accsRes.reason);
      }

      if (poolRes.status === 'fulfilled') {
        if (reqSeqRef.current.accounts === domainSeqs.accounts) {
          setPools(poolRes.value.pools || []);
          setAccountHealth(poolRes.value.health || []);
          setAccountDriveRoles(poolRes.value.drive_roles || []);
        }
      } else {
        recordDegraded('账号池', poolRes.reason);
      }

      if (drvsRes.status === 'fulfilled') {
        if (reqSeqRef.current.drives === domainSeqs.drives) {
          setDrives(drvsRes.value);
        }
      } else {
        recordDegraded('云盘', drvsRes.reason);
      }

      if (tsksRes.status === 'fulfilled') {
        if (reqSeqRef.current.tasks === domainSeqs.tasks) {
          setTasks(tsksRes.value);
        }
      } else {
        recordDegraded('同步任务', tsksRes.reason);
      }

      if (appsRes.status === 'fulfilled') {
        if (reqSeqRef.current.approvals === domainSeqs.approvals) {
          setApprovals(appsRes.value);
        }
      } else {
        recordDegraded('待确认删除', appsRes.reason);
      }

      if (logsRes.status === 'fulfilled') {
        seedSseLogs(logsRes.value);
      } else {
        recordDegraded('运行日志', logsRes.reason);
      }

      if (degradedDomains.length > 0) {
        notify('error', `部分数据加载失败（${degradedDomains.join('、')}），请稍后重试`);
      }

      setBootstrapError(null);
      return { ok: true, error: null, unauthorized: false, aborted: false };
    } finally {
      unlink();
      if (controllersRef.current.get('bootstrap') === ctrl) {
        controllersRef.current.delete('bootstrap');
      }
      if (bootSeq === reqSeqRef.current.bootstrap) {
        setBootstrapping(false);
      }
    }
  }, []);

  const resetDomains = useCallback(() => {
    abortAllControllers();
    for (const key of ALL_REQUEST_KEYS) {
      reqSeqRef.current[key] += 1;
    }
    lastErrorToastAtRef.current = {};
    setConfig(null);
    setAccounts([]);
    setPools([]);
    setAccountHealth([]);
    setAccountDriveRoles([]);
    setDrives([]);
    setTasks([]);
    setApprovals([]);
    setBootstrapError(null);
    setBootstrapping(false);
  }, [abortAllControllers]);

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
    resetDomains,
  };
}
