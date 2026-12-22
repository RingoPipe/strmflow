import type { AccountPool, GoogleAccount } from '../types/accounts';
import type { AppConfig } from '../types/config';
import type { DriveRecord } from '../types/drives';
import type { SyncTask, TaskFolderMapping } from '../types/tasks';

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

const PATH_SEGMENT_ENCODE_BYTES = new Set<number>([
  0x20, 0x22, 0x23, 0x25, 0x3c, 0x3e, 0x3f, 0x60, 0x7b, 0x7d, 0x5b, 0x5d,
]);

const CD2_FULL_ENCODE_BYTES = new Set<number>([
  ...PATH_SEGMENT_ENCODE_BYTES,
  0x2f,
  0x3a,
  0x40,
  0x26,
  0x3d,
  0x2b,
  0x24,
  0x2c,
  0x3b,
]);

const UTF8_ENCODER = new TextEncoder();

function percentEncodeWithSet(input: string, extraEncodeBytes: Set<number>): string {
  const bytes = UTF8_ENCODER.encode(input);
  let out = '';
  for (const byte of bytes) {
    if (byte <= 0x1f || byte >= 0x7f || extraEncodeBytes.has(byte)) {
      out += `%${byte.toString(16).toUpperCase().padStart(2, '0')}`;
    } else {
      out += String.fromCharCode(byte);
    }
  }
  return out;
}

function encodeUrlPathPreservingSlashes(path: string): string {
  const normalized = path.replace(/\\/g, '/');
  const leading = normalized.startsWith('/');
  const encodedParts = normalized
    .split('/')
    .filter((seg) => seg.length > 0)
    .map((seg) => percentEncodeWithSet(seg, PATH_SEGMENT_ENCODE_BYTES));
  return leading ? `/${encodedParts.join('/')}` : encodedParts.join('/');
}

export function hasLocalMountTarget(
  task: Pick<SyncTask, 'local_mount_root' | 'folder_mappings'>
): boolean {
  if (task.local_mount_root?.trim()) {
    return true;
  }
  return (task.folder_mappings ?? []).some((mapping) => Boolean(mapping.local_mount_path?.trim()));
}

export function previewStrmLine(task: SyncTask): string {
  const sample = 'Show/Season 1/S01E01.mkv';
  const m0 = task.folder_mappings?.[0];
  const cloudDir = m0?.cloud_path || task.cloud_monitor_path || '/';
  if (task.strm_mode === 'local') {
    const overrideRoot = m0?.local_mount_path?.trim();
    const fallbackRoot = task.local_mount_root?.trim();
    const root = (overrideRoot || fallbackRoot || '/mnt/rclone/gd').replace(/[/\\]+$/, '');
    if (root.includes('\\')) {
      return `${root}\\${sample.replace(/\//g, '\\')}`;
    }
    return `${root}/${sample}`;
  }

  const normalizedCloudDir = cloudDir.replace(/\\/g, '/').replace(/\/+$/, '');
  let target = `${normalizedCloudDir === '' ? '' : normalizedCloudDir}/${sample}`;
  const strip = (task.strm_strip_prefix || '').trim().replace(/\\/g, '/');
  if (strip && target.startsWith(strip)) {
    target = target.slice(strip.length);
  }
  if (!target.startsWith('/')) {
    target = `/${target}`;
  }

  const base = (task.cloud_base_url || 'http://127.0.0.1:19798').trim().replace(/\/+$/, '');
  let suffix = (task.cloud_url_suffix || '').trim().replace(/\\/g, '/');

  if (task.cloud_link_type === 'cd2') {
    if (!suffix) {
      const schemeHost = base.replace('://', '/');
      suffix = `/static/${schemeHost}/False/`;
    }
    if (!suffix.startsWith('/')) {
      suffix = `/${suffix}`;
    }
    if (!suffix.endsWith('/')) {
      suffix = `${suffix}/`;
    }
    return `${base}${suffix}${percentEncodeWithSet(target, CD2_FULL_ENCODE_BYTES)}`;
  }

  if (task.cloud_link_type === 'alist') {
    if (!suffix || suffix === '/d/') {
      suffix = '/d';
    } else {
      suffix = suffix.replace(/\/+$/, '');
      if (suffix && !suffix.startsWith('/')) {
        suffix = `/${suffix}`;
      }
    }
    return `${base}${suffix}${encodeUrlPathPreservingSlashes(target)}`;
  }

  const cleanSuffix = suffix.replace(/\/+$/, '');
  const normSuffix = !cleanSuffix
    ? ''
    : cleanSuffix.startsWith('/')
      ? cleanSuffix
      : `/${cleanSuffix}`;
  return `${base}${normSuffix}${encodeUrlPathPreservingSlashes(target)}`;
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
      defs?.default_strm_exts || '.mkv;.mp4;.avi;.ts;.m2ts;.iso;.mov;.wmv;.flv;.rmvb;.webm',
    min_video_size_mb: defs?.default_min_video_size_mb ?? 10,
    exclude_keywords: defs?.default_exclude_keywords ?? 'sample;预告;@eaDir',
    skip_bdmv_fragments: true,
    force_overwrite_strm: false,
    download_missing_meta: true,
    meta_download_source: 'drive_api',
    meta_exts:
      defs?.default_meta_exts || '.nfo;.jpg;.jpeg;.png;.webp;.tbn;.svg;.ass;.srt;.ssa;.sup',
    max_meta_size_mb: defs?.default_max_meta_size_mb ?? 100,
    oversized_meta_approval_enabled: defs?.default_oversized_meta_approval_enabled ?? true,
    conflict_policy: 'keep_local',
    local_only_policy: 'keep_local',
    upload_meta_whitelist:
      defs?.default_upload_whitelist || '.nfo;.jpg;.jpeg;.png;.svg;.ass;.srt;.sup',
    enable_paired_orphan_gc: true,
    protect_subtitles_on_delete: false,
    clean_empty_folders: true,
    direct_folder_delete_fastpath: true,
    circuit_breaker_enabled: defs?.default_circuit_breaker_enabled ?? true,
    max_delete_count: 200,
    max_delete_ratio: 0.15,
    last_run_at: null,
    last_status: '未运行',
  };
}
