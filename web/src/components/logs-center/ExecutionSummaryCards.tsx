import { SkeletonKpiCard } from '../UiPrimitives';
import type { ExecutionSummaryStats } from './logsCenterTypes';

export function ExecutionSummaryCards({
  summaryStats,
  loading = false,
}: {
  summaryStats: ExecutionSummaryStats;
  loading?: boolean;
}) {
  if (loading) {
    return (
      <div className="grid grid-cols-2 lg:grid-cols-4 gap-4">
        {[0, 1, 2, 3].map((idx) => (
          <SkeletonKpiCard key={idx} label="加载执行汇总..." />
        ))}
      </div>
    );
  }

  return (
    <div className="grid grid-cols-2 lg:grid-cols-4 gap-4">
      <div className="rounded-xl border border-slate-200/90 dark:border-zinc-800 surface-card px-5 py-4">
        <div className="text-xs font-medium text-ink-muted">有效执行批次</div>
        <div className="mt-2 flex items-baseline gap-2">
          <span className="text-2xl font-bold font-mono text-slate-900 dark:text-zinc-50">
            {summaryStats.effectiveCount}
          </span>
          {summaryStats.hiddenEmptyCount > 0 && (
            <span className="text-xs text-ink-muted">
              已折叠 {summaryStats.hiddenEmptyCount} 条空跑
            </span>
          )}
        </div>
      </div>

      <div className="rounded-xl border border-slate-200/90 dark:border-zinc-800 surface-card px-5 py-4">
        <div className="text-xs font-medium text-ink-muted">累计新增 STRM</div>
        <div className="mt-2 text-2xl font-bold font-mono text-emerald-600 dark:text-emerald-400">
          +{summaryStats.created.toLocaleString()}
        </div>
      </div>

      <div className="rounded-xl border border-slate-200/90 dark:border-zinc-800 surface-card px-5 py-4">
        <div className="text-xs font-medium text-ink-muted">累计更新 / 重写</div>
        <div className="mt-2 text-2xl font-bold font-mono text-blue-600 dark:text-blue-400">
          ~{summaryStats.updated.toLocaleString()}
        </div>
      </div>

      <div className="rounded-xl border border-slate-200/90 dark:border-zinc-800 surface-card px-5 py-4">
        <div className="text-xs font-medium text-ink-muted">累计删除与回收</div>
        <div className="mt-2 flex items-baseline gap-2 font-mono">
          <span className="text-2xl font-bold text-rose-600 dark:text-rose-400">
            -{summaryStats.deleted.toLocaleString()}
          </span>
          {summaryStats.gc > 0 && (
            <span className="text-xs text-violet-600 dark:text-violet-400">
              GC {summaryStats.gc} 元数据
            </span>
          )}
        </div>
      </div>
    </div>
  );
}
