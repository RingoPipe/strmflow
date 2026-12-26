import { isOpenListDrive, parseOpenListConfig, type DriveRecord } from '../../../types/drives';
import type { SyncTask, TaskFolderMapping } from '../../../types/tasks';

export function createEmptyFolderMapping(): TaskFolderMapping {
  return {
    cloud_path: '',
    cloud_folder_id: '',
    strm_sub_dir: '',
    local_mount_path: '',
  };
}

export function updateLocalMountRoot(editing: SyncTask, nextRoot: string): SyncTask {
  const prevRoot = (editing.local_mount_root ?? '').trim();
  const existingMappings = Array.isArray(editing.folder_mappings) ? editing.folder_mappings : [];
  const hasMatchingOverride =
    prevRoot.length > 0 &&
    existingMappings.some((m) => (m?.local_mount_path ?? '').trim() === prevRoot);
  if (!hasMatchingOverride) {
    return { ...editing, local_mount_root: nextRoot };
  }
  const nextMappings = existingMappings.map((m) =>
    (m?.local_mount_path ?? '').trim() === prevRoot ? { ...m, local_mount_path: '' } : m
  );
  return {
    ...editing,
    local_mount_root: nextRoot,
    folder_mappings: nextMappings,
  };
}

export function switchTaskDrive(
  editing: SyncTask,
  driveId: string,
  selectedDrive?: DriveRecord
): SyncTask {
  const base: SyncTask = {
    ...editing,
    drive_id: driveId,
    folder_mappings: [],
    cloud_monitor_path: '/',
    cloud_monitor_folder_id: '',
  };
  if (selectedDrive && isOpenListDrive(selectedDrive)) {
    const cfg = parseOpenListConfig(selectedDrive.provider_config_json);
    return {
      ...base,
      poll_interval_seconds: 0,
      realtime_webhook_enabled: false,
      strm_mode: 'cloud',
      cloud_link_type: 'alist',
      cloud_base_url: (editing.cloud_base_url ?? '').trim() ? editing.cloud_base_url : cfg.host,
    };
  }
  return base;
}

export function updateFolderMappingAt(
  mappings: TaskFolderMapping[],
  idx: number,
  patch: Partial<TaskFolderMapping>
): TaskFolderMapping[] {
  if (idx < 0 || idx >= mappings.length) return mappings;
  const list = [...mappings];
  list[idx] = { ...list[idx], ...patch };
  return list;
}

export function removeFolderMappingAt(
  mappings: TaskFolderMapping[],
  idx: number
): TaskFolderMapping[] {
  return mappings.filter((_, i) => i !== idx);
}
