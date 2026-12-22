import { useState } from 'react';
import type { AppConfig } from '../../types/config';
import { notify } from '../../stores/toastStore';
import type { EmbyPluginTab } from './embyPluginTypes';
import { useEmbyForceRefresh } from './useEmbyForceRefresh';
import { useEmbyIntegrationsState } from './useEmbyIntegrationsState';
import { useEmbyServersState } from './useEmbyServersState';

export function useEmbyPluginState({
  config,
  onSaveConfig,
}: {
  config: AppConfig;
  onSaveConfig: (next: AppConfig) => Promise<void>;
}) {
  const [tab, setTab] = useState<EmbyPluginTab>('servers');
  const forceRefresh = useEmbyForceRefresh(config.emby_servers);
  const servers = useEmbyServersState({
    config,
    onSaveConfig,
    onServerDeleted: (serverId) => {
      forceRefresh.setForceServerId((cur) => (cur === serverId ? '' : cur));
    },
  });
  const integrations = useEmbyIntegrationsState({ config, onSaveConfig });

  const jumpToForceRefresh = (serverId: string, location: string) => {
    if (serverId && !config.emby_servers.some((s) => s.id === serverId)) {
      notify('error', '请先保存该 Emby 服务器后再跳转强制刷新');
      return;
    }
    servers.closeServerModal();
    forceRefresh.setForceServerId(serverId);
    forceRefresh.setForcePath(location);
    setTab('refresh');
  };

  return {
    tab,
    setTab,
    ...servers,
    jumpToForceRefresh,
    ...forceRefresh,
    ...integrations,
  };
}
