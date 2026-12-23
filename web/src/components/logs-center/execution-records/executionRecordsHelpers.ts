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

export function buildActivityBuckets(
  history: [string, SyncExecutionStats][],
  slots = 16
): ActivityPulseBucket[] {
  const recent = history.slice(0, slots).reverse();
  return Array.from({ length: slots }, (_, idx) => {
    const entry = recent[idx - (slots - recent.length)];
    if (!entry) return { count: 0, hasError: false };
    const [, st] = entry;
    return {
      count: st.strm_created + st.strm_updated + st.strm_deleted + (st.errors?.length ?? 0),
      hasError: (st.errors?.length ?? 0) > 0,
    };
  });
}
