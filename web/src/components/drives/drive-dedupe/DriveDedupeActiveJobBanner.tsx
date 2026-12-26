import { Loader2, Square } from 'lucide-react';
import type { ActiveJob } from '../../../types/common';

interface DriveDedupeActiveJobBannerProps {
  job: ActiveJob;
  progressPct: number | null;
  onCancel: (job: ActiveJob) => void;
}

export function DriveDedupeActiveJobBanner({
  job,
  progressPct,
  onCancel,
}: DriveDedupeActiveJobBannerProps) {
  return (
    <div
      role="status"
      aria-live="polite"
      className="rounded-lg border border-border-info bg-surface-info p-3 flex flex-wrap items-center justify-between gap-2 text-xs"
    >
      <div className="flex items-center gap-2 min-w-0">
        <Loader2 className="h-3.5 w-3.5 animate-spin text-ink-info shrink-0" aria-hidden="true" />
        <div className="min-w-0">
          <div className="font-medium text-ink-info truncate">
            {job.phase || '正在后台执行一键整合去重...'}
          </div>
          <div className="text-[11px] text-ink-info">
            任务在后台独立运行，关闭本弹窗不会中断任务（
            {progressPct !== null
              ? `进度 ${progressPct}% · ${job.processed}/${job.total}`
              : `已处理 ${job.processed}`}
            ）
          </div>
        </div>
      </div>
      {job.state !== 'cancelling' && (
        <button
          type="button"
          onClick={() => onCancel(job)}
          className="inline-flex items-center gap-1 rounded border border-border-danger bg-surface-danger px-2 py-1 text-[11px] font-medium text-ink-danger hover:bg-surface-danger-hover transition-colors shrink-0"
        >
          <Square className="h-2.5 w-2.5" aria-hidden="true" /> 停止任务
          <span className="sr-only">：{job.target_name}</span>
        </button>
      )}
    </div>
  );
}
