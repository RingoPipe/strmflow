import type { SyncTriggerMode } from '../types/config';
import type {
  DuplicateStrmPolicy,
  PendingApprovalBatch,
  SyncExecutionStats,
  SyncTask,
  TaskRunJobOutcome,
  TaskRunStartResponse,
} from '../types/tasks';
import { type ApiRequestOptions, req } from './client';

export const tasksApi = {
  listTasks: (opts?: ApiRequestOptions) => req<SyncTask[]>('/api/tasks', { signal: opts?.signal }),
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
  startRunTask: (
    id: string,
    mode: SyncTriggerMode,
    refresh_tree_first = false,
    dry_run = false,
    duplicate_policy: DuplicateStrmPolicy = 'skip'
  ) =>
    req<TaskRunStartResponse>(`/api/tasks/${id}/run/start`, {
      method: 'POST',
      body: JSON.stringify({ mode, refresh_tree_first, dry_run, duplicate_policy }),
    }),
  getTaskRunStatus: (jobId: string, opts?: ApiRequestOptions) =>
    req<TaskRunJobOutcome>(`/api/tasks/runs/${encodeURIComponent(jobId)}`, {
      signal: opts?.signal,
    }),

  listApprovals: (opts?: ApiRequestOptions) =>
    req<PendingApprovalBatch[]>('/api/approvals', { signal: opts?.signal }),
  approveBatch: (
    id: string,
    selectedKeys?: string[],
    mergeTargetOverrides?: Record<string, string>
  ) =>
    req<SyncExecutionStats>(`/api/approvals/${id}/approve`, {
      method: 'POST',
      ...(selectedKeys !== undefined || mergeTargetOverrides !== undefined
        ? {
            body: JSON.stringify({
              ...(selectedKeys !== undefined ? { selected_keys: selectedKeys } : {}),
              ...(mergeTargetOverrides !== undefined
                ? { merge_target_overrides: mergeTargetOverrides }
                : {}),
            }),
          }
        : {}),
    }),
  startApproveBatch: (
    id: string,
    selectedKeys?: string[],
    mergeTargetOverrides?: Record<string, string>
  ) =>
    req<TaskRunStartResponse>(`/api/approvals/${id}/approve/start`, {
      method: 'POST',
      ...(selectedKeys !== undefined || mergeTargetOverrides !== undefined
        ? {
            body: JSON.stringify({
              ...(selectedKeys !== undefined ? { selected_keys: selectedKeys } : {}),
              ...(mergeTargetOverrides !== undefined
                ? { merge_target_overrides: mergeTargetOverrides }
                : {}),
            }),
          }
        : {}),
    }),
  rejectBatch: (id: string, opts?: { mute?: boolean }) =>
    req(`/api/approvals/${id}${opts?.mute ? '?mute=true' : ''}`, { method: 'DELETE' }),
};
