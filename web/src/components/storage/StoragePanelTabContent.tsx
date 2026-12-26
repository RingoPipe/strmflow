import type { AppConfig } from '../../types/config';
import { TabPanel } from '../ui/UnderlineTabs';
import { AlistTargetsTab } from './AlistTargetsTab';
import { MountChecksTab } from './MountChecksTab';
import { RcloneTargetsTab } from './RcloneTargetsTab';
import { SharedRegexTab } from './SharedRegexTab';
import type { StoragePanelController } from './storagePanelTabs';

interface StoragePanelTabContentProps {
  config: AppConfig;
  ctrl: StoragePanelController;
  tabsPrefix: string;
}

export function StoragePanelTabContent({ config, ctrl, tabsPrefix }: StoragePanelTabContentProps) {
  return (
    <TabPanel id={`${tabsPrefix}-panel-${ctrl.tab}`} labelledBy={`${tabsPrefix}-tab-${ctrl.tab}`}>
      {ctrl.tab === 'rclone' && (
        <RcloneTargetsTab
          targets={config.rclone_targets}
          testingId={ctrl.testingRcloneId}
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
          testingId={ctrl.testingAlistId}
          onToggle={ctrl.toggleAlist}
          onTest={ctrl.testAlist}
          onEdit={ctrl.openEditAlist}
          onDelete={ctrl.deleteAlist}
        />
      )}

      {ctrl.tab === 'mount' && (
        <MountChecksTab
          checks={config.mount_checks}
          testingId={ctrl.testingMountId}
          onToggle={ctrl.toggleMount}
          onTest={ctrl.testMount}
          onEdit={ctrl.openEditMount}
          onDelete={ctrl.deleteMount}
        />
      )}
    </TabPanel>
  );
}
