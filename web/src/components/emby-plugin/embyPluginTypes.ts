import type {
  AppConfig,
  EmbyServerConfig,
  MediaServerType,
  MoviePilotConfig,
} from '../../types/config';

export type EmbyPluginTab = 'servers' | 'refresh' | 'audit' | 'webhook' | 'moviepilot';

export interface EmbyServerWebhookUrl {
  serverId: string;
  serverName: string;
  serverType?: MediaServerType;
  enabled: boolean;
  inboundUrl: string;
}

export interface EmbyWebhookUrlInfo {
  baseUrl: string;
  inboundUrl: string;
  jellyfinBaseUrl: string;
  jellyfinInboundUrl: string;
  hasVisibleSecret: boolean;
}

export type EmbyPathMapping = EmbyServerConfig['path_mappings'][number];

export type EmbyWebhookConfig = AppConfig['emby_webhook'];

export type EmbyMoviePilotConfig = MoviePilotConfig;
