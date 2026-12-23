import type { AlistTarget, CloudStatusRule, RcloneTarget } from '../../types/config';
import { req } from '../client';

export const storageIntegrationsApi = {
  testRclone: (target: RcloneTarget) =>
    req<{ message: string }>('/api/test/rclone', {
      method: 'POST',
      body: JSON.stringify(target),
    }),
  actionRcloneFullRefresh: () =>
    req<{ results: string[] }>('/api/actions/rclone-full-refresh', { method: 'POST' }),
  actionSyncAllIncremental: () =>
    req<{ triggered_drives: number; message: string }>('/api/actions/sync-all-incremental', {
      method: 'POST',
    }),
  testAlist: (target: AlistTarget) =>
    req<{ message: string }>('/api/test/alist', {
      method: 'POST',
      body: JSON.stringify(target),
    }),
  testMountCheck: (rule: CloudStatusRule) =>
    req<{ message: string }>('/api/test/mount-check', {
      method: 'POST',
      body: JSON.stringify(rule),
    }),
};
