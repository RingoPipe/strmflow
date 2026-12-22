import { useEffect, useMemo, useState } from 'react';
import type {
  AppConfig,
  EmbyServerConfig,
  EmbyTestResult,
  MoviePilotConfig,
  MpTemplateParseResult,
} from '../../types/config';
import { integrationsApi } from '../../api/integrations';
import { useAbortableRequest } from '../../hooks/useAbortableRequest';
import { useConfigArrayModal } from '../../hooks/useConfigArrayModal';
import { useConfigDraft } from '../../hooks/useConfigDraft';
import { useFieldErrors } from '../../hooks/useFieldErrors';
import { useUnsavedChangesGuard } from '../../hooks/useUnsavedChangesGuard';
import { notify } from '../../stores/toastStore';
import { useConfirm } from '../ui/confirmContext';
import { getErrorMessage } from '../../utils/error';
import { runMutation } from '../../utils/runMutation';
import type { EmbyPluginTab } from './embyPluginTypes';
import {
  buildEmbyServerWebhookUrls,
  buildEmbyWebhookUrl,
  createDefaultEmbyServer,
  generateRandomSecretHex,
  validateEmbyServer,
  validateEmbyServerFields,
  validateForceRefreshPath,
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

export function useEmbyPluginState({
  config,
  onSaveConfig,
}: {
  config: AppConfig;
  onSaveConfig: (next: AppConfig) => Promise<void>;
}) {
  const [tab, setTab] = useState<EmbyPluginTab>('servers');
  const confirmDialog = useConfirm();

  const {
    editing: editSrv,
    setEditing: setEditSrv,
    isDirty: editSrvDirty,
    saving: savingServer,
    fieldErrors: serverFieldErrors,
    save: saveServerInternal,
  } = useConfigArrayModal<EmbyServerConfig>({
    items: config.emby_servers,
    onSaveList: (list) => onSaveConfig({ ...config, emby_servers: list }),
    validate: validateEmbyServer,
    validateFields: validateEmbyServerFields,
    onSuccess: (msg) => notify('success', msg),
    onError: (msg) => notify('error', msg),
    successMessage: 'Emby 服务器已保存',
  });
  const [testInfo, setTestInfo] = useState<EmbyTestResult | null>(null);
  const [testingServerId, setTestingServerId] = useState<string | null>(null);
  const { run: runInlineServerTest } = useAbortableRequest();
  const {
    loading: testingEditingServer,
    run: runEditingServerTest,
    cancel: cancelEditingServerTest,
  } = useAbortableRequest();

  // Force refresh form
  const [rawForceServerId, setForceServerId] = useState('');
  const forceServerId = useMemo(() => {
    if (!rawForceServerId) return '';
    return config.emby_servers.some((s) => s.id === rawForceServerId) ? rawForceServerId : '';
  }, [config.emby_servers, rawForceServerId]);
  useEffect(() => {
    if (rawForceServerId && !config.emby_servers.some((s) => s.id === rawForceServerId)) {
      setForceServerId('');
    }
  }, [config.emby_servers, rawForceServerId]);
  const [forcePath, setForcePathState] = useState('');
  const forceFieldErrors = useFieldErrors<'forcePath'>();
  const setForcePath = (value: string) => {
    setForcePathState(value);
    forceFieldErrors.clearField('forcePath');
  };
  const [replaceAllMeta, setReplaceAllMeta] = useState(false);
  const [replaceAllImages, setReplaceAllImages] = useState(true);
  const [syncExternalSubtitles, setSyncExternalSubtitles] = useState(false);
  const [extractMissingMediaInfo, setExtractMissingMediaInfo] = useState(false);
  const [forcing, setForcing] = useState(false);
  const [forceLogs, setForceLogs] = useState<string[]>([]);

  // Webhook form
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

  const openAddServer = () => {
    cancelEditingServerTest();
    setTestInfo(null);
    setEditSrv({
      idx: -1,
      item: createDefaultEmbyServer(config.emby_servers.length),
    });
  };

  const openEditServer = (idx: number, srv: EmbyServerConfig) => {
    cancelEditingServerTest();
    setTestInfo(null);
    setEditSrv({ idx, item: structuredClone(srv) });
  };

  const closeServerModal = () => {
    cancelEditingServerTest();
    setEditSrv(null);
  };

  const updateEditingServer = (nextItem: EmbyServerConfig) => {
    setEditSrv((prev) => (prev ? { ...prev, item: nextItem } : prev));
  };

  const saveServer = async () => {
    if (await saveServerInternal()) {
      cancelEditingServerTest();
      setTestInfo(null);
    }
  };

  const toggleServerEnabled = async (idx: number, srv: EmbyServerConfig, enabled: boolean) => {
    const list = [...config.emby_servers];
    list[idx] = { ...srv, enabled };
    await runMutation(() => onSaveConfig({ ...config, emby_servers: list }), notify);
  };

  const testServerInline = async (srv: EmbyServerConfig) => {
    setTestingServerId(srv.id);
    await runInlineServerTest((signal) => integrationsApi.testEmbyServer(srv, { signal }), {
      onSuccess: (res) => {
        notify('success', `${res.server_name} v${res.version} (${res.libraries.length} 个媒体库)`);
      },
      onError: (e) => {
        notify('error', getErrorMessage(e));
      },
      onFinally: () => {
        setTestingServerId(null);
      },
    });
  };

  const testEditingServer = async () => {
    if (!editSrv) return;
    const target = editSrv.item;
    await runEditingServerTest((signal) => integrationsApi.testEmbyServer(target, { signal }), {
      onSuccess: (res) => {
        setTestInfo(res);
        notify('success', `连接成功: ${res.server_name} v${res.version}`);
      },
      onError: (e) => {
        notify('error', getErrorMessage(e));
      },
    });
  };

  const deleteServer = async (idx: number, srv: EmbyServerConfig) => {
    if (
      !(await confirmDialog({
        title: '删除服务器',
        message: `删除服务器「${srv.name}」？`,
        confirmLabel: '确认删除',
      }))
    ) {
      return;
    }
    const deleted = await runMutation(async () => {
      await onSaveConfig({
        ...config,
        emby_servers: config.emby_servers.filter((_, i) => i !== idx),
      });
      return true;
    }, notify);
    if (deleted) {
      setForceServerId((cur) => (cur === srv.id ? '' : cur));
    }
  };

  const jumpToForceRefresh = (serverId: string, location: string) => {
    if (serverId && !config.emby_servers.some((s) => s.id === serverId)) {
      notify('error', '请先保存该 Emby 服务器后再跳转强制刷新');
      return;
    }
    cancelEditingServerTest();
    setForceServerId(serverId);
    setForcePath(location);
    setEditSrv(null);
    setTab('refresh');
  };

  const runForceRefresh = async () => {
    const selectedServer = forceServerId
      ? config.emby_servers.find((s) => s.id === forceServerId)
      : undefined;
    if (selectedServer && !selectedServer.enabled) {
      notify('error', `服务器「${selectedServer.name}」已禁用，请先启用或切换目标服务器`);
      return;
    }
    const pathError = validateForceRefreshPath(forcePath);
    if (
      !forceFieldErrors.validate(() => ({
        forcePath: pathError || undefined,
      }))
    ) {
      if (pathError) notify('error', pathError);
      return;
    }
    setForcing(true);
    try {
      const res = await integrationsApi.embyForceRefresh({
        server_id: forceServerId || undefined,
        target_path: forcePath.trim(),
        replace_all_metadata: replaceAllMeta,
        replace_all_images: replaceAllImages,
        sync_external_subtitles: syncExternalSubtitles,
        extract_missing_media_info: extractMissingMediaInfo,
      });
      setForceLogs(res.results);
      if (res.partial_failure) {
        const failedCount = res.failed_count ?? 1;
        notify('error', `部分服务器刷新失败（${failedCount} 台失败），请查看下方日志`);
      } else {
        notify('success', '已下发刷新指令');
      }
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setForcing(false);
    }
  };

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
    tab,
    setTab,
    editSrv,
    editSrvDirty,
    savingServer,
    serverFieldErrors,
    testInfo,
    testingServerId,
    testingEditingServer,
    openAddServer,
    openEditServer,
    closeServerModal,
    updateEditingServer,
    saveServer,
    toggleServerEnabled,
    testServerInline,
    testEditingServer,
    deleteServer,
    jumpToForceRefresh,
    forceServerId,
    setForceServerId,
    forcePath,
    setForcePath,
    forcePathError: forceFieldErrors.errors.forcePath,
    replaceAllMeta,
    setReplaceAllMeta,
    replaceAllImages,
    setReplaceAllImages,
    syncExternalSubtitles,
    setSyncExternalSubtitles,
    extractMissingMediaInfo,
    setExtractMissingMediaInfo,
    forcing,
    forceLogs,
    runForceRefresh,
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
