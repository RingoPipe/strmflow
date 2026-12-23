import { describe, expect, it } from 'vitest';
import { makeConfig } from '../../test/fixtures';
import { STORAGE_TAB_LABELS, buildStorageTabs } from './storagePanelTabs';

describe('storagePanelTabs', () => {
  it('maps each storage tab key to its expected label', () => {
    expect(STORAGE_TAB_LABELS).toEqual({
      rclone: 'Rclone 实例',
      shared_regex: 'Rclone 全局正则映射',
      alist: 'Alist 实例',
      mount: '掉盘检测',
    });
  });

  it('builds storage tabs with counts matching config collections', () => {
    const config = makeConfig({
      rclone_targets: [
        {
          id: 'rc-1',
          name: 'RC 1',
          enabled: true,
          host: 'http://127.0.0.1:5572',
          endpoint: '/vfs/refresh',
          username: '',
          password: '',
          timeout_seconds: 60,
          wait_sync: true,
          mappings: [],
          regex_mappings: [],
        },
      ],
      rclone_shared_mappings: [{ regex: '^/a', replacement: '/b' }],
      alist_targets: [],
      mount_checks: [
        {
          id: 'mnt-1',
          name: 'Mount 1',
          enabled: true,
          sign_file: '/mnt/ok',
          sign_file_url: '',
        },
        {
          id: 'mnt-2',
          name: 'Mount 2',
          enabled: false,
          sign_file: '/mnt/ok2',
          sign_file_url: '',
        },
      ],
    });

    expect(buildStorageTabs(config)).toEqual([
      { key: 'rclone', label: 'Rclone 实例', count: 1 },
      { key: 'shared_regex', label: 'Rclone 全局正则映射', count: 1 },
      { key: 'alist', label: 'Alist 实例', count: 0 },
      { key: 'mount', label: '掉盘检测', count: 2 },
    ]);
  });
});
