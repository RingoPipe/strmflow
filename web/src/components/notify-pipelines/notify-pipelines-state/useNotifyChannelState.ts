import { useState } from 'react';
import type { AppConfig } from '../../../types/config';
import { integrationsApi } from '../../../api/integrations';
import { useConfigDraft } from '../../../hooks/useConfigDraft';
import { useFieldErrors } from '../../../hooks/useFieldErrors';
import { notify } from '../../../stores/toastStore';
import { runMutation } from '../../../utils/runMutation';
import {
  type NotifyChannelErrorField,
  collectNotifyChannelErrors,
  resolveTabForChannelError,
} from '../notifyPanelHelpers';
import type {
  CustomNotifyConfig,
  NotifyChannel,
  NotifyTab,
  TelegramConfig,
  WeChatConfig,
} from '../types';
import { mergeChannelDraftIntoConfig, scheduleFocusFirstInvalidControl } from './channelHelpers';

interface UseNotifyChannelStateOptions {
  config: AppConfig;
  tab: NotifyTab;
  setTab: (next: NotifyTab) => void;
  onSaveConfig: (next: AppConfig) => Promise<void>;
}

export function useNotifyChannelState({
  config,
  tab,
  setTab,
  onSaveConfig,
}: UseNotifyChannelStateOptions) {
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

  const saveAll = async () => {
    const next = collectNotifyChannelErrors(channelDraft, ['telegram', 'wechat', 'custom'], false);
    const firstKey = Object.keys(next)[0] as NotifyChannelErrorField | undefined;
    if (firstKey) {
      channelErrors.setErrors(next);
      const targetTab = resolveTabForChannelError(firstKey);
      if (tab !== targetTab) setTab(targetTab);
      scheduleFocusFirstInvalidControl();
      return;
    }
    channelErrors.clearAll();
    setSaving(true);
    try {
      await runMutation(async () => {
        await runSave(() => onSaveConfig(mergeChannelDraftIntoConfig(config, channelDraft)));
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
        const res = await integrationsApi.testMessageNotify(
          ch,
          mergeChannelDraftIntoConfig(config, channelDraft)
        );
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

  return {
    channelDraft,
    isDirty,
    saving,
    testing,
    channelErrors: channelErrors.errors,
    saveAll,
    testChannel,
    updateTelegram,
    updateWeChat,
    updateCustomNotify,
    discardChannelChanges,
  };
}
