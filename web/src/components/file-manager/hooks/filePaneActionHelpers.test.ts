import { describe, expect, it } from 'vitest';
import { makeFmEntry, makeMedium } from '../../../test/fixtures';
import {
  buildDeleteConfirmOptions,
  formatBatchOpFeedback,
  resolveRefreshPaths,
} from './filePaneActionHelpers';

describe('filePaneActionHelpers', () => {
  it('builds delete confirmation options for local and Google Drive with truncation beyond 3 items', () => {
    const local = makeMedium({ medium: 'local', id: 'local:/data' });
    const gdrive = makeMedium({ medium: 'gdrive', id: 'gdrive:drv-1', drive_id: 'drv-1' });
    const items = [
      makeFmEntry({ id: '1', name: 'A.mkv' }),
      makeFmEntry({ id: '2', name: 'B.mkv' }),
      makeFmEntry({ id: '3', name: 'C.mkv' }),
      makeFmEntry({ id: '4', name: 'D.mkv' }),
    ];

    expect(buildDeleteConfirmOptions(local, items.slice(0, 2))).toEqual({
      title: '永久删除确认',
      message: '确定要将「A.mkv、B.mkv」永久删除吗？',
      confirmLabel: '确认删除',
    });

    expect(buildDeleteConfirmOptions(gdrive, items)).toEqual({
      title: '移入回收站',
      message: '确定要将「A.mkv、B.mkv、C.mkv 等共 4 项」移入 Google Drive 回收站吗？',
      confirmLabel: '移入回收站',
    });
  });

  it('formats batch operation feedback for full success and partial failure', () => {
    expect(formatBatchOpFeedback('移动', '移动', { succeeded: 3, failed: 0, errors: [] })).toEqual({
      type: 'success',
      text: '已移动 3 个项目',
    });

    expect(
      formatBatchOpFeedback('删除', '删除', {
        succeeded: 1,
        failed: 2,
        errors: ['permission denied'],
      })
    ).toEqual({
      type: 'error',
      text: '删除完成：成功 1，失败 2（permission denied）',
    });

    expect(formatBatchOpFeedback('复制', '复制', { succeeded: 0, failed: 1, errors: [] })).toEqual({
      type: 'error',
      text: '复制完成：成功 0，失败 1（）',
    });
  });

  it('resolves refresh paths in priority order: overridePaths > selectedItems > currentPath', () => {
    const items = [
      makeFmEntry({ id: '1', name: 'A.mkv', path: '/data/A.mkv' }),
      makeFmEntry({ id: '2', name: 'B.mkv', path: '/data/B.mkv' }),
    ];

    expect(resolveRefreshPaths(['/override'], items, '/data')).toEqual(['/override']);
    expect(resolveRefreshPaths([], items, '/data')).toEqual(['/data/A.mkv', '/data/B.mkv']);
    expect(resolveRefreshPaths(undefined, [], '/data')).toEqual(['/data']);
  });
});
