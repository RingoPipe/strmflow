import { afterEach, describe, expect, it, vi } from 'vitest';
import type { AppConfig, OutboundWebhookConfig } from '../../../types/config';
import { createDefaultOutboundWebhook } from '../helpers';
import {
  buildDeleteWebhookConfirmOptions,
  mergeChannelDraftIntoConfig,
  scheduleFocusFirstInvalidControl,
  validateOutboundWebhookFields,
} from './channelHelpers';

const focusFirstInvalidControlMock = vi.hoisted(() => vi.fn());

vi.mock('../../../hooks/useFieldErrors', () => ({
  focusFirstInvalidControl: focusFirstInvalidControlMock,
}));

function makeWebhook(overrides: Partial<OutboundWebhookConfig> = {}): OutboundWebhookConfig {
  return {
    ...createDefaultOutboundWebhook(),
    name: 'Emby Refresh',
    url: 'https://example.com/hook',
    ...overrides,
  };
}

describe('notify-pipelines-state channelHelpers', () => {
  afterEach(() => {
    vi.restoreAllMocks();
    focusFirstInvalidControlMock.mockReset();
  });

  it('merges channel draft fields into config without mutating unrelated keys', () => {
    const baseConfig = {
      telegram: { enabled: false, chat_id: 'old' },
      wechat: { enabled: false, corpid: 'old', agentid: 'old', mode: 'app' },
      custom_notify: { enabled: false, url: 'old' },
      outbound_webhooks: [makeWebhook()],
    } as unknown as AppConfig;

    const draft = {
      telegram: { enabled: true, chat_id: '12345' },
      wechat: { enabled: true, corpid: 'corp', agentid: '100', mode: 'app' },
      custom_notify: { enabled: true, url: 'https://hook.test' },
    } as unknown as Parameters<typeof mergeChannelDraftIntoConfig>[1];

    const merged = mergeChannelDraftIntoConfig(baseConfig, draft);
    expect(merged.telegram).toBe(draft.telegram);
    expect(merged.wechat).toBe(draft.wechat);
    expect(merged.custom_notify).toBe(draft.custom_notify);
    expect(merged.outbound_webhooks).toBe(baseConfig.outbound_webhooks);
  });

  it('validates outbound webhook required name and url fields and allows empty or compact nested custom_body_template', () => {
    expect(validateOutboundWebhookFields(makeWebhook({ name: '  ', url: '' }))).toEqual({
      name: '请填写名称',
      url: '请填写接收 URL',
      headers: undefined,
      custom_body_template: undefined,
    });
    expect(validateOutboundWebhookFields(makeWebhook())).toEqual({
      name: undefined,
      url: undefined,
      headers: undefined,
      custom_body_template: undefined,
    });
    expect(
      validateOutboundWebhookFields(
        makeWebhook({ format: 'custom_template', custom_body_template: '   ' })
      )
    ).toEqual({
      name: undefined,
      url: undefined,
      headers: undefined,
      custom_body_template: undefined,
    });
    expect(
      validateOutboundWebhookFields(
        makeWebhook({
          format: 'custom_template',
          custom_body_template: '{"event":{"action":"{{ACTION}}"}}',
        })
      )
    ).toEqual({
      name: undefined,
      url: undefined,
      headers: undefined,
      custom_body_template: undefined,
    });
    expect(
      validateOutboundWebhookFields(
        makeWebhook({
          format: 'custom_template',
          custom_body_template: 'bad\u0000template',
        })
      ).custom_body_template
    ).toContain('空字节');
  });

  it('builds delete confirmation dialog options with and without webhook name', () => {
    expect(buildDeleteWebhookConfirmOptions(makeWebhook({ name: 'Prod Hook' }))).toEqual({
      title: '删除下游 Webhook',
      message: '删除下游 Webhook「Prod Hook」？',
      confirmLabel: '确认删除',
    });
    expect(buildDeleteWebhookConfirmOptions(undefined)).toEqual({
      title: '删除下游 Webhook',
      message: '删除下游 Webhook？',
      confirmLabel: '确认删除',
    });
  });

  it('focuses first invalid control via requestAnimationFrame or direct fallback', () => {
    const rafSpy = vi
      .spyOn(window, 'requestAnimationFrame')
      .mockImplementation((cb: FrameRequestCallback) => {
        cb(0);
        return 1;
      });
    scheduleFocusFirstInvalidControl();
    expect(rafSpy).toHaveBeenCalledTimes(1);
    expect(focusFirstInvalidControlMock).toHaveBeenCalledTimes(1);

    focusFirstInvalidControlMock.mockReset();
    const origRaf = window.requestAnimationFrame;
    // @ts-expect-error exercising non-rAF fallback branch
    window.requestAnimationFrame = undefined;
    try {
      scheduleFocusFirstInvalidControl();
      expect(focusFirstInvalidControlMock).toHaveBeenCalledTimes(1);
    } finally {
      window.requestAnimationFrame = origRaf;
    }
  });
});
