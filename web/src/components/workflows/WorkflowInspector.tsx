import { useEffect, useMemo, useState } from 'react';
import {
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  ChevronUp,
  Copy,
  RefreshCw,
  Trash2,
} from 'lucide-react';
import type {
  AppConfig,
  DriveRecord,
  SyncTask,
  WorkflowDefinition,
  WorkflowNode,
  WorkflowRunRecord,
} from '../../types';
import {
  btnDangerCls,
  btnGhostCls,
  btnPrimaryCls,
  inputCls,
  selectCls,
  textareaCls,
} from '../UiPrimitives';
import { getNodeMeta, isTriggerNode } from './canvas/nodeCatalog';
import { NodeKindConfigEditor } from './NodeKindConfigEditor';
import { WorkflowRunsPanel } from './WorkflowRunsPanel';

export function WorkflowInspector({
  draft,
  selectedNode,
  rightMode,
  runs,
  activeRun,
  config,
  drives,
  tasks,
  webhookUrl,
  visibleWebhookToken,
  rotatingToken,
  onSetRightMode,
  onRefreshRuns,
  onSelectRun,
  onSelectNode,
  onDescriptionChange,
  onCopyWebhook,
  onRotateWebhookToken,
  onUpdateSelectedNode,
  onUpdateSelectedNodeConfig,
  onConnectNodes,
  onDeleteNode,
  onDeleteEdge,
}: {
  draft: WorkflowDefinition;
  selectedNode: WorkflowNode | null;
  rightMode: 'inspector' | 'runs';
  runs: WorkflowRunRecord[];
  activeRun: WorkflowRunRecord | null;
  config: AppConfig;
  drives: DriveRecord[];
  tasks: SyncTask[];
  webhookUrl: string;
  visibleWebhookToken: string;
  rotatingToken: boolean;
  onSetRightMode: (mode: 'inspector' | 'runs') => void;
  onRefreshRuns: () => void;
  onSelectRun: (runId: string) => void;
  onSelectNode: (nodeId: string) => void;
  onDescriptionChange: (description: string) => void;
  onCopyWebhook: (message: string) => void;
  onRotateWebhookToken: () => void;
  onUpdateSelectedNode: (patch: Partial<WorkflowNode>, commitHistory?: boolean) => void;
  onUpdateSelectedNodeConfig: (patch: Record<string, unknown>) => void;
  onConnectNodes: (source: string, sourcePort: string, target: string) => void;
  onDeleteNode: (id: string) => void;
  onDeleteEdge: (id: string) => void;
}) {
  const [newConnPort, setNewConnPort] = useState<'out' | 'true' | 'false'>('out');
  const [newConnTarget, setNewConnTarget] = useState<string>('');

  useEffect(() => {
    setNewConnTarget('');
    setNewConnPort(selectedNode?.kind === 'condition' ? 'true' : 'out');
  }, [selectedNode?.id, selectedNode?.kind]);

  const selectedNodeOutgoingEdges = useMemo(() => {
    if (!selectedNode) return [];
    return draft.edges.filter((e) => e.source === selectedNode.id);
  }, [draft.edges, selectedNode]);

  const availableTargetNodes = useMemo(() => {
    if (!selectedNode) return [];
    const activePort = selectedNode.kind === 'condition' ? newConnPort : 'out';
    return draft.nodes.filter((n) => {
      if (n.id === selectedNode.id) return false;
      if (isTriggerNode(n.kind)) return false;
      const alreadyConnected = draft.edges.some(
        (e) => e.source === selectedNode.id && e.source_port === activePort && e.target === n.id
      );
      return !alreadyConnected;
    });
  }, [draft.nodes, draft.edges, selectedNode, newConnPort]);

  return (
    <div className="w-full xl:w-80 shrink-0 border-t xl:border-t-0 xl:border-l border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 flex flex-col overflow-hidden">
      <div className="px-3 py-2 border-b border-slate-200 dark:border-zinc-800 flex items-center justify-between text-xs">
        <div className="flex items-center gap-1">
          <button
            type="button"
            onClick={() => onSetRightMode('inspector')}
            className={`rounded px-2 py-1 font-medium ${
              rightMode === 'inspector'
                ? 'bg-blue-50 text-blue-600 dark:bg-blue-950/60 dark:text-blue-300'
                : 'text-ink-muted hover:bg-slate-100 dark:hover:bg-zinc-800'
            }`}
          >
            节点配置
          </button>
          <button
            type="button"
            onClick={() => {
              onSetRightMode('runs');
              onRefreshRuns();
            }}
            className={`rounded px-2 py-1 font-medium ${
              rightMode === 'runs'
                ? 'bg-blue-50 text-blue-600 dark:bg-blue-950/60 dark:text-blue-300'
                : 'text-ink-muted hover:bg-slate-100 dark:hover:bg-zinc-800'
            }`}
          >
            运行记录 ({runs.length})
          </button>
        </div>
        {rightMode === 'runs' && (
          <button
            type="button"
            onClick={onRefreshRuns}
            className="p-1 text-ink-muted hover:text-slate-600"
            title="刷新运行记录"
          >
            <RefreshCw className="h-3.5 w-3.5" />
          </button>
        )}
      </div>

      <div className="flex-1 overflow-y-auto p-3.5 space-y-3 text-xs">
        {rightMode === 'runs' ? (
          <WorkflowRunsPanel
            runs={runs}
            activeRun={activeRun}
            onSelectRun={onSelectRun}
            onSelectNode={onSelectNode}
          />
        ) : !selectedNode ? (
          <div className="space-y-3">
            <div className="text-ink-muted">
              点击画布上的任意节点即可编辑参数；也可在下方配置工作流说明与 Webhook 触发密钥。
            </div>
            <div>
              <label className="block text-[11px] font-medium text-ink-muted mb-1">
                工作流描述
              </label>
              <textarea
                rows={2}
                value={draft.description}
                onChange={(e) => onDescriptionChange(e.target.value)}
                placeholder="记录此工作流的用途..."
                className={`${textareaCls} py-1.5 text-xs`}
              />
            </div>
            <div>
              <label className="block text-[11px] font-medium text-ink-muted mb-1">
                外部 Webhook 触发地址 (POST)
              </label>
              <div className="flex gap-1">
                <input
                  readOnly
                  value={webhookUrl}
                  className={`${inputCls} font-mono text-[11px] bg-slate-50 dark:bg-zinc-950`}
                />
                {visibleWebhookToken && (
                  <button
                    type="button"
                    onClick={() => onCopyWebhook('已复制 Webhook 触发 URL')}
                    className={btnGhostCls}
                    title="复制 URL"
                  >
                    <Copy className="h-3.5 w-3.5" />
                  </button>
                )}
                <button
                  type="button"
                  disabled={rotatingToken}
                  onClick={onRotateWebhookToken}
                  className={btnGhostCls}
                  title="重置 Webhook 密钥"
                >
                  <RefreshCw className={`h-3.5 w-3.5 ${rotatingToken ? 'animate-spin' : ''}`} />
                </button>
              </div>
              <p className="mt-1 text-[10px] text-ink-muted">
                {visibleWebhookToken
                  ? '此密钥仅在创建或重置后展示一次，请及时复制保存。'
                  : '出于安全原因，已有密钥不回显；保存工作流时将自动保留现有密钥，如需获取新地址请点击右侧重置按钮。'}
              </p>
            </div>
          </div>
        ) : (
          <div className="space-y-3">
            <div className="flex items-center justify-between">
              <span
                className={`rounded px-2 py-0.5 text-[11px] font-medium ${getNodeMeta(selectedNode.kind).badgeCls}`}
              >
                {getNodeMeta(selectedNode.kind).label}
              </span>
              <span className="font-mono text-[10px] text-ink-muted">{selectedNode.id}</span>
            </div>

            <div>
              <label className="block text-[11px] font-medium text-ink-muted mb-1">
                节点显示名称
              </label>
              <input
                value={selectedNode.label}
                onChange={(e) => onUpdateSelectedNode({ label: e.target.value })}
                className={inputCls}
              />
            </div>

            {/* Node Position (X/Y inputs + directional nudge controls) */}
            <div>
              <label className="block text-[11px] font-medium text-ink-muted mb-1">节点位置</label>
              <div className="flex items-center gap-1.5">
                <div className="flex items-center gap-1 flex-1 min-w-0">
                  <span className="text-[11px] font-medium text-ink-muted shrink-0">X</span>
                  <input
                    type="number"
                    step={10}
                    aria-label="X 坐标"
                    value={selectedNode.x}
                    onChange={(e) => {
                      const val = Number(e.target.value);
                      if (!Number.isNaN(val)) {
                        onUpdateSelectedNode({ x: Math.round(val) }, true);
                      }
                    }}
                    className={`${inputCls} lg:h-8 !px-2 !text-xs font-mono [appearance:textfield] [&::-webkit-outer-spin-button]:appearance-none [&::-webkit-inner-spin-button]:appearance-none`}
                  />
                </div>
                <div className="flex items-center gap-1 flex-1 min-w-0">
                  <span className="text-[11px] font-medium text-ink-muted shrink-0">Y</span>
                  <input
                    type="number"
                    step={10}
                    aria-label="Y 坐标"
                    value={selectedNode.y}
                    onChange={(e) => {
                      const val = Number(e.target.value);
                      if (!Number.isNaN(val)) {
                        onUpdateSelectedNode({ y: Math.round(val) }, true);
                      }
                    }}
                    className={`${inputCls} lg:h-8 !px-2 !text-xs font-mono [appearance:textfield] [&::-webkit-outer-spin-button]:appearance-none [&::-webkit-inner-spin-button]:appearance-none`}
                  />
                </div>
                <div
                  className="flex items-center gap-0.5 shrink-0"
                  role="group"
                  aria-label="微调节点位置"
                >
                  <button
                    type="button"
                    title="上移节点"
                    aria-label="上移节点"
                    onClick={(e) =>
                      onUpdateSelectedNode({ y: selectedNode.y - (e.shiftKey ? 50 : 10) }, true)
                    }
                    className={`${btnGhostCls} lg:h-8 !px-1.5`}
                  >
                    <ChevronUp className="h-3.5 w-3.5" />
                  </button>
                  <button
                    type="button"
                    title="下移节点"
                    aria-label="下移节点"
                    onClick={(e) =>
                      onUpdateSelectedNode({ y: selectedNode.y + (e.shiftKey ? 50 : 10) }, true)
                    }
                    className={`${btnGhostCls} lg:h-8 !px-1.5`}
                  >
                    <ChevronDown className="h-3.5 w-3.5" />
                  </button>
                  <button
                    type="button"
                    title="左移节点"
                    aria-label="左移节点"
                    onClick={(e) =>
                      onUpdateSelectedNode({ x: selectedNode.x - (e.shiftKey ? 50 : 10) }, true)
                    }
                    className={`${btnGhostCls} lg:h-8 !px-1.5`}
                  >
                    <ChevronLeft className="h-3.5 w-3.5" />
                  </button>
                  <button
                    type="button"
                    title="右移节点"
                    aria-label="右移节点"
                    onClick={(e) =>
                      onUpdateSelectedNode({ x: selectedNode.x + (e.shiftKey ? 50 : 10) }, true)
                    }
                    className={`${btnGhostCls} lg:h-8 !px-1.5`}
                  >
                    <ChevronRight className="h-3.5 w-3.5" />
                  </button>
                </div>
              </div>
            </div>

            {/* Outgoing Connections */}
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

            {/* Kind-specific config editors */}
            <NodeKindConfigEditor
              selectedNode={selectedNode}
              config={config}
              drives={drives}
              tasks={tasks}
              webhookUrl={webhookUrl}
              visibleWebhookToken={visibleWebhookToken}
              rotatingToken={rotatingToken}
              onUpdateConfig={onUpdateSelectedNodeConfig}
              onCopyWebhook={() => onCopyWebhook('已复制触发地址')}
              onRotateWebhookToken={onRotateWebhookToken}
            />

            {!isTriggerNode(selectedNode.kind) && (
              <div className="pt-2 border-t border-slate-200 dark:border-zinc-800">
                <label className="block text-[11px] font-medium text-ink-muted mb-1">
                  节点出错时策略
                </label>
                <select
                  value={selectedNode.on_error || 'stop'}
                  onChange={(e) =>
                    onUpdateSelectedNode({ on_error: e.target.value as 'stop' | 'continue' })
                  }
                  className={selectCls}
                >
                  <option value="stop">中止下游分支（默认）</option>
                  <option value="continue">记录错误并继续执行下游</option>
                </select>
              </div>
            )}

            <div className="pt-3 border-t border-slate-200 dark:border-zinc-800">
              <button
                type="button"
                onClick={() => onDeleteNode(selectedNode.id)}
                className={`${btnDangerCls} w-full`}
              >
                <Trash2 className="h-3.5 w-3.5" />
                删除节点
              </button>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
