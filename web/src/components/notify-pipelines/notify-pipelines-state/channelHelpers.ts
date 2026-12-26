import type { AppConfig, OutboundWebhookConfig } from '../../../types/config';
import { focusFirstInvalidControl } from '../../../hooks/useFieldErrors';
import type { NotifyChannelDraft } from '../notifyPanelHelpers';
import {
  sanitizeChannelDraftForSubmit,
  validateCustomHeaders,
  validateHttpEndpointUrl,
  validateTemplatePayload,
} from '../validationHelpers';

export function mergeChannelDraftIntoConfig(
  config: AppConfig,
  channelDraft: NotifyChannelDraft
): AppConfig {
  const sanitized = sanitizeChannelDraftForSubmit(channelDraft);
  return {
    ...config,
    telegram: sanitized.telegram,
    wechat: sanitized.wechat,
    custom_notify: sanitized.custom_notify,
  };
}

export function scheduleFocusFirstInvalidControl(): () => void {
  if (typeof window !== 'undefined' && typeof window.requestAnimationFrame === 'function') {
    const rafId = window.requestAnimationFrame(() => focusFirstInvalidControl());
    return () => {
      if (typeof window.cancelAnimationFrame === 'function') {
        window.cancelAnimationFrame(rafId);
      }
    };
  }
  focusFirstInvalidControl();
  return () => {};
}

export function validateOutboundWebhookFields(item: OutboundWebhookConfig) {
  return {
    name: !item.name.trim() ? '请填写名称' : undefined,
    url: validateHttpEndpointUrl(item.url, {
      required: true,
      requiredMessage: '请填写接收 URL',
    }),
    headers: validateCustomHeaders(item.headers),
    custom_body_template:
      item.format === 'custom_template'
        ? validateTemplatePayload(item.custom_body_template, {
            required: true,
            requiredMessage: '请填写自定义 Body 模板',
          })
        : undefined,
  };
}

export function buildDeleteWebhookConfirmOptions(target: OutboundWebhookConfig | undefined) {
  const label = target?.name ? `「${target.name}」` : '';
  return {
    title: '删除下游 Webhook',
    message: `删除下游 Webhook${label}？`,
    confirmLabel: '确认删除',
  };
}
