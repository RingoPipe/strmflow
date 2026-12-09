import type {
  AccountPool,
  ActiveJob,
  DriveRecord,
  GoogleAccount,
  SyncTask,
  SyncTriggerMode,
  TaskFolderMapping,
} from '../../../types';
import type { CarrierSummary } from '../../../utils/streamCalibration';
import type { DryRunMenuState } from '../DryRunMenu';

export type TaskStatusFilter = 'all' | 'on' | 'off';

export interface StatusFilterOption {
  key: TaskStatusFilter;
  label: string;
}

export interface TasksListTableProps {
  tasks: SyncTask[];
  filtered: SyncTask[];
  drives: DriveRecord[];
  pools: AccountPool[];
  accounts: GoogleAccount[];
  activeJobs: ActiveJob[];
  kw: string;
  statusFilter: TaskStatusFilter;
  driveFilter: string;
  runningTaskId: string;
  runningLabel: string;
  dryRunMenu: DryRunMenuState | null;
  onKwChange: (value: string) => void;
  onStatusFilterChange: (value: TaskStatusFilter) => void;
  onDriveFilterChange: (value: string) => void;
  onCreateNew: () => void;
  onEditTask: (task: SyncTask) => void;
  onCloneTask: (task: SyncTask) => void;
  onRunTask: (task: SyncTask, mode: SyncTriggerMode, dryRun: boolean) => void;
  onToggleDryRunMenu: (next: DryRunMenuState | null) => void;
  onRefreshAll: () => Promise<void>;
  onTriggerJobPoll: () => void;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}

export interface TaskRowDerivedState {
  drive: DriveRecord | undefined;
  boundPool: AccountPool | undefined;
  carrier: CarrierSummary;
  poolSize: number;
  isLocalMeta: boolean;
  isAutoConc: boolean;
  dlRecCap: number;
  effMetaConc: number;
  metaDownloadTooltip: string;
  mappings: TaskFolderMapping[];
  shortStatus: string;
  activeJob: ActiveJob | undefined;
  isTaskBusy: boolean;
  sourceLabel: string;
  modeLabel: string;
  scheduleLabel: string;
}
