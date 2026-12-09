import type { DashboardMediaResp, MediaActivityRecord, SyncExecutionStats } from '../../types';
import type { DisplayLogEvent } from '../../stores/sseLogStore';
import type { ExecutionSummaryStats, MediaKindFilter } from './logsCenterTypes';

export function hasEffectiveChanges(st: SyncExecutionStats): boolean {
  return (
    st.strm_created > 0 ||
    st.strm_updated > 0 ||
    st.strm_deleted > 0 ||
    st.folders_fast_deleted > 0 ||
    st.meta_downloaded > 0 ||
    st.meta_uploaded > 0 ||
    st.meta_deleted_or_gc > 0 ||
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

export function formatPlainLogLine(log: DisplayLogEvent): string {
  return `${log.formattedTime} [${log.level}] [${log.scope}] ${log.message}`;
}

export function logLevelBadgeClass(level: string): string {
  switch (level.toUpperCase()) {
    case 'ERROR':
      return 'bg-rose-500/15 text-rose-400';
    case 'WARN':
      return 'bg-amber-500/15 text-amber-400';
    case 'SUCCESS':
      return 'bg-emerald-500/15 text-emerald-400';
    default:
      return 'bg-sky-500/15 text-sky-400';
  }
}

export function buildLogExportFilename(now: Date = new Date()): string {
  const pad = (n: number) => String(n).padStart(2, '0');
  const stamp = `${now.getFullYear()}${pad(now.getMonth() + 1)}${pad(now.getDate())}-${pad(
    now.getHours()
  )}${pad(now.getMinutes())}${pad(now.getSeconds())}`;
  return `strmflow-logs-${stamp}.log`;
}

export function filterLiveLogs(
  logs: DisplayLogEvent[],
  level: string,
  keyword: string,
  newestFirst: boolean
): DisplayLogEvent[] {
  const q = keyword.trim().toLowerCase();
  const arr = logs.filter((l) => {
    if (level !== 'ALL' && l.level.toUpperCase() !== level) return false;
    if (q && !l.message.toLowerCase().includes(q) && !l.scope.toLowerCase().includes(q)) {
      return false;
    }
    return true;
  });
  return newestFirst ? [...arr].reverse() : arr;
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

export function computeExecutionSummary(
  history: [string, SyncExecutionStats][],
  effectiveHistory: [string, SyncExecutionStats][]
): ExecutionSummaryStats {
  let created = 0;
  let updated = 0;
  let deleted = 0;
  let gc = 0;
  for (const [, st] of effectiveHistory) {
    created += st.strm_created;
    updated += st.strm_updated;
    deleted += st.strm_deleted;
    gc += st.meta_deleted_or_gc;
  }
  return {
    effectiveCount: effectiveHistory.length,
    hiddenEmptyCount: history.length - effectiveHistory.length,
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
  merged.sort((a, b) => b.id - a.id);
  return merged.filter((r) => {
    const isAdd = r.action === 'added' || r.action === 'updated';
    if (mediaKindFilter === 'added' && !isAdd) return false;
    if (mediaKindFilter === 'deleted' && isAdd) return false;
    if (mediaSearch.trim()) {
      const q = mediaSearch.toLowerCase();
      const hay = `${r.media_title} ${r.file_name} ${r.task_name} ${r.episode_label}`.toLowerCase();
      if (!hay.includes(q)) return false;
    }
    return true;
  });
}
