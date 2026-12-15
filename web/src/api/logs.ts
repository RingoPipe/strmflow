import type { RealtimeLogEvent } from '../types/logs';
import type { SyncExecutionStats } from '../types/tasks';
import { type ApiRequestOptions, req } from './client';

export interface LogLevelStatus {
  configured_level: string;
  effective_level: string;
  overridden: boolean;
}

export const logsApi = {
  getLogs: (opts?: ApiRequestOptions) =>
    req<RealtimeLogEvent[]>('/api/logs', { signal: opts?.signal }),
  getLogLevel: (opts?: ApiRequestOptions) =>
    req<LogLevelStatus>('/api/logs/level', { signal: opts?.signal }),
  setLogLevel: (level: string) =>
    req<LogLevelStatus>('/api/logs/level', {
      method: 'PUT',
      body: JSON.stringify({ level }),
    }),
  clearMemLogs: () => req<{ ok: boolean }>('/api/logs/clear-mem', { method: 'POST' }),
  clearFileLogs: () => req<{ removed_files: number }>('/api/logs/clear-files', { method: 'POST' }),
  listHistory: (opts?: ApiRequestOptions) =>
    req<[string, SyncExecutionStats][]>('/api/history', { signal: opts?.signal }),
};
