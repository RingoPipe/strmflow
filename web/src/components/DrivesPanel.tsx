import { useId } from 'react';
import { Plus, Upload } from 'lucide-react';
import type {
  AccountDriveRole,
  AccountPool,
  ActiveJob,
  DriveRecord,
  GoogleAccount,
  TaskFolderMapping,
} from '../types';
import {
  PageHeader,
  TabPanel,
  UnderlineTabs,
  btnPrimaryCls,
  btnSecondaryCls,
} from './UiPrimitives';
import type { AppDomainKey } from '../hooks/useAppDomains';
import { useActiveJobsState } from '../stores/activeJobsStore';
import { useSubPageTitle } from '../stores/pageTitleStore';
import { AddDriveModal } from './drives/AddDriveModal';
import { DriveDedupeModal } from './drives/DriveDedupeModal';
import { DriveDuplicatesTab } from './drives/DriveDuplicatesTab';
import { DrivesListTab } from './drives/DrivesListTab';
import { DriveTreeTab } from './drives/DriveTreeTab';
import { EditDriveModal } from './drives/EditDriveModal';
import { ImportBenchDbModal } from './drives/ImportBenchDbModal';
import { useDriveTree } from './drives/useDriveTree';

export function DrivesPanel({
  drives,
  accounts,
  pools = [],
  accountDriveRoles = [],
  activeJobs: activeJobsProp,
  jobsFetchedAt: jobsFetchedAtProp,
  presetDupDriveId,
  onClearPresetDupDriveId,
  onRefreshAll,
  onTriggerJobPoll,
  onCreateTaskFromFolders,
  notify,
}: {
  drives: DriveRecord[];
  accounts: GoogleAccount[];
  pools?: AccountPool[];
  accountDriveRoles?: AccountDriveRole[];
  activeJobs?: ActiveJob[];
  jobsFetchedAt?: number;
  presetDupDriveId?: string;
  onClearPresetDupDriveId?: () => void;
  onRefreshAll: (extraDomains?: AppDomainKey[]) => Promise<void>;
  onTriggerJobPoll: () => void;
  onCreateTaskFromFolders: (driveId: string, selectedFolders: TaskFolderMapping[]) => void;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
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
    onRefreshAll,
    onTriggerJobPoll,
    onCreateTaskFromFolders,
    notify,
  });

  const tabsPrefix = useId();
  const subTabLabels: Record<string, string> = {
    list: '网盘列表',
    tree: '目录树浏览与选目录',
    duplicates: '重名检测与整合',
  };
  useSubPageTitle(subTabLabels[ctrl.subTab] ?? null);

  return (
    <div className="space-y-5">
      <PageHeader
        title="网盘与目录树"
        count={drives.length}
        description="管理 Google Drive 共享盘与个人盘，维护本地 SQLite 目录树索引与实时 Push 推送通道"
        actions={
          ctrl.subTab === 'list' ? (
            <>
              <button
                type="button"
                onClick={() => {
                  ctrl.setImportForm((f) => ({
                    ...f,
                    account_id: f.account_id || accounts[0]?.id || '',
                  }));
                  ctrl.setShowImportModal(true);
                }}
                className={btnSecondaryCls}
              >
                <Upload className="h-3.5 w-3.5" aria-hidden="true" /> 导入快照
              </button>
              <button
                type="button"
                onClick={() => {
                  ctrl.setNewDrive((d) => ({
                    ...d,
                    account_id: d.account_id || accounts[0]?.id || '',
                  }));
                  ctrl.setShowAddModal(true);
                }}
                className={btnPrimaryCls}
              >
                <Plus className="h-3.5 w-3.5" aria-hidden="true" /> 添加网盘
              </button>
            </>
          ) : undefined
        }
      />

      <UnderlineTabs
        ariaLabel="网盘管理视图"
        idPrefix={tabsPrefix}
        tabs={[
          { key: 'list', label: '网盘列表', count: drives.length },
          { key: 'tree', label: '目录树浏览与选目录' },
          {
            key: 'duplicates',
            label: '重名检测与整合',
            count: ctrl.dupSummary?.total_duplicate_groups,
          },
        ]}
        active={ctrl.subTab}
        onChange={(k) => {
          ctrl.setSubTab(k);
          if (k === 'tree' && ctrl.treeItems.length === 0 && drives[0]) {
            ctrl.browseDrive(drives[0]);
          }
          if (k === 'duplicates' && !ctrl.dupSummary && drives[0]) {
            ctrl.loadDuplicates(drives[0].drive_id);
          }
        }}
      />

      <TabPanel
        key={ctrl.subTab}
        id={`${tabsPrefix}-panel-${ctrl.subTab}`}
        labelledBy={`${tabsPrefix}-tab-${ctrl.subTab}`}
        className="animate-tab-enter"
      >
        {ctrl.subTab === 'list' && <DrivesListTab ctrl={ctrl} />}
        {ctrl.subTab === 'tree' && <DriveTreeTab ctrl={ctrl} />}
        {ctrl.subTab === 'duplicates' && <DriveDuplicatesTab ctrl={ctrl} />}
      </TabPanel>

      <AddDriveModal ctrl={ctrl} />
      <ImportBenchDbModal ctrl={ctrl} />
      <EditDriveModal ctrl={ctrl} />
      <DriveDedupeModal ctrl={ctrl} />
    </div>
  );
}
