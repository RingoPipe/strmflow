import type { OutboundWebhookConfig } from '../../types/config';

export const WEBHOOK_TEMPLATE_VARS = [
  '{{ACTION}}',
  '{{FILE_PATH}}',
  '{{SOURCE_PATH}}',
  '{{IS_DIR}}',
  '{{MEDIA_KIND}}',
  '{{FILE_SIZE}}',
  '{{TASK_NAME}}',
  '{{DRIVE_ID}}',
  '{{TIMESTAMP}}',
] as const;

export const DEFAULT_WEBHOOK_TEST_PATH = '/my-drive/动漫/S01E01.strm';
export const DEFAULT_WEBHOOK_TEST_ACTION = 'create';

export function createDefaultOutboundWebhook(now: number = Date.now()): OutboundWebhookConfig {
  return {
    id: `wh-${now}`,
    name: '下游接收器',
    enabled: true,
    url: 'http://127.0.0.1:9000/webhook',
    timeout_seconds: 60,
    secret: '',
    format: 'native_json',
    notify_unmatched: true,
    expand_folder_delete: false,
    headers: {},
    custom_body_template: '{\n  "action": "{{ACTION}}",\n  "path": "{{FILE_PATH}}"\n}',
    path_mappings: [],
    regex_mappings: [],
  };
}

export function appendTemplateVar(currentTemplate: string | undefined, token: string): string {
  return (currentTemplate || '') + token;
}

export function parseWebhookTimeoutSeconds(raw: string, fallback = 60): number {
  const parsed = Number(raw);
  return Number.isFinite(parsed) && parsed > 0 ? parsed : fallback;
}

export function toggleWebhookEnabledAt(
  webhooks: OutboundWebhookConfig[],
  index: number,
  enabled: boolean
): OutboundWebhookConfig[] {
  if (index < 0 || index >= webhooks.length) {
    return webhooks;
  }
  const next = [...webhooks];
  next[index] = { ...webhooks[index], enabled };
  return next;
}

export function removeWebhookAt(
  webhooks: OutboundWebhookConfig[],
  index: number
): OutboundWebhookConfig[] {
  return webhooks.filter((_, i) => i !== index);
}
