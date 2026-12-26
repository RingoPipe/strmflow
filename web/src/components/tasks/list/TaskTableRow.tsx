import { useCallback, useEffect, useRef, useState } from 'react';
import type { SyncTask } from '../../../types/tasks';
import { tasksApi } from '../../../api/tasks';
import { refreshTasksDomain } from '../../../stores/appDomainsStore';
import { notify } from '../../../stores/toastStore';
import { runMutation } from '../../../utils/runMutation';
import { MetaTag } from '../../ui/PrecisionPrimitives';
import { Switch } from '../../ui/FormControls';
import { tableTdCls } from '../../ui/styles';
import { TaskActionButtons, TaskActionsCell } from './TaskActionsCell';
import { TaskMappingsCell } from './TaskMappingsCell';
import { TaskSourceCell } from './TaskSourceCell';
import { TaskStatusCell, TaskStatusContent } from './TaskStatusCell';
import { useTasksListContext } from './tasksListContext';
import { deriveTaskRowState, type TaskListLookupIndexes } from './tasksListHelpers';

function useTaskEnabledToggle(task: SyncTask) {
  const [toggling, setToggling] = useState(false);
  const togglingRef = useRef(false);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const handleToggle = useCallback(
    (nextEnabled: boolean) => {
      if (togglingRef.current) return;
      togglingRef.current = true;
      setToggling(true);
      void runMutation(async () => {
        await tasksApi.updateTask(task.id, { ...task, enabled: nextEnabled });
        await refreshTasksDomain();
      }, notify).finally(() => {
        togglingRef.current = false;
        if (mountedRef.current) {
          setToggling(false);
        }
      });
    },
    [task]
  );

  return { toggling, handleToggle };
}

export function TaskMobileCard({
  task,
  lookupIndexes,
}: {
  task: SyncTask;
  lookupIndexes?: TaskListLookupIndexes;
}) {
  const { drives, pools, accounts, activeJobs, runningTaskId, runningLabel } =
    useTasksListContext();
  const { toggling, handleToggle } = useTaskEnabledToggle(task);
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
    <div
      className={`p-3.5 space-y-2.5 ${derived.isTaskBusy ? 'sf-row-selected' : ''}`}
      data-testid={`task-mobile-card-${task.id}`}
    >
      <div className="flex items-start justify-between gap-2">
        <div className="min-w-0">
          <div
            className={`font-semibold text-sm break-words ${
              task.enabled ? 'text-ink-primary' : 'text-ink-muted'
            }`}
          >
            {task.name}
          </div>
          <div className="mt-1 flex flex-wrap items-center gap-1.5 text-xs text-ink-muted">
            <MetaTag>{derived.sourceLabel || task.drive_id || '本地挂载'}</MetaTag>
            <MetaTag>{derived.modeLabel}</MetaTag>
            <span>{derived.scheduleLabel}</span>
          </div>
          {task.drive_id && (
            <div className="mt-1 flex flex-wrap items-center gap-1.5 text-[11px] text-ink-muted">
              <span
                title={
                  derived.boundPool
                    ? `已自动继承网盘绑定的号池「${derived.boundPool.name}」（${derived.poolSize} 账号）`
                    : '使用单主账号调度'
                }
              >
                {derived.boundPool ? `${derived.boundPool.name} (${derived.poolSize})` : '单主账号'}
              </span>
              <span aria-hidden="true" className="text-ink-subtle/60">
                ·
              </span>
              {task.download_missing_meta ? (
                <span title={derived.metaDownloadTooltip} className="font-mono tabular-nums">
                  {derived.isAutoConc
                    ? `自动 ${derived.effMetaConc} 流`
                    : `手动 ${derived.effMetaConc} 流`}
                </span>
              ) : (
                <span>仅 STRM</span>
              )}
            </div>
          )}
        </div>
        <Switch
          checked={task.enabled}
          disabled={toggling}
          ariaLabel={`启用任务 ${task.name}`}
          onChange={handleToggle}
        />
      </div>

      {(derived.mappings.length > 0 || task.strm_output_dir) && (
        <div className="space-y-1 rounded-lg bg-surface-subtle/50 border border-border-subtle px-2.5 py-2 font-mono text-[11.5px] text-ink-secondary">
          {derived.mappings.slice(0, 2).map((m, idx) => (
            <div key={idx} className="break-all">
              <span>{m.cloud_path || '/'}</span>
              {m.strm_sub_dir && <span className="text-ink-muted"> → {m.strm_sub_dir}</span>}
            </div>
          ))}
          {derived.mappings.length > 2 && (
            <div className="text-[11px] text-ink-muted">
              另有 {derived.mappings.length - 2} 组目录映射
            </div>
          )}
          {task.strm_output_dir && (
            <div className="text-[11px] text-ink-muted break-all">→ {task.strm_output_dir}</div>
          )}
        </div>
      )}

      <div className="flex flex-wrap items-center justify-between gap-2 pt-2 border-t border-border-subtle">
        <div className="min-w-0 flex-1">
          <TaskStatusContent
            task={task}
            shortStatus={derived.shortStatus}
            activeJob={derived.activeJob}
            isTaskBusy={derived.isTaskBusy}
            runningLabel={runningLabel}
            showSparkline={false}
          />
        </div>
        <TaskActionButtons task={task} isTaskBusy={derived.isTaskBusy} />
      </div>
    </div>
  );
}

export function TaskTableRow({
  task,
  lookupIndexes,
}: {
  task: SyncTask;
  lookupIndexes?: TaskListLookupIndexes;
}) {
  const { drives, pools, accounts, activeJobs, runningTaskId, runningLabel } =
    useTasksListContext();
  const { toggling, handleToggle } = useTaskEnabledToggle(task);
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
          disabled={toggling}
          ariaLabel={`启用任务 ${task.name}`}
          onChange={handleToggle}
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
      />
      <TaskActionsCell task={task} isTaskBusy={derived.isTaskBusy} />
    </tr>
  );
}
