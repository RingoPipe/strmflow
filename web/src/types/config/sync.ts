export interface CloudStatusRule {
  id: string;
  name: string;
  enabled: boolean;
  sign_file: string;
  sign_file_url: string;
}

export type StrmMode = 'local' | 'cloud';
export type CloudLinkType = 'cd2' | 'alist' | 'fastemby_redia' | 'custom';
export type MetaDownloadSource = 'drive_api' | 'local_mount';
export type MetaConflictPolicy = 'cloud_overwrite' | 'keep_local' | 'local_upload' | 'newer_wins';
export type MetaLocalOnlyPolicy =
  'delete_local' | 'keep_local' | 'keep_unless_cloud_deleted' | 'upload_to_cloud';
export type SyncTriggerMode = 'full_tree' | 'full_local' | 'incremental_api' | 'realtime_webhook';

export interface StrmDefaultsConfig {
  default_strm_output_root: string;
  default_strm_mode: StrmMode;
  default_cloud_link_type: CloudLinkType;
  default_cloud_base_url: string;
  default_cloud_url_suffix: string;
  default_strm_exts: string;
  default_meta_exts: string;
  default_upload_whitelist: string;
  default_exclude_keywords: string;
  default_min_video_size_mb: number;
  default_max_meta_size_mb?: number;
  default_oversized_meta_approval_enabled?: boolean;
  default_circuit_breaker_enabled?: boolean;
  auto_migrate_cross_task_moves?: boolean;
  cross_task_move_conflict_policy?: string;
  cross_drive_stash_ttl_minutes?: number;
  tmdb_api_key?: string;
  clear_tmdb_api_key?: boolean;
  tmdb_use_google_proxy?: boolean;
  enable_bangumi_fallback?: boolean;
}

export interface FileManagerRoot {
  id: string;
  name: string;
  path: string;
}
