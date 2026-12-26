import type { DuplicateStrmConflict, SyncExecutionStats } from '../../../types/tasks';

export interface GroupedDuplicateConflict {
  key: string;
  conflict_kind: string;
  conflict_target: string;
  duplicate_count: number;
  items: DuplicateStrmConflict[];
}

export interface TaskReportMetricItem {
  k: string;
  v: number;
  warn: boolean;
}

function safeNonNegativeCount(value: unknown): number {
  return typeof value === 'number' && Number.isFinite(value) && value > 0 ? value : 0;
}

export function formatMetaSize(bytes: number): string {
  const safeBytes = Number.isFinite(bytes) && bytes > 0 ? bytes : 0;
  const mb = safeBytes / (1024 * 1024);
  return mb >= 1024 ? `${(mb / 1024).toFixed(2)} GB` : `${mb.toFixed(1)} MB`;
}

export function groupDuplicateConflicts(
  conflicts: DuplicateStrmConflict[]
): GroupedDuplicateConflict[] {
  if (!Array.isArray(conflicts)) return [];
  return Object.values(
    conflicts.reduce<Record<string, GroupedDuplicateConflict>>((acc, item) => {
      if (!item || typeof item !== 'object') return acc;
      const kind = item.conflict_kind || 'duplicate_file';
      const target = item.conflict_target || '';
      const count = safeNonNegativeCount(item.duplicate_count);
      const key = `${kind}::${target}::${count}`;
      if (!acc[key]) {
        acc[key] = {
          key,
          conflict_kind: kind,
          conflict_target: target,
          duplicate_count: count,
          items: [],
        };
      }
      acc[key].items.push(item);
      return acc;
    }, {})
  );
}

export function buildReportMetricItems(
  report: SyncExecutionStats,
  dupSkippedCount: number,
  oversizedSkippedCount: number
): TaskReportMetricItem[] {
  const safeDupSkipped = safeNonNegativeCount(dupSkippedCount);
  const safeOversizedSkipped = safeNonNegativeCount(oversizedSkippedCount);
  return [
    { k: '新建', v: safeNonNegativeCount(report.strm_created), warn: false },
    { k: '更新', v: safeNonNegativeCount(report.strm_updated), warn: false },
    { k: '删除', v: safeNonNegativeCount(report.strm_deleted), warn: false },
    { k: '目录合并删', v: safeNonNegativeCount(report.folders_fast_deleted), warn: false },
    { k: '下载元数据', v: safeNonNegativeCount(report.meta_downloaded), warn: false },
    { k: '上传元数据', v: safeNonNegativeCount(report.meta_uploaded), warn: false },
    { k: '清理元数据', v: safeNonNegativeCount(report.meta_deleted_or_gc), warn: false },
    ...(safeDupSkipped > 0 ? [{ k: '跳过重名', v: safeDupSkipped, warn: true }] : []),
    ...(safeOversizedSkipped > 0
      ? [{ k: '跳过超大元数据', v: safeOversizedSkipped, warn: true }]
      : []),
  ];
}

export function getSampleActionClassName(action: string): string | undefined {
  if (typeof action !== 'string') return undefined;
  if (action.startsWith('[+STRM]')) {
    return 'text-emerald-700 dark:text-emerald-400';
  }
  if (action.startsWith('[-')) {
    return 'text-rose-700 dark:text-rose-400';
  }
  if (action.startsWith('[跳过') || action.startsWith('[同名保护]')) {
    return 'text-amber-700 dark:text-amber-300';
  }
  return undefined;
}
