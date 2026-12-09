export interface DriveRecord {
  drive_id: string;
  account_id: string;
  watch_account_id?: string;
  pool_id?: string;
  pull_concurrency_mode?: 'auto' | 'manual' | string;
  pull_concurrency?: number;
  pull_stream_cap?: number;
  pull_calibrated_at?: string | null;
  drive_name: string;
  remark: string;
  is_team_drive: boolean;
  start_page_token: string;
  watch_channel_id: string;
  watch_resource_id: string;
  watch_expiration: number | null;
  total_nodes: number;
  last_full_sync_at: string | null;
  last_inc_sync_at: string | null;
}

export interface CloudNode {
  id: string;
  drive_id: string;
  parent_id: string;
  name: string;
  mime_type: string;
  is_dir: boolean;
  size: number;
  md5_checksum: string;
  modified_time: number;
}

interface DuplicateNodeBrief {
  id: string;
  size: number;
  md5_checksum: string;
  modified_time: number;
  mime_type: string;
  child_count: number;
}

export interface DuplicateSiblingGroup {
  drive_id: string;
  parent_id: string;
  parent_path: string;
  name: string;
  is_dir: boolean;
  count: number;
  node_ids: string[];
  conflict_kind:
    | 'dir_duplicate'
    | 'file_identical'
    | 'file_size_mismatch'
    | 'file_has_zero_byte'
    | string;
  nodes: DuplicateNodeBrief[];
}

export interface DriveDuplicatesSummary {
  groups: DuplicateSiblingGroup[];
  total_duplicate_groups: number;
  duplicate_dir_groups: number;
  duplicate_file_identical_groups: number;
  duplicate_file_mismatch_groups: number;
  duplicate_file_zero_groups: number;
  standalone_zero_byte_files: number;
  empty_dirs: number;
  account_read_only: boolean;
}

export type SizeMismatchPolicy =
  | 'keep_largest'
  | 'keep_newest_valid'
  | 'smart_by_type'
  | 'rename_keep_all'
  | 'skip';

export interface DriveDedupeOptions {
  dry_run: boolean;
  path_prefix: string;
  merge_duplicate_dirs: boolean;
  dedupe_identical_files: boolean;
  size_mismatch_policy: SizeMismatchPolicy;
  clean_zero_byte_files: boolean;
  clean_empty_dirs: boolean;
  write_pool_id?: string;
  concurrency?: number;
  allow_over_cap?: boolean;
}

interface DedupeActionItem {
  kind: string;
  path: string;
  node_id: string;
  detail: string;
}

export interface DriveDedupeReport {
  drive_id: string;
  drive_name: string;
  dry_run: boolean;
  duration_ms: number;
  dirs_merged: number;
  children_moved: number;
  duplicate_dirs_trashed: number;
  identical_files_trashed: number;
  mismatch_files_trashed: number;
  mismatch_files_renamed: number;
  mismatch_groups_skipped: number;
  zero_byte_files_trashed: number;
  empty_dirs_trashed: number;
  remaining_duplicate_groups: number;
  actions: DedupeActionItem[];
  errors: string[];
}
