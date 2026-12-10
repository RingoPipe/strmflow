import { Copy, Edit3, Trash2 } from 'lucide-react';
import type { SyncTask, SyncTriggerMode } from '../../../types';
import { tasksApi } from '../../../api/tasks';
import { runMutation } from '../../../utils/runMutation';
import { btnDangerCls, btnGhostCls, stickyActionTdCls, useConfirm } from '../../UiPrimitives';
import { DryRunMenu } from '../DryRunMenu';

export function TaskActionsCell({
  task,
  isTaskBusy,
  onRunTask,
  onEditTask,
  onCloneTask,
  onRefreshAll,
  notify,
}: {
  task: SyncTask;
  isTaskBusy: boolean;
  onRunTask: (task: SyncTask, mode: SyncTriggerMode, dryRun: boolean) => void;
  onEditTask: (task: SyncTask) => void;
  onCloneTask: (task: SyncTask) => void;
  onRefreshAll: () => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  const confirmDialog = useConfirm();

  return (
    <td className={stickyActionTdCls}>
      <div className="inline-flex items-center gap-1.5">
        {task.drive_id && (
          <>
            <button
              type="button"
              title="按本地目录树快照对账同步"
              disabled={isTaskBusy}
              onClick={() => onRunTask(task, 'full_tree', false)}
              className={btnGhostCls}
            >
              树同步
            </button>
            <button
              type="button"
              title="仅拉取网盘最新变更并增量同步"
              disabled={isTaskBusy}
              onClick={() => onRunTask(task, 'incremental_api', false)}
              className={btnGhostCls}
            >
              增量
            </button>
          </>
        )}
        {task.local_mount_root && (
          <button
            type="button"
            title="直接遍历本地 Rclone 挂载目录执行对账"
            disabled={isTaskBusy}
            onClick={() => onRunTask(task, 'full_local', false)}
            className={btnGhostCls}
          >
            扫本地
          </button>
        )}
        <DryRunMenu
          task={task}
          disabled={isTaskBusy}
          onRunDryRun={(t, mode) => onRunTask(t, mode, true)}
        />
        <button type="button" onClick={() => onEditTask(task)} className={btnGhostCls}>
          <Edit3 className="h-3 w-3" /> 编辑
        </button>
        <button
          type="button"
          onClick={() => onCloneTask(task)}
          className={btnGhostCls}
          title="克隆任务"
        >
          <Copy className="h-3 w-3" />
        </button>
        <button
          type="button"
          onClick={async () => {
            if (
              !(await confirmDialog({
                title: '删除同步任务',
                message: `确认删除任务「${task.name}」？`,
                confirmLabel: '确认删除',
              }))
            ) {
              return;
            }
            await runMutation(async () => {
              await tasksApi.deleteTask(task.id);
              await onRefreshAll();
            }, notify);
          }}
          className={btnDangerCls}
          title="删除任务"
          aria-label={`删除任务 ${task.name}`}
        >
          <Trash2 className="h-3.5 w-3.5" />
        </button>
      </div>
    </td>
  );
}
