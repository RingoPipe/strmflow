import { describe, expect, it } from 'vitest';
import { DRIVE_SUB_TAB_LABELS, buildDrivesTabs } from './drivesPanelTabs';

describe('drivesPanelTabs', () => {
  it('maps each drive sub-tab key to its expected label', () => {
    expect(DRIVE_SUB_TAB_LABELS).toEqual({
      list: '网盘列表',
      tree: '目录树浏览与选目录',
      duplicates: '重名检测与整合',
    });
  });

  it('builds tab definitions with counts for list and duplicates tabs', () => {
    expect(buildDrivesTabs(3, 5)).toEqual([
      { key: 'list', label: '网盘列表', count: 3 },
      { key: 'tree', label: '目录树浏览与选目录' },
      { key: 'duplicates', label: '重名检测与整合', count: 5 },
    ]);

    expect(buildDrivesTabs(0, undefined)).toEqual([
      { key: 'list', label: '网盘列表', count: 0 },
      { key: 'tree', label: '目录树浏览与选目录' },
      { key: 'duplicates', label: '重名检测与整合', count: undefined },
    ]);
  });
});
