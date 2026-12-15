import { Plus, RefreshCw } from 'lucide-react';
import type { DriveRecord, SyncTask } from '../../../types';
import {
  FilterSelect,
  SearchField,
  ToggleButton,
  ToggleButtonGroup,
  Toolbar,
  btnPrimaryCls,
  btnSecondaryCls,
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
  onSyncAllIncremental,
  syncingAll = false,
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
  onSyncAllIncremental?: () => void;
  syncingAll?: boolean;
}) {
  const statusOptions = buildStatusFilterOptions(tasks);

  return (
    <Toolbar
      left={
        <>
          <ToggleButtonGroup
            ariaLabel="按任务状态筛选"
            className="inline-flex rounded-lg border border-border-default surface-card p-0.5 text-xs shadow-card"
          >
            {statusOptions.map((s) => (
              <ToggleButton
                key={s.key}
                pressed={statusFilter === s.key}
                onClick={() => onStatusFilterChange(s.key)}
                className={`rounded-md px-2.5 py-2.5 lg:py-1 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 font-medium transition-all duration-150 active:scale-[0.98] tabular-nums ${
                  statusFilter === s.key
                    ? 'bg-surface-accent text-ink-accent shadow-sm'
                    : 'text-ink-muted hover:text-ink-primary hover:bg-surface-subtle'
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
        <div className="flex items-center gap-2">
          {onSyncAllIncremental && (
            <button
              type="button"
              disabled={syncingAll}
              onClick={onSyncAllIncremental}
              className={btnSecondaryCls}
            >
              <RefreshCw className={`h-3.5 w-3.5 ${syncingAll ? 'animate-spin' : ''}`} />
              <span>全盘增量同步</span>
            </button>
          )}
          <button type="button" onClick={onCreateNew} className={btnPrimaryCls}>
            <Plus className="h-3.5 w-3.5" /> 新建任务
          </button>
        </div>
      }
    />
  );
}
