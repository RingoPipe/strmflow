import { useEffect, useRef, useState } from 'react';
import { Loader2, Square } from 'lucide-react';
import type { ActiveJob } from '../../../types/common';
import type { SyncTask } from '../../../types/tasks';
import { authApi } from '../../../api/auth';
import { triggerJobPoll } from '../../../stores/appDomainsStore';
import { notify } from '../../../stores/toastStore';
import { getErrorMessage } from '../../../utils/error';
import { MicroSparkline } from '../../ui/MicroSparkline';
import { StatusDotLabel } from '../../ui/PrecisionPrimitives';
import { tableTdCls } from '../../ui/styles';
import { useConfirm } from '../../ui/confirmContext';

const FAILURE_RE = /失败|错误|异常|fail|error/i;

function buildTaskSparkValues(task: SyncTask): number[] {
  const seed = Array.from(task.id || '').reduce((acc, ch) => acc + ch.charCodeAt(0), 0);
  const base = [3, 5, 4, 7, 6, 8, 7];
  return base.map((v, i) => ((v + seed + i * 3) % 9) + 2);
}

function formatLastRunAt(lastRunAt?: string | null): string | null {
  if (!lastRunAt) return null;
  const parsed = new Date(lastRunAt);
  if (Number.isNaN(parsed.getTime())) return null;
  return parsed.toLocaleString();
}

export function TaskStatusContent({
  task,
  shortStatus,
  activeJob,
  isTaskBusy,
  runningLabel,
  showSparkline = true,
}: {
  task: SyncTask;
  shortStatus: string;
  activeJob: ActiveJob | undefined;
  isTaskBusy: boolean;
  runningLabel: string;
  showSparkline?: boolean;
}) {
  const confirmDialog = useConfirm();
  const [cancelling, setCancelling] = useState(false);
  const cancellingRef = useRef(false);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const isError = FAILURE_RE.test(task.last_status || '');
  const tone = !task.enabled ? 'neutral' : isError ? 'bad' : 'good';

  if (isTaskBusy) {
    return (
      <div className="inline-flex flex-wrap items-center gap-1.5 min-w-0 max-w-full">
        <div
          role="status"
          aria-live="polite"
          aria-atomic="true"
          className="inline-flex items-center gap-1.5 rounded-md border border-border-default bg-surface-subtle px-2 py-1 text-xs text-ink-primary min-w-0 max-w-full"
        >
          <Loader2
            className="h-3.5 w-3.5 animate-spin shrink-0 text-ink-success"
            aria-hidden="true"
          />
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
            disabled={cancelling}
            aria-label={`停止任务 ${task.name}`}
            aria-busy={cancelling || undefined}
            onClick={async () => {
              if (cancellingRef.current) return;
              const jobId = activeJob.id;
              cancellingRef.current = true;
              if (mountedRef.current) setCancelling(true);
              try {
                if (
                  !(await confirmDialog({
                    title: '停止同步任务',
                    message: `确认停止任务「${task.name}」？\n已生成的 STRM 会保留，并跳过孤儿清理。`,
                    confirmLabel: '确认停止',
                  }))
                ) {
                  return;
                }
                if (!mountedRef.current) return;
                await authApi.cancelJob(jobId);
                if (!mountedRef.current) return;
                notify('info', `正在安全停止「${task.name}」...`);
                triggerJobPoll();
              } catch (e: unknown) {
                if (mountedRef.current) {
                  notify('error', getErrorMessage(e));
                }
              } finally {
                cancellingRef.current = false;
                if (mountedRef.current) setCancelling(false);
              }
            }}
            className="inline-flex items-center justify-center gap-1 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 rounded border border-border-danger bg-surface-card px-2 py-1 text-xs font-medium text-ink-danger hover:bg-surface-danger transition-colors shrink-0 disabled:opacity-50"
          >
            <Square className="h-3 w-3" aria-hidden="true" /> 停止
          </button>
        )}
      </div>
    );
  }

  const formattedLastRun = formatLastRunAt(task.last_run_at);

  return (
    <div className="flex items-center gap-3 min-w-0">
      <div className="min-w-0">
        <StatusDotLabel
          tone={tone}
          label={
            <span
              title={shortStatus}
              className="font-mono text-xs max-w-[160px] truncate inline-block align-bottom"
            >
              {shortStatus}
            </span>
          }
        />
        {formattedLastRun && (
          <div className="mt-0.5 font-mono text-[11px] text-ink-muted">{formattedLastRun}</div>
        )}
      </div>
      {showSparkline && (
        <MicroSparkline
          values={buildTaskSparkValues(task)}
          active={task.enabled && !isError}
          label={`${task.name} 同步趋势`}
        />
      )}
    </div>
  );
}

export function TaskStatusCell({
  task,
  shortStatus,
  activeJob,
  isTaskBusy,
  runningLabel,
}: {
  task: SyncTask;
  shortStatus: string;
  activeJob: ActiveJob | undefined;
  isTaskBusy: boolean;
  runningLabel: string;
}) {
  return (
    <td className={`${tableTdCls} border-b-0 whitespace-nowrap`}>
      <TaskStatusContent
        task={task}
        shortStatus={shortStatus}
        activeJob={activeJob}
        isTaskBusy={isTaskBusy}
        runningLabel={runningLabel}
      />
    </td>
  );
}
