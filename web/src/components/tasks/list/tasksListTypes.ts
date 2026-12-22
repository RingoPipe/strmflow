import type { AccountPool, ActiveJob, DriveRecord, TaskFolderMapping } from '../../../types';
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
