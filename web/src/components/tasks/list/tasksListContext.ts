import { createContext, useContext } from 'react';
import type { AccountPool, GoogleAccount } from '../../../types/accounts';
import type { ActiveJob } from '../../../types/common';
import type { SyncTriggerMode } from '../../../types/config';
import type { DriveRecord } from '../../../types/drives';
import type { SyncTask } from '../../../types/tasks';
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
  onOpenLibraryAudit?: (task: SyncTask) => void;
}

export const TasksListContext = createContext<TasksListContextValue | null>(null);

export function useTasksListContext(): TasksListContextValue {
  const ctx = useContext(TasksListContext);
  if (!ctx) {
    throw new Error('useTasksListContext must be used within TasksListProvider');
  }
  return ctx;
}
