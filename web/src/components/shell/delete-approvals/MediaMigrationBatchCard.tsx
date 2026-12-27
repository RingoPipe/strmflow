import { useState } from 'react';
import { ArrowRightLeft, CheckSquare, GitMerge, Loader2, Square, X } from 'lucide-react';
import type { PendingMediaMigrationItem } from '../../../types/mediaCatalog';
import type { PendingApprovalBatch } from '../../../types/tasks';

const KEEP_AS_IS_VALUE = '__keep_as_is__';
const CUSTOM_GROUP_VALUE = '__custom__';

function isClusterItem(item: PendingMediaMigrationItem): boolean {
  return Boolean(item.has_connector_cluster) || (item.merge_source_groups?.length ?? 0) >= 2;
}

function getDefaultMergeChoice(item: PendingMediaMigrationItem): string {
  const target = item.merge_target_group?.trim();
  if (target) return target;
  const firstGroup = item.merge_source_groups?.[0]?.trim();
  return firstGroup || KEEP_AS_IS_VALUE;
}

interface MediaMigrationBatchCardProps {
  batch: PendingApprovalBatch;
  selectedMap: Record<string, boolean>;
  isBusy: boolean;
  batchRunning: boolean;
  batchLocked: boolean;
  onToggleItem: (batchId: string, itemKey: string) => void;
  onSetBatchAll: (batchId: string, keys: string[], checked: boolean) => void;
  onApproveSelected: (
    batch: PendingApprovalBatch,
    selectedKeys: string[],
    mergeTargetOverrides?: Record<string, string>
  ) => void;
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
  const [mergeChoices, setMergeChoices] = useState<Record<string, string>>({});
  const [customTargets, setCustomTargets] = useState<Record<string, string>>({});

  const items = batch.media_migration_items ?? [];
  const allKeys = items.map((it) => it.item_key);
  const selectedKeys = items
    .filter((it) => selectedMap[it.item_key] !== false)
    .map((it) => it.item_key);
  const allSelected = allKeys.length > 0 && selectedKeys.length === allKeys.length;

  const hasInvalidCustomTarget = items.some((it) => {
    if (!selectedKeys.includes(it.item_key) || !isClusterItem(it)) return false;
    const choice = mergeChoices[it.item_key] ?? getDefaultMergeChoice(it);
    return choice === CUSTOM_GROUP_VALUE && !(customTargets[it.item_key] ?? '').trim();
  });

  const handleApproveClick = () => {
    const overrides: Record<string, string> = {};
    for (const it of items) {
      if (!selectedKeys.includes(it.item_key) || !isClusterItem(it)) continue;
      const choice = mergeChoices[it.item_key] ?? getDefaultMergeChoice(it);
      if (choice === KEEP_AS_IS_VALUE) {
        overrides[it.item_key] = '';
      } else if (choice === CUSTOM_GROUP_VALUE) {
        overrides[it.item_key] = (customTargets[it.item_key] ?? '').trim();
      } else {
        overrides[it.item_key] = choice;
      }
    }
    if (Object.keys(overrides).length > 0) {
      onApproveSelected(batch, selectedKeys, overrides);
    } else {
      onApproveSelected(batch, selectedKeys);
    }
  };

  return (
    <article
      aria-label={`自动归档审批：${batch.task_name}`}
      className="rounded-xl border border-border-success surface-card p-3.5 space-y-2.5"
    >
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
            aria-pressed={allSelected}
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
        <ul className="max-h-60 overflow-y-auto divide-y divide-border-subtle rounded-lg border border-border-subtle bg-surface-subtle/40 text-xs">
          {items.map((it) => {
            const checked = selectedMap[it.item_key] !== false;
            const cluster = isClusterItem(it);
            const sourceGroups = it.merge_source_groups ?? [];
            const choice = mergeChoices[it.item_key] ?? getDefaultMergeChoice(it);
            const customVal = customTargets[it.item_key] ?? '';
            return (
              <li key={it.item_key} className="px-2.5 py-2 space-y-1.5">
                <div className="flex items-center justify-between gap-2">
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
                </div>
                {cluster && (
                  <div className="pl-5 flex flex-wrap items-center gap-2 text-[11px]">
                    <span className="inline-flex items-center gap-1 rounded border border-border-warning bg-surface-warning px-1.5 py-0.5 text-[10px] font-medium text-ink-warning">
                      <GitMerge className="w-3 h-3" aria-hidden="true" />
                      同源版本连接词冲突
                    </span>
                    <select
                      aria-label={`选择 ${it.title} 合并目标制作组`}
                      disabled={batchLocked || !checked}
                      value={choice}
                      onChange={(e) =>
                        setMergeChoices((prev) => ({ ...prev, [it.item_key]: e.target.value }))
                      }
                      className="rounded-md border border-control-border bg-surface-card px-2 py-0.5 text-[11px] text-ink-primary disabled:opacity-50"
                    >
                      {sourceGroups.map((g) => (
                        <option key={g} value={g}>
                          统一为 {g}
                        </option>
                      ))}
                      <option value={KEEP_AS_IS_VALUE}>不改名原样迁移</option>
                      <option value={CUSTOM_GROUP_VALUE}>自定义制作组名...</option>
                    </select>
                    {choice === CUSTOM_GROUP_VALUE && (
                      <input
                        type="text"
                        aria-label={`自定义 ${it.title} 制作组名`}
                        aria-invalid={checked && !customVal.trim() ? true : undefined}
                        disabled={batchLocked || !checked}
                        value={customVal}
                        onChange={(e) =>
                          setCustomTargets((prev) => ({ ...prev, [it.item_key]: e.target.value }))
                        }
                        placeholder="输入目标制作组名"
                        className="w-36 rounded-md border border-control-border bg-surface-card px-2 py-0.5 text-[11px] text-ink-primary disabled:opacity-50"
                      />
                    )}
                  </div>
                )}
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
          disabled={batchLocked || selectedKeys.length === 0 || hasInvalidCustomTarget}
          aria-busy={isBusy || batchRunning || undefined}
          onClick={handleApproveClick}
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
    </article>
  );
}
