import { useSyncExternalStore } from 'react';
import { accountsApi } from '../api/accounts';
import { authApi } from '../api/auth';
import { isAbortError, isUnauthorizedError } from '../api/client';
import { drivesApi } from '../api/drives';
import { logsApi } from '../api/logs';
import { tasksApi } from '../api/tasks';
import { seedSseLogs } from './sseLogStore';
import { setOverviewSnapshot } from './overviewStore';
import { notify } from './toastStore';
import { getErrorMessage } from '../utils/error';
import type {
  AccountDriveRole,
  AccountHealthSnapshot,
  AccountPool,
  GoogleAccount,
} from '../types/accounts';
import type { AppConfig } from '../types/config';
import type { DriveRecord } from '../types/drives';
import type { PendingApprovalBatch, SyncTask } from '../types/tasks';

export type AppDomainKey = 'overview' | 'config' | 'accounts' | 'drives' | 'tasks' | 'approvals';

export interface BootstrapResult {
  ok: boolean;
  error: string | null;
  unauthorized: boolean;
  aborted: boolean;
}

export interface AccountsDomainState {
  accounts: GoogleAccount[];
  pools: AccountPool[];
  accountHealth: AccountHealthSnapshot[];
  accountDriveRoles: AccountDriveRole[];
}

export interface AppBootstrapState {
  config: AppConfig | null;
  error: string | null;
  loading: boolean;
}

export interface AppDomainCounts {
  accountCount: number;
  driveCount: number;
  taskCount: number;
  approvalCount: number;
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

let configSnapshot: AppConfig | null = null;
let accountsSnapshot: GoogleAccount[] = [];
let poolsSnapshot: AccountPool[] = [];
let accountHealthSnapshot: AccountHealthSnapshot[] = [];
let accountDriveRolesSnapshot: AccountDriveRole[] = [];
let drivesSnapshot: DriveRecord[] = [];
let tasksSnapshot: SyncTask[] = [];
let approvalsSnapshot: PendingApprovalBatch[] = [];
let bootstrapErrorSnapshot: string | null = null;
let bootstrappingSnapshot = false;

let accountsDomainSnapshot: AccountsDomainState = {
  accounts: accountsSnapshot,
  pools: poolsSnapshot,
  accountHealth: accountHealthSnapshot,
  accountDriveRoles: accountDriveRolesSnapshot,
};

let bootstrapStateSnapshot: AppBootstrapState = {
  config: configSnapshot,
  error: bootstrapErrorSnapshot,
  loading: bootstrappingSnapshot,
};

let domainCountsSnapshot: AppDomainCounts = {
  accountCount: 0,
  driveCount: 0,
  taskCount: 0,
  approvalCount: 0,
};

const controllers = new Map<RequestKey, AbortController>();
const reqSeq: Record<RequestKey, number> = {
  overview: 0,
  config: 0,
  accounts: 0,
  drives: 0,
  tasks: 0,
  approvals: 0,
  bootstrap: 0,
};
let lastErrorToastAt: Partial<Record<AppDomainKey, number>> = {};
let jobPollTriggerHandler: (() => void) | null = null;

const listeners = new Set<() => void>();

function emit() {
  for (const listener of listeners) {
    listener();
  }
}

function syncDerivedSnapshots() {
  if (
    accountsDomainSnapshot.accounts !== accountsSnapshot ||
    accountsDomainSnapshot.pools !== poolsSnapshot ||
    accountsDomainSnapshot.accountHealth !== accountHealthSnapshot ||
    accountsDomainSnapshot.accountDriveRoles !== accountDriveRolesSnapshot
  ) {
    accountsDomainSnapshot = {
      accounts: accountsSnapshot,
      pools: poolsSnapshot,
      accountHealth: accountHealthSnapshot,
      accountDriveRoles: accountDriveRolesSnapshot,
    };
  }

  if (
    bootstrapStateSnapshot.config !== configSnapshot ||
    bootstrapStateSnapshot.error !== bootstrapErrorSnapshot ||
    bootstrapStateSnapshot.loading !== bootstrappingSnapshot
  ) {
    bootstrapStateSnapshot = {
      config: configSnapshot,
      error: bootstrapErrorSnapshot,
      loading: bootstrappingSnapshot,
    };
  }

  if (
    domainCountsSnapshot.accountCount !== accountsSnapshot.length ||
    domainCountsSnapshot.driveCount !== drivesSnapshot.length ||
    domainCountsSnapshot.taskCount !== tasksSnapshot.length ||
    domainCountsSnapshot.approvalCount !== approvalsSnapshot.length
  ) {
    domainCountsSnapshot = {
      accountCount: accountsSnapshot.length,
      driveCount: drivesSnapshot.length,
      taskCount: tasksSnapshot.length,
      approvalCount: approvalsSnapshot.length,
    };
  }
}

function commitAndEmit() {
  syncDerivedSnapshots();
  emit();
}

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

function startDomainRequest(domain: AppDomainKey, externalSignal?: AbortSignal) {
  controllers.get(domain)?.abort();
  const ctrl = new AbortController();
  controllers.set(domain, ctrl);
  const seq = ++reqSeq[domain];
  const unlink = linkExternalSignal(ctrl, externalSignal);

  const cleanup = () => {
    unlink();
    if (controllers.get(domain) === ctrl) {
      controllers.delete(domain);
    }
  };

  const isStale = () => seq !== reqSeq[domain] || ctrl.signal.aborted;

  return { ctrl, seq, cleanup, isStale };
}

function handleDomainError(domain: AppDomainKey, e: unknown, options?: { throttle?: boolean }) {
  if (isAbortError(e) || isUnauthorizedError(e)) return;
  if (options?.throttle) {
    const now = Date.now();
    const lastAt = lastErrorToastAt[domain];
    if (lastAt !== undefined && now - lastAt < BACKGROUND_ERROR_COOLDOWN_MS) {
      return;
    }
    lastErrorToastAt[domain] = now;
  }
  const detail = getErrorMessage(e, '请稍后重试');
  notify('error', `刷新${DOMAIN_LABELS[domain]}失败: ${detail}`);
}

export function abortAppDomainRequests(): void {
  for (const ctrl of controllers.values()) {
    ctrl.abort();
  }
  controllers.clear();
}

export function setAppConfig(
  next: AppConfig | null | ((prev: AppConfig | null) => AppConfig | null)
): void {
  const resolved = typeof next === 'function' ? next(configSnapshot) : next;
  if (Object.is(resolved, configSnapshot)) return;
  configSnapshot = resolved;
  commitAndEmit();
}

export async function refreshOverview(signal?: AbortSignal): Promise<void> {
  const { ctrl, cleanup, isStale } = startDomainRequest('overview', signal);
  try {
    const ov = await authApi.getOverview({ signal: ctrl.signal });
    if (isStale()) return;
    delete lastErrorToastAt.overview;
    setOverviewSnapshot(ov);
  } catch (e: unknown) {
    if (isStale()) return;
    handleDomainError('overview', e, { throttle: true });
  } finally {
    cleanup();
  }
}

export async function refreshConfig(): Promise<void> {
  const { ctrl, cleanup, isStale } = startDomainRequest('config');
  try {
    const cfg = await authApi.getConfig({ signal: ctrl.signal });
    if (isStale()) return;
    delete lastErrorToastAt.config;
    configSnapshot = cfg;
    commitAndEmit();
  } catch (e: unknown) {
    if (isStale()) return;
    handleDomainError('config', e);
  } finally {
    cleanup();
  }
}

export async function saveAppConfig(
  next: AppConfig,
  opts?: { restore?: boolean }
): Promise<AppConfig> {
  const saved = await authApi.saveConfig(next, opts);
  setAppConfig(saved);
  await refreshOverview();
  return saved;
}

export async function refreshAccountsAndPools(): Promise<void> {
  const { ctrl, cleanup, isStale } = startDomainRequest('accounts');
  try {
    const [accs, poolRes] = await Promise.all([
      accountsApi.listAccounts({ signal: ctrl.signal }),
      accountsApi.listPools({ signal: ctrl.signal }),
    ]);
    if (isStale()) return;
    delete lastErrorToastAt.accounts;
    accountsSnapshot = accs;
    poolsSnapshot = poolRes.pools || [];
    accountHealthSnapshot = poolRes.health || [];
    accountDriveRolesSnapshot = poolRes.drive_roles || [];
    commitAndEmit();
  } catch (e: unknown) {
    if (isStale()) return;
    handleDomainError('accounts', e);
  } finally {
    cleanup();
  }
}

export async function refreshDrives(): Promise<void> {
  const { ctrl, cleanup, isStale } = startDomainRequest('drives');
  try {
    const drvs = await drivesApi.listDrives({ signal: ctrl.signal });
    if (isStale()) return;
    delete lastErrorToastAt.drives;
    drivesSnapshot = drvs;
    commitAndEmit();
  } catch (e: unknown) {
    if (isStale()) return;
    handleDomainError('drives', e);
  } finally {
    cleanup();
  }
}

export async function refreshTasks(): Promise<void> {
  const { ctrl, cleanup, isStale } = startDomainRequest('tasks');
  try {
    const tsks = await tasksApi.listTasks({ signal: ctrl.signal });
    if (isStale()) return;
    delete lastErrorToastAt.tasks;
    tasksSnapshot = tsks;
    commitAndEmit();
  } catch (e: unknown) {
    if (isStale()) return;
    handleDomainError('tasks', e);
  } finally {
    cleanup();
  }
}

export async function refreshApprovals(): Promise<void> {
  const { ctrl, cleanup, isStale } = startDomainRequest('approvals');
  try {
    const apps = await tasksApi.listApprovals({ signal: ctrl.signal });
    if (isStale()) return;
    delete lastErrorToastAt.approvals;
    approvalsSnapshot = apps;
    commitAndEmit();
  } catch (e: unknown) {
    if (isStale()) return;
    handleDomainError('approvals', e);
  } finally {
    cleanup();
  }
}

export async function refreshDomains(domains: AppDomainKey[]): Promise<void> {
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
}

export function refreshDashboardDomain(): Promise<void> {
  return refreshDomains(['overview', 'drives', 'tasks', 'approvals']);
}

export function refreshAccountsDomain(): Promise<void> {
  return refreshDomains(['accounts', 'overview', 'drives']);
}

export function refreshDrivesDomain(extra: AppDomainKey[] = []): Promise<void> {
  return refreshDomains(['drives', 'overview', ...extra]);
}

export function refreshFilesDomain(): Promise<void> {
  return refreshDomains(['drives', 'tasks']);
}

export function refreshTasksDomain(): Promise<void> {
  return refreshDomains(['tasks', 'overview', 'approvals']);
}

export function refreshApprovalsDomain(): Promise<void> {
  return refreshDomains(['approvals', 'overview', 'tasks']);
}

export async function bootstrapAll(signal?: AbortSignal): Promise<BootstrapResult> {
  for (const key of ALL_REQUEST_KEYS) {
    controllers.get(key)?.abort();
    controllers.delete(key);
  }

  const ctrl = new AbortController();
  controllers.set('bootstrap', ctrl);
  const unlink = linkExternalSignal(ctrl, signal);

  const bootSeq = ++reqSeq.bootstrap;
  const domainSeqs: Record<AppDomainKey, number> = {
    overview: ++reqSeq.overview,
    config: ++reqSeq.config,
    accounts: ++reqSeq.accounts,
    drives: ++reqSeq.drives,
    tasks: ++reqSeq.tasks,
    approvals: ++reqSeq.approvals,
  };

  bootstrappingSnapshot = true;
  bootstrapErrorSnapshot = null;
  commitAndEmit();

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

    if (bootSeq !== reqSeq.bootstrap || ctrl.signal.aborted) {
      return { ok: false, error: null, unauthorized: false, aborted: true };
    }

    if (settled.some((r) => r.status === 'rejected' && isUnauthorizedError(r.reason))) {
      bootstrapErrorSnapshot = null;
      commitAndEmit();
      return { ok: false, error: null, unauthorized: true, aborted: false };
    }

    const [ovRes, cfgRes, accsRes, poolRes, drvsRes, tsksRes, appsRes, logsRes] = settled;

    if (cfgRes.status === 'rejected') {
      if (isAbortError(cfgRes.reason)) {
        return { ok: false, error: null, unauthorized: false, aborted: true };
      }
      const message = getErrorMessage(cfgRes.reason, DEFAULT_BOOTSTRAP_ERROR);
      bootstrapErrorSnapshot = message;
      commitAndEmit();
      return { ok: false, error: message, unauthorized: false, aborted: false };
    }

    if (reqSeq.config === domainSeqs.config) {
      configSnapshot = cfgRes.value;
    }

    const degradedDomains: string[] = [];
    const recordDegraded = (label: string, reason: unknown) => {
      if (isAbortError(reason) || isUnauthorizedError(reason)) return;
      degradedDomains.push(label);
    };

    if (ovRes.status === 'fulfilled') {
      if (reqSeq.overview === domainSeqs.overview) {
        setOverviewSnapshot(ovRes.value);
      }
    } else {
      recordDegraded('概览', ovRes.reason);
    }

    if (accsRes.status === 'fulfilled') {
      if (reqSeq.accounts === domainSeqs.accounts) {
        accountsSnapshot = accsRes.value;
      }
    } else {
      recordDegraded('账号', accsRes.reason);
    }

    if (poolRes.status === 'fulfilled') {
      if (reqSeq.accounts === domainSeqs.accounts) {
        poolsSnapshot = poolRes.value.pools || [];
        accountHealthSnapshot = poolRes.value.health || [];
        accountDriveRolesSnapshot = poolRes.value.drive_roles || [];
      }
    } else {
      recordDegraded('账号池', poolRes.reason);
    }

    if (drvsRes.status === 'fulfilled') {
      if (reqSeq.drives === domainSeqs.drives) {
        drivesSnapshot = drvsRes.value;
      }
    } else {
      recordDegraded('云盘', drvsRes.reason);
    }

    if (tsksRes.status === 'fulfilled') {
      if (reqSeq.tasks === domainSeqs.tasks) {
        tasksSnapshot = tsksRes.value;
      }
    } else {
      recordDegraded('同步任务', tsksRes.reason);
    }

    if (appsRes.status === 'fulfilled') {
      if (reqSeq.approvals === domainSeqs.approvals) {
        approvalsSnapshot = appsRes.value;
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

    bootstrapErrorSnapshot = null;
    commitAndEmit();
    return { ok: true, error: null, unauthorized: false, aborted: false };
  } finally {
    unlink();
    if (controllers.get('bootstrap') === ctrl) {
      controllers.delete('bootstrap');
    }
    if (bootSeq === reqSeq.bootstrap) {
      bootstrappingSnapshot = false;
      commitAndEmit();
    }
  }
}

export function registerJobPollTrigger(handler: (() => void) | null): () => void {
  jobPollTriggerHandler = handler;
  return () => {
    if (jobPollTriggerHandler === handler) {
      jobPollTriggerHandler = null;
    }
  };
}

export function triggerJobPoll(): void {
  jobPollTriggerHandler?.();
}

export function resetAppDomainsStore(): void {
  abortAppDomainRequests();
  for (const key of ALL_REQUEST_KEYS) {
    reqSeq[key] += 1;
  }
  lastErrorToastAt = {};
  configSnapshot = null;
  accountsSnapshot = [];
  poolsSnapshot = [];
  accountHealthSnapshot = [];
  accountDriveRolesSnapshot = [];
  drivesSnapshot = [];
  tasksSnapshot = [];
  approvalsSnapshot = [];
  bootstrapErrorSnapshot = null;
  bootstrappingSnapshot = false;
  commitAndEmit();
}

export function setAppDomainsStateForTest(partial: {
  config?: AppConfig | null;
  accounts?: GoogleAccount[];
  pools?: AccountPool[];
  accountHealth?: AccountHealthSnapshot[];
  accountDriveRoles?: AccountDriveRole[];
  drives?: DriveRecord[];
  tasks?: SyncTask[];
  approvals?: PendingApprovalBatch[];
  bootstrapError?: string | null;
  bootstrapping?: boolean;
}): void {
  if ('config' in partial) configSnapshot = partial.config ?? null;
  if (partial.accounts !== undefined) accountsSnapshot = partial.accounts;
  if (partial.pools !== undefined) poolsSnapshot = partial.pools;
  if (partial.accountHealth !== undefined) accountHealthSnapshot = partial.accountHealth;
  if (partial.accountDriveRoles !== undefined) {
    accountDriveRolesSnapshot = partial.accountDriveRoles;
  }
  if (partial.drives !== undefined) drivesSnapshot = partial.drives;
  if (partial.tasks !== undefined) tasksSnapshot = partial.tasks;
  if (partial.approvals !== undefined) approvalsSnapshot = partial.approvals;
  if ('bootstrapError' in partial) bootstrapErrorSnapshot = partial.bootstrapError ?? null;
  if (partial.bootstrapping !== undefined) bootstrappingSnapshot = partial.bootstrapping;
  commitAndEmit();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function getAppConfigSnapshot(): AppConfig | null {
  return configSnapshot;
}

export function getDrivesSnapshot(): DriveRecord[] {
  return drivesSnapshot;
}

export function getTasksSnapshot(): SyncTask[] {
  return tasksSnapshot;
}

export function getAccountsDomainSnapshot(): AccountsDomainState {
  return accountsDomainSnapshot;
}

export function getApprovalsSnapshot(): PendingApprovalBatch[] {
  return approvalsSnapshot;
}

export function getBootstrapStateSnapshot(): AppBootstrapState {
  return bootstrapStateSnapshot;
}

export function getDomainCountsSnapshot(): AppDomainCounts {
  return domainCountsSnapshot;
}

export function useAppConfig(): AppConfig | null {
  return useSyncExternalStore(subscribe, getAppConfigSnapshot, getAppConfigSnapshot);
}

export function useDrives(): DriveRecord[] {
  return useSyncExternalStore(subscribe, getDrivesSnapshot, getDrivesSnapshot);
}

export function useTasks(): SyncTask[] {
  return useSyncExternalStore(subscribe, getTasksSnapshot, getTasksSnapshot);
}

export function useAccountsDomain(): AccountsDomainState {
  return useSyncExternalStore(subscribe, getAccountsDomainSnapshot, getAccountsDomainSnapshot);
}

export function useApprovals(): PendingApprovalBatch[] {
  return useSyncExternalStore(subscribe, getApprovalsSnapshot, getApprovalsSnapshot);
}

export function useBootstrapState(): AppBootstrapState {
  return useSyncExternalStore(subscribe, getBootstrapStateSnapshot, getBootstrapStateSnapshot);
}

export function useAppDomainCounts(): AppDomainCounts {
  return useSyncExternalStore(subscribe, getDomainCountsSnapshot, getDomainCountsSnapshot);
}
