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
  return { ...editing, local_mount_root: nextRoot };
}

export interface MappingStrmPreview {
  effectiveMountRoot: string;
  previewContent: string;
  hasDuplicateTrailingSegment: boolean;
  suggestedMountPath: string;
}

function normalizeMonitorPrefix(driveName: string, rawPath: string): string {
  const cleaned = rawPath
    .trim()
    .replace(/\\/g, '/')
    .replace(/^\/+|\/+$/g, '');
  const trimmedDrive = driveName.trim();
  if (!trimmedDrive) {
    return cleaned ? `/${cleaned}` : '/';
  }
  if (!cleaned) {
    return `/${trimmedDrive}`;
  }
  if (cleaned === trimmedDrive || cleaned.startsWith(`${trimmedDrive}/`)) {
    return `/${cleaned}`;
  }
  return `/${trimmedDrive}/${cleaned}`;
}

export function resolveMappingStrmPreview(
  editing: SyncTask,
  driveName: string,
  mapping: TaskFolderMapping
): MappingStrmPreview {
  const explicitMount = (mapping.local_mount_path ?? '').trim();
  const baseRoot = (editing.local_mount_root ?? '').trim();
  const trimmedBase = baseRoot.replace(/[/\\]+$/, '');
  const mappingsCount = Array.isArray(editing.folder_mappings) ? editing.folder_mappings.length : 0;

  let effectiveMountRoot = '';
  let relUnderDrive = '';

  if (explicitMount) {
    effectiveMountRoot = explicitMount;
  } else if (mappingsCount === 0 || !baseRoot) {
    effectiveMountRoot = baseRoot;
  } else {
    const prefix = normalizeMonitorPrefix(driveName, mapping.cloud_path ?? '');
    const trimmedDrive = driveName.trim();
    const driveRoot = trimmedDrive ? `/${trimmedDrive}` : '';
    if (driveRoot && prefix === driveRoot) {
      relUnderDrive = '';
    } else if (driveRoot && prefix.startsWith(`${driveRoot}/`)) {
      relUnderDrive = prefix.slice(driveRoot.length + 1);
    } else {
      relUnderDrive = prefix.replace(/^\/+|\/+$/g, '');
    }
    if (!relUnderDrive) {
      effectiveMountRoot = baseRoot;
    } else if (trimmedBase.includes('\\')) {
      effectiveMountRoot = `${trimmedBase}\\${relUnderDrive.replace(/\//g, '\\')}`;
    } else {
      effectiveMountRoot = `${trimmedBase}/${relUnderDrive}`;
    }
  }

  const normalizedRoot = effectiveMountRoot.replace(/[/\\]+$/, '');
  const previewContent = normalizedRoot
    ? normalizedRoot.includes('\\')
      ? `${normalizedRoot}\\示例剧集\\S01E01.mkv`
      : `${normalizedRoot}/示例剧集/S01E01.mkv`
    : '';

  let hasDuplicateTrailingSegment = false;
  if (!explicitMount && trimmedBase && relUnderDrive) {
    const baseParts = trimmedBase.replace(/\\/g, '/').split('/').filter(Boolean);
    const relParts = relUnderDrive.split('/').filter(Boolean);
    const baseTail = baseParts[baseParts.length - 1]?.toLowerCase() ?? '';
    const relTail = relParts[relParts.length - 1]?.toLowerCase() ?? '';
    if (baseTail && relTail && baseTail === relTail) {
      hasDuplicateTrailingSegment = true;
    }
  }

  return {
    effectiveMountRoot,
    previewContent,
    hasDuplicateTrailingSegment,
    suggestedMountPath: baseRoot,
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
