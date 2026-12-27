import { useId } from 'react';
import { saveAppConfig, useAppConfig, useTasks } from '../stores/appDomainsStore';
import { useSubPageTitle } from '../stores/pageTitleStore';
import { UnsavedChangesBar } from './shared/UnsavedChangesBar';
import { PageHeader } from './ui/PageHeader';
import { UnderlineTabs } from './ui/UnderlineTabs';
import { StoragePanelHeaderActions } from './storage/StoragePanelHeaderActions';
import { StoragePanelModals } from './storage/StoragePanelModals';
import { StoragePanelTabContent } from './storage/StoragePanelTabContent';
import { STORAGE_TAB_LABELS, buildStorageTabs } from './storage/storagePanelTabs';
import { useStoragePanel } from './storage/useStoragePanel';
import type { AppConfig } from '../types/config';

async function persistAppConfig(next: AppConfig): Promise<void> {
  await saveAppConfig(next);
}

export function StoragePanel() {
  const config = useAppConfig();
  if (!config) return null;
  return <StoragePanelContent config={config} />;
}

function StoragePanelContent({ config }: { config: AppConfig }) {
  const tasks = useTasks();
  const ctrl = useStoragePanel({ config, tasks, onSaveConfig: persistAppConfig });
  const tabsPrefix = useId();
  useSubPageTitle(STORAGE_TAB_LABELS[ctrl.tab]);

  return (
    <div className="max-w-[1440px] mx-auto w-full space-y-5">
      <PageHeader
        title="挂载与缓存"
        description="管理 Rclone VFS 缓存热刷新、全局路径正则映射、Alist 缓存实例与掉盘检测探针"
        actions={
          <StoragePanelHeaderActions
            tab={ctrl.tab}
            rcloneTargetsCount={config.rclone_targets.length}
            refreshingRclone={ctrl.refreshingRclone}
            saving={ctrl.saving}
            isDirty={ctrl.isDirty}
            onRefreshAllRclone={ctrl.refreshAllRclone}
            onOpenAddRclone={ctrl.openAddRclone}
            onOpenAddAlist={ctrl.openAddAlist}
            onOpenAddMount={ctrl.openAddMount}
            onSaveSharedRegex={ctrl.saveSharedRegex}
          />
        }
      />

      <UnderlineTabs
        ariaLabel="存储与挂载视图"
        idPrefix={tabsPrefix}
        tabs={buildStorageTabs(config)}
        active={ctrl.tab}
        onChange={ctrl.setTab}
      />

      <StoragePanelTabContent config={config} ctrl={ctrl} tabsPrefix={tabsPrefix} />

      <UnsavedChangesBar
        dirty={ctrl.isDirty}
        saving={ctrl.saving}
        onDiscard={ctrl.reset}
        onSave={ctrl.saveSharedRegex}
        saveLabel="保存规则"
      />

      <StoragePanelModals sharedRegexMappings={config.rclone_shared_mappings} ctrl={ctrl} />
    </div>
  );
}
