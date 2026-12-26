import { describe, expect, it } from 'vitest';
import type { OutboundWebhookConfig } from '../../types/config';
import {
  DEFAULT_WEBHOOK_TEST_ACTION,
  DEFAULT_WEBHOOK_TEST_PATH,
  WEBHOOK_TEMPLATE_VARS,
  appendTemplateVar,
  createDefaultOutboundWebhook,
  parseWebhookTimeoutSeconds,
  removeWebhookAt,
  toggleWebhookEnabledAt,
} from './helpers';

function makeWebhook(overrides: Partial<OutboundWebhookConfig> = {}): OutboundWebhookConfig {
  return {
    ...createDefaultOutboundWebhook(1000),
    ...overrides,
  };
}

describe('notify-pipelines helpers', () => {
  it('creates a default outbound webhook with expected defaults and deterministic timestamp id', () => {
    const wh = createDefaultOutboundWebhook(1700000000000);
    expect(wh).toEqual({
      id: 'wh-1700000000000',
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
    });
  });

  it('appends template variables safely to existing or empty templates', () => {
    expect(appendTemplateVar(undefined, '{{ACTION}}')).toBe('{{ACTION}}');
    expect(appendTemplateVar('', '{{FILE_PATH}}')).toBe('{{FILE_PATH}}');
    expect(appendTemplateVar('{"task":"', '{{TASK_NAME}}')).toBe('{"task":"{{TASK_NAME}}');
    expect(WEBHOOK_TEMPLATE_VARS).toContain('{{TASK_NAME}}');
    expect(DEFAULT_WEBHOOK_TEST_ACTION).toBe('create');
    expect(DEFAULT_WEBHOOK_TEST_PATH).toBe('/my-drive/动漫/S01E01.strm');
  });

  it('parses webhook timeout seconds with fallback for zero, negative, non-finite, or empty strings', () => {
    expect(parseWebhookTimeoutSeconds('30')).toBe(30);
    expect(parseWebhookTimeoutSeconds('0')).toBe(60);
    expect(parseWebhookTimeoutSeconds('-10')).toBe(60);
    expect(parseWebhookTimeoutSeconds('Infinity')).toBe(60);
    expect(parseWebhookTimeoutSeconds('')).toBe(60);
    expect(parseWebhookTimeoutSeconds('abc')).toBe(60);
    expect(parseWebhookTimeoutSeconds('abc', 45)).toBe(45);
  });

  it('toggles webhook enabled state immutably and ignores out-of-range indices', () => {
    const first = makeWebhook({ id: 'wh-1', enabled: true });
    const second = makeWebhook({ id: 'wh-2', enabled: false });
    const list = [first, second];

    const updated = toggleWebhookEnabledAt(list, 0, false);
    expect(updated).not.toBe(list);
    expect(updated[0].enabled).toBe(false);
    expect(updated[1]).toBe(second);
    expect(first.enabled).toBe(true);

    expect(toggleWebhookEnabledAt(list, -1, false)).toBe(list);
    expect(toggleWebhookEnabledAt(list, 2, false)).toBe(list);
  });

  it('removes a webhook at the specified index immutably', () => {
    const first = makeWebhook({ id: 'wh-1' });
    const second = makeWebhook({ id: 'wh-2' });
    const list = [first, second];

    const remaining = removeWebhookAt(list, 0);
    expect(remaining).toEqual([second]);
    expect(list).toHaveLength(2);
  });
});
