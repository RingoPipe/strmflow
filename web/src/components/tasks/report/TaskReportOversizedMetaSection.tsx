import { useId } from 'react';
import { AlertTriangle } from 'lucide-react';
import type { OversizedMetaSummary } from '../../../types/tasks';
import { PathDisplay } from '../../ui/PathDisplay';
import { ScrollableRegion } from '../../ui/ScrollableRegion';
import { formatMetaSize } from './taskReportHelpers';

interface TaskReportOversizedMetaSectionProps {
  oversizedItems: OversizedMetaSummary[];
  oversizedSkippedCount: number;
}

export function TaskReportOversizedMetaSection({
  oversizedItems,
  oversizedSkippedCount,
}: TaskReportOversizedMetaSectionProps) {
  const headingId = useId();
  return (
    <section
      aria-labelledby={headingId}
      className="rounded-md border border-border-default bg-surface-card overflow-hidden"
    >
      <div className="flex items-center justify-between gap-2 px-3 py-2 border-b border-border-default bg-surface-subtle text-xs">
        <div className="flex items-center gap-1.5 min-w-0 font-medium text-amber-700 dark:text-amber-400">
          <AlertTriangle className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          <h3 id={headingId} className="truncate font-medium">
            已跳过 {oversizedSkippedCount}{' '}
            个超过单文件体积上限的元数据（可在仪表盘「需要处理」中按需勾选拉取）
          </h3>
        </div>
        <span className="text-[11px] text-ink-muted shrink-0 font-mono tabular-nums">
          {oversizedItems.length} 项明细
        </span>
      </div>
      <ScrollableRegion
        label="已跳过超大元数据明细"
        className="max-h-48 overflow-y-auto divide-y divide-border-subtle"
      >
        {oversizedItems.map((item, idx) => (
          <div
            key={`${item.rel_path}-${idx}`}
            className="flex items-center justify-between gap-2 px-3 py-1.5 text-[11px] font-mono"
          >
            <div className="min-w-0 flex-1">
              <PathDisplay value={item.rel_path} className="text-[11px] text-ink-primary" />
            </div>
            <span className="shrink-0 text-amber-700 dark:text-amber-300 tabular-nums">
              {formatMetaSize(item.file_size)} / 上限 {item.limit_mb} MB
            </span>
          </div>
        ))}
      </ScrollableRegion>
    </section>
  );
}
