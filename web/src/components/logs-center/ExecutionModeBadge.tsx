import { MetaTag } from '../ui/PrecisionPrimitives';
import { getExecutionModeLabel } from './logsCenterHelpers';

export function ExecutionModeBadge({ mode, dryRun }: { mode: string; dryRun?: boolean }) {
  const label = getExecutionModeLabel(mode);
  return (
    <span className="inline-flex items-center gap-1.5">
      <MetaTag>{label}</MetaTag>
      {dryRun && (
        <MetaTag className="border-border-warning bg-surface-warning text-ink-warning">
          演练
        </MetaTag>
      )}
    </span>
  );
}
