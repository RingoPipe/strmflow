export type LocalMoveConflictPolicy = 'skip_existing' | 'keep_newer' | 'overwrite';
export type NonTaskStrmMode = 'regenerate_by_task' | 'meta_only' | 'rewrite_prefix';

export interface FmMoveMigrationOpts {
  enabled: boolean;
  conflict_policy: LocalMoveConflictPolicy;
  strm_mode: NonTaskStrmMode;
  custom_src_local_dir?: string;
  custom_dst_local_dir?: string;
  strm_rewrite_from_prefix?: string;
  strm_rewrite_to_prefix?: string;
  refresh_emby: boolean;
  refresh_rclone: boolean;
}

export interface FmMoveInspectReq {
  src_drive_id: string;
  item_ids: string[];
  dst_drive_id: string;
  dst_folder_id: string;
  dst_path: string;
  custom_src_local_dir?: string;
  custom_dst_local_dir?: string;
}

export interface FmMoveTaskMatch {
  task_id: string;
  task_name: string;
  drive_id: string;
  strm_root: string;
  mapping_cloud_path: string;
  local_target_path: string;
}

export interface FmMoveInspectResp {
  same_drive: boolean;
  src_task: FmMoveTaskMatch | null;
  dst_task: FmMoveTaskMatch | null;
  src_local_path: string;
  dst_local_path: string;
  local_strm_count: number;
  local_meta_count: number;
  target_conflict_count: number;
  default_enabled: boolean;
  suggested_strm_mode: NonTaskStrmMode;
  reason: string;
}

export interface FmMoveMigrationSummary {
  enabled: boolean;
  moved_meta_files: number;
  regenerated_strms: number;
  rewritten_strms: number;
  skipped_conflicts: number;
  stashed_items: number;
  reclaimed_items: number;
  emby_notified: boolean;
  messages: string[];
  warnings: string[];
}

export interface FmOpResult {
  succeeded: number;
  failed: number;
  messages: string[];
  errors: string[];
  migration_summary?: FmMoveMigrationSummary;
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
