import { useRef } from 'react';
import { Loader2, Pause, Play, Square } from 'lucide-react';
import type { ActiveJob } from '../../types/common';
import type { DriveRecord } from '../../types/drives';
import { useAnimatedPresence } from '../../hooks/useAnimatedPresence';
import { ProgressBar } from '../ui/ProgressBar';
import { DriveJobClock } from './DriveJobClock';

export function DriveActiveJobsBanner({
  drives,
  driveActiveJobs,
  driveJobById,
  pendingJobs,
  jobsFetchedAt,
  controlDriveJob,
}: {
  drives: DriveRecord[];
  driveActiveJobs: ActiveJob[];
  driveJobById: Map<string, ActiveJob>;
  pendingJobs: Record<string, { label: string; startedAt: number }>;
  jobsFetchedAt: number;
  controlDriveJob: (job: ActiveJob, action: 'pause' | 'resume' | 'cancel') => Promise<void>;
}) {
  const hasJobs = driveActiveJobs.length > 0 || Object.keys(pendingJobs).length > 0;
  const { mounted, state, onAnimationEnd } = useAnimatedPresence(hasJobs);
  const lastSnapshotRef = useRef({
    drives,
    driveActiveJobs,
    driveJobById,
    pendingJobs,
    jobsFetchedAt,
  });
  if (hasJobs) {
    lastSnapshotRef.current = {
      drives,
      driveActiveJobs,
      driveJobById,
      pendingJobs,
      jobsFetchedAt,
    };
  }

  if (!mounted) {
    return null;
  }

  const isClosing = state === 'closed';
  const snapshot = hasJobs
    ? { drives, driveActiveJobs, driveJobById, pendingJobs, jobsFetchedAt }
    : lastSnapshotRef.current;

  return (
    <div
      role="region"
      aria-label="网盘同步进行中"
      aria-hidden={isClosing || undefined}
      data-state={state}
      onAnimationEnd={onAnimationEnd}
      className={`rounded-xl border border-border-default bg-surface-subtle/60 p-3.5 space-y-2.5 data-[state=open]:animate-banner-in data-[state=closed]:animate-banner-out ${
        isClosing ? 'pointer-events-none' : ''
      }`.trim()}
    >
      <div className="flex items-center justify-between gap-2 text-xs">
        <div className="flex items-center gap-2 font-semibold text-ink-primary">
          <Loader2 className="h-3.5 w-3.5 animate-spin text-ink-success" />
          <span>
            网盘同步进行中（
            {
              new Set([
                ...snapshot.driveActiveJobs.map((j) => j.target_id),
                ...Object.keys(snapshot.pendingJobs),
              ]).size
            }{' '}
            个活跃任务）
          </span>
        </div>
        <span className="text-[11px] text-ink-muted">
          每页实时刷新 · 完成后自动更新节点数与游标
        </span>
      </div>

      <div className="grid grid-cols-1 lg:grid-cols-2 gap-2.5">
        {snapshot.driveActiveJobs.map((job) => {
          const isPaused = job.state === 'paused';
          const isCancelling = job.state === 'cancelling';
          const hasTotal = typeof job.total === 'number' && job.total > 0;
          const pct = hasTotal
            ? job.phase.includes('写入 SQLite')
              ? 99
              : Math.min(98, Math.round((job.processed / (job.total as number)) * 100))
            : null;

          return (
            <div
              key={job.id}
              className={`rounded-lg border surface-card p-3 space-y-2 transition-colors duration-150 ${
                isPaused ? 'border-amber-500/40' : 'border-border-default'
              }`}
            >
              <div className="flex items-center justify-between gap-2 text-xs">
                <div className="flex items-center gap-1.5 min-w-0">
                  <span className="font-semibold text-slate-900 dark:text-zinc-100 truncate">
                    {job.target_name}
                  </span>
                  <span
                    className={`shrink-0 rounded px-1.5 py-0.5 text-[10px] font-medium ${
                      isPaused
                        ? 'bg-surface-warning text-ink-warning'
                        : 'bg-surface-info text-ink-info'
                    }`}
                  >
                    {isPaused ? '已暂停' : isCancelling ? '停止中' : job.action_label}
                  </span>
                </div>
                <div className="flex items-center gap-2 shrink-0">
                  <div className="flex items-center gap-1.5 font-mono text-[11px] text-ink-muted">
                    <DriveJobClock job={job} fetchedAt={snapshot.jobsFetchedAt} showSpeed />
                    {pct !== null && (
                      <span
                        className={`font-semibold ${
                          isPaused ? 'text-ink-warning' : 'text-ink-info'
                        }`}
                      >
                        ~{pct}%
                      </span>
                    )}
                  </div>
                  {!isCancelling && job.can_pause && (
                    <button
                      type="button"
                      disabled={isClosing}
                      onClick={() => void controlDriveJob(job, isPaused ? 'resume' : 'pause')}
                      className="inline-flex items-center gap-1 rounded border border-border-default bg-surface-subtle px-1.5 py-0.5 text-[11px] font-medium text-ink-secondary hover:border-border-strong hover:text-ink-primary transition-colors"
                    >
                      {isPaused ? (
                        <>
                          <Play className="h-2.5 w-2.5" /> 继续
                        </>
                      ) : (
                        <>
                          <Pause className="h-2.5 w-2.5" /> 暂停
                        </>
                      )}
                    </button>
                  )}
                  {!isCancelling && job.can_cancel && (
                    <button
                      type="button"
                      disabled={isClosing}
                      onClick={() => void controlDriveJob(job, 'cancel')}
                      className="inline-flex items-center gap-1 rounded border border-border-danger bg-surface-danger px-1.5 py-0.5 text-[11px] font-medium text-ink-danger hover:bg-surface-danger-hover transition-colors"
                    >
                      <Square className="h-2.5 w-2.5" /> 停止
                    </button>
                  )}
                </div>
              </div>
              <div className="flex items-center justify-between gap-2 text-[11px] text-slate-600 dark:text-zinc-300">
                <span className="truncate">{isPaused ? `已暂停 · ${job.phase}` : job.phase}</span>
                {hasTotal && (
                  <span className="shrink-0 font-mono text-[10px] text-ink-muted">
                    {job.processed.toLocaleString()} / 预估 {(job.total as number).toLocaleString()}
                  </span>
                )}
              </div>
              <ProgressBar
                label={`${job.target_name} ${job.action_label}进度`}
                value={pct}
                valueText={pct !== null ? `${pct}% · ${job.phase}` : job.phase}
                minFillPercent={4}
                tone={isPaused ? 'warn' : 'good'}
                trackClassName={`h-1.5 w-full overflow-hidden rounded-full ${
                  isPaused ? 'bg-surface-warning' : 'bg-surface-subtle'
                }`}
                indeterminateClassName={
                  isPaused ? 'h-full w-2/5 rounded-full bg-indicator-warn' : undefined
                }
              />
            </div>
          );
        })}
        {Object.entries(snapshot.pendingJobs)
          .filter(([did]) => !snapshot.driveJobById.has(did))
          .map(([did, info]) => {
            const drv = snapshot.drives.find((x) => x.drive_id === did);
            return (
              <div
                key={`pending-${did}`}
                className="rounded-md border border-border-default bg-surface-card p-2.5 space-y-1.5"
              >
                <div className="flex items-center justify-between gap-2 text-xs">
                  <div className="flex items-center gap-1.5">
                    <Loader2 className="h-3.5 w-3.5 animate-spin text-ink-success" />
                    <span className="font-semibold text-ink-primary">{drv?.drive_name || did}</span>
                    <span className="rounded border border-border-subtle bg-surface-subtle px-1.5 py-0.5 text-[10px] font-medium text-ink-secondary">
                      {info.label}
                    </span>
                  </div>
                  <span className="font-mono text-[11px] text-ink-muted">启动中...</span>
                </div>
                <ProgressBar
                  label={`${drv?.drive_name || did} ${info.label}进度`}
                  value={null}
                  valueText="启动中"
                  tone="good"
                  indeterminateClassName="h-full w-1/4 rounded-full bg-indicator-good animate-pulse"
                />
              </div>
            );
          })}
      </div>
    </div>
  );
}
