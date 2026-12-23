import type { FmEntry, FmSyncSelectedReq, FmSyncSelectedResp } from '../../../../types/filemanager';
import type { SyncCloudState } from './syncCloudState';

export function buildSyncCloudPayload({
  driveId,
  selectedItems,
  state,
  dryRun,
}: {
  driveId: string;
  selectedItems: FmEntry[];
  state: SyncCloudState;
  dryRun: boolean;
}): FmSyncSelectedReq {
  return {
    drive_id: driveId,
    item_ids: selectedItems.map((i) => i.id),
    task_id: state.taskId,
    output_dir: state.outputDir.trim(),
    local_mount_root: state.localMountRoot.trim() || undefined,
    dry_run: dryRun,
    strm_mode: state.strmMode,
    cloud_link_type: state.cloudLinkType,
    cloud_base_url: state.cloudBaseUrl.trim(),
    cloud_url_suffix: state.cloudUrlSuffix.trim(),
    strm_strip_prefix: state.strmStripPrefix.trim(),
    strm_exts: state.strmExts.trim(),
    min_video_size_mb: Number(state.minVideoSizeMb) || 0,
    exclude_keywords: state.excludeKeywords.trim(),
    skip_bdmv_fragments: state.skipBdmv,
    force_overwrite_strm: state.forceOverwriteStrm,
    download_missing_meta: state.downloadMeta,
    meta_download_source: state.metaSource,
    meta_exts: state.metaExts.trim(),
    conflict_policy: state.conflictPolicy,
    upload_meta_whitelist: state.uploadWhitelist.trim(),
    notify_emby: state.notifyEmby,
    notify_rclone: state.notifyRclone,
    concurrency: Math.max(1, Number(state.concurrency) || 1),
  };
}

export interface SyncCloudResultNotification {
  type: 'info' | 'success' | 'error';
  message: string;
  shouldResetBaseline: boolean;
}

export function formatSyncCloudResultNotification(
  res: FmSyncSelectedResp,
  dryRun: boolean
): SyncCloudResultNotification {
  if (dryRun) {
    return {
      type: 'info',
      message: `预演完成：预计 STRM +${res.strm_created}/~${res.strm_updated}，元数据下载 ${res.meta_downloaded}/上传 ${res.meta_uploaded}`,
      shouldResetBaseline: false,
    };
  }
  if (res.failed > 0) {
    return {
      type: 'error',
      message: `同步完成（存在失败）：成功 ${res.succeeded}，失败 ${res.failed}`,
      shouldResetBaseline: false,
    };
  }
  return {
    type: 'success',
    message: `同步完成：STRM +${res.strm_created}/~${res.strm_updated}，元数据下载 ${res.meta_downloaded}/上传 ${res.meta_uploaded}`,
    shouldResetBaseline: true,
  };
}
