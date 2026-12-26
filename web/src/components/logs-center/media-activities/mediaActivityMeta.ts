import type { MediaActivityRecord } from '../../../types/dashboard';
import type { MediaKindFilter } from '../logsCenterTypes';

export const MEDIA_KIND_OPTIONS: ReadonlyArray<readonly [MediaKindFilter, string]> = [
  ['ALL', '全部动态'],
  ['added', '仅新增/洗版'],
  ['deleted', '仅删除/回收'],
];

export type MediaActivityActionTone = 'good' | 'neutral' | 'warn' | 'bad';
export type MediaActivityIconKind = 'add' | 'spared' | 'delete';

export interface MediaActivityActionMeta {
  tone: MediaActivityActionTone;
  actionText: string;
  iconKind: MediaActivityIconKind;
}

export function getMediaActivityActionMeta(
  action: MediaActivityRecord['action']
): MediaActivityActionMeta {
  if (action === 'added') {
    return { tone: 'good', actionText: '新增入库', iconKind: 'add' };
  }
  if (action === 'updated') {
    return { tone: 'neutral', actionText: '洗版更新', iconKind: 'add' };
  }
  if (action === 'spared') {
    return { tone: 'warn', actionText: '同名保护', iconKind: 'spared' };
  }
  if (action === 'folder_deleted') {
    return { tone: 'bad', actionText: '整目录合并移除', iconKind: 'delete' };
  }
  return { tone: 'bad', actionText: '单集移除', iconKind: 'delete' };
}

export function getMediaActivitiesStatusMessage(loading: boolean, count: number): string {
  if (loading) return '';
  if (count === 0) return '暂无匹配的媒体增删记录';
  return `当前显示 ${count} 条媒体增删记录`;
}
