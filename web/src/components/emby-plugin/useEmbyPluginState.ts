import { useMemo, useState } from 'react';
import type {
  EmbyServerConfig,
  EmbyTestResult,
  MoviePilotConfig,
  MpTemplateParseResult,
} from '../../types';
import { integrationsApi } from '../../api/integrations';
import { useConfigArrayModal } from '../../hooks/useConfigArrayModal';
import { useConfigDraft } from '../../hooks/useConfigDraft';
import { useUnsavedChangesGuard } from '../../hooks/useUnsavedChangesGuard';
import { useConfirm } from '../UiPrimitives';
import { getErrorMessage } from '../../utils/error';
import { runMutation } from '../../utils/runMutation';
import type { EmbyPluginPanelProps, EmbyPluginTab } from './embyPluginTypes';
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
  notify,
}: Pick<EmbyPluginPanelProps, 'config' | 'onSaveConfig' | 'notify'>) {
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

  // Force refresh form
  const [forceServerId, setForceServerId] = useState('');
  const [forcePath, setForcePath] = useState('');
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
  const [testingMp, setTestingMp] = useState(false);
  const [syncingMp, setSyncingMp] = useState(false);
  const [testingParse, setTestingParse] = useState(false);
  const [parseResult, setParseResult] = useState<MpTemplateParseResult | null>(null);

  useUnsavedChangesGuard(isDirty || isMpDirty, { label: '媒体服务器' });

  const openAddServer = () => {
    setTestInfo(null);
    setEditSrv({
      idx: -1,
      item: createDefaultEmbyServer(config.emby_servers.length),
    });
  };

  const openEditServer = (idx: number, srv: EmbyServerConfig) => {
    setTestInfo(null);
    setEditSrv({ idx, item: structuredClone(srv) });
  };

  const closeServerModal = () => {
    setEditSrv(null);
  };

  const updateEditingServer = (nextItem: EmbyServerConfig) => {
    setEditSrv((prev) => (prev ? { ...prev, item: nextItem } : prev));
  };

  const saveServer = async () => {
    if (await saveServerInternal()) {
      setTestInfo(null);
    }
  };

  const toggleServerEnabled = async (idx: number, srv: EmbyServerConfig, enabled: boolean) => {
    const list = [...config.emby_servers];
    list[idx] = { ...srv, enabled };
    await runMutation(() => onSaveConfig({ ...config, emby_servers: list }), notify);
  };

  const testServerInline = async (srv: EmbyServerConfig) => {
    try {
      const res = await integrationsApi.testEmbyServer(srv);
      notify('success', `${res.server_name} v${res.version} (${res.libraries.length} 个媒体库)`);
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    }
  };

  const testEditingServer = async () => {
    if (!editSrv) return;
    try {
      const res = await integrationsApi.testEmbyServer(editSrv.item);
      setTestInfo(res);
      notify('success', `连接成功: ${res.server_name} v${res.version}`);
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    }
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
    await runMutation(
      () =>
        onSaveConfig({
          ...config,
          emby_servers: config.emby_servers.filter((_, i) => i !== idx),
        }),
      notify
    );
  };

  const jumpToForceRefresh = (serverId: string, location: string) => {
    setForceServerId(serverId);
    setForcePath(location);
    setEditSrv(null);
    setTab('refresh');
  };

  const runForceRefresh = async () => {
    const pathError = validateForceRefreshPath(forcePath);
    if (pathError) {
      notify('error', pathError);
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
      notify('success', '已下发刷新指令');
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
    setTestingMp(true);
    try {
      const res = await integrationsApi.testMoviePilot(mpCfg);
      notify('success', res.message);
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setTestingMp(false);
    }
  };

  const syncMpTemplates = async () => {
    setSyncingMp(true);
    try {
      const res = await integrationsApi.syncMoviePilotTemplates(mpCfg);
      if (res.movie_rename_format || res.tv_rename_format) {
        setMpCfg({
          ...mpCfg,
          movie_rename_format: res.movie_rename_format || mpCfg.movie_rename_format,
          tv_rename_format: res.tv_rename_format || mpCfg.tv_rename_format,
        });
      }
      notify('success', `${res.message}（请点击保存使其生效）`);
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setSyncingMp(false);
    }
  };

  const testMpParse = async (sample: string, mediaKind: string) => {
    setTestingParse(true);
    try {
      const res = await integrationsApi.testMoviePilotParse({
        sample,
        media_kind: mediaKind,
        movie_rename_format: mpCfg.movie_rename_format,
        tv_rename_format: mpCfg.tv_rename_format,
      });
      setParseResult(res);
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setTestingParse(false);
    }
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
  };
}
