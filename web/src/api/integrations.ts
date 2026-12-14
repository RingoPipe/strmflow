import type { PathRule, RegexMappingRule } from '../types/common';
import type {
  AlistTarget,
  AppConfig,
  CloudStatusRule,
  EmbyServerConfig,
  EmbyTestResult,
  OutboundWebhookConfig,
  RcloneTarget,
} from '../types/config';
import { req } from './client';

export const integrationsApi = {
  // Emby Plugin & Testers
  testEmbyServer: (srv: EmbyServerConfig) =>
    req<EmbyTestResult>('/api/emby/test', {
      method: 'POST',
      body: JSON.stringify(srv),
    }),
  embyForceRefresh: (payload: {
    server_id?: string;
    target_path: string;
    replace_all_metadata: boolean;
    replace_all_images: boolean;
    sync_external_subtitles?: boolean;
    extract_missing_media_info?: boolean;
  }) =>
    req<{ results: string[] }>('/api/emby/force-refresh', {
      method: 'POST',
      body: JSON.stringify(payload),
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
