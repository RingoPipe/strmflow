import { describe, expect, it } from 'vitest';
import { makeTask } from '../../test/fixtures';
import {
  DEFAULT_RCLONE_ENDPOINT,
  RCLONE_ENDPOINTS,
  countRcloneRules,
  createDefaultAlistTarget,
  createDefaultMountCheck,
  createDefaultRcloneTarget,
  getAlistTokenPlaceholder,
  getAlistTokenTip,
  getBoundMountTaskNames,
  getRclonePasswordPlaceholder,
  getRclonePasswordTip,
  isValidHttpUrl,
  parseTimeoutSeconds,
  removeItemAt,
  toggleItemEnabledAt,
} from './storageHelpers';

describe('storageHelpers', () => {
  it('creates default Rclone, Alist, and mount check targets with deterministic ids', () => {
    const rclone = createDefaultRcloneTarget(1700000000000);
    expect(rclone).toEqual({
      id: 'rc-1700000000000',
      name: 'Rclone 挂载',
      enabled: true,
      host: 'http://127.0.0.1:5572',
      endpoint: DEFAULT_RCLONE_ENDPOINT,
      username: '',
      password: '',
      timeout_seconds: 60,
      wait_sync: true,
      mappings: [],
      regex_mappings: [],
    });
    expect(RCLONE_ENDPOINTS).toEqual(['/vfs/refresh', '/rc/vfs/refresh']);

    const alist = createDefaultAlistTarget(1700000000001);
    expect(alist).toEqual({
      id: 'al-1700000000001',
      name: 'Alist 服务',
      enabled: true,
      host: 'http://127.0.0.1:5244',
      token: '',
      timeout_seconds: 60,
      mappings: [],
      regex_mappings: [],
    });

    const mount = createDefaultMountCheck(1700000000002);
    expect(mount).toEqual({
      id: 'mnt-1700000000002',
      name: '默认挂载检测',
      enabled: true,
      sign_file: '',
      sign_file_url: '',
    });
  });

  it('counts combined prefix and regex mappings for Rclone targets', () => {
    expect(
      countRcloneRules({
        mappings: [{ from_prefix: '/a', to_prefix: '/b' }],
        regex_mappings: [{ regex: '^/x', replacement: '/y' }],
      })
    ).toBe(2);

    expect(
      countRcloneRules({
        mappings: [{ from_prefix: '/a', to_prefix: '/b' }],
        regex_mappings: undefined,
      })
    ).toBe(1);
  });

  it('parses timeout seconds with fallback for empty, zero, or invalid input', () => {
    expect(parseTimeoutSeconds('30')).toBe(30);
    expect(parseTimeoutSeconds('0')).toBe(60);
    expect(parseTimeoutSeconds('')).toBe(60);
    expect(parseTimeoutSeconds('abc', 45)).toBe(45);
  });

  it('toggles and removes items immutably by index', () => {
    const items = [
      { id: '1', enabled: true },
      { id: '2', enabled: false },
      { id: '3', enabled: true },
    ];

    const toggled = toggleItemEnabledAt(items, 1, true);
    expect(toggled).toEqual([
      { id: '1', enabled: true },
      { id: '2', enabled: true },
      { id: '3', enabled: true },
    ]);
    expect(items[1].enabled).toBe(false);

    const removed = removeItemAt(items, 1);
    expect(removed.map((item) => item.id)).toEqual(['1', '3']);
    expect(items).toHaveLength(3);
  });

  it('formats password and token tips/placeholders for create, edit, and clear states', () => {
    expect(getRclonePasswordTip(false)).toBe('可选，用于 Rclone RC Basic Auth 鉴权');
    expect(getRclonePasswordTip(true)).toContain('已保存的密码不会回显');

    expect(getRclonePasswordPlaceholder(false, false)).toBe('可选');
    expect(getRclonePasswordPlaceholder(true, false)).toBe('留空保持不变');
    expect(getRclonePasswordPlaceholder(true, true)).toBe('保存后将清除已保存密码');

    expect(getAlistTokenTip(false)).toBeUndefined();
    expect(getAlistTokenTip(true)).toContain('已保存的 Token 不会回显');
    expect(getAlistTokenPlaceholder(false)).toBe('');
    expect(getAlistTokenPlaceholder(true)).toBe('留空保持不变');
  });

  it('finds bound mount task names with trimming and id fallback', () => {
    const tasks = [
      makeTask({ id: 'task-1', name: '  电影同步  ', mount_check_group_id: ' mnt-1 ' }),
      makeTask({ id: 'task-2', name: '   ', mount_check_group_id: 'mnt-1' }),
      makeTask({ id: 'task-3', name: '其他任务', mount_check_group_id: 'mnt-2' }),
      makeTask({ id: 'task-4', name: '未绑定任务', mount_check_group_id: '' }),
    ];

    expect(getBoundMountTaskNames(tasks, '   ')).toEqual([]);
    expect(getBoundMountTaskNames(tasks, 'mnt-1')).toEqual(['电影同步', 'task-2']);
    expect(getBoundMountTaskNames(tasks, 'mnt-missing')).toEqual([]);
  });

  it('validates HTTP/HTTPS URLs and clamps timeout seconds to [1, 600]', () => {
    expect(isValidHttpUrl('http://127.0.0.1:5572')).toBe(true);
    expect(isValidHttpUrl('https://alist.example.com/dav')).toBe(true);
    expect(isValidHttpUrl('ftp://127.0.0.1:21')).toBe(false);
    expect(isValidHttpUrl('javascript:alert(1)')).toBe(false);
    expect(isValidHttpUrl('   ')).toBe(false);

    expect(parseTimeoutSeconds('-10')).toBe(60);
    expect(parseTimeoutSeconds('Infinity')).toBe(60);
    expect(parseTimeoutSeconds('15.9')).toBe(15);
    expect(parseTimeoutSeconds('9999')).toBe(600);
  });
});
