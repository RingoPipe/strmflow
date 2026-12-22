import type { AppConfig, OutboundWebhookConfig } from '../../types/config';
import type { FieldErrors } from '../../hooks/useFieldErrors';
import type { NotifyChannel, NotifyTab } from './types';

export type NotifyChannelErrorField =
  'telegram.chat_id' | 'wechat.corpid' | 'wechat.agentid' | 'custom.url';

export interface NotifyChannelDraft {
  telegram: AppConfig['telegram'];
  wechat: AppConfig['wechat'];
  custom_notify: AppConfig['custom_notify'];
}

export const NOTIFY_TAB_LABELS: Record<NotifyTab, string> = {
  telegram: 'Telegram',
  wechat: '企业微信',
  custom: '自定义推送',
  webhook: '下游业务 Webhook',
};

export function collectNotifyChannelErrors(
  channelDraft: NotifyChannelDraft,
  channels: NotifyChannel[],
  requireWhenDisabled: boolean
): FieldErrors<NotifyChannelErrorField> {
  const next: FieldErrors<NotifyChannelErrorField> = {};
  if (
    channels.includes('telegram') &&
    (requireWhenDisabled || channelDraft.telegram.enabled) &&
    !channelDraft.telegram.chat_id.trim()
  ) {
    next['telegram.chat_id'] = '请填写 Chat ID';
  }
  if (
    channels.includes('wechat') &&
    (requireWhenDisabled || channelDraft.wechat.enabled) &&
    channelDraft.wechat.mode !== 'webhook_bot'
  ) {
    if (!channelDraft.wechat.corpid.trim()) {
      next['wechat.corpid'] = '请填写 CorpID';
    }
    if (!channelDraft.wechat.agentid.trim()) {
      next['wechat.agentid'] = '请填写 AgentId';
    }
  }
  if (
    channels.includes('custom') &&
    (requireWhenDisabled || channelDraft.custom_notify.enabled) &&
    !channelDraft.custom_notify.url.trim()
  ) {
    next['custom.url'] = '请填写请求 URL';
  }
  return next;
}

export function resolveTabForChannelError(errorKey: NotifyChannelErrorField): NotifyTab {
  if (errorKey.startsWith('telegram.')) return 'telegram';
  if (errorKey.startsWith('wechat.')) return 'wechat';
  return 'custom';
}

export interface NotifyPanelMetrics {
  activeChannels: number;
  enabledWebhooks: number;
  channelHealthStates: Array<'ok' | 'fail' | 'idle'>;
}

export function computeNotifyPanelMetrics(
  channelDraft: NotifyChannelDraft,
  outboundWebhooks: OutboundWebhookConfig[]
): NotifyPanelMetrics {
  const activeChannels = [
    channelDraft.telegram.enabled,
    channelDraft.wechat.enabled,
    channelDraft.custom_notify.enabled,
  ].filter(Boolean).length;
  const enabledWebhooks = outboundWebhooks.filter((w) => w.enabled).length;
  const channelHealthStates: Array<'ok' | 'fail' | 'idle'> = [
    channelDraft.telegram.enabled ? 'ok' : 'idle',
    channelDraft.wechat.enabled ? 'ok' : 'idle',
    channelDraft.custom_notify.enabled ? 'ok' : 'idle',
    ...outboundWebhooks.slice(0, 7).map((w) => (w.enabled ? ('ok' as const) : ('idle' as const))),
  ];
  return { activeChannels, enabledWebhooks, channelHealthStates };
}
