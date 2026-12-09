import { Loader2, Pause, Play, Square } from 'lucide-react';
import type { ActiveJob, DriveRecord } from '../../types';
import { DriveJobClock } from './driveHelpers';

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
  if (driveActiveJobs.length === 0 && Object.keys(pendingJobs).length === 0) {
    return null;
  }

  return (
    <div className="rounded-xl border border-blue-200/85 dark:border-blue-900/70 bg-blue-50/65 dark:bg-blue-950/30 p-3.5 space-y-2.5 animate-tab-enter">
      <div className="flex items-center justify-between gap-2 text-xs">
        <div className="flex items-center gap-2 font-semibold text-blue-900 dark:text-blue-200">
          <Loader2 className="h-3.5 w-3.5 animate-spin text-blue-600 dark:text-blue-400" />
          <span>
            网盘同步进行中（
            {
              new Set([
                ...driveActiveJobs.map((j) => j.target_id),
                ...Object.keys(pendingJobs),
              ]).size
            }{' '}
            个活跃任务）
          </span>
        </div>
        <span className="text-[11px] text-blue-700/80 dark:text-blue-300/80">
          每页实时刷新 · 完成后自动更新节点数与游标
        </span>
      </div>

      <div className="grid grid-cols-1 lg:grid-cols-2 gap-2.5">
        {driveActiveJobs.map((job) => {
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
                isPaused
                  ? 'border-amber-300/90 dark:border-amber-700/80'
                  : 'border-blue-200/85 dark:border-blue-800/70'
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
                        ? 'bg-amber-100 dark:bg-amber-900/70 text-amber-800 dark:text-amber-200'
                        : 'bg-blue-100 dark:bg-blue-900/70 text-blue-700 dark:text-blue-200'
                    }`}
                  >
                    {isPaused ? '已暂停' : isCancelling ? '停止中' : job.action_label}
                  </span>
                </div>
                <div className="flex items-center gap-2 shrink-0">
                  <div className="flex items-center gap-1.5 font-mono text-[11px] text-ink-muted">
                    <DriveJobClock job={job} fetchedAt={jobsFetchedAt} showSpeed />
                    {pct !== null && (
                      <span
                        className={`font-semibold ${
                          isPaused
                            ? 'text-amber-600 dark:text-amber-400'
                            : 'text-blue-600 dark:text-blue-400'
                        }`}
                      >
                        ~{pct}%
                      </span>
                    )}
                  </div>
                  {!isCancelling && job.can_pause && (
                    <button
                      type="button"
                      onClick={() =>
                        void controlDriveJob(job, isPaused ? 'resume' : 'pause')
                      }
                      className="inline-flex items-center gap-1 rounded border border-slate-200 dark:border-zinc-700 bg-slate-50 dark:bg-zinc-800 px-1.5 py-0.5 text-[11px] font-medium text-slate-700 dark:text-zinc-200 hover:border-blue-400 hover:text-blue-600 transition-colors"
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
                      onClick={() => void controlDriveJob(job, 'cancel')}
                      className="inline-flex items-center gap-1 rounded border border-red-200 dark:border-red-800/80 bg-red-50/60 dark:bg-red-950/40 px-1.5 py-0.5 text-[11px] font-medium text-red-600 dark:text-red-300 hover:bg-red-100 dark:hover:bg-red-900/60 transition-colors"
                    >
                      <Square className="h-2.5 w-2.5" /> 停止
                    </button>
                  )}
                </div>
              </div>
              <div className="flex items-center justify-between gap-2 text-[11px] text-slate-600 dark:text-zinc-300">
                <span className="truncate">
                  {isPaused ? `已暂停 · ${job.phase}` : job.phase}
                </span>
                {hasTotal && (
                  <span className="shrink-0 font-mono text-[10px] text-ink-muted">
                    {job.processed.toLocaleString()} / 预估 {(job.total as number).toLocaleString()}
                  </span>
                )}
              </div>
              <div
                className={`h-1.5 w-full overflow-hidden rounded-full ${
                  isPaused
                    ? 'bg-amber-100 dark:bg-zinc-800'
                    : 'bg-blue-100 dark:bg-zinc-800'
                }`}
              >
                {pct !== null ? (
                  <div
                    className={`h-full rounded-full transition-all duration-500 ${
                      isPaused
                        ? 'bg-amber-500 dark:bg-amber-400'
                        : 'bg-blue-600 dark:bg-blue-500'
                    }`}
                    style={{ width: `${Math.max(4, pct)}%` }}
                  />
                ) : (
                  <div
                    className={`h-full w-2/5 rounded-full ${
                      isPaused
                        ? 'bg-amber-500/90'
                        : 'bg-blue-500/90 animate-pulse'
                    }`}
                  />
                )}
              </div>
            </div>
          );
        })}
        {Object.entries(pendingJobs)
          .filter(([did]) => !driveJobById.has(did))
          .map(([did, info]) => {
            const drv = drives.find((x) => x.drive_id === did);
            return (
              <div
                key={`pending-${did}`}
                className="rounded-md border border-blue-200/80 dark:border-blue-800/70 bg-white dark:bg-zinc-900/90 p-2.5 space-y-1.5"
              >
                <div className="flex items-center justify-between gap-2 text-xs">
                  <div className="flex items-center gap-1.5">
                    <Loader2 className="h-3.5 w-3.5 animate-spin text-blue-600" />
                    <span className="font-semibold text-slate-900 dark:text-zinc-100">
                      {drv?.drive_name || did}
                    </span>
                    <span className="rounded bg-blue-100 dark:bg-blue-900/70 px-1.5 py-0.5 text-[10px] font-medium text-blue-700 dark:text-blue-200">
                      {info.label}
                    </span>
                  </div>
                  <span className="font-mono text-[11px] text-ink-muted">启动中...</span>
                </div>
                <div className="h-1.5 w-full overflow-hidden rounded-full bg-blue-100 dark:bg-zinc-800">
                  <div className="h-full w-1/4 rounded-full bg-blue-500/80 animate-pulse" />
                </div>
              </div>
            );
          })}
      </div>
    </div>
  );
}
