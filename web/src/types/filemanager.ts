import type { CloudLinkType, MetaConflictPolicy, MetaDownloadSource, StrmMode } from './config';

export interface FmStorageMedium {
  id: string;
  medium: 'local' | 'gdrive';
  group: 'local' | 'mount' | 'gdrive';
  label: string;
  subtitle: string;
  root_path: string;
  drive_id: string;
  read_only: boolean;
  removable: boolean;
  exists?: boolean;
  account_name?: string;
  account_email?: string;
  pool_name?: string;
  pool_size?: number;
  pool_projects?: number;
  read_stream_summary?: string;
  write_stream_summary?: string;
}

interface FmBreadcrumb {
  id: string;
  name: string;
  path: string;
}

export interface FmEntry {
  id: string;
  name: string;
  path: string;
  parent_id: string;
  is_dir: boolean;
  size: number;
  modified_time: number;
  ext: string;
  media_kind: 'dir' | 'video' | 'strm' | 'subtitle' | 'image' | 'text' | 'other' | string;
  strm_target?: string | null;
}

export interface FmListResp {
  medium: 'local' | 'gdrive' | string;
  drive_id: string;
  current_id: string;
  current_path: string;
  source: 'local' | 'tree' | 'live_api' | string;
  read_only: boolean;
  account_name?: string;
  account_email?: string;
  pool_name?: string;
  pool_size?: number;
  pool_projects?: number;
  read_stream_summary?: string;
  write_stream_summary?: string;
  breadcrumbs: FmBreadcrumb[];
  entries: FmEntry[];
}

export interface FmSearchResp {
  medium: 'local' | 'gdrive' | string;
  query: string;
  truncated: boolean;
  entries: FmEntry[];
}

export interface FmOpResult {
  succeeded: number;
  failed: number;
  messages: string[];
  errors: string[];
}

export interface FmRenameTemplateToken {
  kind: 'field' | 'text';
  value: string;
  prefix?: string;
  suffix?: string;
  optional?: boolean;
}

export interface FmBatchRenameRule {
  mode: 'template' | 'replace' | 'affix' | 'episode' | 'sequence';
  find?: string;
  replace?: string;
  use_regex?: boolean;
  case_sensitive?: boolean;
  include_ext?: boolean;
  prefix?: string;
  suffix?: string;
  trim_start?: number;
  trim_end?: number;
  title?: string;
  season?: number | null;
  ep_offset?: number;
  ep_pad?: number;
  keep_tags?: boolean;
  start_num?: number;
  step?: number;
  template?: string;
  template_tokens?: FmRenameTemplateToken[];
  field_overrides?: Record<string, string>;
}

export interface FmBatchRenameItemInput {
  id: string;
  name: string;
  is_dir: boolean;
  parent_id: string;
}

export interface FmBatchRenamePreviewRow {
  id: string;
  old_name: string;
  new_name: string;
  changed: boolean;
  conflict?: string | null;
}

export interface FmPreviewResp {
  name: string;
  path: string;
  preview_kind: 'text' | 'image' | 'binary' | string;
  ext: string;
  size: number;
  editable: boolean;
  content: string;
  strm_target_exists?: boolean | null;
  strm_target_note?: string | null;
}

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
