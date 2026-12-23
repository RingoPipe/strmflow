import { describe, expect, it } from 'vitest';
import {
  buildCloudMetaSyncOptions,
  formatEmbyServerOptionLabel,
  hasCloudMetaOverwriteConflict,
  isCloudMetaPullUnavailable,
  isForceRefreshFailureLog,
  isSelectedServerDisabled,
  resolveCloudMetaSyncDescription,
} from './embyForceRefreshHelpers';

describe('embyForceRefreshHelpers', () => {
  it('detects disabled selected servers and formats option labels', () => {
    const servers = [
      { id: 'emby-1', name: '主 Emby', host: 'http://127.0.0.1:8096', enabled: true },
      { id: 'emby-2', name: '备用 Emby', host: 'http://127.0.0.1:8097', enabled: false },
    ];

    expect(isSelectedServerDisabled(servers, '')).toBe(false);
    expect(isSelectedServerDisabled(servers, 'emby-1')).toBe(false);
    expect(isSelectedServerDisabled(servers, 'emby-2')).toBe(true);
    expect(isSelectedServerDisabled(servers, 'missing')).toBe(false);

    expect(formatEmbyServerOptionLabel(servers[0])).toBe('主 Emby (http://127.0.0.1:8096)');
    expect(formatEmbyServerOptionLabel(servers[1])).toBe(
      '备用 Emby (http://127.0.0.1:8097)（已禁用）'
    );
  });

  it('builds cloud metadata sync options with badge counts only when non-zero', () => {
    expect(buildCloudMetaSyncOptions(null)).toEqual([
      { value: 'none', label: '不拉取' },
      { value: 'missing_only', label: '仅拉取缺失', badge: undefined },
      { value: 'overwrite', label: '拉取并覆盖', badge: undefined },
    ]);

    expect(
      buildCloudMetaSyncOptions({
        missing_local_count: 2,
        diff_local_count: 3,
      })
    ).toEqual([
      { value: 'none', label: '不拉取' },
      { value: 'missing_only', label: '仅拉取缺失', badge: 2 },
      { value: 'overwrite', label: '拉取并覆盖', badge: 5 },
    ]);

    expect(
      buildCloudMetaSyncOptions({
        missing_local_count: 0,
        diff_local_count: 1,
      })
    ).toEqual([
      { value: 'none', label: '不拉取' },
      { value: 'missing_only', label: '仅拉取缺失', badge: undefined },
      { value: 'overwrite', label: '拉取并覆盖', badge: 1 },
    ]);
  });

  it('detects pull overwrite conflicts, pull availability, and failure logs', () => {
    expect(hasCloudMetaOverwriteConflict('none', 'refresh_metadata', true, true)).toBe(false);
    expect(hasCloudMetaOverwriteConflict('missing_only', 'scan_files', true, true)).toBe(false);
    expect(hasCloudMetaOverwriteConflict('missing_only', 'refresh_metadata', false, false)).toBe(
      false
    );
    expect(hasCloudMetaOverwriteConflict('missing_only', 'refresh_metadata', true, false)).toBe(
      true
    );
    expect(hasCloudMetaOverwriteConflict('overwrite', 'refresh_metadata', false, true)).toBe(true);

    expect(isCloudMetaPullUnavailable(null)).toBe(false);
    expect(isCloudMetaPullUnavailable({ can_pull_cloud_meta: true })).toBe(false);
    expect(isCloudMetaPullUnavailable({ can_pull_cloud_meta: false })).toBe(true);

    expect(resolveCloudMetaSyncDescription(null, 'none')).toContain('跳过网盘元数据拉取');
    expect(
      resolveCloudMetaSyncDescription(
        { can_pull_cloud_meta: false, reason: '当前目录无关联任务' },
        'missing_only'
      )
    ).toBe('当前目录无关联任务');
    expect(
      resolveCloudMetaSyncDescription({ can_pull_cloud_meta: false, reason: '' }, 'overwrite')
    ).toContain('覆盖本地旧文件');

    expect(isForceRefreshFailureLog('Emby [主 Emby] 深度刷新成功')).toBe(false);
    expect(isForceRefreshFailureLog('Emby [备用 Emby] 刷新失败: timeout')).toBe(true);
    expect(isForceRefreshFailureLog('网盘元数据拉取失败: 403')).toBe(true);
  });
});
