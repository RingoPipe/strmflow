import type { PendingApprovalBatch } from '../../../types/tasks';
import { btnDangerToolbarCls, btnPrimaryCls, btnSecondaryCls } from '../../ui/styles';
import { formatByteSize } from './approvalFormatters';

interface OversizedMetaBatchCardProps {
  batch: PendingApprovalBatch;
  selectedMap: Record<string, boolean>;
  isBusy: boolean;
  batchRunning: boolean;
  batchLocked: boolean;
  onToggleItem: (batchId: string, itemKey: string) => void;
  onSetBatchAll: (batchId: string, keys: string[], checked: boolean) => void;
  onApproveSelected: (batch: PendingApprovalBatch, selectedKeys: string[]) => Promise<void>;
  onRejectAll: (batch: PendingApprovalBatch) => Promise<void>;
  onMute: (batch: PendingApprovalBatch) => Promise<void>;
}

export function OversizedMetaBatchCard({
  batch,
  selectedMap,
  isBusy,
  batchRunning,
  batchLocked,
  onToggleItem,
  onSetBatchAll,
  onApproveSelected,
  onRejectAll,
  onMute,
}: OversizedMetaBatchCardProps) {
  const items = batch.oversized_meta_items || [];
  const selectedKeys = items
    .filter((it) => Boolean(selectedMap[it.item_key]))
    .map((it) => it.item_key);
  const allSelected = items.length > 0 && selectedKeys.length === items.length;
  const someSelected = selectedKeys.length > 0 && !allSelected;
  const selectedBytes = items
    .filter((it) => Boolean(selectedMap[it.item_key]))
    .reduce((acc, it) => acc + Math.max(0, it.file_size), 0);

  return (
    <article
      aria-label={`超大元数据审批：${batch.task_name}`}
      className="rounded-lg border border-border-default bg-surface-subtle/70 p-3 space-y-2.5"
    >
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="min-w-0">
          <div className="flex flex-wrap items-center gap-1.5">
            <span className="inline-flex items-center rounded border border-border-warning bg-surface-warning px-1.5 py-0.5 text-[10px] font-medium text-ink-warning">
              超大元数据
            </span>
            <span className="text-xs font-semibold text-ink-primary">{batch.task_name}</span>
            {batchRunning && (
              <span className="inline-flex items-center rounded border border-border-warning bg-surface-warning px-1.5 py-0.5 text-[10px] font-medium text-ink-warning">
                后台执行中
              </span>
            )}
          </div>
          <div className="mt-1 text-xs text-amber-700 dark:text-amber-300">{batch.reason}</div>
        </div>
        <div className="flex flex-wrap items-center gap-1.5 shrink-0">
          <button
            type="button"
            disabled={batchLocked || selectedKeys.length === 0}
            aria-busy={isBusy || batchRunning || undefined}
            onClick={() => void onApproveSelected(batch, selectedKeys)}
            className={btnPrimaryCls}
          >
            {isBusy
              ? '提交中...'
              : batchRunning
                ? '后台执行中...'
                : `拉取所选 (${selectedKeys.length})`}
          </button>
          <button
            type="button"
            disabled={batchLocked}
            onClick={() => void onRejectAll(batch)}
            className={btnSecondaryCls}
          >
            全部忽略
          </button>
          <button
            type="button"
            disabled={batchLocked}
            onClick={() => void onMute(batch)}
            className={btnDangerToolbarCls}
          >
            不再提醒
          </button>
        </div>
      </div>

      {items.length > 0 && (
        <div className="rounded border border-border-default bg-white dark:bg-surface-canvas overflow-hidden">
          <div className="flex flex-wrap items-center justify-between gap-2 px-2.5 py-1.5 border-b border-border-default bg-surface-subtle/60 text-[11px]">
            <label className="inline-flex items-center gap-1.5 cursor-pointer select-none text-ink-secondary">
              <input
                ref={(el) => {
                  if (el) {
                    el.indeterminate = someSelected;
                  }
                }}
                type="checkbox"
                disabled={batchLocked}
                checked={allSelected}
                onChange={(e) =>
                  onSetBatchAll(
                    batch.id,
                    items.map((i) => i.item_key),
                    e.target.checked
                  )
                }
                className="h-3.5 w-3.5 rounded border-control-border accent-emerald-600"
              />
              <span>
                {allSelected ? '取消全选' : '全选'} ({items.length} 项)
              </span>
            </label>
            {selectedKeys.length > 0 && (
              <span aria-live="polite" aria-atomic="true" className="text-ink-muted tabular-nums">
                已选 {selectedKeys.length} 项 · {formatByteSize(selectedBytes)}
              </span>
            )}
          </div>
          <div className="max-h-48 overflow-y-auto divide-y divide-border-subtle">
            {items.map((item) => {
              const checked = Boolean(selectedMap[item.item_key]);
              return (
                <label
                  key={item.item_key}
                  className="flex items-center justify-between gap-2 px-2.5 py-1.5 text-[11px] cursor-pointer hover:bg-surface-subtle/50"
                >
                  <span className="flex items-center gap-2 min-w-0">
                    <input
                      type="checkbox"
                      disabled={batchLocked}
                      checked={checked}
                      onChange={() => onToggleItem(batch.id, item.item_key)}
                      className="h-3.5 w-3.5 shrink-0 rounded border-control-border accent-emerald-600"
                    />
                    <span className="font-mono text-ink-secondary truncate" title={item.rel_path}>
                      {item.rel_path}
                    </span>
                  </span>
                  <span className="shrink-0 font-mono text-amber-700 dark:text-amber-300 tabular-nums">
                    {formatByteSize(item.file_size)}
                  </span>
                </label>
              );
            })}
          </div>
        </div>
      )}
    </article>
  );
}
