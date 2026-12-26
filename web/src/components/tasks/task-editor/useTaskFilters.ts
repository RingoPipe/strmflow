import { useMemo, useState } from 'react';
import type { SyncTask } from '../../../types/tasks';
import { type TaskStatusFilter, filterTasks } from '../taskEditorHelpers';

export function useTaskFilters(tasks: SyncTask[]) {
  const [kw, setKw] = useState('');
  const [statusFilter, setStatusFilter] = useState<TaskStatusFilter>('all');
  const [driveFilter, setDriveFilter] = useState('');

  const filtered = useMemo(
    () => filterTasks(tasks, { kw, statusFilter, driveFilter }),
    [tasks, kw, statusFilter, driveFilter]
  );

  return {
    kw,
    setKw,
    statusFilter,
    setStatusFilter,
    driveFilter,
    setDriveFilter,
    filtered,
  };
}
