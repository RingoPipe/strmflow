import type { DashboardMediaResp, MediaActivityRecord, SyncExecutionStats } from '../../types';
import type { DisplayLogEvent } from '../../stores/sseLogStore';
import type { ExecutionSummaryStats, MediaKindFilter } from './logsCenterTypes';

const NEUTRAL_MODE_CLS = 'bg-surface-subtle text-ink-secondary border-border-default';

export const EXECUTION_MODE_BADGE_MAP: Record<string, { label: string; cls: string }> = {
  RealtimeWebhook: { label: 'GD 实时推送', cls: NEUTRAL_MODE_CLS },
  realtime_webhook: { label: 'GD 实时推送', cls: NEUTRAL_MODE_CLS },
  ScheduledIncremental: { label: '定时增量', cls: NEUTRAL_MODE_CLS },
  WebhookFallbackPoll: { label: '兜底轮询', cls: NEUTRAL_MODE_CLS },
  ManualIncremental: { label: '手动增量', cls: NEUTRAL_MODE_CLS },
  TaskIncremental: { label: '任务增量', cls: NEUTRAL_MODE_CLS },
  QuickActionSyncAll: { label: '快捷增量', cls: NEUTRAL_MODE_CLS },
  WorkflowIncremental: { label: '工作流增量', cls: NEUTRAL_MODE_CLS },
  PreTreeSyncCatchup: { label: '树同步前追平', cls: NEUTRAL_MODE_CLS },
  DedupeCatchup: { label: '去重后追平', cls: NEUTRAL_MODE_CLS },
  incremental_api: { label: '增量同步', cls: NEUTRAL_MODE_CLS },
  incremental: { label: '增量同步', cls: NEUTRAL_MODE_CLS },
  Incremental: { label: '增量同步', cls: NEUTRAL_MODE_CLS },
  full_tree: { label: '目录树全量', cls: NEUTRAL_MODE_CLS },
  FullTreeSync: { label: '目录树全量', cls: NEUTRAL_MODE_CLS },
  full_local: { label: '本地全量', cls: NEUTRAL_MODE_CLS },
  TreeRebuildReconcile: { label: '重建目录树对齐', cls: NEUTRAL_MODE_CLS },
  delete_approved: { label: '熔断放行', cls: NEUTRAL_MODE_CLS },
  oversized_meta_approved: { label: '超大元数据放行', cls: NEUTRAL_MODE_CLS },
  FileManagerSaveContent: {
    label: '文件管理保存',
    cls: 'bg-teal-50 dark:bg-teal-950/60 text-teal-700 dark:text-teal-400 border-teal-200/70 dark:border-teal-900',
  },
  FileManagerRename: {
    label: '文件管理重命名',
    cls: 'bg-teal-50 dark:bg-teal-950/60 text-teal-700 dark:text-teal-400 border-teal-200/70 dark:border-teal-900',
  },
  FileManagerBatchRename: {
    label: '文件管理批量重命名',
    cls: 'bg-teal-50 dark:bg-teal-950/60 text-teal-700 dark:text-teal-400 border-teal-200/70 dark:border-teal-900',
  },
  FileManagerUpload: {
    label: '文件管理上传',
    cls: 'bg-teal-50 dark:bg-teal-950/60 text-teal-700 dark:text-teal-400 border-teal-200/70 dark:border-teal-900',
  },
  FileManagerMkdir: {
    label: '文件管理建目录',
    cls: 'bg-teal-50 dark:bg-teal-950/60 text-teal-700 dark:text-teal-400 border-teal-200/70 dark:border-teal-900',
  },
  FileManagerDelete: {
    label: '文件管理删除',
    cls: 'bg-rose-50 dark:bg-rose-950/60 text-rose-700 dark:text-rose-400 border-rose-200/70 dark:border-rose-900',
  },
  FileManagerMove: {
    label: '文件管理移动',
    cls: 'bg-teal-50 dark:bg-teal-950/60 text-teal-700 dark:text-teal-400 border-teal-200/70 dark:border-teal-900',
  },
  FileManagerTransfer: {
    label: '文件管理传输',
    cls: 'bg-teal-50 dark:bg-teal-950/60 text-teal-700 dark:text-teal-400 border-teal-200/70 dark:border-teal-900',
  },
  FileManagerMoveDelete: {
    label: '文件管理移出清理',
    cls: 'bg-rose-50 dark:bg-rose-950/60 text-rose-700 dark:text-rose-400 border-rose-200/70 dark:border-rose-900',
  },
};

export const EXECUTION_MODE_FILTER_OPTIONS: { value: string; label: string }[] = [
  { value: 'RealtimeWebhook', label: 'GD 实时推送' },
  { value: 'ScheduledIncremental', label: '定时增量' },
  { value: 'WebhookFallbackPoll', label: '兜底轮询' },
  { value: 'ManualIncremental', label: '手动增量' },
  { value: 'TaskIncremental', label: '任务增量' },
  { value: 'QuickActionSyncAll', label: '快捷增量' },
  { value: 'WorkflowIncremental', label: '工作流增量' },
  { value: 'PreTreeSyncCatchup', label: '树同步前追平' },
  { value: 'DedupeCatchup', label: '去重后追平' },
  { value: 'incremental_api', label: '增量同步' },
  { value: 'full_tree', label: '目录树全量' },
  { value: 'full_local', label: '本地全量' },
  { value: 'TreeRebuildReconcile', label: '重建目录树对齐' },
  { value: 'delete_approved', label: '熔断放行' },
  { value: 'oversized_meta_approved', label: '超大元数据放行' },
  { value: 'FileManagerSaveContent', label: '文件管理保存' },
  { value: 'FileManagerRename', label: '文件管理重命名' },
  { value: 'FileManagerBatchRename', label: '文件管理批量重命名' },
  { value: 'FileManagerUpload', label: '文件管理上传' },
  { value: 'FileManagerMkdir', label: '文件管理建目录' },
  { value: 'FileManagerDelete', label: '文件管理删除' },
  { value: 'FileManagerMove', label: '文件管理移动' },
  { value: 'FileManagerTransfer', label: '文件管理传输' },
  { value: 'FileManagerMoveDelete', label: '文件管理移出清理' },
];

export function getExecutionModeLabel(mode: string): string {
  return EXECUTION_MODE_BADGE_MAP[mode]?.label ?? mode;
}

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

export function formatPlainLogLine(log: DisplayLogEvent): string {
  return `${log.formattedTime} [${log.level}] [${log.scope}] ${log.message}`;
}

export function logLevelBadgeClass(level: string): string {
  switch (level.toUpperCase()) {
    case 'ERROR':
      return 'bg-rose-500/12 text-rose-700 dark:bg-rose-400/15 dark:text-rose-300';
    case 'WARN':
    case 'WARNING':
      return 'bg-amber-500/14 text-amber-800 dark:bg-amber-400/15 dark:text-amber-300';
    case 'SUCCESS':
      return 'bg-emerald-500/12 text-emerald-700 dark:bg-emerald-400/15 dark:text-emerald-300';
    case 'DEBUG':
      return 'bg-slate-500/12 text-slate-600 dark:bg-zinc-400/15 dark:text-zinc-300';
    case 'TRACE':
      return 'bg-slate-400/12 text-slate-600 dark:bg-zinc-500/15 dark:text-zinc-300';
    default:
      return 'bg-teal-500/12 text-teal-700 dark:bg-teal-400/15 dark:text-teal-300';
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
    const normalized = l.level.toUpperCase();
    if (level !== 'ALL') {
      if (level === 'WARN') {
        if (normalized !== 'WARN' && normalized !== 'WARNING') return false;
      } else if (normalized !== level) {
        return false;
      }
    }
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
