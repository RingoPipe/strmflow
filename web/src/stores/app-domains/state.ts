import type {
  AccountDriveRole,
  AccountHealthSnapshot,
  AccountPool,
  GoogleAccount,
} from '../../types/accounts';
import type { AppConfig } from '../../types/config';
import type { DriveRecord } from '../../types/drives';
import type { PendingApprovalBatch, SyncTask } from '../../types/tasks';
import type {
  AccountsDomainState,
  AppBootstrapState,
  AppDomainCounts,
  AppDomainsStatePatch,
} from './types';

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

const listeners = new Set<() => void>();

function emit(): void {
  for (const listener of Array.from(listeners)) {
    listener();
  }
}

function syncDerivedSnapshots(): void {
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

function commitAndEmit(): void {
  syncDerivedSnapshots();
  emit();
}

export function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function patchDomainState(partial: AppDomainsStatePatch): void {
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

export function resetDomainSnapshots(): void {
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

export function setAppConfig(
  next: AppConfig | null | ((prev: AppConfig | null) => AppConfig | null)
): void {
  const resolved = typeof next === 'function' ? next(configSnapshot) : next;
  if (Object.is(resolved, configSnapshot)) return;
  configSnapshot = resolved;
  commitAndEmit();
}

export function setAppDomainsStateForTest(partial: AppDomainsStatePatch): void {
  patchDomainState(partial);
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
