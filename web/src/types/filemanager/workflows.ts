import type { CloudLinkType, MetaConflictPolicy, MetaDownloadSource, StrmMode } from '../config';

interface FmCompareMissingItem {
  node_id: string;
  rel_path: string;
  size: number;
}

interface FmCompareOrphanItem {
  local_path: string;
  rel_path: string;
}

export interface FmCompareStrmResp {
  cloud_path: string;
  local_strm_dir: string;
  matched_count: number;
  missing_local: FmCompareMissingItem[];
  orphan_local: FmCompareOrphanItem[];
}

interface FmLocalOrganizeItem {
  kind: 'empty_dir' | 'orphan_meta' | 'zero_file' | string;
  path: string;
  detail: string;
}

export interface FmLocalOrganizeResp {
  root_path: string;
  dry_run: boolean;
  empty_dirs: number;
  orphan_metas: number;
  zero_files: number;
  deleted_total: number;
  items: FmLocalOrganizeItem[];
  errors: string[];
}

export interface FmSyncSelectedReq {
  drive_id: string;
  item_ids: string[];
  task_id?: string;
  output_dir?: string;
  local_mount_root?: string;
  dry_run?: boolean;
  strm_mode?: StrmMode;
  cloud_link_type?: CloudLinkType;
  cloud_base_url?: string;
  cloud_url_suffix?: string;
  strm_strip_prefix?: string;
  strm_exts?: string;
  min_video_size_mb?: number;
  exclude_keywords?: string;
  skip_bdmv_fragments?: boolean;
  force_overwrite_strm?: boolean;
  download_missing_meta?: boolean;
  meta_download_source?: MetaDownloadSource;
  meta_exts?: string;
  conflict_policy?: MetaConflictPolicy;
  upload_meta_whitelist?: string;
  notify_emby?: boolean;
  notify_rclone?: boolean;
  concurrency?: number;
}

export interface FmSyncSelectedResp {
  dry_run: boolean;
  output_dir: string;
  succeeded: number;
  failed: number;
  strm_created: number;
  strm_updated: number;
  meta_downloaded: number;
  meta_uploaded: number;
  skipped: number;
  messages: string[];
  errors: string[];
}
