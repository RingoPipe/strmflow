import { useEffect, useRef } from 'react';
import type { AppConfig } from '../../types/config';
import { useUnsavedChangesGuard } from '../../hooks/useUnsavedChangesGuard';
import { notify } from '../../stores/toastStore';
import { getErrorMessage } from '../../utils/error';
import { isValidHttpUrl } from './embyPluginHelpers';
import { useEmbyWebhookState } from './useEmbyWebhookState';
import { useMoviePilotState } from './useMoviePilotState';

interface UseEmbyIntegrationsStateParams {
  config: AppConfig;
  onSaveConfig: (next: AppConfig) => Promise<void>;
}

export function useEmbyIntegrationsState({ config, onSaveConfig }: UseEmbyIntegrationsStateParams) {
  const {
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
  } = useEmbyWebhookState({ config, onSaveConfig });

  const {
    mpCfg,
    setMpCfg,
    isMpDirty,
    savingMp,
    setSavingMp,
    resetMpDraft,
    runSaveMp,
    saveMpConfig,
    testingMp,
    syncingMp,
    testingParse,
    parseResult,
    testMpConnection,
    syncMpTemplates,
    testMpParse,
  } = useMoviePilotState({ config, onSaveConfig });

  const hasUnsavedChanges = isWebhookDirty || isMpDirty;
  const savingUnsavedChanges = savingWebhook || savingMp;
  const unsavedChangesMessage =
    isWebhookDirty && isMpDirty
      ? 'Webhook 与 MoviePilot 配置有未保存的修改'
      : isMpDirty
        ? 'MoviePilot 联动配置有未保存的修改'
        : 'Webhook 回调配置有未保存的修改';

  const mountedRef = useRef(true);
  const savingAllRef = useRef(false);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useUnsavedChangesGuard(hasUnsavedChanges, { label: '媒体服务器' });

  const saveAllDirtyConfigs = async () => {
    if (isWebhookDirty && isMpDirty) {
      if (savingAllRef.current || savingWebhook || savingMp) return;
      if (mpCfg.host.trim() && !isValidHttpUrl(mpCfg.host)) {
        notify('error', 'MoviePilot 服务地址需为有效的 http:// 或 https:// URL');
        return;
      }
      const clampedTimeout = Math.min(
        15,
        Math.max(1, Number.isFinite(mpCfg.timeout_seconds) ? Math.floor(mpCfg.timeout_seconds) : 3)
      );
      savingAllRef.current = true;
      setSavingWebhook(true);
      setSavingMp(true);
      try {
        await runSaveWebhook(() =>
          runSaveMp(() =>
            onSaveConfig({
              ...config,
              emby_webhook: webhookCfg,
              moviepilot: { ...mpCfg, timeout_seconds: clampedTimeout },
            })
          )
        );
        if (mountedRef.current) {
          notify('success', 'Webhook 与 MoviePilot 配置已保存');
        }
      } catch (e: unknown) {
        if (mountedRef.current) {
          notify('error', getErrorMessage(e));
        }
      } finally {
        savingAllRef.current = false;
        if (mountedRef.current) {
          setSavingWebhook(false);
          setSavingMp(false);
        }
      }
      return;
    }
    if (isMpDirty) {
      await saveMpConfig();
      return;
    }
    if (isWebhookDirty) {
      await saveWebhookConfig();
    }
  };

  const discardAllDirtyConfigs = () => {
    if (isWebhookDirty) resetWebhookDraft();
    if (isMpDirty) resetMpDraft();
  };

  return {
    webhookCfg,
    setWebhookCfg,
    webhookUrlInfo,
    serverWebhookUrls,
    isWebhookDirty,
    savingWebhook,
    resetWebhookDraft,
    saveWebhookConfig,
    resetWebhookSecret,
    mpCfg,
    setMpCfg,
    isMpDirty,
    savingMp,
    resetMpDraft,
    saveMpConfig,
    testingMp,
    syncingMp,
    testingParse,
    parseResult,
    testMpConnection,
    syncMpTemplates,
    testMpParse,
    hasUnsavedChanges,
    savingUnsavedChanges,
    unsavedChangesMessage,
    saveAllDirtyConfigs,
    discardAllDirtyConfigs,
  };
}
