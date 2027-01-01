import type { CloudStatusRule } from '../../types/config';
import type { SyncTask } from '../../types/tasks';
import { type TaskEditTab, getEffectiveMappings } from './taskFormHelpers';

export type TaskFieldErrors = Partial<
  Record<
    | 'name'
    | 'strm_output_dir'
    | 'local_mount_root'
    | 'mount_check_group_id'
    | 'folder_mappings'
    | 'poll_interval_seconds'
    | 'full_sync_interval_hours'
    | 'strm_mode'
    | 'cloud_base_url'
    | 'min_video_size_mb'
    | 'max_delete_count'
    | 'max_delete_ratio',
    string
  >
>;

export const TASK_FIELD_TAB_MAP: Record<keyof TaskFieldErrors, TaskEditTab> = {
  name: 'dirs',
  strm_output_dir: 'dirs',
  local_mount_root: 'dirs',
  mount_check_group_id: 'dirs',
  folder_mappings: 'dirs',
  poll_interval_seconds: 'schedule',
  full_sync_interval_hours: 'schedule',
  strm_mode: 'strm',
  cloud_base_url: 'strm',
  min_video_size_mb: 'filter',
  max_delete_count: 'clean',
  max_delete_ratio: 'clean',
};

const MAX_DELETE_COUNT_UPPER = 1_000_000;

function hasControlChar(value: string): boolean {
  for (let i = 0; i < value.length; i += 1) {
    const code = value.charCodeAt(i);
    if (code <= 0x1f || (code >= 0x7f && code <= 0x9f)) {
      return true;
    }
  }
  return false;
}

function hasNullByte(value: string): boolean {
  return value.includes('\0');
}

function normalizeComparablePath(raw: string): string {
  const collapsed = raw.trim().replace(/\\/g, '/').replace(/\/+/g, '/');
  if (!collapsed) return '';
  const trimmed = collapsed.length > 1 ? collapsed.replace(/\/+$/, '') : collapsed;
  return /^[a-zA-Z]:/.test(trimmed) ? trimmed.toLowerCase() : trimmed;
}

function pathsOverlapOrContain(aRaw: string, bRaw: string): boolean {
  const a = normalizeComparablePath(aRaw);
  const b = normalizeComparablePath(bRaw);
  if (!a || !b) return false;
  if (a === b) return true;
  const isParent = (parent: string, child: string) =>
    parent === '/' ? child.startsWith('/') : child.startsWith(`${parent}/`);
  return isParent(a, b) || isParent(b, a);
}

function isAbsoluteSubDir(sub: string): boolean {
  return sub.startsWith('/') || sub.startsWith('\\') || /^[a-zA-Z]:/.test(sub);
}

export function getMissingMountCheckError(
  mountCheckGroupId: string | undefined,
  mountChecks: CloudStatusRule[]
): string | undefined {
  const groupId = (mountCheckGroupId || '').trim();
  if (!groupId) return undefined;
  const rules = Array.isArray(mountChecks) ? mountChecks : [];
  const exists = rules.some((rule) => (rule?.id || '').trim() === groupId);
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
  const taskName = (task.name ?? '').trim();
  const outputDir = (task.strm_output_dir ?? '').trim();
  if (!taskName) {
    errors.name = '请填写任务名称';
  }
  if (!outputDir) {
    errors.strm_output_dir = '请填写 STRM 输出根目录';
  } else if (hasNullByte(outputDir)) {
    errors.strm_output_dir = 'STRM 输出根目录不能包含非法空字符';
  }
  const missingMountErr = getMissingMountCheckError(task.mount_check_group_id, mountChecks);
  if (missingMountErr) {
    errors.mount_check_group_id = missingMountErr;
  }
  const mappings = getEffectiveMappings(task);
  if (!mappings.some((m) => (m?.cloud_path ?? '').trim())) {
    errors.folder_mappings = '请至少填写一条监控目录路径';
  } else if (
    mappings.some(
      (m) =>
        hasNullByte(m?.cloud_path ?? '') ||
        hasNullByte(m?.strm_sub_dir ?? '') ||
        hasNullByte(m?.local_mount_path ?? '')
    )
  ) {
    errors.folder_mappings = '目录映射路径不能包含非法空字符';
  }
  if (
    !Number.isFinite(task.poll_interval_seconds) ||
    !Number.isInteger(task.poll_interval_seconds) ||
    task.poll_interval_seconds < 0
  ) {
    errors.poll_interval_seconds = '增量轮询间隔须为大于等于 0 的整数';
  }
  if (
    !Number.isFinite(task.full_sync_interval_hours) ||
    !Number.isInteger(task.full_sync_interval_hours) ||
    task.full_sync_interval_hours < 0
  ) {
    errors.full_sync_interval_hours = '定期全量对账间隔须为大于等于 0 的整数';
  }
  if (!task.strm_mode) {
    errors.strm_mode = '请选择内容生成模式';
  }
  const mountRoot = (task.local_mount_root ?? '').trim();
  if (task.strm_mode === 'local') {
    const missingMount =
      mappings.length > 0
        ? mappings.some((m) => !(m?.local_mount_path ?? '').trim() && !mountRoot)
        : !mountRoot;
    if (missingMount) {
      errors.local_mount_root =
        '本地路径模式下请填写本地挂载根目录，或在目录映射中填写独立挂载路径';
    }
  }
  if (!errors.strm_output_dir && outputDir) {
    const outputRoots: string[] = [outputDir];
    for (const m of mappings) {
      const sub = (m?.strm_sub_dir ?? '').trim();
      if (!sub) continue;
      if (isAbsoluteSubDir(sub)) {
        outputRoots.push(sub);
      } else {
        outputRoots.push(`${outputDir.replace(/[/\\]+$/, '')}/${sub.replace(/^[/\\]+/, '')}`);
      }
    }
    const mountRoots: string[] = [];
    if (mountRoot) mountRoots.push(mountRoot);
    for (const m of mappings) {
      const mp = (m?.local_mount_path ?? '').trim();
      if (mp) mountRoots.push(mp);
    }
    for (const outPath of outputRoots) {
      if (mountRoots.some((mntPath) => pathsOverlapOrContain(outPath, mntPath))) {
        errors.strm_output_dir =
          'STRM 输出目录不能与本地挂载目录重合或互相包含，否则会导致 .strm 写入网盘挂载盘并误上传至云端';
        break;
      }
    }
  }
  if (task.strm_mode === 'cloud') {
    const rawBaseUrl = task.cloud_base_url ?? '';
    if (!rawBaseUrl.trim()) {
      errors.cloud_base_url = '远程直链模式下请填写服务地址 (Base URL)';
    } else if (hasControlChar(rawBaseUrl)) {
      errors.cloud_base_url = '服务地址 (Base URL) 不能包含非法控制字符';
    }
  }
  if (!Number.isFinite(task.min_video_size_mb) || task.min_video_size_mb < 0) {
    errors.min_video_size_mb = '最小文件体积不能小于 0';
  }
  if (task.circuit_breaker_enabled) {
    if (
      !Number.isFinite(task.max_delete_count) ||
      !Number.isInteger(task.max_delete_count) ||
      task.max_delete_count < 0 ||
      task.max_delete_count > MAX_DELETE_COUNT_UPPER
    ) {
      errors.max_delete_count = '单次删除数量上限须为 0 ~ 1000000 之间的整数';
    }
    if (
      !Number.isFinite(task.max_delete_ratio) ||
      task.max_delete_ratio < 0 ||
      task.max_delete_ratio > 1
    ) {
      errors.max_delete_ratio = '单次删除比例上限须在 0.0 ~ 1.0 之间';
    }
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
  if (
    nextErrors.strm_output_dir &&
    (prev.strm_output_dir !== next.strm_output_dir ||
      prev.local_mount_root !== next.local_mount_root ||
      prev.folder_mappings !== next.folder_mappings)
  ) {
    delete nextErrors.strm_output_dir;
    changed = true;
  }
  if (
    nextErrors.local_mount_root &&
    (prev.local_mount_root !== next.local_mount_root ||
      prev.folder_mappings !== next.folder_mappings ||
      prev.strm_mode !== next.strm_mode)
  ) {
    delete nextErrors.local_mount_root;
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
  if (
    nextErrors.poll_interval_seconds &&
    prev.poll_interval_seconds !== next.poll_interval_seconds
  ) {
    delete nextErrors.poll_interval_seconds;
    changed = true;
  }
  if (
    nextErrors.full_sync_interval_hours &&
    prev.full_sync_interval_hours !== next.full_sync_interval_hours
  ) {
    delete nextErrors.full_sync_interval_hours;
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
  if (nextErrors.min_video_size_mb && prev.min_video_size_mb !== next.min_video_size_mb) {
    delete nextErrors.min_video_size_mb;
    changed = true;
  }
  if (
    nextErrors.max_delete_count &&
    (prev.max_delete_count !== next.max_delete_count || !next.circuit_breaker_enabled)
  ) {
    delete nextErrors.max_delete_count;
    changed = true;
  }
  if (
    nextErrors.max_delete_ratio &&
    (prev.max_delete_ratio !== next.max_delete_ratio || !next.circuit_breaker_enabled)
  ) {
    delete nextErrors.max_delete_ratio;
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
