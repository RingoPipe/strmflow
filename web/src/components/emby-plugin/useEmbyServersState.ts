import { useEffect, useRef, useState } from 'react';
import type { AppConfig, EmbyServerConfig, EmbyTestResult } from '../../types/config';
import { integrationsApi } from '../../api/integrations';
import { useAbortableRequest } from '../../hooks/useAbortableRequest';
import { useConfigArrayModal } from '../../hooks/useConfigArrayModal';
import { notify } from '../../stores/toastStore';
import { useConfirm } from '../ui/confirmContext';
import { getErrorMessage } from '../../utils/error';
import { runMutation } from '../../utils/runMutation';
import {
  createDefaultEmbyServer,
  validateEmbyServer,
  validateEmbyServerFields,
} from './embyPluginHelpers';

interface UseEmbyServersStateParams {
  config: AppConfig;
  onSaveConfig: (next: AppConfig) => Promise<void>;
  onServerDeleted: (serverId: string) => void;
}

export function useEmbyServersState({
  config,
  onSaveConfig,
  onServerDeleted,
}: UseEmbyServersStateParams) {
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
  const mountedRef = useRef(true);
  const deletingRef = useRef(false);
  const togglingRef = useRef(false);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);
  const { run: runInlineServerTest } = useAbortableRequest();
  const {
    loading: testingEditingServer,
    run: runEditingServerTest,
    cancel: cancelEditingServerTest,
  } = useAbortableRequest();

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
    if (togglingRef.current) return;
    togglingRef.current = true;
    try {
      const list = [...config.emby_servers];
      list[idx] = { ...srv, enabled };
      await runMutation(() => onSaveConfig({ ...config, emby_servers: list }), notify);
    } finally {
      togglingRef.current = false;
    }
  };

  const testServerInline = async (srv: EmbyServerConfig) => {
    setTestingServerId(srv.id);
    await runInlineServerTest((signal) => integrationsApi.testEmbyServer(srv, { signal }), {
      onSuccess: (res) => {
        const libCount = Array.isArray(res?.libraries) ? res.libraries.length : 0;
        notify('success', `${res.server_name} v${res.version} (${libCount} 个媒体库)`);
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
    if (deletingRef.current) return;
    deletingRef.current = true;
    try {
      if (
        !(await confirmDialog({
          title: '删除服务器',
          message: `删除服务器「${srv.name}」？`,
          confirmLabel: '确认删除',
        })) ||
        !mountedRef.current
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
      if (deleted && mountedRef.current) {
        onServerDeleted(srv.id);
      }
    } finally {
      deletingRef.current = false;
    }
  };

  return {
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
  };
}
