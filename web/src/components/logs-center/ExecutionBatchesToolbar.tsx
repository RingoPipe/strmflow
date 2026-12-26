import { Filter } from 'lucide-react';
import type { SyncExecutionStats } from '../../types/tasks';
import { Checkbox, FilterSelect } from '../ui/FormControls';
import { Toolbar } from '../ui/Layout';
import { selectInlineCls } from '../ui/styles';
import { getExtraExecutionModes } from './executionBatchRowMeta';
import { EXECUTION_MODE_FILTER_OPTIONS, getExecutionModeLabel } from './logsCenterHelpers';

interface ExecutionBatchesToolbarProps {
  filteredHistory: [string, SyncExecutionStats][];
  taskNames: string[];
  availableModes?: string[];
  taskFilter: string;
  modeFilter: string;
  onlyEffective: boolean;
  onTaskFilterChange: (value: string) => void;
  onModeFilterChange: (value: string) => void;
  onOnlyEffectiveChange: (checked: boolean) => void;
}

export function ExecutionBatchesToolbar({
  filteredHistory,
  taskNames,
  availableModes,
  taskFilter,
  modeFilter,
  onlyEffective,
  onTaskFilterChange,
  onModeFilterChange,
  onOnlyEffectiveChange,
}: ExecutionBatchesToolbarProps) {
  const extraModes = getExtraExecutionModes(availableModes, filteredHistory);

  return (
    <Toolbar
      title="执行批次记录"
      count={filteredHistory.length}
      left={
        <div className="flex flex-col sm:flex-row sm:flex-wrap sm:items-center gap-2.5 w-full sm:w-auto">
          <div className="flex flex-col sm:flex-row sm:items-center gap-2 w-full sm:w-auto">
            <Filter
              aria-hidden="true"
              className="hidden sm:inline-block h-3.5 w-3.5 text-ink-muted shrink-0"
            />
            <FilterSelect
              label="按任务筛选"
              value={taskFilter}
              onChange={(e) => onTaskFilterChange(e.target.value)}
              className={`${selectInlineCls} w-full sm:w-auto sm:max-w-[240px]`}
            >
              <option value="ALL">全部任务</option>
              {taskNames.map((n) => (
                <option key={n} value={n}>
                  {n}
                </option>
              ))}
            </FilterSelect>
            <FilterSelect
              label="按触发模式筛选"
              value={modeFilter}
              onChange={(e) => onModeFilterChange(e.target.value)}
              className={`${selectInlineCls} w-full sm:w-40`}
            >
              <option value="ALL">全部触发模式</option>
              {EXECUTION_MODE_FILTER_OPTIONS.map((opt) => (
                <option key={opt.value} value={opt.value}>
                  {opt.label}
                </option>
              ))}
              {extraModes.map((extraMode) => (
                <option key={extraMode} value={extraMode}>
                  {getExecutionModeLabel(extraMode)}
                </option>
              ))}
            </FilterSelect>
          </div>
          <Checkbox
            checked={onlyEffective}
            onChange={(e) => onOnlyEffectiveChange(e.target.checked)}
            label="隐藏无变更空跑（+0 / -0）"
            wrapperClassName="gap-2 rounded-lg border border-border-default bg-surface-card px-3 lg:h-9 text-xs text-ink-secondary self-start sm:self-auto"
          />
        </div>
      }
    />
  );
}
