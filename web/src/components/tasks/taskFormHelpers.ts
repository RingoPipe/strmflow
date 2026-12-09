import type {
  AccountPool,
  DriveRecord,
  GoogleAccount,
  SyncTask,
  TaskFolderMapping,
} from '../../types';

export type TaskEditTab = 'dirs' | 'schedule' | 'strm' | 'filter' | 'meta' | 'clean';

export function countWritableAccountsForDrive(
  drv: DriveRecord | undefined,
  pools: AccountPool[],
  accounts: GoogleAccount[]
): number {
  if (!drv) return 1;
  const boundPool = drv.pool_id ? pools.find((p) => p.id === drv.pool_id) : undefined;
  if (boundPool) {
    const writableInPool = boundPool.account_ids
      .map((id) => accounts.find((a) => a.id === id))
      .filter((a): a is GoogleAccount => Boolean(a && a.enabled && !a.read_only_lock)).length;
    if (writableInPool > 0) return writableInPool;
  }
  const primary = accounts.find((a) => a.id === drv.account_id);
  return primary && primary.enabled && !primary.read_only_lock ? 1 : 0;
}

export function previewStrmLine(task: SyncTask): string {
  const sample = 'Show/Season 1/S01E01.mkv';
  const m0 = task.folder_mappings?.[0];
  const cloudDir = m0?.cloud_path || task.cloud_monitor_path || '/';
  if (task.strm_mode === 'local') {
    const root = (m0?.local_mount_path || task.local_mount_root || '/mnt/rclone/gd').replace(
      /\/+$/,
      ''
    );
    return `${root}/${sample}`;
  }
  const base = (task.cloud_base_url || 'http://127.0.0.1:19798').replace(/\/+$/, '');
  const full = `${cloudDir === '/' ? '' : cloudDir.replace(/\/+$/, '')}/${sample}`;
  const enc = full
    .split('/')
    .map((s) => encodeURIComponent(s))
    .join('/');
  if (task.cloud_link_type === 'cd2') {
    return `${base}/static/${base.replace('://', '/')}/False/${encodeURIComponent(full)}`;
  }
  if (task.cloud_link_type === 'alist') {
    return `${base}/d${enc}${task.cloud_url_suffix}`;
  }
  return `${base}${enc}${task.cloud_url_suffix}`;
}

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
