import type { CloudStatusRule } from '../../types/config';
import type { SyncTask } from '../../types/tasks';
import { type TaskEditTab, getEffectiveMappings } from './taskFormHelpers';

export type TaskFieldErrors = Partial<
  Record<
    | 'name'
    | 'strm_output_dir'
    | 'mount_check_group_id'
    | 'folder_mappings'
    | 'strm_mode'
    | 'cloud_base_url',
    string
  >
>;

export const TASK_FIELD_TAB_MAP: Record<keyof TaskFieldErrors, TaskEditTab> = {
  name: 'dirs',
  strm_output_dir: 'dirs',
  mount_check_group_id: 'dirs',
  folder_mappings: 'dirs',
  strm_mode: 'strm',
  cloud_base_url: 'strm',
};

export function getMissingMountCheckError(
  mountCheckGroupId: string | undefined,
  mountChecks: CloudStatusRule[]
): string | undefined {
  const groupId = (mountCheckGroupId || '').trim();
  if (!groupId) return undefined;
  const exists = mountChecks.some((rule) => rule.id.trim() === groupId);
  if (exists) return undefined;
  return `关联的掉盘检测规则（${groupId}）已不存在，请重新选择有效检测组或改为「不启用」`;
}

export function getInitialTaskFieldErrors(
  task: SyncTask,
  mountChecks: CloudStatusRule[]
): TaskFieldErrors {
  const missingMountErr = getMissingMountCheckError(task.mount_check_group_id, mountChecks);
  return missingMountErr ? { mount_check_group_id: missingMountErr } : {};
}

export function validateTaskFields(
  task: SyncTask,
  mountChecks: CloudStatusRule[]
): TaskFieldErrors {
  const errors: TaskFieldErrors = {};
  if (!task.name.trim()) {
    errors.name = '请填写任务名称';
  }
  if (!task.strm_output_dir.trim()) {
    errors.strm_output_dir = '请填写 STRM 输出根目录';
  }
  const missingMountErr = getMissingMountCheckError(task.mount_check_group_id, mountChecks);
  if (missingMountErr) {
    errors.mount_check_group_id = missingMountErr;
  }
  const mappings = getEffectiveMappings(task);
  if (!mappings.some((m) => m.cloud_path.trim())) {
    errors.folder_mappings = '请至少填写一条监控目录路径';
  }
  if (!task.strm_mode) {
    errors.strm_mode = '请选择内容生成模式';
  }
  if (task.strm_mode === 'cloud' && !task.cloud_base_url.trim()) {
    errors.cloud_base_url = '远程直链模式下请填写服务地址 (Base URL)';
  }
  return errors;
}

export function reconcileTaskFieldErrors(
  curr: TaskFieldErrors,
  prev: SyncTask,
  next: SyncTask,
  mountChecks: CloudStatusRule[]
): TaskFieldErrors {
  const nextErrors: TaskFieldErrors = { ...curr };
  let changed = false;
  if (nextErrors.name && prev.name !== next.name) {
    delete nextErrors.name;
    changed = true;
  }
  if (nextErrors.strm_output_dir && prev.strm_output_dir !== next.strm_output_dir) {
    delete nextErrors.strm_output_dir;
    changed = true;
  }
  if (prev.mount_check_group_id !== next.mount_check_group_id) {
    const missingMountErr = getMissingMountCheckError(next.mount_check_group_id, mountChecks);
    if (missingMountErr !== nextErrors.mount_check_group_id) {
      if (missingMountErr) {
        nextErrors.mount_check_group_id = missingMountErr;
      } else {
        delete nextErrors.mount_check_group_id;
      }
      changed = true;
    }
  }
  if (
    nextErrors.folder_mappings &&
    (prev.folder_mappings !== next.folder_mappings ||
      prev.cloud_monitor_path !== next.cloud_monitor_path)
  ) {
    delete nextErrors.folder_mappings;
    changed = true;
  }
  if (nextErrors.strm_mode && prev.strm_mode !== next.strm_mode) {
    delete nextErrors.strm_mode;
    changed = true;
  }
  if (
    nextErrors.cloud_base_url &&
    (prev.cloud_base_url !== next.cloud_base_url || next.strm_mode !== 'cloud')
  ) {
    delete nextErrors.cloud_base_url;
    changed = true;
  }
  return changed ? nextErrors : curr;
}

export function getValidationToastMessage(
  errors: TaskFieldErrors,
  firstErrorKey: keyof TaskFieldErrors
): string {
  if (errors.name || errors.strm_output_dir) {
    return '请填写任务名称与输出根目录';
  }
  return errors[firstErrorKey] ?? '请检查必填项';
}
