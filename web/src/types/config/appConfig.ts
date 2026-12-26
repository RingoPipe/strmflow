import type { RegexMappingRule } from '../common';
import type {
  AlistTarget,
  EmbyServerConfig,
  EmbyWebhookPluginConfig,
  MoviePilotConfig,
  OutboundWebhookConfig,
  RcloneTarget,
} from './integrations';
import type {
  CustomMessageNotifyConfig,
  TelegramChannelConfig,
  WeChatChannelConfig,
} from './notifications';
import type { CloudStatusRule, FileManagerRoot, StrmDefaultsConfig } from './sync';
import type { HealthMonitorConfig, LoggingConfig, OAuthAppDraft, UpdateConfig } from './system';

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
  health_monitor?: HealthMonitorConfig;
}
