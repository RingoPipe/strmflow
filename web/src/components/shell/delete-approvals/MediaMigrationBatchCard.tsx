import { ArrowRightLeft, CheckSquare, Loader2, Square, X } from 'lucide-react';
import type { PendingApprovalBatch } from '../../../types/tasks';

interface MediaMigrationBatchCardProps {
  batch: PendingApprovalBatch;
  selectedMap: Record<string, boolean>;
  isBusy: boolean;
  batchRunning: boolean;
  batchLocked: boolean;
  onToggleItem: (batchId: string, itemKey: string) => void;
  onSetBatchAll: (batchId: string, keys: string[], checked: boolean) => void;
  onApproveSelected: (batch: PendingApprovalBatch, selectedKeys: string[]) => void;
  onReject: (batch: PendingApprovalBatch) => void;
}

export function MediaMigrationBatchCard({
  batch,
  selectedMap,
  isBusy,
  batchRunning,
  batchLocked,
  onToggleItem,
  onSetBatchAll,
  onApproveSelected,
  onReject,
}: MediaMigrationBatchCardProps) {
  const items = batch.media_migration_items ?? [];
  const allKeys = items.map((it) => it.item_key);
  const selectedKeys = items
    .filter((it) => selectedMap[it.item_key] !== false)
    .map((it) => it.item_key);
  const allSelected = allKeys.length > 0 && selectedKeys.length === allKeys.length;

  return (
    <div className="rounded-xl border border-border-success surface-card p-3.5 space-y-2.5">
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="min-w-0 space-y-0.5">
          <div className="flex items-center gap-2">
            <span className="inline-flex items-center gap-1 rounded-md border border-border-success bg-surface-success px-2 py-0.5 text-[10px] font-semibold text-ink-success">
              <ArrowRightLeft className="w-3 h-3" aria-hidden="true" />
              自动归档审批
            </span>
            <span className="text-xs font-semibold text-ink-primary truncate">
              {batch.task_name}
            </span>
          </div>
          <p className="text-[11px] text-ink-secondary">{batch.reason}</p>
        </div>

        {allKeys.length > 0 && (
          <button
            type="button"
            disabled={batchLocked}
            onClick={() => onSetBatchAll(batch.id, allKeys, !allSelected)}
            className="inline-flex items-center gap-1 text-[11px] font-medium text-ink-secondary hover:text-ink-primary disabled:opacity-50"
          >
            {allSelected ? (
              <CheckSquare className="w-3.5 h-3.5 text-ink-success" aria-hidden="true" />
            ) : (
              <Square className="w-3.5 h-3.5" aria-hidden="true" />
            )}
            {allSelected ? '取消全选' : '全选'} ({selectedKeys.length}/{allKeys.length})
          </button>
        )}
      </div>

      {items.length > 0 && (
        <ul className="max-h-48 overflow-y-auto divide-y divide-border-subtle rounded-lg border border-border-subtle bg-surface-subtle/40 text-xs">
          {items.map((it) => {
            const checked = selectedMap[it.item_key] !== false;
            return (
              <li
                key={it.item_key}
                className="flex items-center justify-between gap-2 px-2.5 py-1.5"
              >
                <label className="flex items-center gap-2 min-w-0 cursor-pointer flex-1">
                  <input
                    type="checkbox"
                    disabled={batchLocked}
                    checked={checked}
                    onChange={() => onToggleItem(batch.id, it.item_key)}
                  />
                  <span className="truncate font-medium text-ink-primary">{it.title}</span>
                </label>
                <span className="shrink-0 text-[11px] text-ink-muted">{it.summary}</span>
              </li>
            );
          })}
        </ul>
      )}

      <div className="flex flex-wrap items-center justify-end gap-2 pt-1">
        <button
          type="button"
          disabled={batchLocked}
          onClick={() => onReject(batch)}
          className="inline-flex items-center gap-1 rounded-lg border border-border-default bg-surface-card px-2.5 py-1 text-xs text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary disabled:opacity-50"
        >
          <X className="w-3 h-3" aria-hidden="true" />
          忽略本批
        </button>
        <button
          type="button"
          disabled={batchLocked || selectedKeys.length === 0}
          onClick={() => onApproveSelected(batch, selectedKeys)}
          className="sf-btn-primary inline-flex items-center gap-1 rounded-lg border px-3 py-1 text-xs font-semibold disabled:opacity-50"
        >
          {isBusy || batchRunning ? (
            <Loader2 className="w-3 h-3 animate-spin" aria-hidden="true" />
          ) : (
            <ArrowRightLeft className="w-3 h-3" aria-hidden="true" />
          )}
          {batchRunning ? '迁移执行中...' : `放行迁移 (${selectedKeys.length})`}
        </button>
      </div>
    </div>
  );
}
