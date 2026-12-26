import { Loader2 } from 'lucide-react';
import { ProgressBar } from '../../ui/ProgressBar';

interface DrivePendingJobCardProps {
  driveName: string;
  label: string;
}

export function DrivePendingJobCard({ driveName, label }: DrivePendingJobCardProps) {
  return (
    <div
      role="status"
      aria-live="polite"
      className="rounded-md border border-border-default bg-surface-card p-2.5 space-y-1.5"
    >
      <div className="flex items-center justify-between gap-2 text-xs">
        <div className="flex items-center gap-1.5">
          <Loader2 className="h-3.5 w-3.5 animate-spin text-ink-success" aria-hidden="true" />
          <span className="font-semibold text-ink-primary">{driveName}</span>
          <span className="rounded border border-border-subtle bg-surface-subtle px-1.5 py-0.5 text-[10px] font-medium text-ink-secondary">
            {label}
          </span>
        </div>
        <span className="font-mono text-[11px] text-ink-muted">启动中...</span>
      </div>
      <ProgressBar
        label={`${driveName} ${label}进度`}
        value={null}
        valueText="启动中"
        tone="good"
        indeterminateClassName="h-full w-1/4 rounded-full bg-indicator-good animate-pulse"
      />
    </div>
  );
}
