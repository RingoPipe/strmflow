import type { SyncExecutionStats } from '../../types/tasks';
import { MetaTag } from '../ui/PrecisionPrimitives';

export interface BatchChangeBadgesProps {
  stats: SyncExecutionStats;
  hasAny: boolean;
}

export function BatchChangeBadges({ stats, hasAny }: BatchChangeBadgesProps) {
  return (
    <>
      {stats.strm_created > 0 && (
        <span className="font-semibold text-ink-success">
          +{stats.strm_created.toLocaleString()} 新增
        </span>
      )}
      {stats.strm_updated > 0 && (
        <span className="font-medium text-ink-secondary">
          ~{stats.strm_updated.toLocaleString()} 改写
        </span>
      )}
      {stats.strm_deleted > 0 && (
        <span className="font-semibold text-ink-danger">
          -{stats.strm_deleted.toLocaleString()} 删除
        </span>
      )}
      {stats.folders_fast_deleted > 0 && <MetaTag>整目录×{stats.folders_fast_deleted}</MetaTag>}
      {stats.meta_downloaded > 0 && <MetaTag>元数据 +{stats.meta_downloaded}</MetaTag>}
      {stats.meta_deleted_or_gc > 0 && <MetaTag>GC {stats.meta_deleted_or_gc}</MetaTag>}
      {stats.duplicate_siblings_spared > 0 && (
        <MetaTag>同名保护×{stats.duplicate_siblings_spared}</MetaTag>
      )}
      {(stats.meta_oversize_skipped ?? 0) > 0 && (
        <MetaTag className="border-border-warning bg-surface-warning text-ink-warning">
          超大跳过 {stats.meta_oversize_skipped}
        </MetaTag>
      )}
      {(stats.errors?.length ?? 0) > 0 && (
        <MetaTag className="border-border-danger bg-surface-danger text-ink-danger">
          异常 {stats.errors.length}
        </MetaTag>
      )}
      {!hasAny && <span className="text-ink-muted">无变更</span>}
    </>
  );
}
