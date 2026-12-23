import { describe, expect, it } from 'vitest';
import { getMediaActivitiesStatusMessage, getMediaActivityActionMeta } from './mediaActivityMeta';

describe('mediaActivityMeta', () => {
  it('maps each activity action to expected tone, label, and icon kind', () => {
    expect(getMediaActivityActionMeta('added')).toEqual({
      tone: 'good',
      actionText: '新增入库',
      iconKind: 'add',
    });
    expect(getMediaActivityActionMeta('updated')).toEqual({
      tone: 'neutral',
      actionText: '洗版更新',
      iconKind: 'add',
    });
    expect(getMediaActivityActionMeta('spared')).toEqual({
      tone: 'warn',
      actionText: '同名保护',
      iconKind: 'spared',
    });
    expect(getMediaActivityActionMeta('folder_deleted')).toEqual({
      tone: 'bad',
      actionText: '整目录合并移除',
      iconKind: 'delete',
    });
    expect(getMediaActivityActionMeta('deleted')).toEqual({
      tone: 'bad',
      actionText: '单集移除',
      iconKind: 'delete',
    });
  });

  it('builds live status messages for loading, empty, and non-empty states', () => {
    expect(getMediaActivitiesStatusMessage(true, 0)).toBe('');
    expect(getMediaActivitiesStatusMessage(true, 5)).toBe('');
    expect(getMediaActivitiesStatusMessage(false, 0)).toBe('暂无匹配的媒体增删记录');
    expect(getMediaActivitiesStatusMessage(false, 3)).toBe('当前显示 3 条媒体增删记录');
  });
});
