import { Loader2 } from 'lucide-react';
import type { ActiveJob } from '../../../types/common';
import { ProgressBar } from '../../ui/ProgressBar';

interface DirectSaExecutionProgressProps {
  activeJob: ActiveJob | null;
}

export function DirectSaExecutionProgress({ activeJob }: DirectSaExecutionProgressProps) {
  const hasTotal = Boolean(activeJob && activeJob.total && activeJob.total > 0);
  const pct =
    hasTotal && activeJob && activeJob.total
      ? Math.min(100, Math.round((activeJob.processed / activeJob.total) * 100))
      : null;

  return (
    <div
      role="status"
      aria-live="polite"
      className="rounded-lg border border-border-default bg-surface-subtle/70 p-3 space-y-1.5"
    >
      <div className="flex items-center justify-between text-ink-primary">
        <span className="inline-flex items-center gap-1.5 font-medium">
          <Loader2 className="h-3.5 w-3.5 animate-spin text-ink-success" aria-hidden="true" />
          {activeJob?.phase || '正在执行 SA 联动清理流...'}
        </span>
        {hasTotal && activeJob && (
          <span className="font-mono text-[11px] tabular-nums text-ink-secondary">
            {activeJob.processed} / {activeJob.total}
          </span>
        )}
      </div>
      <ProgressBar
        label={activeJob?.phase || 'SA 联动清理进度'}
        value={pct}
        valueText={
          hasTotal && activeJob
            ? `${activeJob.processed} / ${activeJob.total}`
            : activeJob?.phase || '正在执行 SA 联动清理流'
        }
        tone="good"
        trackClassName="h-1.5 w-full overflow-hidden rounded-full bg-surface-subtle"
        indeterminateClassName="h-full w-[45%] rounded-full bg-indicator-good animate-pulse"
      />
    </div>
  );
}
