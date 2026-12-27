import type { DashboardMediaResp, MediaActivityRecord } from '../../../types/dashboard';
import type { SyncExecutionStats } from '../../../types/tasks';
import type { ExecutionSummaryStats, MediaKindFilter } from '../logsCenterTypes';

export function hasEffectiveChanges(st: SyncExecutionStats): boolean {
  return (
    st.strm_created > 0 ||
    st.strm_updated > 0 ||
    st.strm_deleted > 0 ||
    st.folders_fast_deleted > 0 ||
    st.meta_downloaded > 0 ||
    st.meta_uploaded > 0 ||
    st.meta_deleted_or_gc > 0 ||
    (st.meta_oversize_skipped ?? 0) > 0 ||
    st.duplicate_siblings_spared > 0 ||
    st.wash_upgrades_refreshed > 0 ||
    st.circuit_breaker_triggered ||
    (st.errors?.length ?? 0) > 0
  );
}

export function cleanActionPreview(act: string): string {
  return act
    .replace(/^\[[+-]STRM\]\s*/i, '')
    .replace(/^\[-目录\]\s*/i, '')
    .replace(/^\[同名保护\]\s*/i, '')
    .trim();
}

export function filterExecutionHistory(
  history: [string, SyncExecutionStats][],
  onlyEffective: boolean,
  taskFilter: string,
  modeFilter: string
): [string, SyncExecutionStats][] {
  return history.filter(([, st]) => {
    if (onlyEffective && !hasEffectiveChanges(st)) return false;
    if (taskFilter !== 'ALL' && st.task_name !== taskFilter) return false;
    if (modeFilter !== 'ALL' && st.mode !== modeFilter) return false;
    return true;
  });
}

function safeNonNegativeCount(value: number | undefined): number {
  return typeof value === 'number' && Number.isFinite(value) && value > 0 ? value : 0;
}

export function computeExecutionSummary(
  history: [string, SyncExecutionStats][],
  effectiveHistory: [string, SyncExecutionStats][]
): ExecutionSummaryStats {
  let created = 0;
  let updated = 0;
  let deleted = 0;
  let gc = 0;
  for (const [, st] of effectiveHistory) {
    created += safeNonNegativeCount(st.strm_created);
    updated += safeNonNegativeCount(st.strm_updated);
    deleted += safeNonNegativeCount(st.strm_deleted);
    gc += safeNonNegativeCount(st.meta_deleted_or_gc);
  }
  return {
    effectiveCount: effectiveHistory.length,
    hiddenEmptyCount: Math.max(0, history.length - effectiveHistory.length),
    created,
    updated,
    deleted,
    gc,
  };
}

export function filterMediaActivities(
  mediaData: DashboardMediaResp | null,
  mediaKindFilter: MediaKindFilter,
  mediaSearch: string
): MediaActivityRecord[] {
  const merged: MediaActivityRecord[] = [
    ...(mediaData?.recent_added ?? []),
    ...(mediaData?.recent_deleted ?? []),
  ];
  merged.sort((a, b) => {
    const aId = Number.isFinite(a.id) ? a.id : 0;
    const bId = Number.isFinite(b.id) ? b.id : 0;
    return bId - aId;
  });
  const q = (mediaSearch ?? '').trim().toLowerCase();
  return merged.filter((r) => {
    const isAdd = r.action === 'added' || r.action === 'updated';
    if (mediaKindFilter === 'added' && !isAdd) return false;
    if (mediaKindFilter === 'deleted' && isAdd) return false;
    if (q) {
      const hay = [r.media_title, r.file_name, r.task_name, r.episode_label]
        .filter((part): part is string => typeof part === 'string' && part.length > 0)
        .join(' ')
        .toLowerCase();
      if (!hay.includes(q)) return false;
    }
    return true;
  });
}
