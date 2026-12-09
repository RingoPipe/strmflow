import type { RealtimeLogEvent } from '../types/logs';
import type { SyncExecutionStats } from '../types/tasks';
import { type ApiRequestOptions, req } from './client';

export const logsApi = {
  getLogs: (opts?: ApiRequestOptions) =>
    req<RealtimeLogEvent[]>('/api/logs', { signal: opts?.signal }),
  clearMemLogs: () => req<{ ok: boolean }>('/api/logs/clear-mem', { method: 'POST' }),
  clearFileLogs: () =>
    req<{ removed_files: number }>('/api/logs/clear-files', { method: 'POST' }),
  listHistory: (opts?: ApiRequestOptions) =>
    req<[string, SyncExecutionStats][]>('/api/history', { signal: opts?.signal }),
};
