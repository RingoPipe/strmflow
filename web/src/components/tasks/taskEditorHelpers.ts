import type { SyncTriggerMode } from '../../types/config';
import type {
  DuplicateStrmPolicy,
  SyncExecutionStats,
  SyncTask,
  TaskFolderMapping,
} from '../../types/tasks';
import { getEffectiveMappings } from './taskFormHelpers';

export type TaskStatusFilter = 'all' | 'on' | 'off';

export function applyMappingsToTask(task: SyncTask, mappings: TaskFolderMapping[]): SyncTask {
  return {
    ...task,
    folder_mappings: mappings,
    cloud_monitor_path: mappings[0]?.cloud_path || '/',
    cloud_monitor_folder_id: mappings[0]?.cloud_folder_id || '',
  };
}

export function mergePickedDirs(task: SyncTask, picked: TaskFolderMapping[]): TaskFolderMapping[] {
  const current = getEffectiveMappings(task).filter((m) => m.cloud_path && m.cloud_path !== '/');
  const existingPaths = new Set(current.map((m) => m.cloud_path));
  const merged = [...current];
  for (const item of picked) {
    const cloudPath = item?.cloud_path;
    if (!cloudPath || existingPaths.has(cloudPath)) continue;
    existingPaths.add(cloudPath);
    merged.push(item);
  }
  return merged;
}

export function cloneTaskAsDraft(task: SyncTask): SyncTask {
  const cloned = structuredClone(task);
  cloned.id = '';
  cloned.name = `${task.name}_copy`;
  return cloned;
}

export function filterTasks(
  tasks: SyncTask[],
  filters: {
    kw: string;
    statusFilter: TaskStatusFilter;
    driveFilter: string;
  }
): SyncTask[] {
  const { kw, statusFilter, driveFilter } = filters;
  const trimmedKw = kw.trim().toLowerCase();
  return tasks.filter((t) => {
    if (statusFilter === 'on' && !t.enabled) return false;
    if (statusFilter === 'off' && t.enabled) return false;
    if (driveFilter && t.drive_id !== driveFilter) return false;
    if (
      trimmedKw &&
      !(t.name ?? '').toLowerCase().includes(trimmedKw) &&
      !(t.strm_output_dir ?? '').toLowerCase().includes(trimmedKw)
    ) {
      return false;
    }
    return true;
  });
}

export function formatTaskRunLabel(
  mode: SyncTriggerMode,
  dryRun: boolean,
  duplicatePolicy: DuplicateStrmPolicy
): string {
  const modeName =
    mode === 'full_local'
      ? '本地挂载扫描'
      : mode === 'incremental_api'
        ? '增量同步'
        : duplicatePolicy === 'force_generate'
          ? '树同步（强制生成重名项）'
          : '按目录树同步';
  return dryRun ? `演练 · ${modeName}` : modeName;
}

function safeNonNegativeCount(value: unknown): number {
  return typeof value === 'number' && Number.isFinite(value) && value > 0 ? value : 0;
}

export function formatTaskRunCompletionToast(
  taskName: string,
  rep: SyncExecutionStats
): { type: 'info' | 'success'; message: string } {
  const skipParts: string[] = [];
  const dupSkipped = safeNonNegativeCount(rep.duplicate_conflicts_skipped);
  const metaSkipped = safeNonNegativeCount(rep.meta_oversize_skipped);
  if (dupSkipped > 0) {
    skipParts.push(`跳过重名冲突 ${dupSkipped}`);
  }
  if (metaSkipped > 0) {
    skipParts.push(`跳过超大元数据 ${metaSkipped}`);
  }
  const skipSuffix = skipParts.length > 0 ? `，${skipParts.join('，')}` : '';
  const created = safeNonNegativeCount(rep.strm_created);
  const deleted = safeNonNegativeCount(rep.strm_deleted);
  const durationMs = safeNonNegativeCount(rep.duration_ms);
  return {
    type: skipParts.length > 0 ? 'info' : 'success',
    message: `${taskName}: +${created} / -${deleted}${skipSuffix} (${durationMs}ms)`,
  };
}
