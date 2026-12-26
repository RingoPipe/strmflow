import { accountsApi } from '../../api/accounts';
import { authApi } from '../../api/auth';
import { drivesApi } from '../../api/drives';
import { tasksApi } from '../../api/tasks';
import type { AppConfig } from '../../types/config';
import { setOverviewSnapshot } from '../overviewStore';
import {
  clearDomainErrorToast,
  getRequestSessionEpoch,
  handleDomainError,
  invalidateDomainRequest,
  startDomainRequest,
} from './requests';
import { patchDomainState, setAppConfig } from './state';
import type { AppDomainKey } from './types';

export async function refreshOverview(signal?: AbortSignal): Promise<void> {
  const { ctrl, cleanup, isStale } = startDomainRequest('overview', signal);
  try {
    const ov = await authApi.getOverview({ signal: ctrl.signal });
    if (isStale()) return;
    clearDomainErrorToast('overview');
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
    clearDomainErrorToast('config');
    patchDomainState({ config: cfg });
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
  const startEpoch = getRequestSessionEpoch();
  const saved = await authApi.saveConfig(next, opts);
  if (getRequestSessionEpoch() !== startEpoch) {
    return saved;
  }
  invalidateDomainRequest('config');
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
    clearDomainErrorToast('accounts');
    patchDomainState({
      accounts: accs,
      pools: poolRes.pools || [],
      accountHealth: poolRes.health || [],
      accountDriveRoles: poolRes.drive_roles || [],
    });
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
    clearDomainErrorToast('drives');
    patchDomainState({ drives: drvs });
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
    clearDomainErrorToast('tasks');
    patchDomainState({ tasks: tsks });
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
    clearDomainErrorToast('approvals');
    patchDomainState({ approvals: apps });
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
