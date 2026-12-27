import { useId } from 'react';
import type { ActiveJob } from '../types/common';
import type { TaskFolderMapping } from '../types/tasks';
import { PageHeader } from './ui/PageHeader';
import { UnderlineTabs } from './ui/UnderlineTabs';
import { useActiveJobsState } from '../stores/activeJobsStore';
import { useAccountsDomain, useDrives } from '../stores/appDomainsStore';
import { useSubPageTitle } from '../stores/pageTitleStore';
import { DrivesPanelHeaderActions } from './drives/DrivesPanelHeaderActions';
import { DrivesPanelModals } from './drives/DrivesPanelModals';
import { DrivesPanelTabContent } from './drives/DrivesPanelTabContent';
import { DRIVE_SUB_TAB_LABELS, buildDrivesTabs } from './drives/drivesPanelTabs';
import { useDriveTree } from './drives/useDriveTree';

export function DrivesPanel({
  activeJobs: activeJobsProp,
  jobsFetchedAt: jobsFetchedAtProp,
  presetDupDriveId,
  onClearPresetDupDriveId,
  onCreateTaskFromFolders,
}: {
  activeJobs?: ActiveJob[];
  jobsFetchedAt?: number;
  presetDupDriveId?: string;
  onClearPresetDupDriveId?: () => void;
  onCreateTaskFromFolders: (driveId: string, selectedFolders: TaskFolderMapping[]) => void;
}) {
  const drives = useDrives();
  const { accounts, pools, accountDriveRoles } = useAccountsDomain();
  const storeJobsState = useActiveJobsState();
  const activeJobs = activeJobsProp ?? storeJobsState.activeJobs;
  const jobsFetchedAt = jobsFetchedAtProp ?? storeJobsState.jobsFetchedAt;
  const ctrl = useDriveTree({
    drives,
    accounts,
    pools,
    accountDriveRoles,
    activeJobs,
    jobsFetchedAt,
    presetDupDriveId,
    onClearPresetDupDriveId,
    onCreateTaskFromFolders,
  });

  const tabsPrefix = useId();
  useSubPageTitle(DRIVE_SUB_TAB_LABELS[ctrl.subTab] ?? null);

  return (
    <div className="max-w-[1440px] mx-auto w-full space-y-5">
      <PageHeader
        title="网盘与目录树"
        count={drives.length}
        description="管理 Google Drive 共享盘与个人盘，维护本地 SQLite 目录树索引与实时 Push 推送通道"
        actions={
          ctrl.subTab === 'list' ? (
            <DrivesPanelHeaderActions
              onOpenImportModal={ctrl.openImportBenchDbModal}
              onOpenAddModal={ctrl.openAddDriveModal}
            />
          ) : undefined
        }
      />

      <UnderlineTabs
        ariaLabel="网盘管理视图"
        idPrefix={tabsPrefix}
        tabs={buildDrivesTabs(drives.length, ctrl.dupSummary?.total_duplicate_groups)}
        active={ctrl.subTab}
        onChange={(k) => {
          ctrl.setSubTab(k);
          if (k === 'tree' && ctrl.treeItems.length === 0 && !ctrl.loadingTree) {
            const targetDrive = drives.find((d) => d.drive_id === ctrl.browserDriveId) ?? drives[0];
            if (targetDrive) {
              void ctrl.browseDrive(targetDrive);
            }
          }
          if (k === 'duplicates' && !ctrl.dupSummary && !ctrl.loadingDup) {
            const targetDriveId =
              drives.find((d) => d.drive_id === ctrl.dupDriveId)?.drive_id ?? drives[0]?.drive_id;
            if (targetDriveId) {
              void ctrl.loadDuplicates(targetDriveId);
            }
          }
        }}
      />

      <DrivesPanelTabContent ctrl={ctrl} tabsPrefix={tabsPrefix} />
      <DrivesPanelModals ctrl={ctrl} />
    </div>
  );
}
