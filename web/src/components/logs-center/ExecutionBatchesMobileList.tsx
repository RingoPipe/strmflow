import { Clock } from 'lucide-react';
import type { SyncExecutionStats } from '../../types/tasks';
import { formatDuration } from '../../utils/format';
import { MetaTag } from '../ui/PrecisionPrimitives';
import { SkeletonListRows } from '../ui/Status';
import { btnGhostCls } from '../ui/styles';
import { BatchChangeBadges } from './BatchChangeBadges';
import { ExecutionModeBadge } from './ExecutionModeBadge';
import { buildExecutionBatchRowMeta } from './executionBatchRowMeta';
import type { ExecutionDetailItem } from './logsCenterTypes';

interface ExecutionBatchesMobileListProps {
  loading: boolean;
  emptyMessage: string;
  filteredHistory: [string, SyncExecutionStats][];
  onSelectDetail: (detail: ExecutionDetailItem) => void;
}

export function ExecutionBatchesMobileList({
  loading,
  emptyMessage,
  filteredHistory,
  onSelectDetail,
}: ExecutionBatchesMobileListProps) {
  if (loading) {
    return (
      <SkeletonListRows
        rows={5}
        variant="card"
        label="加载执行记录..."
        className="p-3 space-y-2.5"
      />
    );
  }

  if (filteredHistory.length === 0) {
    return <div className="py-12 px-4 text-center text-sm text-ink-muted">{emptyMessage}</div>;
  }

  return (
    <div className="divide-y divide-border-subtle">
      {filteredHistory.map(([ts, st], i) => {
        const { time: t, hasAny, previewLine, extraCount } = buildExecutionBatchRowMeta(ts, st);
        return (
          <div
            key={`${ts}-${st.task_name}-${i}`}
            data-testid={`batch-mobile-card-${i}`}
            onClick={() => onSelectDetail({ ts, st })}
            className="p-3.5 space-y-2 cursor-pointer hover:bg-surface-subtle/55 transition-colors"
          >
            <div className="flex items-start justify-between gap-2">
              <div className="min-w-0">
                <button
                  type="button"
                  onClick={(e) => {
                    e.stopPropagation();
                    onSelectDetail({ ts, st });
                  }}
                  className="font-semibold text-sm text-left text-ink-primary hover:underline break-words rounded transition-colors"
                >
                  {st.task_name}
                </button>
                <div className="mt-1 flex flex-wrap items-center gap-1.5">
                  <ExecutionModeBadge mode={st.mode} dryRun={st.dry_run} />
                  <span className="font-mono text-[11px] text-ink-muted tabular-nums">
                    {t.main} · {t.rel}
                  </span>
                </div>
              </div>
              <button
                type="button"
                aria-label={`查看 ${st.task_name} (${t.main}) 执行明细`}
                onClick={(e) => {
                  e.stopPropagation();
                  onSelectDetail({ ts, st });
                }}
                className={`${btnGhostCls} shrink-0`}
              >
                明细
              </button>
            </div>
            <div className="flex flex-wrap items-center gap-1.5 font-mono text-xs tabular-nums">
              <BatchChangeBadges stats={st} hasAny={hasAny} />
              <span className="ml-auto inline-flex items-center gap-1 text-[11px] text-ink-muted">
                <Clock className="h-3 w-3 opacity-60" aria-hidden="true" />
                {formatDuration(st.duration_ms)}
              </span>
            </div>
            {previewLine && (
              <div className="flex items-center gap-1.5 min-w-0 text-xs font-mono text-ink-secondary">
                <span className="truncate">{previewLine}</span>
                {extraCount > 0 && <MetaTag>等 {extraCount + 1} 项</MetaTag>}
              </div>
            )}
          </div>
        );
      })}
    </div>
  );
}
