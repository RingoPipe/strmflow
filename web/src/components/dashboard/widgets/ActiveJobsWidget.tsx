import { memo, useCallback, useId, useState } from 'react';
import { Activity, ArrowRight, Pause, Play, Square } from 'lucide-react';
import { authApi } from '../../../api/auth';
import { useOptionalConfirm } from '../../ui/confirmContext';
import { useJobElapsed } from '../../../hooks/useJobElapsed';
import { useActiveJobsState } from '../../../stores/activeJobsStore';
import { triggerJobPoll } from '../../../stores/appDomainsStore';
import { notify } from '../../../stores/toastStore';
import type { ActiveJob, ModuleTabKey } from '../../../types/common';
import { getErrorMessage } from '../../../utils/error';
import { formatElapsed } from '../../../utils/format';
import { ProgressBar } from '../../ui/ProgressBar';

export interface ActiveJobsWidgetProps {
  variant: string;
  onNavigate: (tab: ModuleTabKey) => void;
}

function getJobTone(state?: string): 'good' | 'warn' | 'neutral' {
  if (state === 'paused') return 'warn';
  if (state === 'cancelling') return 'neutral';
  return 'good';
}

function getJobStateLabel(state?: string): string {
  if (state === 'paused') return '已暂停';
  if (state === 'cancelling') return '正在停止';
  return '运行中';
}

interface ActiveJobRowProps {
  job: ActiveJob;
  fetchedAt: number;
  minimal: boolean;
  busy: boolean;
  onTogglePause: (job: ActiveJob) => void;
  onCancel: (job: ActiveJob) => void;
}

const ActiveJobRow = memo(function ActiveJobRow({
  job,
  fetchedAt,
  minimal,
  busy,
  onTogglePause,
  onCancel,
}: ActiveJobRowProps) {
  const elapsedSec = useJobElapsed(job, fetchedAt);
  const total = typeof job.total === 'number' && job.total > 0 ? job.total : null;
  const pct = total ? Math.min(100, Math.round((job.processed / total) * 100)) : null;
  const isPaused = job.state === 'paused';
  const isCancelling = job.state === 'cancelling';

  if (minimal) {
    return (
      <li className="px-4 py-2.5 flex items-center justify-between gap-3 text-xs">
        <div className="min-w-0 flex items-center gap-2">
          <span
            aria-hidden="true"
            className={`h-1.5 w-1.5 rounded-full shrink-0 ${
              isPaused
                ? 'bg-surface-warning-solid'
                : isCancelling
                  ? 'bg-ink-muted'
                  : 'bg-surface-success-solid'
            }`}
          />
          <span className="font-medium text-ink-primary truncate">{job.target_name}</span>
          <span className="text-[11px] text-ink-muted truncate">{job.action_label}</span>
        </div>
        <div className="shrink-0 flex items-center gap-2 font-mono text-[11px] text-ink-secondary tabular-nums">
          <span>{pct !== null ? `${pct}%` : `${job.processed}`}</span>
          <span className="text-ink-muted">{formatElapsed(elapsedSec)}</span>
        </div>
      </li>
    );
  }

  return (
    <li className="px-4 py-3 space-y-2">
      <div className="flex items-start justify-between gap-2">
        <div className="min-w-0">
          <div className="flex items-center gap-2">
            <span className="text-[13px] font-medium text-ink-primary truncate">
              {job.target_name}
            </span>
            <span className="rounded-md bg-surface-subtle border border-border-subtle px-1.5 py-0.5 text-[10.5px] text-ink-secondary shrink-0">
              {getJobStateLabel(job.state)}
            </span>
          </div>
          <div className="mt-0.5 text-[11.5px] text-ink-muted truncate" title={job.phase}>
            {job.action_label}
            {job.phase ? ` · ${job.phase}` : ''}
          </div>
        </div>

        <div className="flex items-center gap-1 shrink-0">
          {job.can_pause !== false && !isCancelling && (
            <button
              type="button"
              disabled={busy}
              onClick={() => onTogglePause(job)}
              aria-label={isPaused ? `继续任务 ${job.target_name}` : `暂停任务 ${job.target_name}`}
              title={isPaused ? '继续' : '暂停'}
              className="inline-flex h-7 w-7 max-lg:h-11 max-lg:w-11 items-center justify-center rounded-md border border-control-border bg-surface-card text-ink-secondary hover:text-ink-primary hover:bg-surface-subtle disabled:opacity-40 transition-colors"
            >
              {isPaused ? (
                <Play className="h-3.5 w-3.5" aria-hidden="true" />
              ) : (
                <Pause className="h-3.5 w-3.5" aria-hidden="true" />
              )}
            </button>
          )}
          {job.can_cancel !== false && !isCancelling && (
            <button
              type="button"
              disabled={busy}
              onClick={() => onCancel(job)}
              aria-label={`停止任务 ${job.target_name}`}
              title="安全停止"
              className="inline-flex h-7 w-7 max-lg:h-11 max-lg:w-11 items-center justify-center rounded-md border border-border-danger bg-surface-danger text-ink-danger hover:bg-surface-danger-hover disabled:opacity-40 transition-colors"
            >
              <Square className="h-3 w-3" aria-hidden="true" />
            </button>
          )}
        </div>
      </div>

      <ProgressBar
        label={`${job.target_name} 执行进度`}
        value={pct}
        valueText={pct !== null ? `${pct}%` : `已处理 ${job.processed} 项`}
        tone={getJobTone(job.state)}
      />

      <div className="flex items-center justify-between gap-2 font-mono text-[11px] text-ink-muted tabular-nums">
        <span>{total ? `${job.processed} / ${total} (${pct}%)` : `已处理 ${job.processed}`}</span>
        <span>已耗时 {formatElapsed(elapsedSec)}</span>
      </div>
    </li>
  );
});

export const ActiveJobsWidget = memo(function ActiveJobsWidget({
  variant,
  onNavigate,
}: ActiveJobsWidgetProps) {
  const headingId = useId();
  const { activeJobs: jobs, jobsFetchedAt: fetchedAt } = useActiveJobsState();
  const confirm = useOptionalConfirm();
  const [busyJobId, setBusyJobId] = useState<string | null>(null);

  const handleTogglePause = useCallback(async (job: ActiveJob) => {
    setBusyJobId(job.id);
    try {
      if (job.state === 'paused') {
        await authApi.resumeJob(job.id);
        notify('success', `已继续任务：${job.target_name}`);
      } else {
        await authApi.pauseJob(job.id);
        notify('success', `已暂停任务：${job.target_name}`);
      }
      triggerJobPoll();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setBusyJobId(null);
    }
  }, []);

  const handleCancel = useCallback(
    async (job: ActiveJob) => {
      const ok = confirm
        ? await confirm({
            title: '停止后台任务',
            message: `确认安全停止正在执行的「${job.target_name}」吗？已完成的部分变更会保留。`,
            confirmLabel: '确认停止',
            cancelLabel: '继续运行',
            danger: true,
          })
        : true;
      if (!ok) return;
      setBusyJobId(job.id);
      try {
        await authApi.cancelJob(job.id);
        notify('success', `已请求停止任务：${job.target_name}`);
        triggerJobPoll();
      } catch (e: unknown) {
        notify('error', getErrorMessage(e));
      } finally {
        setBusyJobId(null);
      }
    },
    [confirm]
  );

  const minimal = variant === 'minimal';

  return (
    <section
      aria-labelledby={headingId}
      className="surface-card rounded-2xl border border-border-default overflow-hidden h-full flex flex-col"
    >
      <div className="px-4 py-3 border-b border-border-subtle flex items-center justify-between gap-2">
        <div className="flex items-center gap-2 min-w-0">
          <h2 id={headingId} className="text-[12.5px] font-medium text-ink-secondary truncate">
            后台运行任务
          </h2>
          <span className="rounded-full bg-surface-subtle px-2 py-0.5 font-mono text-[11px] text-ink-secondary tabular-nums">
            {jobs.length}
          </span>
        </div>
        <button
          type="button"
          onClick={() => onNavigate('tasks')}
          className="inline-flex items-center gap-1 min-h-6 text-xs font-medium text-ink-secondary hover:text-ink-primary transition-colors"
        >
          <span>任务列表</span>
          <ArrowRight className="h-3.5 w-3.5" aria-hidden="true" />
        </button>
      </div>

      {jobs.length === 0 ? (
        <div className="flex-1 px-4 py-7 flex flex-col items-center justify-center text-center gap-1.5">
          <span className="inline-flex h-7 w-7 items-center justify-center rounded-full bg-surface-subtle text-ink-muted">
            <Activity className="h-3.5 w-3.5" aria-hidden="true" />
          </span>
          <div className="text-[12.5px] font-medium text-ink-primary">当前无运行中的后台任务</div>
          <div className="text-[11.5px] text-ink-muted">
            触发全量拉取、同步或去重时将在此实时展示
          </div>
        </div>
      ) : (
        <ul className="inset-divider-list flex-1 overflow-y-auto max-h-[300px] sf-no-scrollbar">
          {jobs.map((job) => (
            <ActiveJobRow
              key={job.id}
              job={job}
              fetchedAt={fetchedAt}
              minimal={minimal}
              busy={busyJobId === job.id}
              onTogglePause={handleTogglePause}
              onCancel={handleCancel}
            />
          ))}
        </ul>
      )}
    </section>
  );
});
