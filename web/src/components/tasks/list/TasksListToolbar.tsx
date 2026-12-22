import type { DriveRecord, SyncTask } from '../../../types';
import { FilterSelect, SearchField } from '../../ui/FormControls';
import { LiveStatus } from '../../ui/Status';
import { ToggleButton, ToggleButtonGroup } from '../../ui/ToggleButtonGroup';
import { selectInlineCls } from '../../ui/styles';
import { buildStatusFilterOptions } from './tasksListHelpers';
import type { TaskStatusFilter } from './tasksListTypes';

export function TasksListToolbar({
  tasks,
  filteredCount,
  drives,
  kw,
  statusFilter,
  driveFilter,
  onKwChange,
  onStatusFilterChange,
  onDriveFilterChange,
}: {
  tasks: SyncTask[];
  filteredCount?: number;
  drives: DriveRecord[];
  kw: string;
  statusFilter: TaskStatusFilter;
  driveFilter: string;
  onKwChange: (value: string) => void;
  onStatusFilterChange: (value: TaskStatusFilter) => void;
  onDriveFilterChange: (value: string) => void;
}) {
  const statusOptions = buildStatusFilterOptions(tasks);
  const statusMessage =
    filteredCount === undefined
      ? ''
      : filteredCount === 0
        ? '暂无匹配的同步任务'
        : `当前显示 ${filteredCount} 个同步任务`;

  return (
    <div className="relative flex flex-col sm:flex-row sm:flex-wrap sm:items-center justify-between gap-2.5">
      <LiveStatus visuallyHidden debounceMs={250} message={statusMessage} />
      <div className="flex flex-col sm:flex-row sm:flex-wrap sm:items-center gap-2 w-full sm:w-auto">
        <ToggleButtonGroup
          ariaLabel="按任务状态筛选"
          className="inline-flex w-full sm:w-auto rounded-lg border border-border-default bg-surface-subtle p-0.5 text-xs"
        >
          {statusOptions.map((s) => (
            <ToggleButton
              key={s.key}
              pressed={statusFilter === s.key}
              onClick={() => onStatusFilterChange(s.key)}
              className={`flex-1 sm:flex-initial rounded-[6px] px-2.5 py-2.5 lg:py-1 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 font-medium transition-[color,background-color,box-shadow] duration-150 tabular-nums ${
                statusFilter === s.key
                  ? 'bg-surface-card dark:bg-surface-elevated text-ink-primary shadow-card'
                  : 'text-ink-secondary hover:text-ink-primary'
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
          className={`${selectInlineCls} lg:h-8 w-full sm:w-40 lg:text-xs`}
        >
          <option value="">全部网盘</option>
          {drives.map((d) => (
            <option key={d.drive_id} value={d.drive_id}>
              {d.drive_name}
            </option>
          ))}
        </FilterSelect>
      </div>

      <SearchField
        value={kw}
        onChange={onKwChange}
        label="搜索任务名或输出路径"
        placeholder="搜索任务名或输出路径..."
        className="w-full sm:w-60"
      />
    </div>
  );
}
