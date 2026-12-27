export type CloudProviderType = 'google_drive' | 'open_list';

export interface OpenListSourceConfig {
  host: string;
  token: string;
  root_path: string;
  password: string;
  qps_limit: number;
  jitter_min_ms: number;
  jitter_max_ms: number;
  per_page: number;
  max_depth: number;
  force_refresh: boolean;
  prune_unchanged_dirs: boolean;
}

export interface SourceTestResult {
  ok: boolean;
  provider_type: CloudProviderType;
  version: string;
  root_path: string;
  sample_entries: number;
  message: string;
}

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
  provider_type?: CloudProviderType;
  provider_config_json?: string;
}

export function isOpenListDrive(drive?: Pick<DriveRecord, 'provider_type'> | null): boolean {
  return drive?.provider_type === 'open_list';
}

export function createDefaultOpenListConfig(): OpenListSourceConfig {
  return {
    host: '',
    token: '',
    root_path: '/',
    password: '',
    qps_limit: 1,
    jitter_min_ms: 200,
    jitter_max_ms: 600,
    per_page: 100,
    max_depth: 12,
    force_refresh: false,
    prune_unchanged_dirs: false,
  };
}

export function areOpenListConfigsEqual(a: OpenListSourceConfig, b: OpenListSourceConfig): boolean {
  return (
    a.host === b.host &&
    a.token === b.token &&
    a.root_path === b.root_path &&
    a.password === b.password &&
    a.qps_limit === b.qps_limit &&
    a.jitter_min_ms === b.jitter_min_ms &&
    a.jitter_max_ms === b.jitter_max_ms &&
    a.per_page === b.per_page &&
    a.max_depth === b.max_depth &&
    a.force_refresh === b.force_refresh &&
    a.prune_unchanged_dirs === b.prune_unchanged_dirs
  );
}

function isPlainRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function readOwnProp(record: Record<string, unknown>, key: string): unknown {
  return Object.prototype.hasOwnProperty.call(record, key) ? record[key] : undefined;
}

function readBoundedNumber(
  record: Record<string, unknown>,
  key: string,
  fallback: number,
  minValue: number
): number {
  const val = readOwnProp(record, key);
  return typeof val === 'number' && Number.isFinite(val) && val >= minValue ? val : fallback;
}

export function parseOpenListConfig(raw?: string | null): OpenListSourceConfig {
  const defaults = createDefaultOpenListConfig();
  if (!raw || !raw.trim()) return defaults;
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!isPlainRecord(parsed)) {
      return defaults;
    }
    const host = readOwnProp(parsed, 'host');
    const token = readOwnProp(parsed, 'token');
    const rootPath = readOwnProp(parsed, 'root_path');
    const password = readOwnProp(parsed, 'password');
    const forceRefresh = readOwnProp(parsed, 'force_refresh');
    const pruneUnchanged = readOwnProp(parsed, 'prune_unchanged_dirs');
    return {
      host: typeof host === 'string' ? host : defaults.host,
      token: typeof token === 'string' ? token : defaults.token,
      root_path: typeof rootPath === 'string' && rootPath.trim() ? rootPath : '/',
      password: typeof password === 'string' ? password : defaults.password,
      qps_limit: readBoundedNumber(parsed, 'qps_limit', defaults.qps_limit, 0),
      jitter_min_ms: readBoundedNumber(parsed, 'jitter_min_ms', defaults.jitter_min_ms, 0),
      jitter_max_ms: readBoundedNumber(parsed, 'jitter_max_ms', defaults.jitter_max_ms, 0),
      per_page: readBoundedNumber(parsed, 'per_page', defaults.per_page, 1),
      max_depth: readBoundedNumber(parsed, 'max_depth', defaults.max_depth, 0),
      force_refresh: typeof forceRefresh === 'boolean' ? forceRefresh : defaults.force_refresh,
      prune_unchanged_dirs:
        typeof pruneUnchanged === 'boolean' ? pruneUnchanged : defaults.prune_unchanged_dirs,
    };
  } catch {
    return defaults;
  }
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
    'dir_duplicate' | 'file_identical' | 'file_size_mismatch' | 'file_has_zero_byte' | string;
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
  'keep_largest' | 'keep_newest_valid' | 'smart_by_type' | 'rename_keep_all' | 'skip';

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
