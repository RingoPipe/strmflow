import type { PathRule, RegexMappingRule } from '../types/common';
import type {
  AlistTarget,
  AppConfig,
  CloudStatusRule,
  EmbyServerConfig,
  EmbyTestResult,
  MoviePilotConfig,
  MoviePilotTestResult,
  MpTemplateParseResult,
  OutboundWebhookConfig,
  RcloneTarget,
} from '../types/config';
import { type ApiRequestOptions, req } from './client';

export interface TelegramTemplateDiagnostic {
  line: number;
  column: number;
  severity: 'error' | 'warning' | string;
  message: string;
  target?: 'standard' | 'rich' | string;
}

export interface TelegramStudioScenarioPreview {
  scenario: string;
  label: string;
  standard_html: string;
  rich_html: string;
  has_poster: boolean;
  has_buttons: boolean;
}

export interface TelegramTemplateValidationResult {
  valid: boolean;
  standard_errors: TelegramTemplateDiagnostic[];
  rich_errors: TelegramTemplateDiagnostic[];
  warnings: TelegramTemplateDiagnostic[];
  previews: TelegramStudioScenarioPreview[];
}

export type EmbyManualRefreshMode = 'scan_files' | 'refresh_metadata' | 'subtitles_only';
export type CloudMetaSyncPolicy = 'none' | 'missing_only' | 'overwrite';

export interface EmbyForceRefreshMatchedTask {
  task_id: string;
  task_name: string;
  drive_id: string;
  drive_name: string;
  cloud_dir_path: string;
  local_dir_path: string;
  conflict_policy: string;
  download_missing_meta: boolean;
}

export interface EmbyForceRefreshInspectResp {
  resolved_path: string;
  rewritten_from?: string | null;
  matched_task?: EmbyForceRefreshMatchedTask | null;
  cloud_meta_count: number;
  missing_local_count: number;
  diff_local_count: number;
  synced_identical_count: number;
  oversized_count: number;
  sample_missing_names: string[];
  sample_diff_names: string[];
  can_pull_cloud_meta: boolean;
  reason?: string | null;
}

export const integrationsApi = {
  // Emby Plugin & Testers
  testEmbyServer: (srv: EmbyServerConfig, opts?: ApiRequestOptions) =>
    req<EmbyTestResult>('/api/emby/test', {
      method: 'POST',
      body: JSON.stringify(srv),
      signal: opts?.signal,
    }),
  inspectEmbyForceRefresh: (targetPath: string, opts?: ApiRequestOptions) =>
    req<EmbyForceRefreshInspectResp>('/api/emby/force-refresh/inspect', {
      method: 'POST',
      body: JSON.stringify({ target_path: targetPath }),
      signal: opts?.signal,
    }),
  embyForceRefresh: (payload: {
    server_id?: string;
    target_path: string;
    refresh_mode?: EmbyManualRefreshMode;
    cloud_meta_sync?: CloudMetaSyncPolicy;
    replace_all_metadata: boolean;
    replace_all_images: boolean;
    sync_external_subtitles?: boolean;
    extract_missing_media_info?: boolean;
  }) =>
    req<{
      results: string[];
      resolved_path?: string;
      rewritten_from?: string | null;
      meta_downloaded?: number;
      failed_count?: number;
      partial_failure?: boolean;
    }>('/api/emby/force-refresh', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  testMoviePilot: (cfg: MoviePilotConfig, opts?: ApiRequestOptions) =>
    req<MoviePilotTestResult>('/api/moviepilot/test', {
      method: 'POST',
      body: JSON.stringify(cfg),
      signal: opts?.signal,
    }),
  syncMoviePilotTemplates: (cfg: MoviePilotConfig, opts?: ApiRequestOptions) =>
    req<MoviePilotTestResult>('/api/moviepilot/sync-templates', {
      method: 'POST',
      body: JSON.stringify(cfg),
      signal: opts?.signal,
    }),
  testMoviePilotParse: (
    payload: {
      sample: string;
      media_kind?: string;
      movie_rename_format: string;
      tv_rename_format: string;
    },
    opts?: ApiRequestOptions
  ) =>
    req<MpTemplateParseResult>('/api/moviepilot/test-parse', {
      method: 'POST',
      body: JSON.stringify(payload),
      signal: opts?.signal,
    }),

  // Notification & Downstream Testers + Quick Actions
  testRclone: (target: RcloneTarget) =>
    req<{ message: string }>('/api/test/rclone', {
      method: 'POST',
      body: JSON.stringify(target),
    }),
  actionRcloneFullRefresh: () =>
    req<{ results: string[] }>('/api/actions/rclone-full-refresh', { method: 'POST' }),
  actionSyncAllIncremental: () =>
    req<{ triggered_drives: number; message: string }>('/api/actions/sync-all-incremental', {
      method: 'POST',
    }),
  testAlist: (target: AlistTarget) =>
    req<{ message: string }>('/api/test/alist', {
      method: 'POST',
      body: JSON.stringify(target),
    }),
  testMountCheck: (rule: CloudStatusRule) =>
    req<{ message: string }>('/api/test/mount-check', {
      method: 'POST',
      body: JSON.stringify(rule),
    }),
  testMessageNotify: (channel: 'telegram' | 'wechat' | 'custom', config: AppConfig) =>
    req<{ message: string }>('/api/test/notify', {
      method: 'POST',
      body: JSON.stringify({ channel, config }),
    }),
  validateTelegramTemplate: (payload: {
    event: string;
    preset?: string;
    standard_template: string;
    rich_html: string;
  }) =>
    req<TelegramTemplateValidationResult>('/api/telegram/template/validate', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  transpileTelegramTemplate: (payload: { event: string; standard_template: string }) =>
    req<{ rich_html: string }>('/api/telegram/template/transpile', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  testTelegramTemplate: (payload: {
    event: string;
    scenario: string;
    mode?: string;
    telegram: AppConfig['telegram'];
  }) =>
    req<{ message: string }>('/api/telegram/template/test', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  testOutboundWebhook: (hook: OutboundWebhookConfig, test_path: string, action = 'create') =>
    req<{ results: string[] }>('/api/test/outbound-webhook', {
      method: 'POST',
      body: JSON.stringify({ hook, test_path, action }),
    }),
  previewRegexRules: (payload: {
    sample_path: string;
    shared_rules?: RegexMappingRule[];
    rules?: RegexMappingRule[];
    prefix_rules?: PathRule[];
  }) =>
    req<{ output_path: string; matched: boolean }>('/api/test/regex-preview', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
};
