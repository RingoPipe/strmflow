import { Plus } from 'lucide-react';
import type { DriveRecord, SyncTask } from '../../../types';
import {
  FilterSelect,
  SearchField,
  ToggleButton,
  ToggleButtonGroup,
  Toolbar,
  btnPrimaryCls,
  selectInlineCls,
} from '../../UiPrimitives';
import { buildStatusFilterOptions } from './tasksListHelpers';
import type { TaskStatusFilter } from './tasksListTypes';

export function TasksListToolbar({
  tasks,
  drives,
  kw,
  statusFilter,
  driveFilter,
  onKwChange,
  onStatusFilterChange,
  onDriveFilterChange,
  onCreateNew,
}: {
  tasks: SyncTask[];
  drives: DriveRecord[];
  kw: string;
  statusFilter: TaskStatusFilter;
  driveFilter: string;
  onKwChange: (value: string) => void;
  onStatusFilterChange: (value: TaskStatusFilter) => void;
  onDriveFilterChange: (value: string) => void;
  onCreateNew: () => void;
}) {
  const statusOptions = buildStatusFilterOptions(tasks);

  return (
    <Toolbar
      left={
        <>
          <ToggleButtonGroup
            ariaLabel="按任务状态筛选"
            className="inline-flex rounded-lg border border-slate-200/90 dark:border-zinc-800 surface-card p-0.5 text-xs shadow-card"
          >
            {statusOptions.map((s) => (
              <ToggleButton
                key={s.key}
                pressed={statusFilter === s.key}
                onClick={() => onStatusFilterChange(s.key)}
                className={`rounded-md px-2.5 py-2.5 lg:py-1 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 font-medium transition-all duration-150 active:scale-[0.98] tabular-nums ${
                  statusFilter === s.key
                    ? 'bg-blue-600 text-white shadow-sm shadow-blue-600/20'
                    : 'text-slate-600 dark:text-zinc-400 hover:text-slate-900 dark:hover:text-zinc-100 hover:bg-slate-100/75 dark:hover:bg-zinc-800/75'
                }`}
              >
                {s.label}
              </ToggleButton>
            ))}
          </ToggleButtonGroup>

          <FilterSelect
            label="按网盘筛选"
            value={driveFilter}
            onChange={(e) => onDriveFilterChange(e.target.value)}
            className={`${selectInlineCls} w-40`}
          >
            <option value="">全部网盘</option>
            {drives.map((d) => (
              <option key={d.drive_id} value={d.drive_id}>
                {d.drive_name}
              </option>
            ))}
          </FilterSelect>

          <SearchField
            value={kw}
            onChange={onKwChange}
            label="搜索任务名或输出路径"
            placeholder="搜索任务名或输出路径..."
            className="w-56"
          />
        </>
      }
      right={
        <button type="button" onClick={onCreateNew} className={btnPrimaryCls}>
          <Plus className="h-3.5 w-3.5" /> 新建任务
        </button>
      }
    />
  );
}
