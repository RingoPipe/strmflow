import { useState } from 'react';
import type { AppConfig, OutboundWebhookConfig } from '../../types/config';
import { integrationsApi } from '../../api/integrations';
import { useConfigArrayModal } from '../../hooks/useConfigArrayModal';
import { useConfigDraft } from '../../hooks/useConfigDraft';
import { focusFirstInvalidControl, useFieldErrors } from '../../hooks/useFieldErrors';
import { useUnsavedChangesGuard } from '../../hooks/useUnsavedChangesGuard';
import { saveAppConfig } from '../../stores/appDomainsStore';
import { useSubPageTitle } from '../../stores/pageTitleStore';
import { notify } from '../../stores/toastStore';
import { runMutation } from '../../utils/runMutation';
import { useConfirm } from '../ui/confirmContext';
import { createDefaultOutboundWebhook, removeWebhookAt, toggleWebhookEnabledAt } from './helpers';
import {
  NOTIFY_TAB_LABELS,
  type NotifyChannelErrorField,
  collectNotifyChannelErrors,
  computeNotifyPanelMetrics,
  resolveTabForChannelError,
} from './notifyPanelHelpers';
import type {
  CustomNotifyConfig,
  NotifyChannel,
  NotifyTab,
  TelegramConfig,
  WeChatConfig,
} from './types';

export function useNotifyPipelinesState(config: AppConfig) {
  const onSaveConfig = async (next: AppConfig) => {
    await saveAppConfig(next);
  };
  const [tab, setTab] = useState<NotifyTab>('telegram');
  const confirmDialog = useConfirm();
  const {
    draft: channelDraft,
    setDraft: setChannelDraft,
    isDirty,
    reset,
    runSave,
  } = useConfigDraft(config, {
    select: (cfg) => ({
      telegram: cfg.telegram,
      wechat: cfg.wechat,
      custom_notify: cfg.custom_notify,
    }),
  });
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState('');
  const channelErrors = useFieldErrors<NotifyChannelErrorField>();

  useSubPageTitle(NOTIFY_TAB_LABELS[tab]);
  useUnsavedChangesGuard(isDirty, { label: '消息与 Webhook' });

  const {
    editing: editWh,
    setEditing: setEditWh,
    isDirty: editWhDirty,
    saving: savingWh,
    fieldErrors: whFieldErrors,
    save: saveWebhookModal,
  } = useConfigArrayModal<OutboundWebhookConfig>({
    items: config.outbound_webhooks,
    onSaveList: (list) => onSaveConfig({ ...config, outbound_webhooks: list }),
    validateFields: (item) => ({
      name: !item.name.trim() ? '请填写名称' : undefined,
      url: !item.url.trim() ? '请填写接收 URL' : undefined,
    }),
    onSuccess: (msg) => notify('success', msg),
    onError: (msg) => notify('error', msg),
    successMessage: '下游 Webhook 已保存',
  });

  const saveAll = async () => {
    const next = collectNotifyChannelErrors(channelDraft, ['telegram', 'wechat', 'custom'], false);
    const firstKey = Object.keys(next)[0] as NotifyChannelErrorField | undefined;
    if (firstKey) {
      channelErrors.setErrors(next);
      const targetTab = resolveTabForChannelError(firstKey);
      if (tab !== targetTab) setTab(targetTab);
      if (typeof window !== 'undefined' && typeof window.requestAnimationFrame === 'function') {
        window.requestAnimationFrame(() => focusFirstInvalidControl());
      } else {
        focusFirstInvalidControl();
      }
      return;
    }
    channelErrors.clearAll();
    setSaving(true);
    try {
      await runMutation(async () => {
        await runSave(() =>
          onSaveConfig({
            ...config,
            telegram: channelDraft.telegram,
            wechat: channelDraft.wechat,
            custom_notify: channelDraft.custom_notify,
          })
        );
        notify('success', '通知配置已保存');
      }, notify);
    } finally {
      setSaving(false);
    }
  };

  const testChannel = async (ch: NotifyChannel) => {
    if (!channelErrors.validate(() => collectNotifyChannelErrors(channelDraft, [ch], true))) {
      return;
    }
    setTesting(ch);
    try {
      await runMutation(async () => {
        const res = await integrationsApi.testMessageNotify(ch, {
          ...config,
          telegram: channelDraft.telegram,
          wechat: channelDraft.wechat,
          custom_notify: channelDraft.custom_notify,
        });
        notify('success', res.message);
      }, notify);
    } finally {
      setTesting('');
    }
  };

  const updateTelegram = (telegram: TelegramConfig) => {
    if (telegram.chat_id !== channelDraft.telegram.chat_id || !telegram.enabled) {
      channelErrors.clearField('telegram.chat_id');
    }
    setChannelDraft((prev) => ({ ...prev, telegram }));
  };

  const updateWeChat = (wechat: WeChatConfig) => {
    if (
      wechat.corpid !== channelDraft.wechat.corpid ||
      !wechat.enabled ||
      wechat.mode === 'webhook_bot'
    ) {
      channelErrors.clearField('wechat.corpid');
    }
    if (
      wechat.agentid !== channelDraft.wechat.agentid ||
      !wechat.enabled ||
      wechat.mode === 'webhook_bot'
    ) {
      channelErrors.clearField('wechat.agentid');
    }
    setChannelDraft((prev) => ({ ...prev, wechat }));
  };

  const updateCustomNotify = (custom_notify: CustomNotifyConfig) => {
    if (custom_notify.url !== channelDraft.custom_notify.url || !custom_notify.enabled) {
      channelErrors.clearField('custom.url');
    }
    setChannelDraft((prev) => ({ ...prev, custom_notify }));
  };

  const discardChannelChanges = () => {
    channelErrors.clearAll();
    reset();
  };

  const openAddWebhook = () => {
    setEditWh({
      idx: -1,
      item: createDefaultOutboundWebhook(),
    });
  };

  const openEditWebhook = (idx: number, item: OutboundWebhookConfig) => {
    setEditWh({ idx, item });
  };

  const closeWebhookModal = () => {
    setEditWh(null);
  };

  const toggleWebhookEnabled = async (idx: number, enabled: boolean) => {
    await runMutation(
      () =>
        onSaveConfig({
          ...config,
          outbound_webhooks: toggleWebhookEnabledAt(config.outbound_webhooks, idx, enabled),
        }),
      notify
    );
  };

  const deleteWebhook = async (idx: number) => {
    const target = config.outbound_webhooks[idx];
    const label = target?.name ? `「${target.name}」` : '';
    if (
      !(await confirmDialog({
        title: '删除下游 Webhook',
        message: `删除下游 Webhook${label}？`,
        confirmLabel: '确认删除',
      }))
    ) {
      return;
    }
    await runMutation(
      () =>
        onSaveConfig({
          ...config,
          outbound_webhooks: removeWebhookAt(config.outbound_webhooks, idx),
        }),
      notify
    );
  };

  const metrics = computeNotifyPanelMetrics(channelDraft, config.outbound_webhooks);

  return {
    tab,
    setTab,
    channelDraft,
    isDirty,
    saving,
    testing,
    channelErrors: channelErrors.errors,
    editWh,
    setEditWh,
    editWhDirty,
    savingWh,
    whFieldErrors,
    saveWebhookModal,
    saveAll,
    testChannel,
    updateTelegram,
    updateWeChat,
    updateCustomNotify,
    discardChannelChanges,
    openAddWebhook,
    openEditWebhook,
    closeWebhookModal,
    toggleWebhookEnabled,
    deleteWebhook,
    metrics,
  };
}
