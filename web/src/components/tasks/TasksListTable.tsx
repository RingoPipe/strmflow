import { useMemo } from 'react';
import { Plus, RefreshCw } from 'lucide-react';
import { MetricStrip, MetricStripCell, StatusDotLabel } from '../ui/PrecisionPrimitives';
import { PageHeader } from '../ui/PageHeader';
import { Panel } from '../ui/Layout';
import { ScrollableTable } from '../ui/ScrollableTable';
import { btnPrimaryCls, btnSecondaryCls, stickyActionThCls, tableThCls } from '../ui/styles';
import { stickyActionScrollCls } from '../ui/styles';
import { useIsMobile } from '../../hooks/useMediaQuery';
import { hasLocalMountTarget } from '../../utils/taskHelpers';
import { TaskMobileCard, TaskTableRow } from './list/TaskTableRow';
import { TasksListToolbar } from './list/TasksListToolbar';
import { TasksTableEmptyRow } from './list/TasksTableEmptyRow';
import {
  buildTaskListJobIndexes,
  buildTaskListStaticIndexes,
  type TaskListLookupIndexes,
} from './list/tasksListHelpers';
import type { TasksListTableProps } from './list/tasksListTypes';

export function TasksListTable({
  tasks,
  filtered,
  drives,
  pools,
  accounts,
  activeJobs,
  debounceSeconds,
  kw,
  statusFilter,
  driveFilter,
  runningTaskId,
  runningLabel,
  onKwChange,
  onStatusFilterChange,
  onDriveFilterChange,
  onCreateNew,
  onSyncAllIncremental,
  syncingAll,
  onEditTask,
  onCloneTask,
  onRunTask,
  onRefreshAll,
  onTriggerJobPoll,
  notify,
}: TasksListTableProps & { debounceSeconds?: number }) {
  const staticIndexes = useMemo(
    () => buildTaskListStaticIndexes(drives, pools, accounts),
    [drives, pools, accounts]
  );
  const jobIndexes = useMemo(() => buildTaskListJobIndexes(activeJobs), [activeJobs]);
  const lookupIndexes = useMemo<TaskListLookupIndexes>(
    () => ({
      ...staticIndexes,
      ...jobIndexes,
    }),
    [staticIndexes, jobIndexes]
  );

  const summary = useMemo(() => {
    const enabledCount = tasks.filter((t) => t.enabled).length;
    const activeWatches = drives.filter((d) => Boolean(d.watch_channel_id)).length;
    const localCount = tasks.filter((t) => hasLocalMountTarget(t)).length;
    return { enabledCount, activeWatches, localCount };
  }, [drives, tasks]);

  const isMobile = useIsMobile();

  return (
    <div className="space-y-5 min-w-0 w-full max-w-full">
      <PageHeader
        title="同步任务"
        count={tasks.length}
        description="配置云盘目录树到本地 STRM / 软链接的实时 Webhook 监控与定时编排任务"
        actions={
          <>
            {onSyncAllIncremental && (
              <button
                type="button"
                disabled={syncingAll}
                onClick={onSyncAllIncremental}
                className={btnSecondaryCls}
              >
                <RefreshCw
                  className={`h-3.5 w-3.5 ${syncingAll ? 'animate-spin' : ''}`}
                  aria-hidden="true"
                />
                <span>全盘增量同步</span>
              </button>
            )}
            <button type="button" onClick={onCreateNew} className={btnPrimaryCls}>
              <Plus className="h-3.5 w-3.5" aria-hidden="true" /> 新建任务
            </button>
          </>
        }
      />

      <MetricStrip columns={4}>
        <MetricStripCell
          label="任务编排状态"
          value={
            <>
              {summary.enabledCount}
              <span className="text-xs font-normal text-ink-muted">/{tasks.length}</span>
            </>
          }
          sub="启用中"
        />
        <MetricStripCell
          label="Webhook 实时通道"
          value={
            <>
              {summary.activeWatches}
              <span className="text-xs font-normal text-ink-muted">/{drives.length}</span>
            </>
          }
          right={
            <StatusDotLabel
              tone={summary.activeWatches > 0 ? 'good' : 'neutral'}
              pulse={summary.activeWatches > 0}
              label={summary.activeWatches > 0 ? '在线' : '未启用'}
              labelClassName={
                summary.activeWatches > 0 ? 'font-medium text-ink-success' : 'text-ink-muted'
              }
            />
          }
        />
        <MetricStripCell
          label="挂载直扫任务"
          value={summary.localCount}
          sub={`云盘任务 ${tasks.length - summary.localCount}`}
        />
        <MetricStripCell
          label="合并防抖窗口"
          value={
            <>
              {debounceSeconds ?? 5}
              <span className="ml-0.5 text-xs font-normal text-ink-muted">s</span>
            </>
          }
          sub={activeJobs.length > 0 ? `${activeJobs.length} 个任务运行中` : '空闲待命'}
        />
      </MetricStrip>

      <TasksListToolbar
        tasks={tasks}
        filteredCount={filtered.length}
        drives={drives}
        kw={kw}
        statusFilter={statusFilter}
        driveFilter={driveFilter}
        onKwChange={onKwChange}
        onStatusFilterChange={onStatusFilterChange}
        onDriveFilterChange={onDriveFilterChange}
      />

      <Panel noPad title="同步任务清单" count={filtered.length}>
        {isMobile ? (
          filtered.length === 0 ? (
            <div className="py-12 px-4 text-center text-xs text-ink-muted">暂无匹配的同步任务</div>
          ) : (
            <div className="divide-y divide-border-subtle">
              {filtered.map((task) => (
                <TaskMobileCard
                  key={task.id}
                  task={task}
                  drives={drives}
                  pools={pools}
                  accounts={accounts}
                  activeJobs={activeJobs}
                  lookupIndexes={lookupIndexes}
                  runningTaskId={runningTaskId}
                  runningLabel={runningLabel}
                  onEditTask={onEditTask}
                  onCloneTask={onCloneTask}
                  onRunTask={onRunTask}
                  onRefreshAll={onRefreshAll}
                  onTriggerJobPoll={onTriggerJobPoll}
                  notify={notify}
                />
              ))}
            </div>
          )
        ) : (
          <ScrollableTable label="同步任务列表" className={stickyActionScrollCls}>
            <thead>
              <tr>
                <th scope="col" className={`${tableThCls} w-14`}>
                  启用
                </th>
                <th scope="col" className={tableThCls}>
                  任务 / 源网盘
                </th>
                <th scope="col" className={tableThCls}>
                  目录映射 (源目录 → 本地输出)
                </th>
                <th scope="col" className={tableThCls}>
                  模式 / 调度
                </th>
                <th scope="col" className={tableThCls}>
                  最近状态
                </th>
                <th scope="col" className={`${stickyActionThCls} w-28`}>
                  操作
                </th>
              </tr>
            </thead>
            <tbody className="sf-tbody">
              {filtered.length === 0 ? (
                <TasksTableEmptyRow />
              ) : (
                filtered.map((task) => (
                  <TaskTableRow
                    key={task.id}
                    task={task}
                    drives={drives}
                    pools={pools}
                    accounts={accounts}
                    activeJobs={activeJobs}
                    lookupIndexes={lookupIndexes}
                    runningTaskId={runningTaskId}
                    runningLabel={runningLabel}
                    onEditTask={onEditTask}
                    onCloneTask={onCloneTask}
                    onRunTask={onRunTask}
                    onRefreshAll={onRefreshAll}
                    onTriggerJobPoll={onTriggerJobPoll}
                    notify={notify}
                  />
                ))
              )}
            </tbody>
          </ScrollableTable>
        )}
      </Panel>
    </div>
  );
}
