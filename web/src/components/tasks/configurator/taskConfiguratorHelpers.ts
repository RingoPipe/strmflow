import type { SyncTask } from '../../../types/tasks';
import type { UnderlineTabItem } from '../../ui/UnderlineTabs';
import { type TaskEditTab, getEffectiveMappings } from '../taskFormHelpers';
import type { TaskFieldErrors } from '../useTaskEditor';

export interface TaskConfiguratorTabErrors {
  hasDirsError: boolean;
  hasStrmError: boolean;
}

export function getTaskConfiguratorTitle(editing: SyncTask): string {
  return editing.id ? `编辑任务 - ${editing.name}` : '新建同步任务';
}

export function getTaskConfiguratorTabErrors(
  fieldErrors: TaskFieldErrors
): TaskConfiguratorTabErrors {
  const hasDirsError = Boolean(
    fieldErrors.name ||
    fieldErrors.strm_output_dir ||
    fieldErrors.local_mount_root ||
    fieldErrors.mount_check_group_id ||
    fieldErrors.folder_mappings
  );
  const hasStrmError = Boolean(fieldErrors.strm_mode || fieldErrors.cloud_base_url);
  return { hasDirsError, hasStrmError };
}

export function buildTaskConfiguratorTabs(
  editing: SyncTask,
  fieldErrors: TaskFieldErrors
): UnderlineTabItem<TaskEditTab>[] {
  const { hasDirsError, hasStrmError } = getTaskConfiguratorTabErrors(fieldErrors);
  const hasScheduleError = Boolean(
    fieldErrors.poll_interval_seconds || fieldErrors.full_sync_interval_hours
  );
  const hasFilterError = Boolean(fieldErrors.min_video_size_mb);
  const hasCleanError = Boolean(fieldErrors.max_delete_count || fieldErrors.max_delete_ratio);
  return [
    {
      key: 'dirs',
      label: '目录映射',
      count: getEffectiveMappings(editing).length,
      hasError: hasDirsError,
    },
    { key: 'schedule', label: '调度触发', hasError: hasScheduleError },
    { key: 'strm', label: 'STRM 规则', hasError: hasStrmError },
    { key: 'filter', label: '过滤条件', hasError: hasFilterError },
    { key: 'meta', label: '元数据同步' },
    { key: 'clean', label: '清理与保护', hasError: hasCleanError },
  ];
}
