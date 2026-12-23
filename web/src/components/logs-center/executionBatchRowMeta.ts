import type { SyncExecutionStats } from '../../types/tasks';
import { formatCompactTime } from '../../utils/format';
import {
  EXECUTION_MODE_FILTER_OPTIONS,
  cleanActionPreview,
  hasEffectiveChanges,
} from './logsCenterHelpers';

export interface ExecutionBatchRowMeta {
  time: ReturnType<typeof formatCompactTime>;
  hasAny: boolean;
  previewLine: string;
  extraCount: number;
}

export function buildExecutionBatchRowMeta(
  ts: string,
  stats: SyncExecutionStats
): ExecutionBatchRowMeta {
  return {
    time: formatCompactTime(ts),
    hasAny: hasEffectiveChanges(stats),
    previewLine: stats.sample_actions?.[0] ? cleanActionPreview(stats.sample_actions[0]) : '',
    extraCount: Math.max(0, stats.strm_created + stats.strm_updated + stats.strm_deleted - 1),
  };
}

export function getExtraExecutionModes(
  availableModes: string[] | undefined,
  filteredHistory: [string, SyncExecutionStats][]
): string[] {
  const modes = availableModes ?? filteredHistory.map(([, s]) => s.mode);
  return Array.from(
    new Set(
      modes.filter(
        (mode) => Boolean(mode) && !EXECUTION_MODE_FILTER_OPTIONS.some((opt) => opt.value === mode)
      )
    )
  );
}
