import type { PendingApprovalBatch } from '../../../types/tasks';
import { btnDangerToolbarCls, btnPrimaryCls } from '../../ui/styles';
import {
  buildPendingDeletePaths,
  formatBreakerDisplay,
  formatPendingPathsSummary,
  isEmbyWebhookBatch,
} from './approvalFormatters';
import { PendingDeletePathsDisclosure } from './PendingDeletePathsDisclosure';

interface DeleteCircuitBreakerBatchCardProps {
  batch: PendingApprovalBatch;
  showKindBadge: boolean;
  isBusy: boolean;
  batchRunning: boolean;
  batchLocked: boolean;
  onApprove: (batch: PendingApprovalBatch) => Promise<void>;
  onReject: (batch: PendingApprovalBatch) => Promise<void>;
}

export function DeleteCircuitBreakerBatchCard({
  batch,
  showKindBadge,
  isBusy,
  batchRunning,
  batchLocked,
  onApprove,
  onReject,
}: DeleteCircuitBreakerBatchCardProps) {
  const { folderCount, fileCount, allPaths } = buildPendingDeletePaths(batch);
  const breakerDisplay = batch.breaker_meta ? formatBreakerDisplay(batch.breaker_meta) : null;
  const isEmbyWebhook = isEmbyWebhookBatch(batch);

  return (
    <article
      aria-label={`熔断删除审批：${batch.task_name}`}
      className="rounded-lg border border-border-default bg-surface-subtle/70 p-3 space-y-2"
    >
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="min-w-0">
          <div className="flex flex-wrap items-center gap-1.5">
            {showKindBadge && (
              <span className="inline-flex items-center rounded border border-border-danger bg-surface-danger px-1.5 py-0.5 text-[10px] font-medium text-ink-danger">
                熔断删除
              </span>
            )}
            <span className="text-xs font-semibold text-ink-primary">{batch.task_name}</span>
            {isEmbyWebhook && (
              <span className="inline-flex items-center rounded border border-border-info bg-surface-info px-1.5 py-0.5 text-[10px] font-medium text-ink-info">
                Emby Webhook
              </span>
            )}
            {breakerDisplay && (
              <span className="inline-flex items-center rounded border border-border-warning bg-surface-warning px-1.5 py-0.5 text-[10px] font-medium text-ink-warning">
                {breakerDisplay.badge}
              </span>
            )}
          </div>
          {breakerDisplay ? (
            <div className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-0.5 font-mono text-xs tabular-nums text-amber-700 dark:text-amber-300">
              {breakerDisplay.metrics.map((seg, idx) => (
                <span key={seg} className="inline-flex items-center gap-2">
                  {idx > 0 && (
                    <span aria-hidden="true" className="text-ink-subtle">
                      ·
                    </span>
                  )}
                  <span>{seg}</span>
                </span>
              ))}
            </div>
          ) : (
            <div className="mt-0.5 text-xs text-amber-700 dark:text-amber-300">{batch.reason}</div>
          )}
        </div>
        <div className="flex items-center gap-1.5 shrink-0">
          <button
            type="button"
            disabled={batchLocked}
            aria-busy={isBusy || batchRunning || undefined}
            onClick={() => void onApprove(batch)}
            className={btnPrimaryCls}
          >
            {isBusy ? '执行中...' : batchRunning ? '后台执行中...' : '放行执行'}
          </button>
          <button
            type="button"
            disabled={batchLocked}
            onClick={() => void onReject(batch)}
            className={btnDangerToolbarCls}
          >
            忽略
          </button>
        </div>
      </div>
      {allPaths.length > 0 && (
        <PendingDeletePathsDisclosure
          summaryLabel={formatPendingPathsSummary(folderCount, fileCount)}
          allPaths={allPaths}
        />
      )}
    </article>
  );
}
