import { FilterSelect, SearchField } from '../../ui/FormControls';
import { LiveStatus } from '../../ui/Status';
import { ToggleButton, ToggleButtonGroup } from '../../ui/ToggleButtonGroup';
import { selectInlineCls } from '../../ui/styles';
import { buildStatusFilterOptions } from './tasksListHelpers';
import { useTasksListContext } from './tasksListContext';

export function TasksListToolbar() {
  const {
    tasks,
    filtered,
    drives,
    kw,
    statusFilter,
    driveFilter,
    onKwChange,
    onStatusFilterChange,
    onDriveFilterChange,
  } = useTasksListContext();
  const filteredCount = filtered.length;
  const statusOptions = buildStatusFilterOptions(tasks);
  const statusMessage =
    filteredCount === 0 ? '暂无匹配的同步任务' : `当前显示 ${filteredCount} 个同步任务`;

  return (
    <div className="relative flex flex-col sm:flex-row sm:flex-wrap sm:items-center justify-between gap-2.5">
      <LiveStatus visuallyHidden debounceMs={250} message={statusMessage} />
      <div className="flex flex-col sm:flex-row sm:flex-wrap sm:items-center gap-2 w-full sm:w-auto">
        <ToggleButtonGroup
          ariaLabel="按任务状态筛选"
          className="inline-flex items-center w-full sm:w-auto lg:h-9 rounded-lg border border-border-default bg-surface-subtle p-[3px] text-xs"
        >
          {statusOptions.map((s) => (
            <ToggleButton
              key={s.key}
              pressed={statusFilter === s.key}
              onClick={() => onStatusFilterChange(s.key)}
              className={`flex-1 sm:flex-initial inline-flex items-center justify-center rounded-[5px] px-2.5 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 lg:h-full leading-none font-medium transition-[color,background-color,box-shadow] duration-150 tabular-nums ${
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
          className={`${selectInlineCls} w-full sm:w-40 lg:text-xs`}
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
