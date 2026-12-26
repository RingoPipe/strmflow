import { Clock } from 'lucide-react';
import type { SyncExecutionStats } from '../../types/tasks';
import { formatDuration } from '../../utils/format';
import { MetaTag } from '../ui/PrecisionPrimitives';
import { ScrollableTable } from '../ui/ScrollableTable';
import { SkeletonTableRows } from '../ui/Status';
import {
  btnGhostCls,
  stickyActionScrollCls,
  stickyActionTdCls,
  stickyActionThCls,
  tableTdCls,
  tableThCls,
} from '../ui/styles';
import { BatchChangeBadges } from './BatchChangeBadges';
import { ExecutionModeBadge } from './ExecutionModeBadge';
import { buildExecutionBatchRowMeta } from './executionBatchRowMeta';
import type { ExecutionDetailItem } from './logsCenterTypes';

interface ExecutionBatchesDesktopTableProps {
  loading: boolean;
  emptyMessage: string;
  filteredHistory: [string, SyncExecutionStats][];
  onSelectDetail: (detail: ExecutionDetailItem) => void;
}

export function ExecutionBatchesDesktopTable({
  loading,
  emptyMessage,
  filteredHistory,
  onSelectDetail,
}: ExecutionBatchesDesktopTableProps) {
  return (
    <ScrollableTable label="执行批次记录列表" className={stickyActionScrollCls}>
      <thead>
        <tr>
          <th scope="col" className={tableThCls}>
            执行时间
          </th>
          <th scope="col" className={tableThCls}>
            任务与触发方式
          </th>
          <th scope="col" className={tableThCls}>
            变更统计
          </th>
          <th scope="col" className={tableThCls}>
            变更内容预览
          </th>
          <th scope="col" className={tableThCls}>
            耗时
          </th>
          <th scope="col" className={stickyActionThCls}>
            操作
          </th>
        </tr>
      </thead>
      <tbody className="sf-tbody">
        {loading ? (
          <SkeletonTableRows cols={6} rows={5} label="加载执行记录..." />
        ) : filteredHistory.length === 0 ? (
          <tr>
            <td colSpan={6} className="py-12 text-center text-sm text-ink-muted">
              {emptyMessage}
            </td>
          </tr>
        ) : (
          filteredHistory.map(([ts, st], i) => {
            const { time: t, hasAny, previewLine, extraCount } = buildExecutionBatchRowMeta(ts, st);
            return (
              <tr
                key={`${ts}-${st.task_name}-${i}`}
                onClick={() => onSelectDetail({ ts, st })}
                className="group/row cursor-pointer hover:bg-surface-subtle/55 transition-colors duration-100"
              >
                <td className={`${tableTdCls} border-b-0 whitespace-nowrap`}>
                  <div className="font-mono text-xs text-ink-primary">{t.main}</div>
                  <div className="text-[11px] text-ink-muted mt-0.5">{t.rel}</div>
                </td>

                <td className={`${tableTdCls} border-b-0 whitespace-nowrap`}>
                  <button
                    type="button"
                    onClick={(e) => {
                      e.stopPropagation();
                      onSelectDetail({ ts, st });
                    }}
                    className="font-semibold text-left text-ink-primary hover:underline rounded transition-colors"
                  >
                    {st.task_name}
                  </button>
                  <div className="mt-1">
                    <ExecutionModeBadge mode={st.mode} dryRun={st.dry_run} />
                  </div>
                </td>

                <td className={`${tableTdCls} border-b-0`}>
                  <div className="flex flex-wrap items-center gap-1.5 font-mono text-xs tabular-nums">
                    <BatchChangeBadges stats={st} hasAny={hasAny} />
                  </div>
                </td>

                <td className={`${tableTdCls} border-b-0 max-w-[340px]`}>
                  {previewLine ? (
                    <div className="flex items-center gap-1.5 min-w-0">
                      <span
                        className="font-mono text-xs text-ink-secondary truncate"
                        title={previewLine}
                      >
                        {previewLine}
                      </span>
                      {extraCount > 0 && <MetaTag>等 {extraCount + 1} 项</MetaTag>}
                    </div>
                  ) : (
                    <span className="text-xs text-ink-muted">-</span>
                  )}
                </td>

                <td
                  className={`${tableTdCls} border-b-0 font-mono text-xs text-ink-muted whitespace-nowrap`}
                >
                  <span className="inline-flex items-center gap-1">
                    <Clock className="h-3 w-3 opacity-60" aria-hidden="true" />
                    {formatDuration(st.duration_ms)}
                  </span>
                </td>

                <td className={`${stickyActionTdCls} border-b-0`}>
                  <button
                    type="button"
                    aria-label={`查看 ${st.task_name} (${t.main}) 执行明细`}
                    onClick={(e) => {
                      e.stopPropagation();
                      onSelectDetail({ ts, st });
                    }}
                    className={btnGhostCls}
                  >
                    明细
                  </button>
                </td>
              </tr>
            );
          })
        )}
      </tbody>
    </ScrollableTable>
  );
}
