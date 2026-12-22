import { useMemo, useState } from 'react';
import type { AppConfig, MoviePilotConfig, MpTemplateParseResult } from '../../types/config';
import { integrationsApi } from '../../api/integrations';
import { useAbortableRequest } from '../../hooks/useAbortableRequest';
import { useConfigDraft } from '../../hooks/useConfigDraft';
import { useUnsavedChangesGuard } from '../../hooks/useUnsavedChangesGuard';
import { notify } from '../../stores/toastStore';
import { getErrorMessage } from '../../utils/error';
import {
  buildEmbyServerWebhookUrls,
  buildEmbyWebhookUrl,
  generateRandomSecretHex,
} from './embyPluginHelpers';

const DEFAULT_MOVIEPILOT_CONFIG: MoviePilotConfig = {
  enabled: false,
  host: '',
  api_key: '',
  movie_rename_format: '',
  tv_rename_format: '',
  enable_recognize_fallback: false,
  timeout_seconds: 3,
};

interface UseEmbyIntegrationsStateParams {
  config: AppConfig;
  onSaveConfig: (next: AppConfig) => Promise<void>;
}

export function useEmbyIntegrationsState({ config, onSaveConfig }: UseEmbyIntegrationsStateParams) {
  const {
    draft: webhookCfg,
    setDraft: setWebhookCfg,
    isDirty,
    reset: resetWebhookDraft,
    runSave,
  } = useConfigDraft(config.emby_webhook);
  const [savingWebhook, setSavingWebhook] = useState(false);

  const normalizedMp = useMemo<MoviePilotConfig>(
    () => ({ ...DEFAULT_MOVIEPILOT_CONFIG, ...(config.moviepilot ?? {}) }),
    [config.moviepilot]
  );
  const {
    draft: mpCfg,
    setDraft: setMpCfg,
    isDirty: isMpDirty,
    reset: resetMpDraft,
    runSave: runSaveMp,
  } = useConfigDraft(normalizedMp);
  const [savingMp, setSavingMp] = useState(false);
  const { loading: testingMp, run: runTestMpConnection } = useAbortableRequest();
  const { loading: syncingMp, run: runSyncMpTemplates } = useAbortableRequest();
  const { loading: testingParse, run: runTestMpParse } = useAbortableRequest();
  const [parseResult, setParseResult] = useState<MpTemplateParseResult | null>(null);

  const hasUnsavedChanges = isDirty || isMpDirty;
  const savingUnsavedChanges = savingWebhook || savingMp;
  const unsavedChangesMessage =
    isDirty && isMpDirty
      ? 'Webhook 与 MoviePilot 配置有未保存的修改'
      : isMpDirty
        ? 'MoviePilot 联动配置有未保存的修改'
        : 'Webhook 回调配置有未保存的修改';

  useUnsavedChangesGuard(hasUnsavedChanges, { label: '媒体服务器' });

  const saveWebhookConfig = async () => {
    setSavingWebhook(true);
    try {
      await runSave(() => onSaveConfig({ ...config, emby_webhook: webhookCfg }));
      notify('success', 'Emby Webhook 配置已保存');
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setSavingWebhook(false);
    }
  };

  const resetWebhookSecret = () => {
    setWebhookCfg({
      ...webhookCfg,
      callback_secret: generateRandomSecretHex(16),
    });
  };

  const saveMpConfig = async () => {
    setSavingMp(true);
    try {
      await runSaveMp(() => onSaveConfig({ ...config, moviepilot: mpCfg }));
      notify('success', '识别模板与 MoviePilot 配置已保存');
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setSavingMp(false);
    }
  };

  const testMpConnection = async () => {
    const snapshot = mpCfg;
    await runTestMpConnection((signal) => integrationsApi.testMoviePilot(snapshot, { signal }), {
      onSuccess: (res) => {
        notify('success', res.message);
      },
      onError: (e) => {
        notify('error', getErrorMessage(e));
      },
    });
  };

  const syncMpTemplates = async () => {
    const snapshot = mpCfg;
    await runSyncMpTemplates(
      (signal) => integrationsApi.syncMoviePilotTemplates(snapshot, { signal }),
      {
        onSuccess: (res) => {
          if (res.movie_rename_format || res.tv_rename_format) {
            setMpCfg((prev) => ({
              ...prev,
              movie_rename_format: res.movie_rename_format || prev.movie_rename_format,
              tv_rename_format: res.tv_rename_format || prev.tv_rename_format,
            }));
          }
          notify('success', `${res.message}（请点击保存使其生效）`);
        },
        onError: (e) => {
          notify('error', getErrorMessage(e));
        },
      }
    );
  };

  const saveAllDirtyConfigs = async () => {
    if (isDirty && isMpDirty) {
      setSavingWebhook(true);
      setSavingMp(true);
      try {
        await runSave(() =>
          runSaveMp(() =>
            onSaveConfig({
              ...config,
              emby_webhook: webhookCfg,
              moviepilot: mpCfg,
            })
          )
        );
        notify('success', 'Webhook 与 MoviePilot 配置已保存');
      } catch (e: unknown) {
        notify('error', getErrorMessage(e));
      } finally {
        setSavingWebhook(false);
        setSavingMp(false);
      }
      return;
    }
    if (isMpDirty) {
      await saveMpConfig();
      return;
    }
    if (isDirty) {
      await saveWebhookConfig();
    }
  };

  const discardAllDirtyConfigs = () => {
    if (isDirty) resetWebhookDraft();
    if (isMpDirty) resetMpDraft();
  };

  const testMpParse = async (sample: string, mediaKind: string) => {
    const payload = {
      sample,
      media_kind: mediaKind,
      movie_rename_format: mpCfg.movie_rename_format,
      tv_rename_format: mpCfg.tv_rename_format,
    };
    await runTestMpParse((signal) => integrationsApi.testMoviePilotParse(payload, { signal }), {
      onSuccess: (res) => {
        setParseResult(res);
      },
      onError: (e) => {
        notify('error', getErrorMessage(e));
      },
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
    isWebhookDirty: isDirty,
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
