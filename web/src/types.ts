export interface PathRule {
  from_prefix: string;
  to_prefix: string;
}

export interface RegexMappingRule {
  regex: string;
  replacement: string;
}

export interface OAuthAppDraft {
  account_remark: string;
  reuse_account_id?: string;
  target_account_id?: string;
  client_id: string;
  client_secret: string;
  redirect_uri: string;
  scope_mode:
    | 'readonly'
    | 'readwrite'
    | 'gcp_sa_builder'
    | 'org_group_admin'
    | 'full_admin_all'
    | string;
  custom_scopes?: string[];
  login_hint?: string;
}

export interface LoggingConfig {
  log_level: 'quiet' | 'info' | 'debug' | string;
  log_save_enabled: boolean;
  log_dir: string;
  log_max_size_mb: number;
  cleanup_enabled: boolean;
  retention_days: number;
  cleanup_cron: string;
}

export interface CloudStatusRule {
  id: string;
  name: string;
  enabled: boolean;
  sign_file: string;
  sign_file_url: string;
}

export interface TelegramChannelConfig {
  enabled: boolean;
  bot_token: string;
  chat_id: string;
  user_whitelist: string;
  use_google_proxy: boolean;
  notify_realtime_strm: boolean;
  notify_sync_task: boolean;
  notify_circuit_breaker: boolean;
  notify_emby_event: boolean;
  filter_words: string;
}

export interface WeChatChannelConfig {
  enabled: boolean;
  mode: 'app' | 'webhook_bot' | string;
  corpid: string;
  appsecret: string;
  agentid: string;
  touser: string;
  proxy_url: string;
  bot_webhook_key: string;
  notify_realtime_strm: boolean;
  notify_sync_task: boolean;
  notify_circuit_breaker: boolean;
  notify_emby_event: boolean;
  filter_words: string;
}

export interface CustomMessageNotifyConfig {
  enabled: boolean;
  name: string;
  method: string;
  url: string;
  headers: Record<string, string>;
  body_template: string;
}

export interface RcloneTarget {
  id: string;
  name: string;
  enabled: boolean;
  host: string;
  endpoint: string;
  username: string;
  password: string;
  clear_password?: boolean;
  timeout_seconds: number;
  wait_sync: boolean;
  mappings: PathRule[];
  regex_mappings: RegexMappingRule[];
}

export interface AlistTarget {
  id: string;
  name: string;
  enabled: boolean;
  host: string;
  token: string;
  timeout_seconds: number;
  mappings: PathRule[];
  regex_mappings: RegexMappingRule[];
}

export interface EmbyServerConfig {
  id: string;
  name: string;
  enabled: boolean;
  host: string;
  public_host: string;
  api_key: string;
  time_delay: number;
  refresh_on_strm: boolean;
  refresh_on_metadata: boolean;
  refresh_on_wash: boolean;
  path_mappings: PathRule[];
}

export interface EmbyWebhookPluginConfig {
  callback_secret: string;
  push_library_new_to_notify: boolean;
  sync_delete_enabled: boolean;
  sync_delete_exclude_dirs: string;
}

export type WebhookFormat = 'native_json' | 'clouddrive2_compat' | 'custom_template';

export interface OutboundWebhookConfig {
  id: string;
  name: string;
  enabled: boolean;
  url: string;
  timeout_seconds: number;
  secret: string;
  clear_secret?: boolean;
  format: WebhookFormat;
  notify_unmatched: boolean;
  expand_folder_delete: boolean;
  headers: Record<string, string>;
  custom_body_template: string;
  path_mappings: PathRule[];
  regex_mappings: RegexMappingRule[];
}

export type StrmMode = 'local' | 'cloud';
export type CloudLinkType = 'cd2' | 'alist' | 'fastemby_redia' | 'custom';
export type MetaDownloadSource = 'drive_api' | 'local_mount';
export type MetaConflictPolicy = 'cloud_overwrite' | 'keep_local' | 'local_upload' | 'newer_wins';
export type MetaLocalOnlyPolicy =
  | 'delete_local'
  | 'keep_local'
  | 'keep_unless_cloud_deleted'
  | 'upload_to_cloud';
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
}

export interface FileManagerRoot {
  id: string;
  name: string;
  path: string;
}

export interface AppConfig {
  auth: {
    enabled: boolean;
    username: string;
    password: string;
    api_token: string;
  };
  server: {
    public_url: string;
    gd_webhook_path: string;
    gd_webhook_secret: string;
    restrict_to_domain: boolean;
    ssl_enabled: boolean;
    ssl_cert_path: string;
    ssl_key_path: string;
    debounce_seconds: number;
    rclone_wait_seconds: number;
    fallback_poll_minutes: number;
    block_private_outbound?: boolean;
    outbound_allowlist?: string[];
  };
  google: {
    proxy_url: string;
    qps_limit: number;
    list_delay_ms: number;
    personal_drive_alias: string;
  };
  oauth_draft: OAuthAppDraft;
  logging: LoggingConfig;
  mount_checks: CloudStatusRule[];
  telegram: TelegramChannelConfig;
  wechat: WeChatChannelConfig;
  custom_notify: CustomMessageNotifyConfig;
  rclone_shared_mappings: RegexMappingRule[];
  rclone_targets: RcloneTarget[];
  alist_targets: AlistTarget[];
  emby_servers: EmbyServerConfig[];
  emby_webhook: EmbyWebhookPluginConfig;
  outbound_webhooks: OutboundWebhookConfig[];
  strm_defaults?: StrmDefaultsConfig;
  file_manager_roots?: FileManagerRoot[];
}

export interface EmbyLibraryBrief {
  name: string;
  item_id: string;
  locations: string[];
}

export interface EmbyTestResult {
  server_name: string;
  version: string;
  operating_system: string;
  libraries: EmbyLibraryBrief[];
}

export type GoogleAuthType = 'oauth' | 'service_account';
export type PoolScheduleStrategy = 'least_inflight' | 'round_robin' | 'failover';

export interface GoogleAccount {
  id: string;
  name: string;
  email: string;
  auth_type?: GoogleAuthType;
  client_id: string;
  client_secret: string;
  refresh_token: string;
  sa_private_key?: string;
  sa_project_id?: string;
  sa_token_uri?: string;
  oauth_scopes?: string;
  qps_limit?: number | null;
  enabled?: boolean;
  read_only_lock: boolean;
  created_at: string;
}

export interface GcpProjectBrief {
  project_id: string;
  name: string;
  lifecycle_state: string;
  existing_sa_count?: number | null;
  drive_api_enabled?: boolean | null;
}

export interface DriveAdminCheckItem {
  drive_id: string;
  drive_name: string;
  can_manage_members: boolean;
  domain_users_only: boolean;
  total_members: number;
  group_members: number;
  direct_sa_members: number;
  remaining_slots: number;
  already_present_count: number;
  error: string;
}

export type SaProvisionAuthMode = 'org_group' | 'free_group' | 'direct_sa' | 'generate_only';

export interface SaProvisionRunReq {
  generate_sas: boolean;
  gcp_account_id?: string;
  project_id?: string;
  create_new_project?: boolean;
  new_project_name?: string;
  sa_count?: number;
  sa_name_prefix?: string;
  read_only_lock?: boolean;
  qps_limit?: number | null;
  pool_id?: string;
  new_pool_name?: string;
  account_ids?: string[];
  auth_mode: SaProvisionAuthMode;
  org_group_account_id?: string;
  group_email?: string;
  group_name?: string;
  create_group_if_missing?: boolean;
  drive_admin_account_id?: string;
  drive_ids?: string[];
  drive_role?: 'reader' | 'fileOrganizer' | 'contributor' | string;
  grant_group_to_drives?: boolean;
}

export interface SaProvisionStepLog {
  stage: string;
  ok: boolean;
  message: string;
}

export interface SaProvisionRunReport {
  project_id: string;
  pool_id: string;
  auth_mode: string;
  created_sa_count: number;
  created_sa_emails: string[];
  target_sa_emails: string[];
  group_email: string;
  group_members_added: number;
  group_members_skipped: number;
  drive_perms_created: number;
  drive_perms_updated: number;
  drive_perms_skipped: number;
  cancelled: boolean;
  duration_ms: number;
  steps: SaProvisionStepLog[];
  errors: string[];
}

export interface SaProvisionRevokeReq {
  drive_admin_account_id: string;
  drive_ids: string[];
  pool_id?: string;
  account_ids?: string[];
  group_email?: string;
  dry_run: boolean;
}

export interface SaRevokeItem {
  drive_id: string;
  drive_name: string;
  permission_id: string;
  perm_type: string;
  email: string;
  role: string;
  revoked: boolean;
  error: string;
}

export interface SaProvisionRevokeReport {
  dry_run: boolean;
  matched: number;
  revoked: number;
  items: SaRevokeItem[];
  errors: string[];
}

export interface OrgGroupBrief {
  email: string;
  name: string;
  direct_members_count?: number | null;
}

export interface SaCleanupReq {
  dry_run: boolean;
  pool_id?: string;
  account_ids?: string[];
  revoke_drive_permissions: boolean;
  drive_admin_account_id?: string;
  drive_ids?: string[];
  group_email?: string;
  remove_from_org_group: boolean;
  delete_org_group: boolean;
  org_group_account_id?: string;
  delete_gcp_sas: boolean;
  gcp_account_id?: string;
  delete_local_sas: boolean;
  delete_pool: boolean;
}

export interface OrgGroupCleanupMemberItem {
  group_email: string;
  member_email: string;
  removed: boolean;
  error: string;
}

export interface GcpSaCleanupItem {
  project_id: string;
  sa_email: string;
  exists_in_gcp: boolean;
  deleted: boolean;
  error: string;
}

export interface LocalSaCleanupItem {
  account_id: string;
  name: string;
  email: string;
  shared_with_other_pools: boolean;
  used_as_drive_primary: boolean;
  will_delete: boolean;
  deleted: boolean;
}

export interface SaCleanupReport {
  dry_run: boolean;
  cancelled: boolean;
  duration_ms: number;
  total_matched: number;
  total_executed: number;
  drive_matched: number;
  drive_revoked: number;
  drive_items: SaRevokeItem[];
  is_free_google_group: boolean;
  free_group_manage_url: string;
  org_group_email: string;
  org_group_members_matched: number;
  org_group_members_removed: number;
  org_group_members: OrgGroupCleanupMemberItem[];
  org_group_will_delete: boolean;
  org_group_deleted: boolean;
  gcp_sas_matched: number;
  gcp_sas_deleted: number;
  gcp_sas: GcpSaCleanupItem[];
  local_sas_matched: number;
  local_sas_deleted: number;
  local_sas: LocalSaCleanupItem[];
  pool_will_delete: boolean;
  pool_deleted: boolean;
  unbound_drives: string[];
  steps: SaProvisionStepLog[];
  errors: string[];
}

export interface PoolSaEmailsResp {
  pool_id: string;
  pool_name: string;
  count: number;
  emails: string[];
  chunks: string[][];
}

export interface AccountPool {
  id: string;
  name: string;
  description: string;
  account_ids: string[];
  strategy: PoolScheduleStrategy;
  max_concurrency: number;
  cooldown_base_secs: number;
  created_at: string;
}

export interface AccountHealthSnapshot {
  account_id: string;
  status: 'healthy' | 'cooling' | 'dead' | 'disabled' | string;
  inflight: number;
  total_requests: number;
  total_errors: number;
  avg_latency_ms: number;
  consecutive_failures: number;
  cooldown_remaining_secs: number;
  dead_reason?: string | null;
  denied_drives: string[];
}

export type DriveRoleKind =
  | 'manager'
  | 'content_manager'
  | 'contributor'
  | 'commenter'
  | 'viewer'
  | 'no_access'
  | 'error'
  | string;

export interface AccountDriveRole {
  account_id: string;
  drive_id: string;
  role: DriveRoleKind;
  can_read: boolean;
  can_upload: boolean;
  can_trash_move: boolean;
  error: string;
  checked_at: string;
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
  duplicate_siblings_spared: number;
  wash_upgrades_refreshed: number;
  circuit_breaker_triggered: boolean;
  pending_approval_id: string | null;
  duplicate_conflicts_skipped?: number;
  duplicate_conflicts?: DuplicateStrmConflict[];
  sample_actions: string[];
  errors: string[];
}

export interface PendingApprovalBatch {
  id: string;
  task_id: string;
  task_name: string;
  created_at: string;
  reason: string;
  delete_strm_paths: string[];
  delete_folder_paths: string[];
}

export interface DuplicateNodeBrief {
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

export interface DedupeActionItem {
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

export interface ActiveJob {
  id: string;
  kind: 'task_sync' | 'tree_pull' | 'drive_inc' | 'drive_dedupe' | string;
  target_id: string;
  target_name: string;
  action_label: string;
  phase: string;
  processed: number;
  total?: number | null;
  started_at: string;
  elapsed_seconds?: number;
  state?: 'running' | 'paused' | 'cancelling' | string;
  can_pause?: boolean;
  can_cancel?: boolean;
}

export interface OverviewResp {
  total_accounts: number;
  total_drives: number;
  total_indexed_nodes: number;
  total_tasks: number;
  enabled_tasks: number;
  active_watches: number;
  pending_approvals: number;
  today_completed_tasks: number;
  history_completed_tasks: number;
  uptime_seconds: number;
  uptime_display: string;
  recent_history: [string, SyncExecutionStats][];
  active_jobs?: ActiveJob[];
}

export interface RealtimeLogEvent {
  id: number;
  timestamp: string;
  level: string;
  scope: string;
  message: string;
}

export interface MediaActivityRecord {
  id: number;
  created_at: string;
  task_id: string;
  task_name: string;
  action: 'added' | 'updated' | 'deleted' | 'folder_deleted' | 'spared' | string;
  media_title: string;
  episode_label: string;
  file_name: string;
  rel_path: string;
  file_size: number;
  meta_gc_count: number;
  poster_url?: string | null;
  emby_web_url?: string | null;
}

export interface EmbyLibrarySummary {
  server_id: string;
  server_name: string;
  public_host: string;
  emby_server_uid: string;
  movie_count: number;
  series_count: number;
  episode_count: number;
  libraries: EmbyLibraryBrief[];
}

export interface EmbyPosterItem {
  server_id: string;
  server_name: string;
  emby_server_uid: string;
  item_id: string;
  name: string;
  item_type: string;
  year?: number | null;
  rating?: number | null;
  child_count?: number | null;
  library_id: string;
  library_name: string;
  date_created: string;
  has_primary_image: boolean;
  poster_url?: string | null;
  emby_web_url?: string | null;
}

export interface DashboardMediaResp {
  emby_connected: boolean;
  emby_summaries: EmbyLibrarySummary[];
  latest_items: EmbyPosterItem[];
  recent_added: MediaActivityRecord[];
  recent_deleted: MediaActivityRecord[];
  today_added_count: number;
  today_deleted_count: number;
}

export type ModuleTabKey =
  | 'dashboard'
  | 'accounts'
  | 'drives'
  | 'files'
  | 'tasks'
  | 'workflows'
  | 'records'
  | 'storage'
  | 'emby'
  | 'notify'
  | 'settings'
  | 'logs';

// Multi-Medium File Manager DTOs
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

export interface FmBreadcrumb {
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

export interface FmBatchRenameRule {
  mode: 'replace' | 'affix' | 'episode' | 'sequence';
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

export interface FmCompareMissingItem {
  node_id: string;
  rel_path: string;
  size: number;
}

export interface FmCompareOrphanItem {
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

export interface FmLocalOrganizeItem {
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

export type WorkflowErrorPolicy = 'stop' | 'continue';

export interface WorkflowNode {
  id: string;
  kind: string;
  label: string;
  x: number;
  y: number;
  config: Record<string, any>;
  on_error: WorkflowErrorPolicy;
}

export interface WorkflowEdge {
  id: string;
  source: string;
  source_port: 'out' | 'true' | 'false' | string;
  target: string;
}

export interface WorkflowDefinition {
  id: string;
  name: string;
  description: string;
  enabled: boolean;
  webhook_token: string;
  nodes: WorkflowNode[];
  edges: WorkflowEdge[];
  created_at?: string;
  updated_at?: string;
  last_run_at?: string | null;
  last_status?: string;
}

export interface WorkflowNodeRun {
  node_id: string;
  label: string;
  kind: string;
  status: 'success' | 'failed' | 'skipped' | string;
  duration_ms: number;
  summary: string;
  error?: string | null;
  branch_taken?: string | null;
  strm_created: number;
  strm_deleted: number;
  changed_count: number;
}

export interface WorkflowRunRecord {
  id: string;
  workflow_id: string;
  workflow_name: string;
  trigger_source: string;
  status: 'success' | 'failed' | 'partial' | string;
  started_at: string;
  duration_ms: number;
  node_runs: WorkflowNodeRun[];
  summary: string;
}

export interface AccountDriveRoleUpdateItem {
  drive_id: string;
  drive_name: string;
  ok: boolean;
  action: 'created' | 'updated' | 'unchanged' | 'removed' | 'not_direct' | 'error' | string;
  effective_role: string;
  note: string;
  error: string;
}

export interface AccountDriveRoleUpdateResp {
  target_account_id: string;
  target_email: string;
  role: string;
  results: AccountDriveRoleUpdateItem[];
}

export interface AccountAuditItem {
  account_id: string;
  name: string;
  email: string;
  auth_type: GoogleAuthType;
  sa_project_id: string;
  enabled: boolean;
  status: 'ok' | 'dead' | 'no_drive_access' | 'transient_error' | string;
  latency_ms: number;
  reason: string;
  pool_names: string[];
  bound_drives: string[];
  is_drive_primary: boolean;
}

export interface AccountAuditResp {
  pool_id: string;
  pool_name: string;
  total: number;
  ok_count: number;
  dead_count: number;
  no_drive_count: number;
  transient_count: number;
  dangling_account_ids: string[];
  items: AccountAuditItem[];
}

export interface CleanupInvalidAccountsResp {
  ok: boolean;
  mode: string;
  deleted_count: number;
  removed_from_pool: number;
  dangling_pruned: number;
  skipped_bound: { account_id: string; name: string; drives: string[] }[];
}
