import { MetricStrip, MetricStripCell } from '../ui/PrecisionPrimitives';
import { SkeletonKpiCard } from '../ui/Status';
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
    <MetricStrip columns={4}>
      <MetricStripCell
        label="有效执行批次"
        value={summaryStats.effectiveCount.toLocaleString()}
        sub={
          summaryStats.hiddenEmptyCount > 0
            ? `已折叠 ${summaryStats.hiddenEmptyCount} 条空跑`
            : '含媒体变更批次'
        }
      />
      <MetricStripCell
        label="累计新增 STRM"
        value={<span className="text-ink-success">+{summaryStats.created.toLocaleString()}</span>}
        sub="新增索引与媒体文件"
      />
      <MetricStripCell
        label="累计更新 / 重写"
        value={<span className="text-ink-primary">~{summaryStats.updated.toLocaleString()}</span>}
        sub="路径修正与洗版"
      />
      <MetricStripCell
        label="累计删除与回收"
        value={<span className="text-ink-danger">-{summaryStats.deleted.toLocaleString()}</span>}
        sub={summaryStats.gc > 0 ? `GC ${summaryStats.gc} 元数据` : '删除与清理'}
      />
    </MetricStrip>
  );
}
