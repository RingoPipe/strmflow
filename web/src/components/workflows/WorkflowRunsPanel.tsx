import { AlertTriangle, CheckCircle2, Loader2, XCircle } from 'lucide-react';
import type { WorkflowRunRecord } from '../../types/workflows';
import { SkeletonListRows } from '../ui/Status';
import { ToggleButton, ToggleButtonGroup } from '../ui/ToggleButtonGroup';

function renderRunStatusIcon(status: WorkflowRunRecord['status']) {
  if (status === 'success') {
    return (
      <CheckCircle2
        role="img"
        aria-label="运行成功"
        className="h-3.5 w-3.5 shrink-0 text-emerald-500"
      />
    );
  }
  if (status === 'running') {
    return (
      <Loader2
        role="img"
        aria-label="运行中"
        className="h-3.5 w-3.5 shrink-0 animate-spin text-sky-500"
      />
    );
  }
  if (status === 'interrupted' || status === 'cancelled' || status === 'partial') {
    const label =
      status === 'interrupted' ? '运行中断' : status === 'cancelled' ? '已取消' : '部分成功';
    return (
      <AlertTriangle
        role="img"
        aria-label={label}
        className="h-3.5 w-3.5 shrink-0 text-amber-500"
      />
    );
  }
  return (
    <XCircle role="img" aria-label="运行失败" className="h-3.5 w-3.5 shrink-0 text-rose-500" />
  );
}

export function WorkflowRunsPanel({
  runs,
  loading = false,
  activeRun,
  onSelectRun,
  onSelectNode,
}: {
  runs: WorkflowRunRecord[];
  loading?: boolean;
  activeRun: WorkflowRunRecord | null;
  onSelectRun: (runId: string) => void;
  onSelectNode: (nodeId: string) => void;
}) {
  if (loading && runs.length === 0) {
    return (
      <SkeletonListRows
        rows={4}
        variant="card"
        withAvatar
        avatarClassName="h-5 w-5 rounded-full shrink-0"
        label="加载运行记录..."
      />
    );
  }

  if (runs.length === 0) {
    return <div className="py-10 text-center text-ink-muted">暂无运行记录</div>;
  }

  return (
    <div className="space-y-2.5">
      <ToggleButtonGroup ariaLabel="工作流运行记录" className="space-y-1.5">
        {runs.map((r) => (
          <ToggleButton
            key={r.id}
            pressed={activeRun?.id === r.id}
            onClick={() => onSelectRun(r.id)}
            className={`w-full text-left rounded-lg border px-2.5 py-2 transition-colors ${
              activeRun?.id === r.id
                ? 'border-ink-primary bg-surface-subtle sf-row-selected'
                : 'border-border-default hover:border-slate-300'
            }`}
          >
            <div className="flex items-center justify-between gap-1">
              <span className="inline-flex items-center gap-1 font-semibold">
                {renderRunStatusIcon(r.status)}
                {r.trigger_source}
              </span>
              <span className="font-mono tabular-nums text-[10px] text-ink-muted">
                {r.status === 'running' ? '运行中' : `${r.duration_ms}ms`}
              </span>
            </div>
            <div className="mt-0.5 text-[11px] text-ink-muted">{r.summary}</div>
            <div className="mt-0.5 font-mono tabular-nums text-[10px] text-ink-muted">
              {new Date(r.started_at).toLocaleString()}
            </div>
          </ToggleButton>
        ))}
      </ToggleButtonGroup>

      {activeRun && (
        <div className="pt-2 border-t border-border-default space-y-1.5">
          <div className="font-semibold text-slate-700 dark:text-zinc-200">逐节点执行明细</div>
          {activeRun.node_runs.map((nr, i) => (
            <button
              key={`${nr.node_id}-${i}`}
              type="button"
              onClick={() => onSelectNode(nr.node_id)}
              className="w-full text-left rounded-md border border-border-subtle bg-surface-subtle/50 p-2 hover:border-border-strong transition-colors"
            >
              <div className="flex items-center justify-between gap-2">
                <span className="font-medium text-slate-800 dark:text-zinc-100">{nr.label}</span>
                <span
                  className={`rounded px-1.5 py-0.5 font-mono tabular-nums text-[10px] ${
                    nr.status === 'success'
                      ? 'bg-surface-success text-ink-success'
                      : nr.status === 'failed'
                        ? 'bg-surface-danger text-ink-danger'
                        : 'bg-surface-subtle text-ink-muted'
                  }`}
                >
                  {nr.status} · {nr.duration_ms}ms
                </span>
              </div>
              <div className="mt-1 text-[11px] text-ink-muted break-all">{nr.summary}</div>
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
