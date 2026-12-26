import type React from 'react';
import { X } from 'lucide-react';
import type { WorkflowNode, WorkflowNodeRun } from '../../../../types/workflows';
import { CanvasNodeRunBadge } from './CanvasNodeRunBadge';

interface CanvasNodeCardBodyProps {
  node: WorkflowNode;
  icon: React.ComponentType<{ className?: string; 'aria-hidden'?: boolean | 'true' | 'false' }>;
  badgeCls: string;
  configSummary: string;
  isSelected: boolean;
  run?: WorkflowNodeRun;
  onDeleteNode: (id: string) => void;
}

export function CanvasNodeCardBody({
  node,
  icon: Icon,
  badgeCls,
  configSummary,
  isSelected,
  run,
  onDeleteNode,
}: CanvasNodeCardBodyProps) {
  return (
    <div className="pointer-events-none relative z-10 h-full flex flex-col justify-between pl-3.5 pr-4 py-2.5">
      <div className="flex items-center justify-between gap-1.5">
        <div className="flex items-center gap-1.5 min-w-0">
          <span
            className={`inline-flex h-5 w-5 shrink-0 items-center justify-center rounded-md ${badgeCls}`}
          >
            <Icon className="h-3 w-3" aria-hidden="true" />
          </span>
          <span className="truncate text-xs font-semibold text-slate-900 dark:text-zinc-100">
            {node.label}
          </span>
        </div>
        <div className="relative h-6 w-6 shrink-0">
          <button
            type="button"
            title="删除节点"
            aria-label={`删除节点 ${node.label}`}
            onPointerDown={(e) => e.stopPropagation()}
            onClick={(e) => {
              e.stopPropagation();
              onDeleteNode(node.id);
            }}
            style={{
              width: 'var(--port-hit-size)',
              height: 'var(--port-hit-size)',
            }}
            className={`pointer-events-auto ${
              isSelected ? 'opacity-100' : 'opacity-100 lg:opacity-0 lg:group-hover:opacity-100'
            } group-focus-within:opacity-100 focus:opacity-100 absolute right-0 top-1/2 -translate-y-1/2 h-6 w-6 min-h-6 min-w-6 inline-flex items-center justify-end pr-1.5 rounded text-ink-muted hover:bg-surface-danger hover:text-ink-danger focus-visible:outline-focus-ring-danger transition-opacity`}
          >
            <X className="h-3 w-3 shrink-0" aria-hidden="true" />
          </button>
        </div>
      </div>

      <div className="flex items-center justify-between gap-2">
        <span className="truncate text-[11px] text-ink-muted">{configSummary}</span>
        {run && <CanvasNodeRunBadge run={run} />}
      </div>
    </div>
  );
}
