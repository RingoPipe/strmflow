import { CheckCircle2, XCircle } from 'lucide-react';
import type { WorkflowRunRecord } from '../../types';
import { SkeletonListRows } from '../UiPrimitives';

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
      <div className="space-y-1.5">
        {runs.map((r) => (
          <button
            key={r.id}
            type="button"
            onClick={() => onSelectRun(r.id)}
            className={`w-full text-left rounded-lg border px-2.5 py-2 transition-colors ${
              activeRun?.id === r.id
                ? 'border-blue-500 bg-blue-50/50 dark:bg-blue-950/30'
                : 'border-slate-200 dark:border-zinc-800 hover:border-slate-300'
            }`}
          >
            <div className="flex items-center justify-between gap-1">
              <span className="inline-flex items-center gap-1 font-semibold">
                {r.status === 'success' ? (
                  <CheckCircle2 className="h-3.5 w-3.5 text-emerald-500" />
                ) : (
                  <XCircle className="h-3.5 w-3.5 text-rose-500" />
                )}
                {r.trigger_source}
              </span>
              <span className="font-mono text-[10px] text-ink-muted">{r.duration_ms}ms</span>
            </div>
            <div className="mt-0.5 text-[11px] text-ink-muted">{r.summary}</div>
            <div className="mt-0.5 font-mono text-[10px] text-ink-muted">
              {new Date(r.started_at).toLocaleString()}
            </div>
          </button>
        ))}
      </div>

      {activeRun && (
        <div className="pt-2 border-t border-slate-200 dark:border-zinc-800 space-y-1.5">
          <div className="font-semibold text-slate-700 dark:text-zinc-200">逐节点执行明细</div>
          {activeRun.node_runs.map((nr, i) => (
            <button
              key={`${nr.node_id}-${i}`}
              type="button"
              onClick={() => onSelectNode(nr.node_id)}
              className="w-full text-left rounded-md border border-slate-200/80 dark:border-zinc-800 bg-slate-50/60 dark:bg-surface-canvas/60 p-2 hover:border-blue-400 transition-colors"
            >
              <div className="flex items-center justify-between gap-2">
                <span className="font-medium text-slate-800 dark:text-zinc-100">{nr.label}</span>
                <span
                  className={`rounded px-1.5 py-0.5 font-mono text-[10px] ${
                    nr.status === 'success'
                      ? 'bg-emerald-50 text-emerald-700 dark:bg-emerald-950/60 dark:text-emerald-300'
                      : nr.status === 'failed'
                        ? 'bg-rose-50 text-rose-700 dark:bg-rose-950/60 dark:text-rose-300'
                        : 'bg-slate-200/70 text-ink-muted dark:bg-zinc-800'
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
