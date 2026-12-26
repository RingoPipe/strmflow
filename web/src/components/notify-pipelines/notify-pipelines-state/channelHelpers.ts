import type { AppConfig, OutboundWebhookConfig } from '../../../types/config';
import { focusFirstInvalidControl } from '../../../hooks/useFieldErrors';
import type { NotifyChannelDraft } from '../notifyPanelHelpers';

export function mergeChannelDraftIntoConfig(
  config: AppConfig,
  channelDraft: NotifyChannelDraft
): AppConfig {
  return {
    ...config,
    telegram: channelDraft.telegram,
    wechat: channelDraft.wechat,
    custom_notify: channelDraft.custom_notify,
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
    url: !item.url.trim() ? '请填写接收 URL' : undefined,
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
