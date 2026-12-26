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

export interface LoggingConfig {
  log_level: 'quiet' | 'info' | 'debug' | string;
  log_save_enabled: boolean;
  log_dir: string;
  log_max_size_mb: number;
  cleanup_enabled: boolean;
  retention_days: number;
  cleanup_cron: string;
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

export interface HealthMonitorConfig {
  mount_probe_interval_secs: number;
  alert_cooldown_secs: number;
  pool_healthy_ratio_threshold: number;
  watch_expiry_warn_hours: number;
}
