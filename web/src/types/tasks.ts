import type { PendingMediaMigrationItem } from './mediaCatalog';
import type {
  CloudLinkType,
  MetaConflictPolicy,
  MetaDownloadSource,
  MetaLocalOnlyPolicy,
  StrmMode,
} from './config';

export interface TaskFolderMapping {
  cloud_path: string;
  cloud_folder_id: string;
  strm_sub_dir: string;
  local_mount_path: string;
}

export interface SyncTask {
  id: string;
  name: string;
  enabled: boolean;
  drive_id: string;
  cloud_monitor_path: string;
  cloud_monitor_folder_id: string;
  local_mount_root: string;
  strm_output_dir: string;
  folder_mappings?: TaskFolderMapping[];
  mount_check_group_id: string;
  realtime_webhook_enabled: boolean;
  poll_interval_seconds: number;
  full_sync_interval_hours: number;
  num_threads: number;
  meta_download_cap?: number;
  meta_upload_streams?: number;
  meta_upload_cap?: number;
  strm_mode: StrmMode;
  cloud_link_type: CloudLinkType;
  cloud_base_url: string;
  cloud_url_suffix: string;
  strm_strip_prefix: string;
  strm_exts: string;
  min_video_size_mb: number;
  exclude_keywords: string;
  skip_bdmv_fragments: boolean;
  force_overwrite_strm: boolean;
  download_missing_meta: boolean;
  meta_download_source: MetaDownloadSource;
  meta_exts: string;
  max_meta_size_mb?: number;
  oversized_meta_approval_enabled?: boolean;
  conflict_policy: MetaConflictPolicy;
  local_only_policy: MetaLocalOnlyPolicy;
  upload_meta_whitelist: string;
  enable_paired_orphan_gc: boolean;
  protect_subtitles_on_delete: boolean;
  clean_empty_folders: boolean;
  direct_folder_delete_fastpath: boolean;
  circuit_breaker_enabled: boolean;
  max_delete_count: number;
  max_delete_ratio: number;
  last_run_at: string | null;
  last_status: string;
}

export type DuplicateStrmPolicy = 'skip' | 'force_generate';

export interface DuplicateStrmConflict {
  rel_path: string;
  conflict_kind: 'duplicate_dir' | 'duplicate_file' | string;
  conflict_target: string;
  duplicate_count: number;
  skipped: boolean;
}

export interface OversizedMetaSummary {
  rel_path: string;
  file_size: number;
  limit_mb: number;
}

export interface SyncExecutionStats {
  task_id: string;
  task_name: string;
  mode: string;
  dry_run: boolean;
  duration_ms: number;
  strm_created: number;
  strm_updated: number;
  strm_deleted: number;
  folders_fast_deleted: number;
  meta_downloaded: number;
  meta_uploaded: number;
  meta_deleted_or_gc: number;
  meta_oversize_skipped?: number;
  duplicate_siblings_spared: number;
  wash_upgrades_refreshed: number;
  circuit_breaker_triggered: boolean;
  pending_approval_id: string | null;
  duplicate_conflicts_skipped?: number;
  duplicate_conflicts?: DuplicateStrmConflict[];
  oversized_meta_items?: OversizedMetaSummary[];
  sample_actions: string[];
  errors: string[];
}

export type ApprovalBatchKind = 'delete_circuit_breaker' | 'oversized_meta' | 'media_migration';

export interface PendingOversizedMetaItem {
  item_key: string;
  drive_id?: string;
  file_id?: string;
  rel_path: string;
  full_cloud_path?: string;
  dst_path: string;
  local_mount_root?: string;
  use_local_mount?: boolean;
  file_size: number;
  limit_mb: number;
}

export interface CircuitBreakerMeta {
  rule: 'count' | 'ratio' | 'wipeout' | string;
  source?: string | null;
  current_net_deletes: number;
  recent_net_deletes: number;
  window_minutes: number;
  threshold_count: number;
  threshold_ratio: number;
  total_existing_strms: number;
}

export interface PendingApprovalBatch {
  id: string;
  kind?: ApprovalBatchKind;
  task_id: string;
  task_name: string;
  created_at: string;
  reason: string;
  breaker_meta?: CircuitBreakerMeta | null;
  delete_strm_paths: string[];
  delete_folder_paths: string[];
  delete_meta_paths?: string[];
  oversized_meta_items?: PendingOversizedMetaItem[];
  media_migration_items?: PendingMediaMigrationItem[];
}

export interface TaskRunStartResponse {
  started: boolean;
  job_id: string;
  message: string;
}

export interface TaskRunJobOutcome {
  job_id: string;
  task_id: string;
  task_name: string;
  status: 'running' | 'completed' | 'failed';
  stats: SyncExecutionStats | null;
  error: string | null;
  finished_at: string | null;
}
