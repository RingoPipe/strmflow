import { useEffect, useId } from 'react';
import { Plus, Save } from 'lucide-react';
import type { AppConfig } from '../types/config';
import { saveAppConfig, useAppConfig, useTasks } from '../stores/appDomainsStore';
import { useSubPageTitle } from '../stores/pageTitleStore';
import { UnsavedChangesBar } from './shared/UnsavedChangesBar';
import { LazyModalPresence } from './ui/LazyModalPresence';
import { PageHeader } from './ui/PageHeader';
import { TabPanel, UnderlineTabs } from './ui/UnderlineTabs';
import { btnPrimaryCls } from './ui/styles';
import { EmbyAuditTab } from './emby-plugin/EmbyAuditTab';
import { EmbyForceRefreshTab } from './emby-plugin/EmbyForceRefreshTab';
import { EmbyServerModal } from './emby-plugin/EmbyServerModal';
import { EmbyServersTable } from './emby-plugin/EmbyServersTable';
import { EmbyWebhookTab } from './emby-plugin/EmbyWebhookTab';
import { MoviePilotTab } from './emby-plugin/MoviePilotTab';
import type { EmbyPluginTab } from './emby-plugin/embyPluginTypes';
import { useEmbyPluginState } from './emby-plugin/useEmbyPluginState';

const TAB_LABELS: Record<EmbyPluginTab, string> = {
  servers: '服务器列表',
  refresh: '手动指定路径刷新',
  audit: '媒体库体检',
  webhook: 'Webhook 回调与同步删除',
  moviepilot: '识别与 MP 联动',
};

async function persistAppConfig(next: AppConfig): Promise<void> {
  await saveAppConfig(next);
}

interface EmbyPluginPanelProps {
  presetAuditTaskId?: string;
  onClearPresetAuditTaskId?: () => void;
}

export function EmbyPluginPanel({
  presetAuditTaskId,
  onClearPresetAuditTaskId,
}: EmbyPluginPanelProps = {}) {
  const config = useAppConfig();
  if (!config) return null;
  return (
    <EmbyPluginPanelContent
      config={config}
      presetAuditTaskId={presetAuditTaskId}
      onClearPresetAuditTaskId={onClearPresetAuditTaskId}
    />
  );
}

function EmbyPluginPanelContent({
  config,
  presetAuditTaskId,
  onClearPresetAuditTaskId,
}: {
  config: AppConfig;
  presetAuditTaskId?: string;
  onClearPresetAuditTaskId?: () => void;
}) {
  const tasks = useTasks();
  const state = useEmbyPluginState({ config, onSaveConfig: persistAppConfig });
  const { setTab } = state;

  useEffect(() => {
    if (presetAuditTaskId) {
      setTab('audit');
    }
  }, [presetAuditTaskId, setTab]);

  const tabsPrefix = useId();
  useSubPageTitle(TAB_LABELS[state.tab]);

  return (
    <div className="max-w-[1440px] mx-auto w-full space-y-5">
      <PageHeader
        title="媒体服务器"
        count={config.emby_servers.length}
        description="管理 Emby / Jellyfin 服务器接入、精准目录刷新、STRM 体检与 Webhook 双向同步删除回调"
        actions={
          state.tab === 'servers' ? (
            <button type="button" onClick={state.openAddServer} className={btnPrimaryCls}>
              <Plus className="h-3.5 w-3.5" aria-hidden="true" /> 添加服务器
            </button>
          ) : state.tab === 'webhook' ? (
            <button
              type="button"
              disabled={state.savingWebhook || !state.isWebhookDirty}
              aria-busy={state.savingWebhook || undefined}
              onClick={state.saveWebhookConfig}
              className={btnPrimaryCls}
            >
              <Save className="h-3.5 w-3.5" aria-hidden="true" />{' '}
              {state.savingWebhook ? '保存中...' : '保存配置'}
            </button>
          ) : state.tab === 'moviepilot' ? (
            <button
              type="button"
              disabled={state.savingMp || !state.isMpDirty}
              aria-busy={state.savingMp || undefined}
              onClick={state.saveMpConfig}
              className={btnPrimaryCls}
            >
              <Save className="h-3.5 w-3.5" aria-hidden="true" />{' '}
              {state.savingMp ? '保存中...' : '保存配置'}
            </button>
          ) : undefined
        }
      />

      <UnderlineTabs
        ariaLabel="Emby / Jellyfin 媒体库视图"
        idPrefix={tabsPrefix}
        tabs={[
          { key: 'servers', label: '服务器列表', count: config.emby_servers.length },
          { key: 'refresh', label: '手动指定路径刷新' },
          { key: 'audit', label: '媒体库体检' },
          { key: 'webhook', label: 'Webhook 回调与同步删除' },
          { key: 'moviepilot', label: '识别与 MP 联动' },
        ]}
        active={state.tab}
        onChange={state.setTab}
      />

      <TabPanel
        id={`${tabsPrefix}-panel-${state.tab}`}
        labelledBy={`${tabsPrefix}-tab-${state.tab}`}
      >
        {state.tab === 'servers' && (
          <EmbyServersTable
            servers={config.emby_servers}
            testingServerId={state.testingServerId}
            onToggleEnabled={state.toggleServerEnabled}
            onTestServer={state.testServerInline}
            onEditServer={state.openEditServer}
            onDeleteServer={state.deleteServer}
          />
        )}

        {state.tab === 'refresh' && (
          <EmbyForceRefreshTab
            servers={config.emby_servers}
            form={{
              forceServerId: state.forceServerId,
              forcePath: state.forcePath,
              forcePathError: state.forcePathError,
              refreshMode: state.refreshMode,
              cloudMetaSync: state.cloudMetaSync,
              inspectResult: state.inspectResult,
              inspectLoading: state.inspectLoading,
              inspectError: state.inspectError,
              replaceAllMeta: state.replaceAllMeta,
              replaceAllImages: state.replaceAllImages,
              syncExternalSubtitles: state.syncExternalSubtitles,
              extractMissingMediaInfo: state.extractMissingMediaInfo,
            }}
            forcing={state.forcing}
            forceLogs={state.forceLogs}
            actions={{
              onChangeServerId: state.setForceServerId,
              onChangePath: state.setForcePath,
              onChangeRefreshMode: state.setRefreshMode,
              onChangeCloudMetaSync: state.setCloudMetaSync,
              onChangeReplaceAllMeta: state.setReplaceAllMeta,
              onChangeReplaceAllImages: state.setReplaceAllImages,
              onChangeSyncExternalSubtitles: state.setSyncExternalSubtitles,
              onChangeExtractMissingMediaInfo: state.setExtractMissingMediaInfo,
              onForceRefresh: state.runForceRefresh,
            }}
          />
        )}

        {state.tab === 'audit' && (
          <EmbyAuditTab
            servers={config.emby_servers}
            tasks={tasks}
            presetTaskId={presetAuditTaskId}
            onClearPresetTaskId={onClearPresetAuditTaskId}
          />
        )}

        {state.tab === 'webhook' && (
          <EmbyWebhookTab
            webhookCfg={state.webhookCfg}
            webhookUrlInfo={state.webhookUrlInfo}
            serverWebhookUrls={state.serverWebhookUrls}
            onChangeWebhookCfg={state.setWebhookCfg}
            onResetSecret={state.resetWebhookSecret}
          />
        )}

        {state.tab === 'moviepilot' && (
          <MoviePilotTab
            mpCfg={state.mpCfg}
            testingMp={state.testingMp}
            syncingMp={state.syncingMp}
            testingParse={state.testingParse}
            parseResult={state.parseResult}
            onChangeMpCfg={state.setMpCfg}
            onTestConnection={() => void state.testMpConnection()}
            onSyncTemplates={() => void state.syncMpTemplates()}
            onTestParse={(sample, kind) => void state.testMpParse(sample, kind)}
          />
        )}
      </TabPanel>

      <UnsavedChangesBar
        dirty={state.hasUnsavedChanges}
        saving={state.savingUnsavedChanges}
        message={state.unsavedChangesMessage}
        onDiscard={state.discardAllDirtyConfigs}
        onSave={() => void state.saveAllDirtyConfigs()}
        saveLabel="保存配置"
      />

      <LazyModalPresence data={state.editSrv}>
        {(editSrv, open) => (
          <EmbyServerModal
            open={open}
            editing={editSrv}
            dirty={state.editSrvDirty}
            saving={state.savingServer}
            testing={state.testingEditingServer}
            fieldErrors={state.serverFieldErrors}
            tasks={tasks}
            testInfo={state.testInfo}
            onChangeItem={state.updateEditingServer}
            onTestConnection={state.testEditingServer}
            onSave={state.saveServer}
            onClose={state.closeServerModal}
            onSelectLibraryLocation={state.jumpToForceRefresh}
          />
        )}
      </LazyModalPresence>
    </div>
  );
}
