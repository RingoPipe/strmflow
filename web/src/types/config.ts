import type { PathRule, RegexMappingRule } from './common';

export interface OAuthAppDraft {
  account_remark: string;
  reuse_account_id?: string;
  target_account_id?: string;
  client_id: string;
  client_secret: string;
  redirect_uri: string;
  scope_mode:
    'readonly' | 'readwrite' | 'gcp_sa_builder' | 'org_group_admin' | 'full_admin_all' | string;
  custom_scopes?: string[];
  login_hint?: string;
}

interface LoggingConfig {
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

export interface TelegramTopicRouting {
  chat_id?: string;
  message_thread_id?: number | null;
  disable_notification?: boolean | null;
}

export type TelegramInlineButtonStyle = '' | 'primary' | 'success' | 'danger';

export interface TelegramInlineButtonTemplate {
  text: string;
  url: string;
  style?: TelegramInlineButtonStyle | string;
}

export interface TelegramSavedTemplate {
  id: string;
  name: string;
  event: string;
  standard_template: string;
  rich_html: string;
  inline_buttons?: TelegramInlineButtonTemplate[][] | null;
}

interface TelegramChannelConfig {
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
  api_base_url?: string;
  message_thread_id?: number | null;
  disable_notification?: boolean;
  protect_content?: boolean;
  enable_inline_buttons?: boolean;
  parse_mode?: 'rich' | 'standard' | 'html' | 'markdown' | string;
  template_preset?: 'compact' | 'detailed' | 'minimal' | 'emby_card' | string;
  emby_poster_style?: 'backdrop' | 'poster' | string;
  tmdb_api_key?: string;
  clear_tmdb_api_key?: boolean;
  custom_templates?: Record<string, string>;
  custom_rich_templates?: Record<string, string>;
  custom_inline_buttons?: Record<string, TelegramInlineButtonTemplate[][]>;
  saved_templates?: TelegramSavedTemplate[];
  active_template_ids?: Record<string, string>;
  emby_aggregate_window_secs?: number;
  category_routes?: Record<string, TelegramTopicRouting>;
}

interface WeChatChannelConfig {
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
  msg_type?: 'auto' | 'markdown' | 'news' | 'text' | string;
  default_pic_url?: string;
  default_link_url?: string;
}

interface CustomMessageNotifyConfig {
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
  sync_subtitles_via_strm_assistant?: boolean;
  path_mappings: PathRule[];
}

interface EmbyWebhookPluginConfig {
  callback_secret: string;
  push_library_new_to_notify: boolean;
  sync_delete_enabled: boolean;
  sync_delete_exclude_dirs: string;
}

export interface MoviePilotConfig {
  enabled: boolean;
  host: string;
  api_key: string;
  clear_api_key?: boolean;
  movie_rename_format: string;
  tv_rename_format: string;
  enable_recognize_fallback: boolean;
  timeout_seconds: number;
}

export interface MoviePilotTestResult {
  connected: boolean;
  movie_rename_format: string;
  tv_rename_format: string;
  message: string;
}

export interface ParsedMediaSpecs {
  resolution: string;
  source: string;
  video_codec: string;
  hdr_range: string;
  bit_depth: string;
  audio_codec: string;
  release_group: string;
  language: string;
}

export interface MpTemplateParseResult {
  matched_by: 'movie_template' | 'tv_template' | 'regex_fallback' | string;
  specs: ParsedMediaSpecs;
  title: string;
  year: string;
  season_episode: string;
  quality: string;
  media_specs: string;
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
}

export interface FileManagerRoot {
  id: string;
  name: string;
  path: string;
}

export interface UpdateConfig {
  channel: 'auto' | 'stable' | 'dev';
  auto_check_enabled: boolean;
  check_interval_hours: number;
  auto_update_enabled: boolean;
  notify_on_new_version: boolean;
  watchtower_url: string;
  watchtower_token: string;
  clear_watchtower_token?: boolean;
}

export type UpdateCapability =
  'docker_socket' | 'watchtower_api' | 'docker_manual' | 'native_binary';

export interface UpdateCheckInfo {
  channel: string;
  latest_version: string;
  latest_commit?: string | null;
  has_update: boolean;
  published_at?: string | null;
  release_url: string;
  release_notes: string;
  binary_asset_name?: string | null;
  binary_asset_url?: string | null;
  checksums_url?: string | null;
  checked_at: string;
}

export interface UpdateStatusSnapshot {
  boot_id?: string;
  current_version: string;
  current_commit: string;
  current_channel: string;
  effective_channel: string;
  capability: UpdateCapability;
  can_self_update: boolean;
  in_docker: boolean;
  container_image?: string | null;
  target_image?: string | null;
  compose_drift_warning?: string | null;
  pinned_tag_warning?: string | null;
  manual_command?: string | null;
  applying: boolean;
  last_error?: string | null;
  latest?: UpdateCheckInfo | null;
}

export interface UpdateApplyResult {
  started: boolean;
  will_restart: boolean;
  capability: UpdateCapability;
  target_version: string;
  message: string;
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
    oauth_redirect_uri?: string;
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
    brand_icon?: string;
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
  moviepilot?: MoviePilotConfig;
  outbound_webhooks: OutboundWebhookConfig[];
  strm_defaults?: StrmDefaultsConfig;
  file_manager_roots?: FileManagerRoot[];
  update?: UpdateConfig;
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
