import type { SyncTriggerMode } from '../types/config';
import type {
  DuplicateStrmPolicy,
  PendingApprovalBatch,
  SyncExecutionStats,
  SyncTask,
} from '../types/tasks';
import { type ApiRequestOptions, req } from './client';

export const tasksApi = {
  listTasks: (opts?: ApiRequestOptions) =>
    req<SyncTask[]>('/api/tasks', { signal: opts?.signal }),
  createTask: (t: SyncTask) =>
    req<SyncTask>('/api/tasks', { method: 'POST', body: JSON.stringify(t) }),
  updateTask: (id: string, t: SyncTask) =>
    req<SyncTask>(`/api/tasks/${id}`, { method: 'PUT', body: JSON.stringify(t) }),
  deleteTask: (id: string) => req(`/api/tasks/${id}`, { method: 'DELETE' }),
  runTask: (
    id: string,
    mode: SyncTriggerMode,
    refresh_tree_first = false,
    dry_run = false,
    duplicate_policy: DuplicateStrmPolicy = 'skip'
  ) =>
    req<SyncExecutionStats>(`/api/tasks/${id}/run`, {
      method: 'POST',
      body: JSON.stringify({ mode, refresh_tree_first, dry_run, duplicate_policy }),
    }),

  listApprovals: (opts?: ApiRequestOptions) =>
    req<PendingApprovalBatch[]>('/api/approvals', { signal: opts?.signal }),
  approveBatch: (id: string) =>
    req<SyncExecutionStats>(`/api/approvals/${id}/approve`, { method: 'POST' }),
  rejectBatch: (id: string) => req(`/api/approvals/${id}`, { method: 'DELETE' }),
};
