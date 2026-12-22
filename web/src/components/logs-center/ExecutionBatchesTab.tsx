import type { SyncExecutionStats } from '../../types/tasks';
import { useIsMobile } from '../../hooks/useMediaQuery';
import { LiveStatus } from '../ui/Status';
import { TabPanel } from '../ui/UnderlineTabs';
import { ExecutionBatchesDesktopTable } from './ExecutionBatchesDesktopTable';
import { ExecutionBatchesMobileList } from './ExecutionBatchesMobileList';
import { ExecutionBatchesToolbar } from './ExecutionBatchesToolbar';
import type { ExecutionDetailItem } from './logsCenterTypes';

export { BatchChangeBadges } from './BatchChangeBadges';

interface ExecutionBatchesTabProps {
  panelId: string;
  labelledBy: string;
  loading?: boolean;
  historyCount: number;
  filteredHistory: [string, SyncExecutionStats][];
  taskNames: string[];
  availableModes?: string[];
  taskFilter: string;
  modeFilter: string;
  onlyEffective: boolean;
  onTaskFilterChange: (value: string) => void;
  onModeFilterChange: (value: string) => void;
  onOnlyEffectiveChange: (checked: boolean) => void;
  onSelectDetail: (detail: ExecutionDetailItem) => void;
}

export function ExecutionBatchesTab({
  panelId,
  labelledBy,
  loading = false,
  historyCount,
  filteredHistory,
  taskNames,
  availableModes,
  taskFilter,
  modeFilter,
  onlyEffective,
  onTaskFilterChange,
  onModeFilterChange,
  onOnlyEffectiveChange,
  onSelectDetail,
}: ExecutionBatchesTabProps) {
  const isMobile = useIsMobile();
  const emptyMessage =
    onlyEffective && historyCount > 0
      ? '当前筛选条件下暂无有效变更（取消勾选“隐藏无变更空跑”可查看全部批次）'
      : '暂无执行记录';
  const statusMessage = loading
    ? ''
    : filteredHistory.length === 0
      ? emptyMessage
      : `当前显示 ${filteredHistory.length} 条执行批次记录`;

  return (
    <TabPanel id={panelId} labelledBy={labelledBy} className="relative space-y-4">
      <ExecutionBatchesToolbar
        filteredHistory={filteredHistory}
        taskNames={taskNames}
        availableModes={availableModes}
        taskFilter={taskFilter}
        modeFilter={modeFilter}
        onlyEffective={onlyEffective}
        onTaskFilterChange={onTaskFilterChange}
        onModeFilterChange={onModeFilterChange}
        onOnlyEffectiveChange={onOnlyEffectiveChange}
      />

      <div className="rounded-[14px] border border-border-default surface-card overflow-hidden">
        {isMobile ? (
          <ExecutionBatchesMobileList
            loading={loading}
            emptyMessage={emptyMessage}
            filteredHistory={filteredHistory}
            onSelectDetail={onSelectDetail}
          />
        ) : (
          <ExecutionBatchesDesktopTable
            loading={loading}
            emptyMessage={emptyMessage}
            filteredHistory={filteredHistory}
            onSelectDetail={onSelectDetail}
          />
        )}
      </div>
      <LiveStatus visuallyHidden ready={!loading} message={statusMessage} />
    </TabPanel>
  );
}
