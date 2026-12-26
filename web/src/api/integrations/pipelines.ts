import type { PathRule, RegexMappingRule } from '../../types/common';
import type { AppConfig, OutboundWebhookConfig } from '../../types/config';
import { type ApiRequestOptions, pickRequestOptions, req } from '../client';

export const pipelineIntegrationsApi = {
  testMessageNotify: (
    channel: 'telegram' | 'wechat' | 'custom',
    config: AppConfig,
    opts?: ApiRequestOptions
  ) =>
    req<{ message: string }>('/api/test/notify', {
      method: 'POST',
      body: JSON.stringify({ channel, config }),
      ...pickRequestOptions(opts),
    }),
  testOutboundWebhook: (
    hook: OutboundWebhookConfig,
    test_path: string,
    action = 'create',
    opts?: ApiRequestOptions
  ) =>
    req<{ results: string[] }>('/api/test/outbound-webhook', {
      method: 'POST',
      body: JSON.stringify({ hook, test_path, action }),
      ...pickRequestOptions(opts),
    }),
  previewRegexRules: (
    payload: {
      sample_path: string;
      shared_rules?: RegexMappingRule[];
      rules?: RegexMappingRule[];
      prefix_rules?: PathRule[];
    },
    opts?: ApiRequestOptions
  ) =>
    req<{ output_path: string; matched: boolean }>('/api/test/regex-preview', {
      method: 'POST',
      body: JSON.stringify(payload),
      ...pickRequestOptions(opts),
    }),
};
