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
import type { DryRunMenuState } from '../DryRunMenu';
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
  dryRunMenu,
  onEditTask,
  onCloneTask,
  onRunTask,
  onToggleDryRunMenu,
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
  dryRunMenu: DryRunMenuState | null;
  onEditTask: (task: SyncTask) => void;
  onCloneTask: (task: SyncTask) => void;
  onRunTask: (task: SyncTask, mode: SyncTriggerMode, dryRun: boolean) => void;
  onToggleDryRunMenu: (next: DryRunMenuState | null) => void;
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
    <tr className="group/row hover:bg-slate-50/90 dark:hover:bg-zinc-800/55 transition-colors duration-150">
      <td className={tableTdCls}>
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
      <td className={`${tableTdCls} whitespace-nowrap`}>
        <div className="text-xs font-medium text-slate-700 dark:text-zinc-200">
          {derived.modeLabel}
        </div>
        <div className="mt-0.5 text-[11px] text-ink-muted">{derived.scheduleLabel}</div>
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
        dryRunMenu={dryRunMenu}
        onRunTask={onRunTask}
        onToggleDryRunMenu={onToggleDryRunMenu}
        onEditTask={onEditTask}
        onCloneTask={onCloneTask}
        onRefreshAll={onRefreshAll}
        notify={notify}
      />
    </tr>
  );
}
