import type { AlistTarget, CloudStatusRule, RcloneTarget } from '../../types/config';
import { type ApiRequestOptions, pickRequestOptions, req } from '../client';

export const storageIntegrationsApi = {
  testRclone: (target: RcloneTarget, opts?: ApiRequestOptions) =>
    req<{ message: string }>('/api/test/rclone', {
      method: 'POST',
      body: JSON.stringify(target),
      ...pickRequestOptions(opts),
    }),
  actionRcloneFullRefresh: (opts?: ApiRequestOptions) =>
    req<{ results: string[] }>('/api/actions/rclone-full-refresh', {
      method: 'POST',
      ...pickRequestOptions(opts),
    }),
  actionSyncAllIncremental: (opts?: ApiRequestOptions) =>
    req<{ triggered_drives: number; message: string }>('/api/actions/sync-all-incremental', {
      method: 'POST',
      ...pickRequestOptions(opts),
    }),
  testAlist: (target: AlistTarget, opts?: ApiRequestOptions) =>
    req<{ message: string }>('/api/test/alist', {
      method: 'POST',
      body: JSON.stringify(target),
      ...pickRequestOptions(opts),
    }),
  testMountCheck: (rule: CloudStatusRule, opts?: ApiRequestOptions) =>
    req<{ message: string }>('/api/test/mount-check', {
      method: 'POST',
      body: JSON.stringify(rule),
      ...pickRequestOptions(opts),
    }),
};
