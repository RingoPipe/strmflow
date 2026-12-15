import type {
  AccountPool,
  ActiveJob,
  DriveRecord,
  GoogleAccount,
  SyncTask,
  SyncTriggerMode,
} from '../../../types';
import { tasksApi } from '../../../api/tasks';
import { runMutation } from '../../../utils/runMutation';
import { Switch, tableTdCls } from '../../UiPrimitives';
import { TaskActionsCell } from './TaskActionsCell';
import { TaskMappingsCell } from './TaskMappingsCell';
import { TaskSourceCell } from './TaskSourceCell';
import { TaskStatusCell } from './TaskStatusCell';
import { deriveTaskRowState, type TaskListLookupIndexes } from './tasksListHelpers';

export function TaskTableRow({
  task,
  drives,
  pools,
  accounts,
  activeJobs,
  lookupIndexes,
  runningTaskId,
  runningLabel,
  onEditTask,
  onCloneTask,
  onRunTask,
  onRefreshAll,
  onTriggerJobPoll,
  notify,
}: {
  task: SyncTask;
  drives: DriveRecord[];
  pools: AccountPool[];
  accounts: GoogleAccount[];
  activeJobs: ActiveJob[];
  lookupIndexes?: TaskListLookupIndexes;
  runningTaskId: string;
  runningLabel: string;
  onEditTask: (task: SyncTask) => void;
  onCloneTask: (task: SyncTask) => void;
  onRunTask: (task: SyncTask, mode: SyncTriggerMode, dryRun: boolean) => void;
  onRefreshAll: () => Promise<void>;
  onTriggerJobPoll: () => void;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  const derived = deriveTaskRowState({
    task,
    drives,
    pools,
    accounts,
    activeJobs,
    runningTaskId,
    indexes: lookupIndexes,
  });

  return (
    <tr className="group/row hover:bg-surface-subtle/55 transition-colors duration-100">
      <td className={`${tableTdCls} border-b-0`}>
        <Switch
          checked={task.enabled}
          ariaLabel={`启用任务 ${task.name}`}
          onChange={(v) => {
            void runMutation(async () => {
              await tasksApi.updateTask(task.id, { ...task, enabled: v });
              await onRefreshAll();
            }, notify);
          }}
        />
      </td>
      <TaskSourceCell task={task} derived={derived} />
      <TaskMappingsCell task={task} mappings={derived.mappings} />
      <td className={`${tableTdCls} border-b-0 whitespace-nowrap`}>
        <div className="font-mono text-[11px] inline-flex items-center rounded-[5px] border border-border-default bg-surface-subtle px-1.5 py-0.5 text-ink-secondary">
          {derived.modeLabel}
        </div>
        <div className="mt-1 text-[11.5px] text-ink-muted">{derived.scheduleLabel}</div>
      </td>
      <TaskStatusCell
        task={task}
        shortStatus={derived.shortStatus}
        activeJob={derived.activeJob}
        isTaskBusy={derived.isTaskBusy}
        runningLabel={runningLabel}
        onTriggerJobPoll={onTriggerJobPoll}
        notify={notify}
      />
      <TaskActionsCell
        task={task}
        isTaskBusy={derived.isTaskBusy}
        onRunTask={onRunTask}
        onEditTask={onEditTask}
        onCloneTask={onCloneTask}
        onRefreshAll={onRefreshAll}
        notify={notify}
      />
    </tr>
  );
}
