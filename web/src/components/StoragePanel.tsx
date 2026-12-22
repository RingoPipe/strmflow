import { useId } from 'react';
import { Plus, RefreshCw, Save } from 'lucide-react';
import { saveAppConfig, useAppConfig, useTasks } from '../stores/appDomainsStore';
import { useSubPageTitle } from '../stores/pageTitleStore';
import { UnsavedChangesBar } from './shared/UnsavedChangesBar';
import { LazyModalPresence } from './ui/LazyModalPresence';
import { PageHeader } from './ui/PageHeader';
import { TabPanel, UnderlineTabs } from './ui/UnderlineTabs';
import { btnPrimaryCls, btnSecondaryCls } from './ui/styles';
import { AlistTargetModal } from './storage/AlistTargetModal';
import { AlistTargetsTab } from './storage/AlistTargetsTab';
import { MountCheckModal } from './storage/MountCheckModal';
import { MountChecksTab } from './storage/MountChecksTab';
import { RcloneTargetModal } from './storage/RcloneTargetModal';
import { RcloneTargetsTab } from './storage/RcloneTargetsTab';
import { SharedRegexTab } from './storage/SharedRegexTab';
import { useStoragePanel } from './storage/useStoragePanel';
import type { AppConfig } from '../types/config';

export function StoragePanel() {
  const config = useAppConfig();
  if (!config) return null;
  return <StoragePanelContent config={config} />;
}

function StoragePanelContent({ config }: { config: AppConfig }) {
  const tasks = useTasks();
  const handleSaveConfig = async (next: AppConfig) => {
    await saveAppConfig(next);
  };
  const ctrl = useStoragePanel({ config, tasks, onSaveConfig: handleSaveConfig });
  const tabsPrefix = useId();
  const tabLabels: Record<string, string> = {
    rclone: 'Rclone 实例',
    shared_regex: 'Rclone 全局正则映射',
    alist: 'Alist 实例',
    mount: '掉盘检测',
  };
  useSubPageTitle(tabLabels[ctrl.tab] ?? null);

  return (
    <div className="space-y-5">
      <PageHeader
        title="挂载与缓存"
        description="管理 Rclone VFS 缓存热刷新、全局路径正则映射、Alist 缓存实例与掉盘检测探针"
        actions={
          ctrl.tab === 'rclone' ? (
            <>
              {config.rclone_targets.length > 0 && (
                <button
                  type="button"
                  disabled={ctrl.refreshingRclone}
                  onClick={() => void ctrl.refreshAllRclone()}
                  className={btnSecondaryCls}
                >
                  <RefreshCw
                    className={`h-3.5 w-3.5 ${ctrl.refreshingRclone ? 'animate-spin' : ''}`}
                    aria-hidden="true"
                  />
                  <span>刷新 Rclone 缓存</span>
                </button>
              )}
              <button type="button" onClick={ctrl.openAddRclone} className={btnPrimaryCls}>
                <Plus className="h-3.5 w-3.5" aria-hidden="true" /> 添加 Rclone
              </button>
            </>
          ) : ctrl.tab === 'alist' ? (
            <button type="button" onClick={ctrl.openAddAlist} className={btnPrimaryCls}>
              <Plus className="h-3.5 w-3.5" aria-hidden="true" /> 添加 Alist
            </button>
          ) : ctrl.tab === 'mount' ? (
            <button type="button" onClick={ctrl.openAddMount} className={btnPrimaryCls}>
              <Plus className="h-3.5 w-3.5" aria-hidden="true" /> 添加检测组
            </button>
          ) : (
            <button
              type="button"
              disabled={ctrl.saving || !ctrl.isDirty}
              onClick={ctrl.saveSharedRegex}
              className={btnPrimaryCls}
            >
              <Save className="h-3.5 w-3.5" aria-hidden="true" />{' '}
              {ctrl.saving ? '保存中...' : '保存规则'}
            </button>
          )
        }
      />

      <UnderlineTabs
        ariaLabel="存储与挂载视图"
        idPrefix={tabsPrefix}
        tabs={[
          { key: 'rclone', label: 'Rclone 实例', count: config.rclone_targets.length },
          {
            key: 'shared_regex',
            label: 'Rclone 全局正则映射',
            count: config.rclone_shared_mappings.length,
          },
          { key: 'alist', label: 'Alist 实例', count: config.alist_targets.length },
          { key: 'mount', label: '掉盘检测', count: config.mount_checks.length },
        ]}
        active={ctrl.tab}
        onChange={ctrl.setTab}
      />

      <TabPanel id={`${tabsPrefix}-panel-${ctrl.tab}`} labelledBy={`${tabsPrefix}-tab-${ctrl.tab}`}>
        {ctrl.tab === 'rclone' && (
          <RcloneTargetsTab
            targets={config.rclone_targets}
            onToggle={ctrl.toggleRclone}
            onTest={ctrl.testRclone}
            onEdit={ctrl.openEditRclone}
            onDelete={ctrl.deleteRclone}
          />
        )}

        {ctrl.tab === 'shared_regex' && (
          <SharedRegexTab rules={ctrl.sharedRegex} onChange={ctrl.setSharedRegex} />
        )}

        {ctrl.tab === 'alist' && (
          <AlistTargetsTab
            targets={config.alist_targets}
            onToggle={ctrl.toggleAlist}
            onTest={ctrl.testAlist}
            onEdit={ctrl.openEditAlist}
            onDelete={ctrl.deleteAlist}
          />
        )}

        {ctrl.tab === 'mount' && (
          <MountChecksTab
            checks={config.mount_checks}
            onToggle={ctrl.toggleMount}
            onTest={ctrl.testMount}
            onEdit={ctrl.openEditMount}
            onDelete={ctrl.deleteMount}
          />
        )}
      </TabPanel>

      <UnsavedChangesBar
        dirty={ctrl.isDirty}
        saving={ctrl.saving}
        onDiscard={ctrl.reset}
        onSave={ctrl.saveSharedRegex}
        saveLabel="保存规则"
      />

      <LazyModalPresence data={ctrl.editRc}>
        {(editRc, open) => (
          <RcloneTargetModal
            open={open}
            editing={editRc}
            dirty={ctrl.editRcDirty}
            saving={ctrl.savingRc}
            fieldErrors={ctrl.rcFieldErrors}
            sharedRegexMappings={config.rclone_shared_mappings}
            onChange={ctrl.setEditRc}
            onClose={() => ctrl.setEditRc(null)}
            onTest={ctrl.testRclone}
            onSave={ctrl.saveRcloneItem}
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence data={ctrl.editAl}>
        {(editAl, open) => (
          <AlistTargetModal
            open={open}
            editing={editAl}
            dirty={ctrl.editAlDirty}
            saving={ctrl.savingAl}
            fieldErrors={ctrl.alFieldErrors}
            onChange={ctrl.setEditAl}
            onClose={() => ctrl.setEditAl(null)}
            onTest={ctrl.testAlist}
            onSave={ctrl.saveAlistItem}
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence data={ctrl.editMount}>
        {(editMount, open) => (
          <MountCheckModal
            open={open}
            editing={editMount}
            dirty={ctrl.editMountDirty}
            saving={ctrl.savingMount}
            fieldErrors={ctrl.mountFieldErrors}
            onChange={ctrl.setEditMount}
            onClose={() => ctrl.setEditMount(null)}
            onSave={ctrl.saveMountItem}
          />
        )}
      </LazyModalPresence>
    </div>
  );
}
