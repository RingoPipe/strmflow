import type { AppConfig, OutboundWebhookConfig } from '../../types/config';
import type { FieldErrors } from '../../hooks/useFieldErrors';
import type { NotifyChannel, NotifyTab } from './types';
import {
  validateCustomHeaders,
  validateHttpEndpointUrl,
  validateTemplatePayload,
} from './validationHelpers';

export type NotifyChannelErrorField =
  | 'telegram.chat_id'
  | 'telegram.api_base_url'
  | 'wechat.corpid'
  | 'wechat.agentid'
  | 'wechat.proxy_url'
  | 'wechat.default_pic_url'
  | 'wechat.default_link_url'
  | 'custom.url'
  | 'custom.headers'
  | 'custom.body_template';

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
  if (channels.includes('telegram') && (requireWhenDisabled || channelDraft.telegram.enabled)) {
    if (!channelDraft.telegram.chat_id.trim()) {
      next['telegram.chat_id'] = '请填写 Chat ID';
    }
    const apiBaseUrlErr = validateHttpEndpointUrl(channelDraft.telegram.api_base_url, {
      required: false,
    });
    if (apiBaseUrlErr) {
      next['telegram.api_base_url'] = apiBaseUrlErr;
    }
  }
  if (channels.includes('wechat') && (requireWhenDisabled || channelDraft.wechat.enabled)) {
    if (channelDraft.wechat.mode !== 'webhook_bot') {
      if (!channelDraft.wechat.corpid.trim()) {
        next['wechat.corpid'] = '请填写 CorpID';
      }
      if (!channelDraft.wechat.agentid.trim()) {
        next['wechat.agentid'] = '请填写 AgentId';
      }
    }
    const proxyUrlErr = validateHttpEndpointUrl(channelDraft.wechat.proxy_url, { required: false });
    if (proxyUrlErr) {
      next['wechat.proxy_url'] = proxyUrlErr;
    }
    const defaultPicUrlErr = validateHttpEndpointUrl(channelDraft.wechat.default_pic_url, {
      required: false,
    });
    if (defaultPicUrlErr) {
      next['wechat.default_pic_url'] = defaultPicUrlErr;
    }
    const defaultLinkUrlErr = validateHttpEndpointUrl(channelDraft.wechat.default_link_url, {
      required: false,
    });
    if (defaultLinkUrlErr) {
      next['wechat.default_link_url'] = defaultLinkUrlErr;
    }
  }
  if (channels.includes('custom') && (requireWhenDisabled || channelDraft.custom_notify.enabled)) {
    const customUrlErr = validateHttpEndpointUrl(channelDraft.custom_notify.url, {
      required: true,
      requiredMessage: '请填写请求 URL',
    });
    if (customUrlErr) {
      next['custom.url'] = customUrlErr;
    }
    const headersErr = validateCustomHeaders(channelDraft.custom_notify.headers);
    if (headersErr) {
      next['custom.headers'] = headersErr;
    }
    if (channelDraft.custom_notify.method !== 'GET') {
      const templateErr = validateTemplatePayload(channelDraft.custom_notify.body_template, {
        required: false,
      });
      if (templateErr) {
        next['custom.body_template'] = templateErr;
      }
    }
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
  outboundWebhooks: OutboundWebhookConfig[] | undefined
): NotifyPanelMetrics {
  const safeWebhooks = Array.isArray(outboundWebhooks) ? outboundWebhooks : [];
  const activeChannels = [
    channelDraft.telegram.enabled,
    channelDraft.wechat.enabled,
    channelDraft.custom_notify.enabled,
  ].filter(Boolean).length;
  const enabledWebhooks = safeWebhooks.filter((w) => w.enabled).length;
  const channelHealthStates: Array<'ok' | 'fail' | 'idle'> = [
    channelDraft.telegram.enabled ? 'ok' : 'idle',
    channelDraft.wechat.enabled ? 'ok' : 'idle',
    channelDraft.custom_notify.enabled ? 'ok' : 'idle',
    ...safeWebhooks.slice(0, 7).map((w) => (w.enabled ? ('ok' as const) : ('idle' as const))),
  ];
  return { activeChannels, enabledWebhooks, channelHealthStates };
}
