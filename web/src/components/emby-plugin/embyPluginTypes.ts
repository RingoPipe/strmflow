import type { AppConfig, EmbyServerConfig, MoviePilotConfig, SyncTask } from '../../types';

export type EmbyPluginTab = 'servers' | 'refresh' | 'webhook' | 'moviepilot';

type EmbyNotifyFn = (type: 'success' | 'error' | 'info', msg: string) => void;

export interface EmbyPluginPanelProps {
  config: AppConfig;
  tasks: SyncTask[];
  onSaveConfig: (next: AppConfig) => Promise<void>;
  notify: EmbyNotifyFn;
}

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
