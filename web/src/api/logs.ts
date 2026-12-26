import type { RealtimeLogEvent } from '../types/logs';
import type { SyncExecutionStats } from '../types/tasks';
import { type ApiRequestOptions, pickRequestOptions, req } from './client';

export interface LogLevelStatus {
  configured_level: string;
  effective_level: string;
  overridden: boolean;
}

export const logsApi = {
  getLogs: (opts?: ApiRequestOptions) =>
    req<RealtimeLogEvent[]>('/api/logs', pickRequestOptions(opts)),
  getLogLevel: (opts?: ApiRequestOptions) =>
    req<LogLevelStatus>('/api/logs/level', pickRequestOptions(opts)),
  setLogLevel: (level: string, opts?: ApiRequestOptions) =>
    req<LogLevelStatus>('/api/logs/level', {
      method: 'PUT',
      body: JSON.stringify({ level }),
      ...pickRequestOptions(opts),
    }),
  clearMemLogs: (opts?: ApiRequestOptions) =>
    req<{ ok: boolean }>('/api/logs/clear-mem', {
      method: 'POST',
      ...pickRequestOptions(opts),
    }),
  clearFileLogs: (opts?: ApiRequestOptions) =>
    req<{ removed_files: number }>('/api/logs/clear-files', {
      method: 'POST',
      ...pickRequestOptions(opts),
    }),
  listHistory: (opts?: ApiRequestOptions) =>
    req<[string, SyncExecutionStats][]>('/api/history', pickRequestOptions(opts)),
};
