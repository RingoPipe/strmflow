import { useEffect, useMemo, useState } from 'react';
import type { WorkflowDefinition, WorkflowNode } from '../../../types';
import { btnDangerCls, btnPrimaryCls, selectCls } from '../../UiPrimitives';
import {
  type ConnectionPort,
  getAvailableTargetNodes,
  getDefaultConnectionPort,
  getOutgoingEdges,
} from './inspectorHelpers';

export interface NodeConnectionsSectionProps {
  draft: WorkflowDefinition;
  selectedNode: WorkflowNode;
  onConnectNodes: (source: string, sourcePort: string, target: string) => void;
  onDeleteEdge: (id: string) => void;
}

export function NodeConnectionsSection({
  draft,
  selectedNode,
  onConnectNodes,
  onDeleteEdge,
}: NodeConnectionsSectionProps) {
  const [newConnPort, setNewConnPort] = useState<ConnectionPort>(() =>
    getDefaultConnectionPort(selectedNode.kind)
  );
  const [newConnTarget, setNewConnTarget] = useState<string>('');

  useEffect(() => {
    setNewConnTarget('');
    setNewConnPort(getDefaultConnectionPort(selectedNode.kind));
  }, [selectedNode.id, selectedNode.kind]);

  const selectedNodeOutgoingEdges = useMemo(
    () => getOutgoingEdges(draft.edges, selectedNode.id),
    [draft.edges, selectedNode.id]
  );

  const availableTargetNodes = useMemo(
    () => getAvailableTargetNodes(draft.nodes, draft.edges, selectedNode, newConnPort),
    [draft.nodes, draft.edges, selectedNode, newConnPort]
  );

  return (
    <div className="pt-2 border-t border-slate-200 dark:border-zinc-800 space-y-2">
      <div className="text-[11px] font-medium text-ink-muted">下游连线</div>
      {selectedNodeOutgoingEdges.length === 0 ? (
        <div className="text-[11px] text-ink-muted">暂无下游连线</div>
      ) : (
        <div className="space-y-1.5">
          {selectedNodeOutgoingEdges.map((edge) => {
            const targetNode = draft.nodes.find((n) => n.id === edge.target);
            const targetLabel = targetNode?.label || edge.target;
            return (
              <div
                key={edge.id}
                className="flex items-center justify-between gap-2 rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/80 dark:bg-zinc-950/60 px-2.5 py-1.5"
              >
                <div className="flex items-center gap-1.5 min-w-0">
                  {selectedNode.kind === 'condition' && (
                    <span
                      className={`shrink-0 rounded px-1.5 py-0.5 text-[10px] font-semibold ${
                        edge.source_port === 'true'
                          ? 'bg-emerald-50 text-emerald-700 dark:bg-emerald-950/60 dark:text-emerald-300'
                          : 'bg-amber-50 text-amber-700 dark:bg-amber-950/60 dark:text-amber-300'
                      }`}
                    >
                      {edge.source_port === 'true' ? 'True' : 'False'}
                    </span>
                  )}
                  <span className="truncate text-xs font-medium text-slate-700 dark:text-zinc-200">
                    {targetLabel}
                  </span>
                </div>
                <button
                  type="button"
                  aria-label={`删除到 ${targetLabel} 的连线`}
                  onClick={() => onDeleteEdge(edge.id)}
                  className={btnDangerCls}
                >
                  删除
                </button>
              </div>
            );
          })}
        </div>
      )}

      <div className="space-y-1.5">
        {selectedNode.kind === 'condition' && (
          <select
            aria-label="选择分支端口"
            value={newConnPort}
            onChange={(e) => {
              setNewConnPort(e.target.value as 'true' | 'false');
              setNewConnTarget('');
            }}
            className={`${selectCls} lg:h-8 text-xs`}
          >
            <option value="true">True 分支 (满足条件)</option>
            <option value="false">False 分支 (不满足条件)</option>
          </select>
        )}
        <div className="flex items-center gap-1.5">
          <select
            aria-label="选择目标节点"
            value={newConnTarget}
            onChange={(e) => setNewConnTarget(e.target.value)}
            className={`${selectCls} lg:h-8 text-xs flex-1 min-w-0`}
          >
            <option value="">选择目标节点...</option>
            {availableTargetNodes.map((n) => (
              <option key={n.id} value={n.id}>
                {n.label}
              </option>
            ))}
          </select>
          <button
            type="button"
            disabled={!newConnTarget}
            onClick={() => {
              if (!newConnTarget) return;
              const port = selectedNode.kind === 'condition' ? newConnPort : 'out';
              onConnectNodes(selectedNode.id, port, newConnTarget);
              setNewConnTarget('');
            }}
            className={`${btnPrimaryCls} lg:h-8 px-2.5 text-xs`}
          >
            添加连线
          </button>
        </div>
      </div>
    </div>
  );
}
