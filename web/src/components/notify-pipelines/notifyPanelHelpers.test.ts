import { describe, expect, it } from 'vitest';
import { makeConfig } from '../../test/fixtures';
import {
  collectNotifyChannelErrors,
  computeNotifyPanelMetrics,
  resolveTabForChannelError,
} from './notifyPanelHelpers';

describe('notifyPanelHelpers', () => {
  it('collects errors only for enabled channels unless requireWhenDisabled is true', () => {
    const cfg = makeConfig();
    const draft = {
      telegram: { ...cfg.telegram, enabled: false, chat_id: '' },
      wechat: { ...cfg.wechat, enabled: false, mode: 'app' as const, corpid: '', agentid: '' },
      custom_notify: { ...cfg.custom_notify, enabled: false, url: '' },
    };

    expect(collectNotifyChannelErrors(draft, ['telegram', 'wechat', 'custom'], false)).toEqual({});
    expect(collectNotifyChannelErrors(draft, ['telegram', 'wechat', 'custom'], true)).toEqual({
      'telegram.chat_id': '请填写 Chat ID',
      'wechat.corpid': '请填写 CorpID',
      'wechat.agentid': '请填写 AgentId',
      'custom.url': '请填写请求 URL',
    });
  });

  it('skips wechat app credentials when mode is webhook_bot', () => {
    const cfg = makeConfig();
    const draft = {
      telegram: { ...cfg.telegram, enabled: true, chat_id: '12345' },
      wechat: {
        ...cfg.wechat,
        enabled: true,
        mode: 'webhook_bot' as const,
        corpid: '',
        agentid: '',
      },
      custom_notify: { ...cfg.custom_notify, enabled: true, url: 'https://example.com/hook' },
    };

    expect(collectNotifyChannelErrors(draft, ['telegram', 'wechat', 'custom'], true)).toEqual({});
  });

  it('resolves the owning tab for each channel error field', () => {
    expect(resolveTabForChannelError('telegram.chat_id')).toBe('telegram');
    expect(resolveTabForChannelError('wechat.corpid')).toBe('wechat');
    expect(resolveTabForChannelError('wechat.agentid')).toBe('wechat');
    expect(resolveTabForChannelError('custom.url')).toBe('custom');
  });

  it('computes active channel counts and caps webhook health dots at 7', () => {
    const cfg = makeConfig();
    const draft = {
      telegram: { ...cfg.telegram, enabled: true },
      wechat: { ...cfg.wechat, enabled: false },
      custom_notify: { ...cfg.custom_notify, enabled: true },
    };
    const webhooks = Array.from({ length: 9 }, (_, i) => ({
      id: `wh-${i}`,
      name: `Hook ${i}`,
      enabled: i % 2 === 0,
      url: `http://127.0.0.1:900${i}/hook`,
      timeout_seconds: 30,
      secret: '',
      format: 'native_json' as const,
      notify_unmatched: true,
      expand_folder_delete: false,
      headers: {},
      custom_body_template: '',
      path_mappings: [],
      regex_mappings: [],
    }));

    const metrics = computeNotifyPanelMetrics(draft, webhooks);
    expect(metrics.activeChannels).toBe(2);
    expect(metrics.enabledWebhooks).toBe(5);
    expect(metrics.channelHealthStates).toEqual([
      'ok',
      'idle',
      'ok',
      'ok',
      'idle',
      'ok',
      'idle',
      'ok',
      'idle',
      'ok',
    ]);
  });
});
