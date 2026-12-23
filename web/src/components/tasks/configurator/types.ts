import type { AccountPool, GoogleAccount } from '../../../types/accounts';
import type { AppConfig } from '../../../types/config';
import type { DriveRecord } from '../../../types/drives';
import type { SyncTask, TaskFolderMapping } from '../../../types/tasks';
import type { TaskEditTab } from '../taskFormHelpers';
import type { TaskFieldErrors } from '../useTaskEditor';

export interface TaskConfiguratorModalProps {
  open?: boolean;
  editing: SyncTask;
  editTab: TaskEditTab;
  dirty?: boolean;
  saving?: boolean;
  fieldErrors?: TaskFieldErrors;
  drives: DriveRecord[];
  pools: AccountPool[];
  accounts: GoogleAccount[];
  config: AppConfig;
  onTabChange: (tab: TaskEditTab) => void;
  onChange: (next: SyncTask) => void;
  onSetMappings: (next: TaskFolderMapping[]) => void;
  onOpenDirPicker: (driveId: string) => void;
  onSave: () => void;
  onClose: () => void;
}
