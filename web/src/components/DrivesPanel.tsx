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
  LazyModalPresence,
  PageHeader,
  Skeleton,
  TabPanel,
  UnderlineTabs,
  btnPrimaryCls,
  btnSecondaryCls,
} from './UiPrimitives';
import type { AppDomainKey } from '../hooks/useAppDomains';
import { useActiveJobsState } from '../stores/activeJobsStore';
import { useSubPageTitle } from '../stores/pageTitleStore';
import { DrivesListTab } from './drives/DrivesListTab';
import { useDriveTree } from './drives/useDriveTree';
import { createRetryableLazy } from './shell/retryableLazy';
import { LazyChunkBoundary } from './ui/LazyChunkBoundary';
import { LazyModalSlot } from './ui/LazyModalSlot';

const driveTreeTabLoader = createRetryableLazy(() =>
  import('./drives/DriveTreeTab').then((m) => ({ default: m.DriveTreeTab }))
);
const driveDuplicatesTabLoader = createRetryableLazy(() =>
  import('./drives/DriveDuplicatesTab').then((m) => ({ default: m.DriveDuplicatesTab }))
);
const addDriveModalLoader = createRetryableLazy(() =>
  import('./drives/AddDriveModal').then((m) => ({ default: m.AddDriveModal }))
);
const importBenchDbModalLoader = createRetryableLazy(() =>
  import('./drives/ImportBenchDbModal').then((m) => ({ default: m.ImportBenchDbModal }))
);
const editDriveModalLoader = createRetryableLazy(() =>
  import('./drives/EditDriveModal').then((m) => ({ default: m.EditDriveModal }))
);
const driveDedupeModalLoader = createRetryableLazy(() =>
  import('./drives/DriveDedupeModal').then((m) => ({ default: m.DriveDedupeModal }))
);

function TabLoadingFallback() {
  return (
    <div className="space-y-3 py-4" role="status" aria-busy="true" aria-label="加载中">
      <Skeleton className="h-9 w-64" />
      <Skeleton className="h-36 w-full" />
    </div>
  );
}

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
        id={`${tabsPrefix}-panel-${ctrl.subTab}`}
        labelledBy={`${tabsPrefix}-tab-${ctrl.subTab}`}
      >
        {ctrl.subTab === 'list' && <DrivesListTab ctrl={ctrl} />}
        {ctrl.subTab === 'tree' && (
          <LazyChunkBoundary
            loader={driveTreeTabLoader}
            label="目录树浏览与选目录"
            fallback={<TabLoadingFallback />}
            resetKey={ctrl.subTab}
            render={(DriveTreeTab) => <DriveTreeTab ctrl={ctrl} />}
          />
        )}
        {ctrl.subTab === 'duplicates' && (
          <LazyChunkBoundary
            loader={driveDuplicatesTabLoader}
            label="重名检测与整合"
            fallback={<TabLoadingFallback />}
            resetKey={ctrl.subTab}
            render={(DriveDuplicatesTab) => <DriveDuplicatesTab ctrl={ctrl} />}
          />
        )}
      </TabPanel>

      <LazyModalPresence open={ctrl.showAddModal}>
        {(open) => (
          <LazyModalSlot
            loader={addDriveModalLoader}
            open={open}
            label="手动添加网盘"
            contextDescription="当前网盘列表状态已保留"
            onClose={() => ctrl.setShowAddModal(false)}
            render={(AddDriveModal) => <AddDriveModal ctrl={ctrl} />}
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence open={ctrl.showImportModal}>
        {(open) => (
          <LazyModalSlot
            loader={importBenchDbModalLoader}
            open={open}
            label="导入快照"
            contextDescription="当前网盘列表状态已保留"
            onClose={() => ctrl.setShowImportModal(false)}
            render={(ImportBenchDbModal) => <ImportBenchDbModal ctrl={ctrl} />}
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence data={ctrl.editDrive}>
        {(_activeDrive, open) => (
          <LazyModalSlot
            loader={editDriveModalLoader}
            open={open}
            label="编辑网盘"
            contextDescription="当前网盘列表状态已保留"
            onClose={() => !ctrl.savingEdit && ctrl.setEditDrive(null)}
            render={(EditDriveModal) => <EditDriveModal ctrl={ctrl} />}
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence open={ctrl.showDedupeModal}>
        {(open) => (
          <LazyModalSlot
            loader={driveDedupeModalLoader}
            open={open}
            label="一键整合"
            contextDescription="当前重名检测结果已保留"
            onClose={() => ctrl.setShowDedupeModal(false)}
            render={(DriveDedupeModal) => <DriveDedupeModal ctrl={ctrl} />}
          />
        )}
      </LazyModalPresence>
    </div>
  );
}
