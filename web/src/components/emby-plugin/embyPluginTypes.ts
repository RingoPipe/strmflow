import type { AppConfig, EmbyServerConfig, MoviePilotConfig } from '../../types/config';

export type EmbyPluginTab = 'servers' | 'refresh' | 'webhook' | 'moviepilot';

export interface EmbyServerWebhookUrl {
  serverId: string;
  serverName: string;
  enabled: boolean;
  inboundUrl: string;
}

export interface EmbyWebhookUrlInfo {
  baseUrl: string;
  inboundUrl: string;
  hasVisibleSecret: boolean;
}

export type EmbyPathMapping = EmbyServerConfig['path_mappings'][number];

export type EmbyWebhookConfig = AppConfig['emby_webhook'];

export type EmbyMoviePilotConfig = MoviePilotConfig;
