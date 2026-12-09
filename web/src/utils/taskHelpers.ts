import type {
  AccountPool,
  AppConfig,
  DriveRecord,
  GoogleAccount,
  SyncTask,
  TaskFolderMapping,
} from '../types';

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

export function createEmptyTask(
  config: AppConfig,
  driveId = '',
  presetMappings: TaskFolderMapping[] = []
): SyncTask {
  const defs = config.strm_defaults;
  const firstPath = presetMappings[0]?.cloud_path || '/';
  return {
    id: '',
    name:
      presetMappings.length === 1
        ? presetMappings[0].strm_sub_dir || '同步任务'
        : presetMappings.length > 1
        ? `多目录同步 (${presetMappings.length})`
        : '新建同步任务',
    enabled: true,
    drive_id: driveId,
    cloud_monitor_path: firstPath,
    cloud_monitor_folder_id: presetMappings[0]?.cloud_folder_id || '',
    local_mount_root: '',
    strm_output_dir: defs?.default_strm_output_root || './strm_output',
    folder_mappings: presetMappings,
    mount_check_group_id: '',
    realtime_webhook_enabled: true,
    poll_interval_seconds: 300,
    full_sync_interval_hours: 0,
    num_threads: 0, // 0 = 自动适配（按载体规模与项目数计算元数据下载流）
    meta_download_cap: 0,
    meta_upload_streams: 0, // 0 = 自动适配（按可写载体计算元数据上传流）
    meta_upload_cap: 0,
    strm_mode: defs?.default_strm_mode || 'cloud',
    cloud_link_type: defs?.default_cloud_link_type || 'cd2',
    cloud_base_url: defs?.default_cloud_base_url || 'http://127.0.0.1:19798',
    cloud_url_suffix: defs?.default_cloud_url_suffix || '',
    strm_strip_prefix: '',
    strm_exts:
      defs?.default_strm_exts ||
      '.mkv;.mp4;.avi;.ts;.m2ts;.iso;.mov;.wmv;.flv;.rmvb;.webm',
    min_video_size_mb: defs?.default_min_video_size_mb ?? 10,
    exclude_keywords: defs?.default_exclude_keywords ?? 'sample;预告;@eaDir',
    skip_bdmv_fragments: true,
    force_overwrite_strm: false,
    download_missing_meta: true,
    meta_download_source: 'drive_api',
    meta_exts:
      defs?.default_meta_exts ||
      '.nfo;.jpg;.jpeg;.png;.webp;.tbn;.svg;.ass;.srt;.ssa;.sup',
    conflict_policy: 'keep_local',
    local_only_policy: 'keep_local',
    upload_meta_whitelist:
      defs?.default_upload_whitelist || '.nfo;.jpg;.jpeg;.png;.svg;.ass;.srt;.sup',
    enable_paired_orphan_gc: true,
    protect_subtitles_on_delete: false,
    clean_empty_folders: true,
    direct_folder_delete_fastpath: true,
    circuit_breaker_enabled: true,
    max_delete_count: 200,
    max_delete_ratio: 0.15,
    last_run_at: null,
    last_status: '未运行',
  };
}
