import type { MetaDownloadSource } from '../../../types/config';
import type { SyncTask } from '../../../types/tasks';

export interface TaskMetaPreset {
  label: string;
  patch: Pick<SyncTask, 'download_missing_meta' | 'conflict_policy' | 'local_only_policy'>;
}

export const TASK_META_PRESETS: readonly TaskMetaPreset[] = [
  {
    label: '本地优先 (默认)',
    patch: {
      download_missing_meta: true,
      conflict_policy: 'keep_local',
      local_only_policy: 'keep_local',
    },
  },
  {
    label: '对齐网盘',
    patch: {
      download_missing_meta: true,
      conflict_policy: 'cloud_overwrite',
      local_only_policy: 'delete_local',
    },
  },
  {
    label: '双向回传',
    patch: {
      download_missing_meta: true,
      conflict_policy: 'local_upload',
      local_only_policy: 'upload_to_cloud',
    },
  },
  {
    label: '仅 STRM (不拉元数据)',
    patch: {
      download_missing_meta: false,
      conflict_policy: 'keep_local',
      local_only_policy: 'keep_local',
    },
  },
];

export function canDownloadTaskMeta(
  task: Pick<SyncTask, 'download_missing_meta' | 'conflict_policy'>
): boolean {
  return (
    task.download_missing_meta ||
    task.conflict_policy === 'cloud_overwrite' ||
    task.conflict_policy === 'newer_wins'
  );
}

export function applyMetaDownloadSourceChange(editing: SyncTask, value: string): SyncTask {
  if (value === 'off') {
    return { ...editing, download_missing_meta: false };
  }
  return {
    ...editing,
    download_missing_meta: true,
    meta_download_source: value as MetaDownloadSource,
  };
}

export function normalizeMaxMetaSizeMb(rawValue: string): number {
  const parsed = Number(rawValue);
  if (!Number.isFinite(parsed) || parsed <= 0) return 0;
  return parsed;
}
