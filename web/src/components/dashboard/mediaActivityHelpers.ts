import type { MediaActivityRecord } from '../../types/dashboard';
import { formatShortTime } from '../../utils/format';
import { formatActivitySecondaryLabel } from './dashboardHelpers';

export type ActivityFeedKind = 'added' | 'deleted';
export type ActivityTone = 'add' | 'del' | 'warn';

export const MAX_ACTIVITY_FEED_ITEMS = 10;

export function formatActivityTimestamp(ts?: string | null, nowMs?: number): string {
  if (typeof ts !== 'string') return '-';
  const trimmed = ts.trim();
  if (!trimmed) return '-';
  const parsed = new Date(trimmed);
  if (Number.isNaN(parsed.getTime())) return '-';
  return formatShortTime(trimmed, nowMs);
}

export interface ActivityRowPresentation {
  tone: ActivityTone;
  statusLabel: string;
  dotClassName: string;
  secondaryLabel: string;
  fullPathLabel: string;
  canExpandPath: boolean;
}

export function getActivityRowPresentation(
  rec: MediaActivityRecord,
  kind: ActivityFeedKind
): ActivityRowPresentation {
  const isFolderDel = rec.action === 'folder_deleted';
  const isSpared = rec.action === 'spared';
  const isWash = rec.action === 'updated';

  const tone: ActivityTone = kind === 'added' ? 'add' : isSpared ? 'warn' : 'del';
  const secondaryLabel = formatActivitySecondaryLabel(rec);
  const relPath = typeof rec.rel_path === 'string' ? rec.rel_path.trim() : '';
  const fileName = typeof rec.file_name === 'string' ? rec.file_name.trim() : '';
  const fullPathLabel = relPath || fileName;
  const canExpandPath = Boolean(fullPathLabel && fullPathLabel !== secondaryLabel);

  const statusLabel =
    kind === 'added'
      ? isWash
        ? '洗版更新'
        : '新增入库'
      : isSpared
        ? '同名保护'
        : isFolderDel
          ? '整目录合并移除'
          : '单集移除';

  const dotClassName =
    kind === 'added'
      ? isWash
        ? 'bg-ink-muted'
        : 'bg-surface-success-solid'
      : isSpared
        ? 'bg-surface-warning-solid'
        : 'bg-surface-danger-solid';

  return {
    tone,
    statusLabel,
    dotClassName,
    secondaryLabel,
    fullPathLabel,
    canExpandPath,
  };
}
