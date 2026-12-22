import type { AccountPool } from '../../../types/accounts';
import type { ActiveJob } from '../../../types/common';
import type { DriveRecord } from '../../../types/drives';
import type { TaskFolderMapping } from '../../../types/tasks';
import type { CarrierSummary } from '../../../utils/streamCalibration';

export type TaskStatusFilter = 'all' | 'on' | 'off';

export interface StatusFilterOption {
  key: TaskStatusFilter;
  label: string;
}

export interface TasksListTableProps {
  debounceSeconds?: number;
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
