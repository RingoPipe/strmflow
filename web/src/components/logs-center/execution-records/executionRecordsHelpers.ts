import type { SyncExecutionStats } from '../../../types/tasks';

export interface ActivityPulseBucket {
  count: number;
  hasError: boolean;
}

export interface HistoryFilterOptions {
  taskNames: string[];
  availableModes: string[];
}

export function extractHistoryFilterOptions(
  history: [string, SyncExecutionStats][]
): HistoryFilterOptions {
  return {
    taskNames: Array.from(new Set(history.map(([, s]) => s.task_name).filter(Boolean))),
    availableModes: Array.from(new Set(history.map(([, s]) => s.mode).filter(Boolean))),
  };
}

function safeCount(value: number | undefined): number {
  return typeof value === 'number' && Number.isFinite(value) && value > 0 ? value : 0;
}

export function buildActivityBuckets(
  history: [string, SyncExecutionStats][],
  slots = 16
): ActivityPulseBucket[] {
  const safeSlots = Number.isFinite(slots) && slots > 0 ? Math.floor(slots) : 0;
  if (safeSlots === 0) return [];
  const recent = history.slice(0, safeSlots).reverse();
  return Array.from({ length: safeSlots }, (_, idx) => {
    const entry = recent[idx - (safeSlots - recent.length)];
    if (!entry) return { count: 0, hasError: false };
    const [, st] = entry;
    const errorCount = st.errors?.length ?? 0;
    return {
      count:
        safeCount(st.strm_created) +
        safeCount(st.strm_updated) +
        safeCount(st.strm_deleted) +
        errorCount,
      hasError: errorCount > 0,
    };
  });
}
