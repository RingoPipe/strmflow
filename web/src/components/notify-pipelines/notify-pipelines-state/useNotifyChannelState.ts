import { useEffect, useRef, useState } from 'react';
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
  const mountedRef = useRef(true);
  const savingRef = useRef(false);
  const testingRef = useRef(false);
  const cancelFocusRef = useRef<(() => void) | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      cancelFocusRef.current?.();
      cancelFocusRef.current = null;
    };
  }, []);

  const notifyIfMounted: typeof notify = (type, message, options) =>
    mountedRef.current ? notify(type, message, options) : 0;

  const saveAll = async () => {
    if (savingRef.current) return;
    const next = collectNotifyChannelErrors(channelDraft, ['telegram', 'wechat', 'custom'], false);
    const firstKey = Object.keys(next)[0] as NotifyChannelErrorField | undefined;
    if (firstKey) {
      channelErrors.setErrors(next);
      const targetTab = resolveTabForChannelError(firstKey);
      if (tab !== targetTab) setTab(targetTab);
      cancelFocusRef.current?.();
      cancelFocusRef.current = scheduleFocusFirstInvalidControl();
      return;
    }
    channelErrors.clearAll();
    savingRef.current = true;
    setSaving(true);
    try {
      await runMutation(async () => {
        await runSave(() => onSaveConfig(mergeChannelDraftIntoConfig(config, channelDraft)));
        notifyIfMounted('success', '通知配置已保存');
      }, notifyIfMounted);
    } finally {
      savingRef.current = false;
      if (mountedRef.current) {
        setSaving(false);
      }
    }
  };

  const testChannel = async (ch: NotifyChannel) => {
    if (testingRef.current) return;
    if (!channelErrors.validate(() => collectNotifyChannelErrors(channelDraft, [ch], true))) {
      return;
    }
    testingRef.current = true;
    setTesting(ch);
    try {
      await runMutation(async () => {
        const res = await integrationsApi.testMessageNotify(
          ch,
          mergeChannelDraftIntoConfig(config, channelDraft)
        );
        notifyIfMounted('success', res.message);
      }, notifyIfMounted);
    } finally {
      testingRef.current = false;
      if (mountedRef.current) {
        setTesting('');
      }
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
