import { useMemo } from 'react';
import { Panel, ScrollableTable, stickyActionThCls, tableThCls } from '../UiPrimitives';
import { stickyActionScrollCls } from '../ui/styles';
import { TaskTableRow } from './list/TaskTableRow';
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
}: TasksListTableProps) {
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

  return (
    <>
      <TasksListToolbar
        tasks={tasks}
        drives={drives}
        kw={kw}
        statusFilter={statusFilter}
        driveFilter={driveFilter}
        onKwChange={onKwChange}
        onStatusFilterChange={onStatusFilterChange}
        onDriveFilterChange={onDriveFilterChange}
        onCreateNew={onCreateNew}
        onSyncAllIncremental={onSyncAllIncremental}
        syncingAll={syncingAll}
      />

      <Panel noPad>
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
              <th scope="col" className={stickyActionThCls}>
                操作
              </th>
            </tr>
          </thead>
          <tbody>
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
      </Panel>
    </>
  );
}
