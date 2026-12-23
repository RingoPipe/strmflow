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

export function formatMetaSize(bytes: number): string {
  const mb = Math.max(0, bytes) / (1024 * 1024);
  return mb >= 1024 ? `${(mb / 1024).toFixed(2)} GB` : `${mb.toFixed(1)} MB`;
}

export function groupDuplicateConflicts(
  conflicts: DuplicateStrmConflict[]
): GroupedDuplicateConflict[] {
  return Object.values(
    conflicts.reduce<Record<string, GroupedDuplicateConflict>>((acc, item) => {
      const key = `${item.conflict_kind}::${item.conflict_target}::${item.duplicate_count}`;
      if (!acc[key]) {
        acc[key] = {
          key,
          conflict_kind: item.conflict_kind,
          conflict_target: item.conflict_target,
          duplicate_count: item.duplicate_count,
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
  return [
    { k: '新建', v: report.strm_created, warn: false },
    { k: '更新', v: report.strm_updated, warn: false },
    { k: '删除', v: report.strm_deleted, warn: false },
    { k: '目录合并删', v: report.folders_fast_deleted, warn: false },
    { k: '下载元数据', v: report.meta_downloaded, warn: false },
    { k: '上传元数据', v: report.meta_uploaded, warn: false },
    { k: '清理元数据', v: report.meta_deleted_or_gc, warn: false },
    ...(dupSkippedCount > 0 ? [{ k: '跳过重名', v: dupSkippedCount, warn: true }] : []),
    ...(oversizedSkippedCount > 0
      ? [{ k: '跳过超大元数据', v: oversizedSkippedCount, warn: true }]
      : []),
  ];
}

export function getSampleActionClassName(action: string): string | undefined {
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
