import { Loader2 } from 'lucide-react';
import type { ActiveJob } from '../../../types/common';
import { ProgressBar } from '../../ui/ProgressBar';

interface PoolCleanupProgressPanelProps {
  busy: 'preview' | 'execute';
  elapsedSec: number;
  activeJob: ActiveJob | null;
}

export function PoolCleanupProgressPanel({
  busy,
  elapsedSec,
  activeJob,
}: PoolCleanupProgressPanelProps) {
  const isExecute = busy === 'execute';
  const progressLabel = isExecute ? '号池云端与本地清理进度' : '号池清理演练扫描进度';
  const activeJobTotal =
    activeJob && typeof activeJob.total === 'number' && activeJob.total > 0
      ? activeJob.total
      : null;
  const pct =
    activeJob && activeJobTotal !== null
      ? Math.min(100, Math.round((activeJob.processed / activeJobTotal) * 100))
      : 0;

  return (
    <div
      role="status"
      aria-live="polite"
      className="rounded-lg border border-border-default bg-surface-subtle/70 p-3.5 space-y-2"
    >
      <div className="flex items-center justify-between gap-3">
        <div className="flex items-center gap-2 text-xs font-semibold text-ink-primary">
          <Loader2 className="h-4 w-4 animate-spin shrink-0 text-ink-success" aria-hidden="true" />
          <span>
            {isExecute
              ? '正在执行云端与本地清理，请勿关闭窗口…'
              : '正在扫描云端与本地待清理清单（只读 Dry-Run）…'}
          </span>
        </div>
        <span className="font-mono tabular-nums text-xs font-semibold text-ink-secondary whitespace-nowrap">
          已耗时 {elapsedSec}s
        </span>
      </div>
      <div className="text-[11px] text-ink-muted">
        {activeJob?.phase
          ? `当前进度：${activeJob.phase}`
          : isExecute
            ? '正在按顺序调用 Google Drive / 域名群组 / GCP IAM 接口逐项清理（通常耗时 20–60 秒）…'
            : '正在查询共享盘权限、域名群组成员与 GCP 云端 SA 状态…'}
      </div>
      {activeJob && activeJobTotal !== null ? (
        <div className="space-y-1">
          <ProgressBar
            label={progressLabel}
            value={pct}
            valueText={`已完成 ${activeJob.processed} / ${activeJobTotal}`}
            tone="good"
            trackClassName="h-2 w-full overflow-hidden rounded-full bg-surface-subtle"
            fillClassName="h-full rounded-full bg-indicator-good transition-all duration-300"
          />
          <div className="flex justify-between font-mono text-[10px] text-ink-muted">
            <span>
              已完成 {activeJob.processed} / {activeJobTotal}
            </span>
            <span>{pct}%</span>
          </div>
        </div>
      ) : (
        <ProgressBar
          label={progressLabel}
          value={null}
          valueText={activeJob?.phase || (isExecute ? '正在执行清理' : '正在扫描')}
          tone="good"
          trackClassName="h-1.5 w-full overflow-hidden rounded-full bg-surface-subtle"
          indeterminateClassName="h-full w-1/3 rounded-full bg-indicator-good animate-pulse"
        />
      )}
    </div>
  );
}
