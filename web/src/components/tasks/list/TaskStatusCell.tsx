import { Loader2, Square } from 'lucide-react';
import type { ActiveJob, SyncTask } from '../../../types';
import { authApi } from '../../../api/auth';
import { getErrorMessage } from '../../../utils/error';
import { tableTdCls, useConfirm } from '../../UiPrimitives';

export function TaskStatusCell({
  task,
  shortStatus,
  activeJob,
  isTaskBusy,
  runningLabel,
  onTriggerJobPoll,
  notify,
}: {
  task: SyncTask;
  shortStatus: string;
  activeJob: ActiveJob | undefined;
  isTaskBusy: boolean;
  runningLabel: string;
  onTriggerJobPoll: () => void;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  const confirmDialog = useConfirm();

  return (
    <td className={`${tableTdCls} whitespace-nowrap`}>
      {isTaskBusy ? (
        <div className="inline-flex items-center gap-1.5">
          <div className="inline-flex items-center gap-1.5 rounded-md border border-blue-200 dark:border-blue-800 bg-blue-50 dark:bg-blue-950/50 px-2 py-1 text-xs text-blue-700 dark:text-blue-300">
            <Loader2 className="h-3.5 w-3.5 animate-spin shrink-0" />
            <div className="max-w-[180px] truncate">
              <span className="font-semibold">
                {activeJob?.state === 'cancelling'
                  ? '停止中'
                  : activeJob?.action_label || runningLabel || '执行中'}
              </span>
              {activeJob?.phase ? ` · ${activeJob.phase}` : '...'}
            </div>
          </div>
          {activeJob?.can_cancel && activeJob.state !== 'cancelling' && (
            <button
              type="button"
              onClick={async () => {
                if (
                  !(await confirmDialog({
                    title: '停止同步任务',
                    message: `确认停止任务「${task.name}」？\n已生成的 STRM 会保留，并跳过孤儿清理。`,
                    confirmLabel: '确认停止',
                  }))
                ) {
                  return;
                }
                try {
                  await authApi.cancelJob(activeJob.id);
                  notify('info', `正在安全停止「${task.name}」...`);
                  onTriggerJobPoll();
                } catch (e: unknown) {
                  notify('error', getErrorMessage(e));
                }
              }}
              className="inline-flex items-center justify-center gap-1 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 rounded border border-red-200 dark:border-red-800 bg-white dark:bg-zinc-900 px-2 py-1 text-xs font-medium text-red-600 dark:text-red-300 hover:bg-red-50 dark:hover:bg-red-950/50 transition-colors"
            >
              <Square className="h-3 w-3" /> 停止
            </button>
          )}
        </div>
      ) : (
        <>
          <div className="font-mono text-xs text-slate-600 dark:text-zinc-300 max-w-[180px] truncate">
            {shortStatus}
          </div>
          {task.last_run_at && (
            <div className="mt-0.5 font-mono text-[11px] text-ink-muted">
              {new Date(task.last_run_at).toLocaleString()}
            </div>
          )}
        </>
      )}
    </td>
  );
}
