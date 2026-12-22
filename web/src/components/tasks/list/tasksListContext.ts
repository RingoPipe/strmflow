import { createContext, useContext } from 'react';
import type {
  AccountPool,
  ActiveJob,
  DriveRecord,
  GoogleAccount,
  SyncTask,
  SyncTriggerMode,
} from '../../../types';
import type { TaskStatusFilter } from './tasksListTypes';

export interface TasksListContextValue {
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
  syncingAll: boolean;
  onKwChange: (value: string) => void;
  onStatusFilterChange: (value: TaskStatusFilter) => void;
  onDriveFilterChange: (value: string) => void;
  onCreateNew: () => void;
  onSyncAllIncremental?: () => void;
  onEditTask: (task: SyncTask) => void;
  onCloneTask: (task: SyncTask) => void;
  onRunTask: (task: SyncTask, mode: SyncTriggerMode, dryRun: boolean) => void;
}

export const TasksListContext = createContext<TasksListContextValue | null>(null);

export function useTasksListContext(): TasksListContextValue {
  const ctx = useContext(TasksListContext);
  if (!ctx) {
    throw new Error('useTasksListContext must be used within TasksListProvider');
  }
  return ctx;
}
