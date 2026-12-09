import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Plus, Sparkles } from 'lucide-react';
import type {
  AppConfig,
  DriveRecord,
  SyncTask,
  WorkflowDefinition,
  WorkflowNode,
  WorkflowNodeRun,
  WorkflowRunRecord,
} from '../types';
import { api, isAbortError } from '../api';
import { WorkflowCanvas, getNodeMeta, isTriggerNode } from './WorkflowCanvas';
import { autoLayoutGraph } from '../utils/workflowHelpers';
import { btnPrimaryCls, btnSecondaryCls, useConfirm } from './UiPrimitives';
import { getErrorMessage } from '../utils/error';
import { copyToClipboard } from '../utils/clipboard';
import { buildStarterTemplate, uid } from './workflows/starterTemplates';
import { useWorkflowHistory } from './workflows/useWorkflowHistory';
import { WorkflowListSidebar } from './workflows/WorkflowListSidebar';
import { WorkflowEditorToolbar } from './workflows/WorkflowEditorToolbar';
import { WorkflowInspector } from './workflows/WorkflowInspector';

function isEditableElement(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  const tag = target.tagName;
  return tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || target.isContentEditable;
}

export function WorkflowsPanel({
  config,
  drives,
  tasks,
  onTriggerJobPoll,
  notify,
  onRegisterNavGuard,
}: {
  config: AppConfig;
  drives: DriveRecord[];
  tasks: SyncTask[];
  onTriggerJobPoll: () => void;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
  onRegisterNavGuard?: (guard: (() => Promise<boolean> | boolean) | null) => void;
}) {
  const [workflows, setWorkflows] = useState<WorkflowDefinition[]>([]);
  const [activeId, setActiveId] = useState<string>('');
  const {
    draft,
    dirty,
    canUndo,
    canRedo,
    reset: resetHistory,
    commit: commitHistory,
    updatePresent,
    markSaved,
    undo,
    redo,
  } = useWorkflowHistory();

  const [saving, setSaving] = useState(false);
  const [running, setRunning] = useState(false);
  const [rotatingToken, setRotatingToken] = useState(false);
  const [revealedTokens, setRevealedTokens] = useState<Record<string, string>>({});

  const confirmDialog = useConfirm();
  const [selectedNodeId, setSelectedNodeId] = useState<string | null>(null);
  const [selectedEdgeId, setSelectedEdgeId] = useState<string | null>(null);
  const [showTemplates, setShowTemplates] = useState(false);
  const [rightMode, setRightMode] = useState<'inspector' | 'runs'>('inspector');

  const [runs, setRuns] = useState<WorkflowRunRecord[]>([]);
  const [activeRunId, setActiveRunId] = useState<string>('');
  const runsAbortRef = useRef<AbortController | null>(null);
  const workflowsAbortRef = useRef<AbortController | null>(null);
  const dirtyRef = useRef(dirty);
  dirtyRef.current = dirty;

  // Register dirty-state tab navigation guard with App shell
  useEffect(() => {
    if (!onRegisterNavGuard) return;
    onRegisterNavGuard(async () => {
      if (!dirtyRef.current) return true;
      return confirmDialog({
        title: '离开工作流编排',
        message: '当前工作流有未保存修改，确认离开吗？',
        confirmLabel: '放弃修改并离开',
      });
    });
    return () => {
      onRegisterNavGuard(null);
    };
  }, [onRegisterNavGuard, confirmDialog]);

  // Warn before browser reload/close when draft has unsaved changes
  useEffect(() => {
    if (!dirty) return;
    const handleBeforeUnload = (e: BeforeUnloadEvent) => {
      e.preventDefault();
      e.returnValue = '';
    };
    window.addEventListener('beforeunload', handleBeforeUnload);
    return () => {
      window.removeEventListener('beforeunload', handleBeforeUnload);
    };
  }, [dirty]);

  // Global Ctrl/Cmd+Z and Ctrl/Cmd+Shift+Z shortcuts
  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
      if (isEditableElement(e.target)) return;
      const key = e.key.toLowerCase();
      if (key === 'z') {
        e.preventDefault();
        if (e.shiftKey) {
          redo();
        } else {
          undo();
        }
      } else if (key === 'y' && e.ctrlKey && !e.metaKey) {
        e.preventDefault();
        redo();
      }
    };
    window.addEventListener('keydown', handleKeyDown);
    return () => {
      window.removeEventListener('keydown', handleKeyDown);
    };
  }, [undo, redo]);

  // Clear selection if undo/redo removes the selected node or edge
  useEffect(() => {
    if (!draft) return;
    if (selectedNodeId && !draft.nodes.some((n) => n.id === selectedNodeId)) {
      setSelectedNodeId(null);
    }
    if (selectedEdgeId && !draft.edges.some((e) => e.id === selectedEdgeId)) {
      setSelectedEdgeId(null);
    }
  }, [draft, selectedNodeId, selectedEdgeId]);

  const driveNameById = useMemo(
    () => Object.fromEntries(drives.map((d) => [d.drive_id, d.drive_name])),
    [drives]
  );
  const taskNameById = useMemo(
    () => Object.fromEntries(tasks.map((t) => [t.id, t.name])),
    [tasks]
  );

  const loadRuns = useCallback(async (wfId: string) => {
    runsAbortRef.current?.abort();
    if (!wfId) {
      runsAbortRef.current = null;
      setRuns([]);
      return;
    }
    const ctrl = new AbortController();
    runsAbortRef.current = ctrl;
    try {
      const list = await api.listWorkflowRuns(wfId, { signal: ctrl.signal });
      if (runsAbortRef.current !== ctrl) return;
      setRuns(list);
      setActiveRunId(list[0]?.id || '');
    } catch (e: unknown) {
      if (isAbortError(e)) return;
      if (runsAbortRef.current === ctrl) {
        setRuns([]);
      }
    }
  }, []);

  const loadWorkflows = useCallback(
    async (preferId?: string) => {
      workflowsAbortRef.current?.abort();
      const ctrl = new AbortController();
      workflowsAbortRef.current = ctrl;
      try {
        const list = await api.listWorkflows({ signal: ctrl.signal });
        if (workflowsAbortRef.current !== ctrl) return;
        setWorkflows(list);
        const target = list.find((w) => w.id === (preferId || activeId)) || list[0] || null;
        if (target) {
          setActiveId(target.id);
          resetHistory(target);
          void loadRuns(target.id);
        } else {
          setActiveId('');
          resetHistory(null);
          setRuns([]);
        }
      } catch (e: unknown) {
        if (isAbortError(e)) return;
        notify('error', getErrorMessage(e));
      }
    },
    [activeId, loadRuns, notify, resetHistory]
  );

  useEffect(() => {
    void loadWorkflows();
    return () => {
      runsAbortRef.current?.abort();
      workflowsAbortRef.current?.abort();
    };
  }, []);

  const activeRun = useMemo(
    () => runs.find((r) => r.id === activeRunId) || runs[0] || null,
    [runs, activeRunId]
  );

  const nodeRunMap = useMemo(() => {
    const m: Record<string, WorkflowNodeRun> = {};
    if (activeRun) {
      for (const nr of activeRun.node_runs) m[nr.node_id] = nr;
    }
    return m;
  }, [activeRun]);

  const selectWorkflow = async (wf: WorkflowDefinition) => {
    if (
      dirty &&
      !(await confirmDialog({
        title: '切换工作流',
        message: '当前工作流有未保存修改，确认切换吗？',
        confirmLabel: '放弃修改并切换',
      }))
    ) {
      return;
    }
    setActiveId(wf.id);
    resetHistory(wf);
    setSelectedNodeId(null);
    setSelectedEdgeId(null);
    void loadRuns(wf.id);
  };

  const createNewWorkflow = async (template?: Partial<WorkflowDefinition>) => {
    const n1 = uid('n');
    const payload: Partial<WorkflowDefinition> = template || {
      name: `新工作流 ${workflows.length + 1}`,
      description: '',
      enabled: true,
      nodes: [
        {
          id: n1,
          kind: 'trigger_manual',
          label: '手动触发',
          x: 60,
          y: 120,
          config: {},
          on_error: 'stop',
        },
      ],
      edges: [],
    };
    try {
      const created = await api.createWorkflow({
        id: '',
        webhook_token: '',
        description: '',
        enabled: true,
        nodes: [],
        edges: [],
        ...payload,
      });
      setShowTemplates(false);
      if (created.webhook_token) {
        setRevealedTokens((prev) => ({ ...prev, [created.id]: created.webhook_token }));
        notify(
          'success',
          `已创建工作流「${created.name}」，Webhook 密钥仅展示一次，请及时复制保存`
        );
      } else {
        notify('success', `已创建工作流「${created.name}」`);
      }
      await loadWorkflows(created.id);
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    }
  };

  const saveDraft = async () => {
    if (!draft) return;
    setSaving(true);
    try {
      const saved = await api.updateWorkflow(draft.id, draft);
      markSaved(saved);
      setWorkflows((prev) => prev.map((w) => (w.id === saved.id ? saved : w)));
      notify('success', '工作流已保存');
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setSaving(false);
    }
  };

  const runCurrentWorkflow = async () => {
    if (!draft) return;
    if (dirty) {
      await saveDraft();
    }
    setRunning(true);
    setTimeout(onTriggerJobPoll, 250);
    try {
      const rec = await api.runWorkflow(draft.id);
      notify(
        rec.status === 'success' ? 'success' : 'info',
        `工作流「${draft.name}」运行完成：${rec.summary}`
      );
      await loadRuns(draft.id);
      setActiveRunId(rec.id);
      setRightMode('runs');
      const list = await api.listWorkflows();
      setWorkflows(list);
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setRunning(false);
      onTriggerJobPoll();
    }
  };

  const addNodeToDraft = useCallback(
    (kind: string) => {
      if (!draft) return;
      const meta = getNodeMeta(kind);
      const maxX = draft.nodes.length > 0 ? Math.max(...draft.nodes.map((n) => n.x)) : -200;
      const avgY =
        draft.nodes.length > 0
          ? Math.round(draft.nodes.reduce((s, n) => s + n.y, 0) / draft.nodes.length)
          : 120;
      const newNode: WorkflowNode = {
        id: uid('n'),
        kind: meta.kind,
        label: meta.label,
        x: Math.max(40, maxX + 260),
        y: Math.max(40, avgY),
        config: structuredClone(meta.defaultConfig),
        on_error: 'stop',
      };
      if ('drive_id' in newNode.config && !newNode.config.drive_id && drives[0]) {
        newNode.config.drive_id = drives[0].drive_id;
      }
      if ('task_id' in newNode.config && !newNode.config.task_id && tasks[0]) {
        newNode.config.task_id = tasks[0].id;
      }

      commitHistory((prev) => {
        const nextEdges = [...prev.edges];
        if (selectedNodeId && !kind.startsWith('trigger_')) {
          const src = prev.nodes.find((n) => n.id === selectedNodeId);
          if (src) {
            nextEdges.push({
              id: uid('e'),
              source: src.id,
              source_port: src.kind === 'condition' ? 'true' : 'out',
              target: newNode.id,
            });
          }
        }
        return {
          ...prev,
          nodes: [...prev.nodes, newNode],
          edges: nextEdges,
        };
      });
      setSelectedNodeId(newNode.id);
      setRightMode('inspector');
    },
    [draft, drives, tasks, selectedNodeId, commitHistory]
  );

  const updateSelectedNode = useCallback(
    (patch: Partial<WorkflowNode>, pushHistory = false) => {
      if (!selectedNodeId) return;
      const apply = pushHistory ? commitHistory : updatePresent;
      apply((prev) => ({
        ...prev,
        nodes: prev.nodes.map((n) => (n.id === selectedNodeId ? { ...n, ...patch } : n)),
      }));
    },
    [selectedNodeId, commitHistory, updatePresent]
  );

  const updateSelectedNodeConfig = useCallback(
    (patch: Record<string, any>) => {
      if (!selectedNodeId) return;
      updatePresent((prev) => ({
        ...prev,
        nodes: prev.nodes.map((n) =>
          n.id === selectedNodeId ? { ...n, config: { ...n.config, ...patch } } : n
        ),
      }));
    },
    [selectedNodeId, updatePresent]
  );

  const moveNode = useCallback(
    (id: string, x: number, y: number) => {
      commitHistory((prev) => {
        const cur = prev.nodes.find((n) => n.id === id);
        if (!cur || (cur.x === x && cur.y === y)) return prev;
        return {
          ...prev,
          nodes: prev.nodes.map((n) => (n.id === id ? { ...n, x, y } : n)),
        };
      });
    },
    [commitHistory]
  );

  const connectNodes = useCallback(
    (source: string, sourcePort: string, target: string) => {
      if (!source || !target || source === target) return;
      commitHistory((prev) => {
        const prevTarget = prev.nodes.find((n) => n.id === target);
        if (!prevTarget || isTriggerNode(prevTarget.kind)) return prev;
        const prevExists = prev.edges.some(
          (e) => e.source === source && e.source_port === sourcePort && e.target === target
        );
        if (prevExists) return prev;
        return {
          ...prev,
          edges: [...prev.edges, { id: uid('e'), source, source_port: sourcePort, target }],
        };
      });
    },
    [commitHistory]
  );

  const deleteNodeById = useCallback(
    (id: string) => {
      commitHistory((prev) => ({
        ...prev,
        nodes: prev.nodes.filter((n) => n.id !== id),
        edges: prev.edges.filter((e) => e.source !== id && e.target !== id),
      }));
      if (selectedNodeId === id) setSelectedNodeId(null);
    },
    [commitHistory, selectedNodeId]
  );

  const deleteEdgeById = useCallback(
    (id: string) => {
      commitHistory((prev) => ({
        ...prev,
        edges: prev.edges.filter((e) => e.id !== id),
      }));
      if (selectedEdgeId === id) setSelectedEdgeId(null);
    },
    [commitHistory, selectedEdgeId]
  );

  const handleAutoLayout = useCallback(() => {
    commitHistory((prev) => ({
      ...prev,
      nodes: autoLayoutGraph(prev.nodes, prev.edges),
    }));
  }, [commitHistory]);

  const rotateWebhookToken = async () => {
    if (!draft) return;
    if (
      !(await confirmDialog({
        title: '重置 Webhook 密钥',
        message: '重置 Webhook 密钥后，旧触发地址将立即失效，确认继续吗？',
        confirmLabel: '确认重置',
      }))
    ) {
      return;
    }
    setRotatingToken(true);
    try {
      const updated = await api.rotateWorkflowToken(draft.id);
      if (updated.webhook_token) {
        setRevealedTokens((prev) => ({ ...prev, [draft.id]: updated.webhook_token }));
      }
      notify('success', '已重置 Webhook 密钥，新密钥仅展示一次，请立即复制保存');
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setRotatingToken(false);
    }
  };

  const deleteCurrentWorkflow = async () => {
    if (!draft) return;
    if (
      !(await confirmDialog({
        title: '删除工作流',
        message: `确认删除工作流「${draft.name}」？`,
        confirmLabel: '确认删除',
      }))
    ) {
      return;
    }
    await api.deleteWorkflow(draft.id);
    notify('info', '已删除工作流');
    await loadWorkflows();
  };

  const selectedNode = draft?.nodes.find((n) => n.id === selectedNodeId) || null;
  const publicBase = (config.server.public_url || window.location.origin).replace(/\/+$/, '');
  const visibleWebhookToken = draft
    ? revealedTokens[draft.id] || draft.webhook_token || ''
    : '';
  const webhookUrl = draft
    ? visibleWebhookToken
      ? `${publicBase}/api/workflows/${draft.id}/trigger?token=${encodeURIComponent(visibleWebhookToken)}`
      : `${publicBase}/api/workflows/${draft.id}/trigger?token=<已隐藏，点击重置获取新密钥>`
    : '';

  return (
    <div className="flex flex-col lg:flex-row gap-4 h-[calc(100vh-116px)] min-h-[600px]">
      <WorkflowListSidebar
        workflows={workflows}
        activeId={activeId}
        showTemplates={showTemplates}
        drives={drives}
        tasks={tasks}
        onToggleTemplates={() => setShowTemplates((v) => !v)}
        onSelectWorkflow={selectWorkflow}
        onCreateWorkflow={createNewWorkflow}
      />

      {!draft ? (
        <div className="flex-1 flex flex-col items-center justify-center rounded-xl border border-dashed border-slate-300 dark:border-zinc-700 bg-white/60 dark:bg-zinc-900/60 p-8 text-center space-y-3">
          <div className="text-sm font-semibold text-slate-800 dark:text-zinc-200">
            可视化 DAG 工作流编排
          </div>
          <p className="max-w-md text-xs text-ink-muted">
            通过拖拽节点与连线，将定时任务、Webhook 回调、内部事件与全量拉树、树同步、重名整合、条件分支、并行刷缓存和通知自由串联。
          </p>
          <div className="flex flex-wrap items-center justify-center gap-2">
            <button
              type="button"
              onClick={() => createNewWorkflow(buildStarterTemplate('nightly_tree', drives, tasks))}
              className={btnPrimaryCls}
            >
              <Sparkles className="h-3.5 w-3.5" /> 创建「每晚拉树 + 树同步」模板
            </button>
            <button type="button" onClick={() => createNewWorkflow()} className={btnSecondaryCls}>
              <Plus className="h-3.5 w-3.5" /> 新建空白画布
            </button>
          </div>
        </div>
      ) : (
        <div className="flex-1 min-w-0 flex flex-col rounded-xl border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900">
          <WorkflowEditorToolbar
            draft={draft}
            dirty={dirty}
            saving={saving}
            running={running}
            canUndo={canUndo}
            canRedo={canRedo}
            onNameChange={(name) => updatePresent((prev) => ({ ...prev, name }))}
            onEnabledChange={(enabled) => updatePresent((prev) => ({ ...prev, enabled }))}
            onUndo={undo}
            onRedo={redo}
            onAddNode={addNodeToDraft}
            onSave={saveDraft}
            onRun={runCurrentWorkflow}
            onDeleteWorkflow={deleteCurrentWorkflow}
          />

          <div className="flex-1 min-h-0 flex flex-col xl:flex-row overflow-hidden rounded-b-xl">
            <div className="flex-1 min-h-[380px] relative">
              <WorkflowCanvas
                nodes={draft.nodes}
                edges={draft.edges}
                selectedNodeId={selectedNodeId}
                selectedEdgeId={selectedEdgeId}
                nodeRunMap={nodeRunMap}
                driveNameById={driveNameById}
                taskNameById={taskNameById}
                onSelectNode={(id) => {
                  setSelectedNodeId(id);
                  if (id) setRightMode('inspector');
                }}
                onSelectEdge={setSelectedEdgeId}
                onMoveNode={moveNode}
                onConnect={connectNodes}
                onDeleteNode={deleteNodeById}
                onDeleteEdge={deleteEdgeById}
                onAutoLayout={handleAutoLayout}
              />
            </div>

            <WorkflowInspector
              draft={draft}
              selectedNode={selectedNode}
              rightMode={rightMode}
              runs={runs}
              activeRun={activeRun}
              config={config}
              drives={drives}
              tasks={tasks}
              webhookUrl={webhookUrl}
              visibleWebhookToken={visibleWebhookToken}
              rotatingToken={rotatingToken}
              onSetRightMode={setRightMode}
              onRefreshRuns={() => void loadRuns(draft.id)}
              onSelectRun={setActiveRunId}
              onSelectNode={(id) => setSelectedNodeId(id)}
              onDescriptionChange={(description) =>
                updatePresent((prev) => ({ ...prev, description }))
              }
              onCopyWebhook={(msg) => {
                void copyToClipboard(webhookUrl).then((ok) => {
                  if (ok) {
                    notify('success', msg);
                  } else {
                    notify('error', '复制 Webhook 地址失败，请手动复制');
                  }
                });
              }}
              onRotateWebhookToken={rotateWebhookToken}
              onUpdateSelectedNode={updateSelectedNode}
              onUpdateSelectedNodeConfig={updateSelectedNodeConfig}
              onConnectNodes={connectNodes}
              onDeleteEdge={deleteEdgeById}
            />
          </div>
        </div>
      )}
    </div>
  );
}
