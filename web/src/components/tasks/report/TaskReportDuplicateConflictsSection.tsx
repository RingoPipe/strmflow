import { useId } from 'react';
import { AlertTriangle } from 'lucide-react';
import { PathDisplay } from '../../ui/PathDisplay';
import { ScrollableRegion } from '../../ui/ScrollableRegion';
import type { GroupedDuplicateConflict } from './taskReportHelpers';

interface TaskReportDuplicateConflictsSectionProps {
  totalConflicts: number;
  dupSkippedCount: number;
  groupedConflicts: GroupedDuplicateConflict[];
}

export function TaskReportDuplicateConflictsSection({
  totalConflicts,
  dupSkippedCount,
  groupedConflicts,
}: TaskReportDuplicateConflictsSectionProps) {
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
            {dupSkippedCount > 0
              ? `发现 ${dupSkippedCount} 个重名冲突 STRM，已跳过生成（建议先合并同名目录）`
              : `已强制生成 ${totalConflicts} 个存在重名冲突的 STRM`}
          </h3>
        </div>
        <span className="text-[11px] text-ink-muted shrink-0 font-mono tabular-nums">
          {groupedConflicts.length} 组
        </span>
      </div>

      <ScrollableRegion
        label="重名冲突明细"
        className="max-h-56 overflow-y-auto divide-y divide-border-subtle"
      >
        {groupedConflicts.map((g) => (
          <div key={g.key} className="px-3 py-2 space-y-1">
            <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
              <div className="flex items-center gap-1.5 min-w-0">
                <span className="shrink-0 rounded border border-border-default bg-surface-subtle px-1.5 py-0.5 text-[10px] font-medium text-ink-secondary tabular-nums">
                  {g.conflict_kind === 'duplicate_dir'
                    ? `同名文件夹 ×${g.duplicate_count}`
                    : `同名文件 ×${g.duplicate_count}`}
                </span>
                <div className="min-w-0 flex-1">
                  <PathDisplay
                    value={g.conflict_target}
                    className="text-[11px] font-medium text-ink-primary"
                  />
                </div>
              </div>
              <span className="text-[11px] text-ink-muted shrink-0 tabular-nums">
                影响 {g.items.length} 个 STRM
              </span>
            </div>
            <div className="pl-2 border-l border-border-default space-y-0.5">
              {g.items.map((item, idx) => (
                <div
                  key={`${item.rel_path}-${idx}`}
                  className="flex items-center justify-between gap-2 text-[11px] font-mono text-ink-secondary"
                >
                  <div className="min-w-0 flex-1">
                    <PathDisplay value={item.rel_path} className="text-[11px] text-ink-secondary" />
                  </div>
                  <span className="shrink-0 text-[10px] font-sans text-ink-muted">
                    {item.skipped ? '已跳过' : '已强制生成'}
                  </span>
                </div>
              ))}
            </div>
          </div>
        ))}
      </ScrollableRegion>
    </section>
  );
}
