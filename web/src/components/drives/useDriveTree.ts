import { useState } from 'react';
import { useJobPollTrigger } from '../../hooks/useJobPollTrigger';
import { refreshDrivesDomain } from '../../stores/appDomainsStore';
import { notify } from '../../stores/toastStore';
import {
  createDefaultImportForm,
  createDefaultNewDrive,
  type DriveSubTab,
  type UseDriveTreeParams,
} from './drive-tree/driveTreeForms';
import { useDriveFolderBrowser } from './drive-tree/useDriveFolderBrowser';
import { useDriveModalState } from './drive-tree/useDriveModalState';
import { useDriveDedupe } from './useDriveDedupe';
import { useDriveJobs } from './useDriveJobs';

export { createDefaultImportForm, createDefaultNewDrive, type UseDriveTreeParams };

export function useDriveTree({
  drives,
  accounts,
  pools,
  accountDriveRoles,
  activeJobs,
  jobsFetchedAt,
  presetDupDriveId,
  onClearPresetDupDriveId,
  onCreateTaskFromFolders,
}: UseDriveTreeParams) {
  const [subTab, setSubTab] = useState<DriveSubTab>('list');
  const { triggerNow: triggerJobPoll, schedulePoll: scheduleJobPoll } = useJobPollTrigger();

  const initialDriveId = drives[0]?.drive_id || '';
  const modalState = useDriveModalState({ accounts });
  const folderBrowser = useDriveFolderBrowser({
    initialDriveId,
    onSwitchToTreeTab: () => setSubTab('tree'),
  });
  const jobs = useDriveJobs({ activeJobs });
  const dedupe = useDriveDedupe({
    initialDriveId,
    activeJobs,
    presetDupDriveId,
    onClearPresetDupDriveId,
    onSwitchToDuplicatesTab: () => setSubTab('duplicates'),
  });

  return {
    drives,
    accounts,
    pools,
    accountDriveRoles,
    activeJobs,
    jobsFetchedAt,
    onRefreshAll: refreshDrivesDomain,
    triggerJobPoll,
    scheduleJobPoll,
    onCreateTaskFromFolders,
    notify,
    subTab,
    setSubTab,
    ...modalState,
    ...folderBrowser,
    ...jobs,
    ...dedupe,
  };
}

export type DriveTreeController = ReturnType<typeof useDriveTree>;
