import { Clock, FlaskConical, Loader2, Pencil, Play, Trash2 } from 'lucide-react';
import type { MediaMigrationRule } from '../../../types/mediaCatalog';
import { cn } from '../cn';
import {
  formatCompletionScopeLabel,
  formatConnectorClusterPolicyLabel,
  formatGranularityLabel,
  formatSharedMetaModeLabel,
  formatVersionPolicyLabel,
} from './ruleHelpers';

interface MigrationRuleCardProps {
  rule: MediaMigrationRule;
  taskNameById: Map<string, string>;
  busy: boolean;
  runningMode?: 'dry' | 'live' | null;
  toggling?: boolean;
  deleting?: boolean;
  onToggleEnabled: (rule: MediaMigrationRule) => void;
  onDryRun: (rule: MediaMigrationRule) => void;
  onRunNow: (rule: MediaMigrationRule) => void;
  onEdit: (rule: MediaMigrationRule) => void;
  onDelete: (rule: MediaMigrationRule) => void;
}

export function MigrationRuleCard({
  rule,
  taskNameById,
  busy,
  runningMode = null,
  toggling = false,
  deleting = false,
  onToggleEnabled,
  onDryRun,
  onRunNow,
  onEdit,
  onDelete,
}: MigrationRuleCardProps) {
  const anyBusy = busy || deleting;
  const dryRunning = busy && runningMode !== 'live';
  const liveRunning = busy && runningMode === 'live';

  return (
    <article
      aria-label={rule.name}
      aria-busy={anyBusy || toggling || undefined}
      className="rounded-xl border border-border-default surface-card p-4 space-y-3"
    >
      <div className="flex items-start justify-between gap-2">
        <div className="min-w-0">
          <div className="flex items-center gap-2">
            <span className="truncate text-sm font-semibold text-ink-primary">{rule.name}</span>
            <span
              className={cn(
                'rounded-md border px-2 py-0.5 text-[10px] font-semibold',
                rule.execution_mode === 'auto'
                  ? 'border-border-success bg-surface-success text-ink-success'
                  : 'border-border-badge bg-surface-badge text-ink-badge'
              )}
            >
              {rule.execution_mode === 'auto' ? '直接自动迁移' : '生成待办审批'}
            </span>
          </div>
          <div className="mt-1 text-xs text-ink-secondary">
            {taskNameById.get(rule.src_task_id) ?? rule.src_task_id} →{' '}
            {taskNameById.get(rule.dst_task_id) ?? rule.dst_task_id}
            {rule.dst_subpath ? ` / ${rule.dst_subpath}` : ''}
          </div>
        </div>
        <label className="inline-flex items-center gap-1.5 text-xs text-ink-muted cursor-pointer">
          <input
            type="checkbox"
            checked={rule.enabled}
            disabled={toggling || deleting}
            onChange={() => onToggleEnabled(rule)}
          />
          启用
        </label>
      </div>

      <div className="flex flex-wrap items-center gap-1.5 text-[11px] text-ink-muted">
        <span className="rounded-md bg-surface-subtle px-2 py-0.5">
          粒度：{formatGranularityLabel(rule.granularity)}
        </span>
        <span className="rounded-md bg-surface-subtle px-2 py-0.5">
          完结：{formatCompletionScopeLabel(rule.completion_scope)}
        </span>
        <span className="rounded-md bg-surface-subtle px-2 py-0.5">
          版本：{formatVersionPolicyLabel(rule)}
        </span>
        <span className="rounded-md bg-surface-subtle px-2 py-0.5">
          同源冲突：{formatConnectorClusterPolicyLabel(rule.connector_cluster_policy)}
        </span>
        {rule.granularity !== 'series' && (
          <span className="rounded-md bg-surface-subtle px-2 py-0.5">
            整体元数据：{formatSharedMetaModeLabel(rule.shared_meta_mode)}
          </span>
        )}
        {rule.cron_expr && (
          <span className="inline-flex items-center gap-1 rounded-md bg-surface-subtle px-2 py-0.5 font-mono">
            <Clock className="w-3 h-3" aria-hidden="true" />
            {rule.cron_expr}
          </span>
        )}
      </div>

      {rule.last_summary && (
        <div className="rounded-lg bg-surface-subtle/60 px-2.5 py-1.5 text-[11px] text-ink-secondary">
          最近执行：{rule.last_summary}
        </div>
      )}

      <div className="flex flex-wrap items-center justify-end gap-2 pt-1 border-t border-border-subtle">
        <button
          type="button"
          disabled={anyBusy}
          aria-busy={dryRunning || undefined}
          onClick={() => onDryRun(rule)}
          className="inline-flex items-center gap-1 rounded-lg border border-border-default bg-surface-card px-2.5 py-1 text-xs text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary disabled:opacity-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ink-primary"
        >
          {dryRunning ? (
            <Loader2 className="w-3 h-3 animate-spin" aria-hidden="true" />
          ) : (
            <FlaskConical className="w-3 h-3" aria-hidden="true" />
          )}
          模拟演练
        </button>
        <button
          type="button"
          disabled={anyBusy}
          aria-busy={liveRunning || undefined}
          onClick={() => onRunNow(rule)}
          className="inline-flex items-center gap-1 rounded-lg border border-border-success bg-surface-success px-2.5 py-1 text-xs font-medium text-ink-success hover:bg-surface-success-hover disabled:opacity-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ink-primary"
        >
          {liveRunning ? (
            <Loader2 className="w-3 h-3 animate-spin" aria-hidden="true" />
          ) : (
            <Play className="w-3 h-3" aria-hidden="true" />
          )}
          立即执行
        </button>
        <button
          type="button"
          disabled={anyBusy}
          onClick={() => onEdit(rule)}
          className="inline-flex items-center gap-1 rounded-lg border border-border-default bg-surface-card px-2.5 py-1 text-xs text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary disabled:opacity-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ink-primary"
        >
          <Pencil className="w-3 h-3" aria-hidden="true" />
          编辑
        </button>
        <button
          type="button"
          disabled={anyBusy}
          aria-busy={deleting || undefined}
          onClick={() => onDelete(rule)}
          className="inline-flex items-center gap-1 rounded-lg border border-border-danger bg-surface-danger px-2.5 py-1 text-xs text-ink-danger hover:bg-surface-danger-hover disabled:opacity-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ink-primary"
        >
          {deleting ? (
            <Loader2 className="w-3 h-3 animate-spin" aria-hidden="true" />
          ) : (
            <Trash2 className="w-3 h-3" aria-hidden="true" />
          )}
          删除
        </button>
      </div>
    </article>
  );
}
