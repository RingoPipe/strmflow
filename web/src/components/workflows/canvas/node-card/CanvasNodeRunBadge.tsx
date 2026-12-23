import { Check, X } from 'lucide-react';
import type { WorkflowNodeRun } from '../../../../types/workflows';

interface CanvasNodeRunBadgeProps {
  run: WorkflowNodeRun;
}

export function CanvasNodeRunBadge({ run }: CanvasNodeRunBadgeProps) {
  const badgeTone =
    run.status === 'success'
      ? 'bg-surface-success text-ink-success'
      : run.status === 'failed'
        ? 'bg-surface-danger text-ink-danger'
        : 'bg-surface-badge text-ink-badge';

  return (
    <span
      title={run.summary}
      className={`pointer-events-auto inline-flex items-center gap-0.5 shrink-0 rounded px-1 py-0.5 font-mono text-[10px] font-medium ${badgeTone}`}
    >
      {run.status === 'success' ? (
        <>
          <Check className="h-2.5 w-2.5 shrink-0" aria-hidden="true" />
          <span>{run.duration_ms}ms</span>
        </>
      ) : run.status === 'failed' ? (
        <>
          <X className="h-2.5 w-2.5 shrink-0" aria-hidden="true" />
          <span>失败</span>
        </>
      ) : (
        '跳过'
      )}
    </span>
  );
}
