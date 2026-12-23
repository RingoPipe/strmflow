import { ScrollableRegion } from '../../ui/ScrollableRegion';
import { getSampleActionClassName } from './taskReportHelpers';

interface TaskReportSampleActionsProps {
  sampleActions: string[];
}

export function TaskReportSampleActions({ sampleActions }: TaskReportSampleActionsProps) {
  return (
    <ScrollableRegion
      label="任务变更样本"
      className="max-h-56 overflow-y-auto rounded-lg border border-border-default bg-surface-terminal p-3 font-mono text-xs text-slate-700 dark:text-zinc-200 space-y-1"
    >
      {sampleActions.length ? (
        sampleActions.map((s, i) => (
          <div key={i} className={getSampleActionClassName(s)}>
            {s}
          </div>
        ))
      ) : (
        <div className="text-ink-muted">无变更</div>
      )}
    </ScrollableRegion>
  );
}
