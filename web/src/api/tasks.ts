import type { SyncTriggerMode } from '../types/config';
import type {
  DuplicateStrmPolicy,
  PendingApprovalBatch,
  SyncExecutionStats,
  SyncTask,
  TaskRunJobOutcome,
  TaskRunStartResponse,
} from '../types/tasks';
import { type ApiRequestOptions, pickRequestOptions, req } from './client';

export const tasksApi = {
  listTasks: (opts?: ApiRequestOptions) => req<SyncTask[]>('/api/tasks', pickRequestOptions(opts)),
  createTask: (t: SyncTask, opts?: ApiRequestOptions) =>
    req<SyncTask>('/api/tasks', {
      method: 'POST',
      body: JSON.stringify(t),
      ...pickRequestOptions(opts),
    }),
  updateTask: (id: string, t: SyncTask, opts?: ApiRequestOptions) =>
    req<SyncTask>(`/api/tasks/${encodeURIComponent(id)}`, {
      method: 'PUT',
      body: JSON.stringify(t),
      ...pickRequestOptions(opts),
    }),
  deleteTask: (id: string, opts?: ApiRequestOptions) =>
    req(`/api/tasks/${encodeURIComponent(id)}`, {
      method: 'DELETE',
      ...pickRequestOptions(opts),
    }),
  runTask: (
    id: string,
    mode: SyncTriggerMode,
    refresh_tree_first = false,
    dry_run = false,
    duplicate_policy: DuplicateStrmPolicy = 'skip',
    opts?: ApiRequestOptions
  ) =>
    req<SyncExecutionStats>(`/api/tasks/${encodeURIComponent(id)}/run`, {
      method: 'POST',
      body: JSON.stringify({ mode, refresh_tree_first, dry_run, duplicate_policy }),
      ...pickRequestOptions(opts),
    }),
  startRunTask: (
    id: string,
    mode: SyncTriggerMode,
    refresh_tree_first = false,
    dry_run = false,
    duplicate_policy: DuplicateStrmPolicy = 'skip',
    opts?: ApiRequestOptions
  ) =>
    req<TaskRunStartResponse>(`/api/tasks/${encodeURIComponent(id)}/run/start`, {
      method: 'POST',
      body: JSON.stringify({ mode, refresh_tree_first, dry_run, duplicate_policy }),
      ...pickRequestOptions(opts),
    }),
  getTaskRunStatus: (jobId: string, opts?: ApiRequestOptions) =>
    req<TaskRunJobOutcome>(
      `/api/tasks/runs/${encodeURIComponent(jobId)}`,
      pickRequestOptions(opts)
    ),

  listApprovals: (opts?: ApiRequestOptions) =>
    req<PendingApprovalBatch[]>('/api/approvals', pickRequestOptions(opts)),
  approveBatch: (
    id: string,
    selectedKeys?: string[],
    mergeTargetOverrides?: Record<string, string>,
    opts?: ApiRequestOptions
  ) =>
    req<SyncExecutionStats>(`/api/approvals/${encodeURIComponent(id)}/approve`, {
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
      ...pickRequestOptions(opts),
    }),
  startApproveBatch: (
    id: string,
    selectedKeys?: string[],
    mergeTargetOverrides?: Record<string, string>,
    opts?: ApiRequestOptions
  ) =>
    req<TaskRunStartResponse>(`/api/approvals/${encodeURIComponent(id)}/approve/start`, {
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
      ...pickRequestOptions(opts),
    }),
  rejectBatch: (id: string, opts?: ApiRequestOptions & { mute?: boolean }) =>
    req(`/api/approvals/${encodeURIComponent(id)}${opts?.mute ? '?mute=true' : ''}`, {
      method: 'DELETE',
      ...pickRequestOptions(opts),
    }),
};
