import { useEffect, useRef, useState } from 'react';
import type { AppConfig } from '../../types/config';
import { useConfigDraft } from '../../hooks/useConfigDraft';
import { notify } from '../../stores/toastStore';
import { getErrorMessage } from '../../utils/error';
import {
  buildEmbyServerWebhookUrls,
  buildEmbyWebhookUrl,
  generateRandomSecretHex,
} from './embyPluginHelpers';

interface UseEmbyWebhookStateParams {
  config: AppConfig;
  onSaveConfig: (next: AppConfig) => Promise<void>;
}

export function useEmbyWebhookState({ config, onSaveConfig }: UseEmbyWebhookStateParams) {
  const {
    draft: webhookCfg,
    setDraft: setWebhookCfg,
    isDirty: isWebhookDirty,
    reset: resetWebhookDraft,
    runSave: runSaveWebhook,
  } = useConfigDraft(config.emby_webhook);
  const [savingWebhook, setSavingWebhook] = useState(false);
  const mountedRef = useRef(true);
  const savingRef = useRef(false);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const saveWebhookConfig = async () => {
    if (savingRef.current) return;
    savingRef.current = true;
    setSavingWebhook(true);
    try {
      await runSaveWebhook(() => onSaveConfig({ ...config, emby_webhook: webhookCfg }));
      if (mountedRef.current) {
        notify('success', 'Emby Webhook 配置已保存');
      }
    } catch (e: unknown) {
      if (mountedRef.current) {
        notify('error', getErrorMessage(e));
      }
    } finally {
      savingRef.current = false;
      if (mountedRef.current) {
        setSavingWebhook(false);
      }
    }
  };

  const resetWebhookSecret = () => {
    setWebhookCfg({
      ...webhookCfg,
      callback_secret: generateRandomSecretHex(16),
    });
  };

  const webhookUrlInfo = buildEmbyWebhookUrl(
    config.server.public_url,
    window.location.origin,
    webhookCfg.callback_secret
  );
  const serverWebhookUrls = buildEmbyServerWebhookUrls(
    config.server.public_url,
    window.location.origin,
    webhookCfg.callback_secret,
    config.emby_servers
  );

  return {
    webhookCfg,
    setWebhookCfg,
    webhookUrlInfo,
    serverWebhookUrls,
    isWebhookDirty,
    savingWebhook,
    setSavingWebhook,
    resetWebhookDraft,
    runSaveWebhook,
    saveWebhookConfig,
    resetWebhookSecret,
  };
}
