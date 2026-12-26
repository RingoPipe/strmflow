import type { AccountDriveRole, AccountPool, GoogleAccount } from '../../../types/accounts';
import type { ActiveJob } from '../../../types/common';
import {
  createDefaultOpenListConfig,
  parseOpenListConfig,
  type CloudProviderType,
  type DriveRecord,
  type OpenListSourceConfig,
} from '../../../types/drives';
import type { TaskFolderMapping } from '../../../types/tasks';

export type DriveSubTab = 'list' | 'tree' | 'duplicates';

export interface EditDriveState {
  original: DriveRecord;
  provider_type: CloudProviderType;
  openlist_config: OpenListSourceConfig;
  account_id: string;
  watch_account_id: string;
  pool_id: string;
  pull_concurrency_mode: 'auto' | 'manual';
  pull_concurrency: number;
  pull_stream_cap: number;
  drive_name: string;
  remark: string;
}

export interface NewDriveDraft {
  provider_type: CloudProviderType;
  openlist_config: OpenListSourceConfig;
  drive_id: string;
  account_id: string;
  watch_account_id: string;
  drive_name: string;
  remark: string;
  is_team_drive: boolean;
}

export function createDefaultNewDrive(defaultAccountId = ''): NewDriveDraft {
  return {
    provider_type: 'google_drive',
    openlist_config: createDefaultOpenListConfig(),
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

export function createEditDriveState(d: DriveRecord): EditDriveState {
  return {
    original: d,
    provider_type: d.provider_type === 'open_list' ? 'open_list' : 'google_drive',
    openlist_config: parseOpenListConfig(d.provider_config_json),
    account_id: d.account_id,
    watch_account_id: d.watch_account_id || '',
    pool_id: d.pool_id || '',
    pull_concurrency_mode: d.pull_concurrency_mode === 'manual' ? 'manual' : 'auto',
    pull_concurrency: d.pull_concurrency || 0,
    pull_stream_cap: d.pull_stream_cap || 0,
    drive_name: d.drive_name,
    remark: d.remark,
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
  onCreateTaskFromFolders: (driveId: string, selectedFolders: TaskFolderMapping[]) => void;
}
