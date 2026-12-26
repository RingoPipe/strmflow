import type { PathRule, RegexMappingRule } from '../common';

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

export type MediaServerType = 'emby' | 'jellyfin';

export interface EmbyServerConfig {
  id: string;
  name: string;
  server_type?: MediaServerType;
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

export interface EmbyWebhookPluginConfig {
  callback_secret: string;
  push_library_new_to_notify: boolean;
  sync_delete_enabled: boolean;
  sync_delete_exclude_dirs: string;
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
