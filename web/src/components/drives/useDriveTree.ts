import { useState } from 'react';
import type {
  AccountDriveRole,
  AccountPool,
  ActiveJob,
  CloudNode,
  DriveRecord,
  GoogleAccount,
  TaskFolderMapping,
} from '../../types';
import type { AppDomainKey } from '../../hooks/useAppDomains';
import { useJobPollTrigger } from '../../hooks/useJobPollTrigger';
import { useCloudTreeBrowser } from '../shared/useCloudTreeBrowser';
import { useDriveDedupe } from './useDriveDedupe';
import { useDriveJobs } from './useDriveJobs';

export function createDefaultNewDrive(defaultAccountId = '') {
  return {
    drive_id: '',
    account_id: defaultAccountId,
    watch_account_id: '',
    drive_name: '',
    remark: '',
    is_team_drive: true,
  };
}

export function createDefaultImportForm(defaultAccountId = '') {
  return {
    sqlite_path: '',
    account_id: defaultAccountId,
  };
}

export interface UseDriveTreeParams {
  drives: DriveRecord[];
  accounts: GoogleAccount[];
  pools: AccountPool[];
  accountDriveRoles: AccountDriveRole[];
  activeJobs: ActiveJob[];
  jobsFetchedAt: number;
  presetDupDriveId?: string;
  onClearPresetDupDriveId?: () => void;
  onRefreshAll: (extraDomains?: AppDomainKey[]) => Promise<void>;
  onTriggerJobPoll: () => void;
  onCreateTaskFromFolders: (driveId: string, selectedFolders: TaskFolderMapping[]) => void;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}

export function useDriveTree({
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
}: UseDriveTreeParams) {
  const [subTab, setSubTab] = useState<'list' | 'tree' | 'duplicates'>('list');

  const [showAddModal, setShowAddModal] = useState(false);
  const [showImportModal, setShowImportModal] = useState(false);
  const [editDrive, setEditDrive] = useState<{
    original: DriveRecord;
    account_id: string;
    watch_account_id: string;
    pool_id: string;
    pull_concurrency_mode: 'auto' | 'manual';
    pull_concurrency: number;
    pull_stream_cap: number;
    drive_name: string;
    remark: string;
  } | null>(null);
  const [savingEdit, setSavingEdit] = useState(false);

  const defaultAccountId = accounts[0]?.id || '';
  const [newDrive, setNewDrive] = useState(() => createDefaultNewDrive(defaultAccountId));
  const [importForm, setImportForm] = useState(() => createDefaultImportForm(defaultAccountId));

  const resetNewDrive = () => {
    setNewDrive(createDefaultNewDrive(accounts[0]?.id || ''));
  };

  const resetImportForm = () => {
    setImportForm(createDefaultImportForm(accounts[0]?.id || ''));
  };

  const openAddDriveModal = () => {
    resetNewDrive();
    setShowAddModal(true);
  };

  const closeAddDriveModal = () => {
    setShowAddModal(false);
    resetNewDrive();
  };

  const openImportBenchDbModal = () => {
    resetImportForm();
    setShowImportModal(true);
  };

  const closeImportBenchDbModal = () => {
    setShowImportModal(false);
    resetImportForm();
  };

  const { triggerNow: triggerJobPoll, schedulePoll: scheduleJobPoll } =
    useJobPollTrigger(onTriggerJobPoll);

  const {
    rootId: browserDriveId,
    setRootId: setBrowserDriveId,
    currentPath,
    breadcrumbs,
    items: treeItems,
    loading: loadingTree,
    browse: browseCloudTree,
  } = useCloudTreeBrowser<CloudNode>({
    initialRootId: drives[0]?.drive_id || '',
    onError: (err) => notify('error', err.message),
  });
  const [selectedMap, setSelectedMap] = useState<Record<string, TaskFolderMapping>>({});

  const jobs = useDriveJobs({
    activeJobs,
    triggerJobPoll,
    notify,
  });

  const dedupe = useDriveDedupe({
    initialDriveId: drives[0]?.drive_id || '',
    activeJobs,
    presetDupDriveId,
    onClearPresetDupDriveId,
    onSwitchToDuplicatesTab: () => setSubTab('duplicates'),
    onRefreshAll,
    triggerJobPoll,
    notify,
  });

  const openEditDriveModal = (d: DriveRecord) => {
    setEditDrive({
      original: d,
      account_id: d.account_id,
      watch_account_id: d.watch_account_id || '',
      pool_id: d.pool_id || '',
      pull_concurrency_mode: d.pull_concurrency_mode === 'manual' ? 'manual' : 'auto',
      pull_concurrency: d.pull_concurrency || 0,
      pull_stream_cap: d.pull_stream_cap || 0,
      drive_name: d.drive_name,
      remark: d.remark,
    });
  };

  const browseDrive = async (drive: DriveRecord, folderId = '', folderLabel = '') => {
    setSubTab('tree');
    await browseCloudTree(drive.drive_id, drive.drive_name, folderId, folderLabel);
  };

  const toggleSelectFolder = (item: CloudNode) => {
    const fullPath = currentPath === '/' ? `/${item.name}` : `${currentPath}/${item.name}`;
    setSelectedMap((prev) => {
      const next = { ...prev };
      if (next[item.id]) {
        delete next[item.id];
      } else {
        next[item.id] = {
          cloud_path: fullPath,
          cloud_folder_id: item.id,
          strm_sub_dir: item.name,
          local_mount_path: '',
        };
      }
      return next;
    });
  };

  const selectedList = Object.values(selectedMap);

  return {
    drives,
    accounts,
    pools,
    accountDriveRoles,
    activeJobs,
    jobsFetchedAt,
    onRefreshAll,
    triggerJobPoll,
    scheduleJobPoll,
    onCreateTaskFromFolders,
    notify,
    subTab,
    setSubTab,
    showAddModal,
    setShowAddModal,
    showImportModal,
    setShowImportModal,
    editDrive,
    setEditDrive,
    savingEdit,
    setSavingEdit,
    newDrive,
    setNewDrive,
    resetNewDrive,
    openAddDriveModal,
    closeAddDriveModal,
    importForm,
    setImportForm,
    resetImportForm,
    openImportBenchDbModal,
    closeImportBenchDbModal,
    browserDriveId,
    setBrowserDriveId,
    currentPath,
    breadcrumbs,
    treeItems,
    loadingTree,
    selectedMap,
    setSelectedMap,
    openEditDriveModal,
    browseDrive,
    toggleSelectFolder,
    selectedList,
    ...jobs,
    ...dedupe,
  };
}

export type DriveTreeController = ReturnType<typeof useDriveTree>;
