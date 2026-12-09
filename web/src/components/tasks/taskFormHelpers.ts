import type { SyncTask, TaskFolderMapping } from '../../types';

export {
  countWritableAccountsForDrive,
  previewStrmLine,
} from '../../utils/taskHelpers';

export type TaskEditTab = 'dirs' | 'schedule' | 'strm' | 'filter' | 'meta' | 'clean';

export function getEffectiveMappings(t: SyncTask): TaskFolderMapping[] {
  if (t.folder_mappings && t.folder_mappings.length > 0) {
    return t.folder_mappings;
  }
  return [
    {
      cloud_path: t.cloud_monitor_path || '/',
      cloud_folder_id: t.cloud_monitor_folder_id || '',
      strm_sub_dir: '',
      local_mount_path: t.local_mount_root || '',
    },
  ];
}
