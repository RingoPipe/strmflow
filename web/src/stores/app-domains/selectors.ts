import { useSyncExternalStore } from 'react';
import type { AppConfig } from '../../types/config';
import type { DriveRecord } from '../../types/drives';
import type { PendingApprovalBatch, SyncTask } from '../../types/tasks';
import {
  getAccountsDomainSnapshot,
  getAppConfigSnapshot,
  getApprovalsSnapshot,
  getBootstrapStateSnapshot,
  getDomainCountsSnapshot,
  getDrivesSnapshot,
  getTasksSnapshot,
  subscribe,
} from './state';
import type { AccountsDomainState, AppBootstrapState, AppDomainCounts } from './types';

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
