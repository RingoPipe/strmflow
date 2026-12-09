import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  CheckCircle2,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  ChevronUp,
  Copy,
  History,
  Play,
  Plus,
  RefreshCw,
  Save,
  Sparkles,
  Trash2,
  XCircle,
} from 'lucide-react';
import type {
  AppConfig,
  DriveRecord,
  SyncTask,
  WorkflowDefinition,
  WorkflowEdge,
  WorkflowNode,
  WorkflowNodeRun,
  WorkflowRunRecord,
} from '../types';
import { api, isAbortError } from '../api';
import {
  NODE_H,
  NODE_W,
  WORKFLOW_NODE_CATALOG,
  WorkflowCanvas,
  getNodeMeta,
  isTriggerNode,
} from './WorkflowCanvas';
import {
  PopoverMenu,
  Switch,
  btnDangerCls,
  btnGhostCls,
  btnPrimaryCls,
  btnSecondaryCls,
  inputCls,
  selectCls,
} from './UiPrimitives';

function uid(prefix: string): string {
  return `${prefix}_${Math.random().toString(36).slice(2, 9)}`;
}

function autoLayoutGraph(nodes: WorkflowNode[], edges: WorkflowEdge[]): WorkflowNode[] {
  if (nodes.length === 0) return nodes;
  const inDeg: Record<string, number> = {};
  const adj: Record<string, string[]> = {};
  for (const n of nodes) {
    inDeg[n.id] = 0;
    adj[n.id] = [];
  }
  for (const e of edges) {
    if (adj[e.source] && inDeg[e.target] !== undefined) {
      adj[e.source].push(e.target);
      inDeg[e.target]++;
    }
  }
  const layer: Record<string, number> = {};
  const q: string[] = nodes.filter((n) => inDeg[n.id] === 0).map((n) => n.id);
  for (const id of q) layer[id] = 0;
  let head = 0;
  while (head < q.length) {
    const u = q[head++];
    for (const v of adj[u] || []) {
      layer[v] = Math.max(layer[v] ?? 0, (layer[u] ?? 0) + 1);
      inDeg[v]--;
      if (inDeg[v] <= 0) q.push(v);
    }
  }
  const buckets: Record<number, WorkflowNode[]> = {};
  for (const n of nodes) {
    const l = layer[n.id] ?? 0;
    if (!buckets[l]) buckets[l] = [];
    buckets[l].push(n);
  }
  const pos: Record<string, { x: number; y: number }> = {};
  for (const [lStr, group] of Object.entries(buckets)) {
    const l = Number(lStr);
    group.forEach((n, idx) => {
      pos[n.id] = {
        x: 40 + l * (NODE_W + 84),
        y: 50 + idx * (NODE_H + 46),
      };
    });
  }
  return nodes.map((n) => (pos[n.id] ? { ...n, x: pos[n.id].x, y: pos[n.id].y } : n));
}

function buildStarterTemplate(
  tplKey: 'nightly_tree' | 'webhook_dedupe' | 'push_chain',
  drives: DriveRecord[],
  tasks: SyncTask[]
): Partial<WorkflowDefinition> {
  const driveId = drives[0]?.drive_id || '';
  const taskId = tasks[0]?.id || '';
  if (tplKey === 'nightly_tree') {
    const n1 = uid('n'),
      n2 = uid('n'),
      n3 = uid('n'),
      n4 = uid('n'),
      n5 = uid('n');
    return {
      name: '每晚定时全量拉树 + 树同步 + 变更通知',
      description: '每天凌晨 03:00 拉取最新目录树，按目录树同步任务，若有变更则推送通知',
      enabled: false,
      nodes: [
        { id: n1, kind: 'trigger_cron', label: '每晚 03:00 定时', x: 40, y: 120, config: { cron: '0 3 * * *' }, on_error: 'stop' },
        { id: n2, kind: 'drive_pull_tree', label: '全量拉取目录树', x: 340, y: 120, config: { drive_id: driveId }, on_error: 'stop' },
        { id: n3, kind: 'task_sync', label: '按目录树同步', x: 640, y: 120, config: { task_id: taskId, mode: 'full_tree', dry_run: false }, on_error: 'stop' },
        { id: n4, kind: 'condition', label: '检查是否有变更', x: 940, y: 120, config: { rule: 'prev_has_changes', threshold: 1 }, on_error: 'stop' },
        { id: n5, kind: 'notify_message', label: '推送同步报告', x: 1240, y: 60, config: { title: '每晚同步完成：{{workflow_name}}', body: '{{summary}}' }, on_error: 'continue' },
      ],
      edges: [
        { id: uid('e'), source: n1, source_port: 'out', target: n2 },
        { id: uid('e'), source: n2, source_port: 'out', target: n3 },
        { id: uid('e'), source: n3, source_port: 'out', target: n4 },
        { id: uid('e'), source: n4, source_port: 'true', target: n5 },
      ],
    };
  }
  if (tplKey === 'webhook_dedupe') {
    const n1 = uid('n'),
      n2 = uid('n'),
      n3 = uid('n'),
      n4 = uid('n');
    return {
      name: 'Webhook 触发重名体检与通知',
      description: '外部接口触发一键整合预览（Dry-Run），若发现重名或空项自动推送告警',
      enabled: true,
      nodes: [
        { id: n1, kind: 'trigger_webhook', label: '外部接口触发', x: 40, y: 110, config: {}, on_error: 'stop' },
        {
          id: n2,
          kind: 'drive_dedupe',
          label: '重名与空项预览',
          x: 340,
          y: 110,
          config: {
            drive_id: driveId,
            dry_run: true,
            path_prefix: '',
            merge_duplicate_dirs: true,
            dedupe_identical_files: true,
            size_mismatch_policy: 'keep_largest',
            clean_zero_byte_files: true,
            clean_empty_dirs: true,
          },
          on_error: 'stop',
        },
        { id: n3, kind: 'condition', label: '存在重名/空项？', x: 640, y: 110, config: { rule: 'prev_dedupe_found', threshold: 1 }, on_error: 'stop' },
        { id: n4, kind: 'notify_message', label: '发送体检提醒', x: 940, y: 60, config: { title: '网盘重名体检提醒', body: '{{summary}}' }, on_error: 'continue' },
      ],
      edges: [
        { id: uid('e'), source: n1, source_port: 'out', target: n2 },
        { id: uid('e'), source: n2, source_port: 'out', target: n3 },
        { id: uid('e'), source: n3, source_port: 'true', target: n4 },
      ],
    };
  }
  const n1 = uid('n'),
    n2 = uid('n'),
    n3 = uid('n'),
    n4 = uid('n'),
    n5 = uid('n');
  return {
    name: 'Push 变更后并行刷新与通知',
    description: '收到网盘 Push 增量完成后延迟 3 秒，并行执行 Rclone 刷新与消息通知再汇合',
    enabled: false,
    nodes: [
      { id: n1, kind: 'trigger_event', label: 'Push 变更完成', x: 40, y: 120, config: { event_type: 'drive_push_completed', drive_id: driveId, task_id: '' }, on_error: 'stop' },
      { id: n2, kind: 'delay', label: '等待挂载稳定 3s', x: 330, y: 120, config: { seconds: 3 }, on_error: 'stop' },
      { id: n3, kind: 'rclone_refresh', label: '刷新 Rclone 缓存', x: 620, y: 50, config: { path: '' }, on_error: 'continue' },
      { id: n4, kind: 'notify_message', label: '发送完成通知', x: 620, y: 190, config: { title: 'Push 联动作业完成', body: '{{summary}}' }, on_error: 'continue' },
      { id: n5, kind: 'merge', label: '分支汇合', x: 920, y: 120, config: {}, on_error: 'stop' },
    ],
    edges: [
      { id: uid('e'), source: n1, source_port: 'out', target: n2 },
      { id: uid('e'), source: n2, source_port: 'out', target: n3 },
      { id: uid('e'), source: n2, source_port: 'out', target: n4 },
      { id: uid('e'), source: n3, source_port: 'out', target: n5 },
      { id: uid('e'), source: n4, source_port: 'out', target: n5 },
    ],
  };
}

export function WorkflowsPanel({
  config,
  drives,
  tasks,
  onTriggerJobPoll,
  notify,
}: {
  config: AppConfig;
  drives: DriveRecord[];
  tasks: SyncTask[];
  onTriggerJobPoll: () => void;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  const [workflows, setWorkflows] = useState<WorkflowDefinition[]>([]);
  const [activeId, setActiveId] = useState<string>('');
  const [draft, setDraft] = useState<WorkflowDefinition | null>(null);
  const [dirty, setDirty] = useState(false);
  const [saving, setSaving] = useState(false);
  const [running, setRunning] = useState(false);
  const [rotatingToken, setRotatingToken] = useState(false);
  const [revealedTokens, setRevealedTokens] = useState<Record<string, string>>({});

  const [selectedNodeId, setSelectedNodeId] = useState<string | null>(null);
  const [selectedEdgeId, setSelectedEdgeId] = useState<string | null>(null);
  const [newConnPort, setNewConnPort] = useState<'out' | 'true' | 'false'>('out');
  const [newConnTarget, setNewConnTarget] = useState<string>('');
  const [addNodeAnchor, setAddNodeAnchor] = useState<{ top: number; left: number } | null>(null);
  const addNodeBtnRef = useRef<HTMLButtonElement | null>(null);
  const [showTemplates, setShowTemplates] = useState(false);
  const [rightMode, setRightMode] = useState<'inspector' | 'runs'>('inspector');

  const [runs, setRuns] = useState<WorkflowRunRecord[]>([]);
  const [activeRunId, setActiveRunId] = useState<string>('');
  const runsAbortRef = useRef<AbortController | null>(null);
  const workflowsAbortRef = useRef<AbortController | null>(null);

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
        const target =
          list.find((w) => w.id === (preferId || activeId)) || list[0] || null;
        if (target) {
          setActiveId(target.id);
          setDraft(structuredClone(target));
          setDirty(false);
          void loadRuns(target.id);
        } else {
          setActiveId('');
          setDraft(null);
          setRuns([]);
        }
      } catch (e: any) {
        if (isAbortError(e)) return;
        notify('error', e.message);
      }
    },
    [activeId, loadRuns, notify]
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

  const selectWorkflow = (wf: WorkflowDefinition) => {
    if (dirty && !confirm('当前工作流有未保存修改，确认切换吗？')) return;
    setActiveId(wf.id);
    setDraft(structuredClone(wf));
    setDirty(false);
    setSelectedNodeId(null);
    setSelectedEdgeId(null);
    loadRuns(wf.id);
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
    } catch (e: any) {
      notify('error', e.message);
    }
  };

  const saveDraft = async () => {
    if (!draft) return;
    setSaving(true);
    try {
      const saved = await api.updateWorkflow(draft.id, draft);
      setDraft(structuredClone(saved));
      setWorkflows((prev) => prev.map((w) => (w.id === saved.id ? saved : w)));
      setDirty(false);
      notify('success', '工作流已保存');
    } catch (e: any) {
      notify('error', e.message);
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
    } catch (e: any) {
      notify('error', e.message);
    } finally {
      setRunning(false);
      onTriggerJobPoll();
    }
  };

  const addNodeToDraft = (kind: string) => {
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
    // Auto-fill first drive or task if applicable
    if ('drive_id' in newNode.config && !newNode.config.drive_id && drives[0]) {
      newNode.config.drive_id = drives[0].drive_id;
    }
    if ('task_id' in newNode.config && !newNode.config.task_id && tasks[0]) {
      newNode.config.task_id = tasks[0].id;
    }

    const nextEdges = [...draft.edges];
    if (selectedNodeId && !kind.startsWith('trigger_')) {
      const src = draft.nodes.find((n) => n.id === selectedNodeId);
      if (src) {
        nextEdges.push({
          id: uid('e'),
          source: src.id,
          source_port: src.kind === 'condition' ? 'true' : 'out',
          target: newNode.id,
        });
      }
    }

    setDraft({
      ...draft,
      nodes: [...draft.nodes, newNode],
      edges: nextEdges,
    });
    setSelectedNodeId(newNode.id);
    setRightMode('inspector');
    setAddNodeAnchor(null);
    setDirty(true);
  };

  const updateSelectedNode = (patch: Partial<WorkflowNode>) => {
    if (!draft || !selectedNodeId) return;
    setDraft({
      ...draft,
      nodes: draft.nodes.map((n) => (n.id === selectedNodeId ? { ...n, ...patch } : n)),
    });
    setDirty(true);
  };

  const updateSelectedNodeConfig = (patch: Record<string, any>) => {
    if (!draft || !selectedNodeId) return;
    setDraft({
      ...draft,
      nodes: draft.nodes.map((n) =>
        n.id === selectedNodeId ? { ...n, config: { ...n.config, ...patch } } : n
      ),
    });
    setDirty(true);
  };

  const selectedNode = draft?.nodes.find((n) => n.id === selectedNodeId) || null;

  useEffect(() => {
    setNewConnTarget('');
    setNewConnPort(selectedNode?.kind === 'condition' ? 'true' : 'out');
  }, [selectedNodeId, selectedNode?.kind]);

  const connectNodes = useCallback(
    (source: string, sourcePort: string, target: string) => {
      if (!draft || !source || !target || source === target) return;
      const targetNode = draft.nodes.find((n) => n.id === target);
      if (!targetNode || isTriggerNode(targetNode.kind)) return;
      const exists = draft.edges.some(
        (e) => e.source === source && e.source_port === sourcePort && e.target === target
      );
      if (exists) return;
      setDraft((prev) => {
        if (!prev) return null;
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
      setDirty(true);
    },
    [draft]
  );

  const deleteEdgeById = useCallback(
    (id: string) => {
      setDraft((prev) =>
        prev ? { ...prev, edges: prev.edges.filter((e) => e.id !== id) } : null
      );
      if (selectedEdgeId === id) setSelectedEdgeId(null);
      setDirty(true);
    },
    [selectedEdgeId]
  );

  const selectedNodeOutgoingEdges = useMemo(() => {
    if (!draft || !selectedNode) return [];
    return draft.edges.filter((e) => e.source === selectedNode.id);
  }, [draft, selectedNode]);

  const availableTargetNodes = useMemo(() => {
    if (!draft || !selectedNode) return [];
    const activePort = selectedNode.kind === 'condition' ? newConnPort : 'out';
    return draft.nodes.filter((n) => {
      if (n.id === selectedNode.id) return false;
      if (isTriggerNode(n.kind)) return false;
      const alreadyConnected = draft.edges.some(
        (e) => e.source === selectedNode.id && e.source_port === activePort && e.target === n.id
      );
      return !alreadyConnected;
    });
  }, [draft, selectedNode, newConnPort]);

  const rotateWebhookToken = async () => {
    if (!draft) return;
    if (!confirm('重置 Webhook 密钥后，旧触发地址将立即失效，确认继续吗？')) return;
    setRotatingToken(true);
    try {
      const updated = await api.rotateWorkflowToken(draft.id);
      if (updated.webhook_token) {
        setRevealedTokens((prev) => ({ ...prev, [draft.id]: updated.webhook_token }));
      }
      notify('success', '已重置 Webhook 密钥，新密钥仅展示一次，请立即复制保存');
    } catch (e: any) {
      notify('error', e.message);
    } finally {
      setRotatingToken(false);
    }
  };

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
      {/* Left Sidebar: Workflow List */}
      <div className="w-full lg:w-64 shrink-0 flex flex-col rounded-xl border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 overflow-hidden">
        <div className="p-3 border-b border-slate-200 dark:border-zinc-800 flex items-center justify-between gap-2">
          <span className="text-xs font-semibold text-slate-900 dark:text-zinc-100">
            工作流列表 ({workflows.length})
          </span>
          <div className="flex items-center gap-1">
            <button
              type="button"
              title="从模板创建"
              onClick={() => setShowTemplates((v) => !v)}
              className="inline-flex items-center gap-1 rounded-md border border-slate-200 dark:border-zinc-700 px-2 py-1 text-[11px] text-slate-600 dark:text-zinc-300 hover:bg-slate-100 dark:hover:bg-zinc-800"
            >
              <Sparkles className="h-3 w-3 text-blue-600" /> 模板
            </button>
            <button
              type="button"
              title="新建空白工作流"
              onClick={() => createNewWorkflow()}
              className="inline-flex items-center justify-center rounded-md bg-blue-600 p-1 text-white hover:bg-blue-700"
            >
              <Plus className="h-3.5 w-3.5" />
            </button>
          </div>
        </div>

        {showTemplates && (
          <div className="p-2.5 border-b border-slate-200 dark:border-zinc-800 bg-blue-50/50 dark:bg-blue-950/20 space-y-1.5 text-xs">
            <div className="text-[11px] font-medium text-blue-700 dark:text-blue-300">
              一键导入内置模板：
            </div>
            <button
              type="button"
              onClick={() => createNewWorkflow(buildStarterTemplate('nightly_tree', drives, tasks))}
              className="w-full text-left rounded-md border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2.5 py-1.5 hover:border-blue-400"
            >
              <div className="font-medium">每晚定时拉树 → 树同步 → 通知</div>
              <div className="text-[10px] text-slate-400">Cron 03:00 + 条件分支判断变更</div>
            </button>
            <button
              type="button"
              onClick={() => createNewWorkflow(buildStarterTemplate('webhook_dedupe', drives, tasks))}
              className="w-full text-left rounded-md border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2.5 py-1.5 hover:border-blue-400"
            >
              <div className="font-medium">Webhook 触发重名体检</div>
              <div className="text-[10px] text-slate-400">接口触发 + 整合预览 + 告警通知</div>
            </button>
            <button
              type="button"
              onClick={() => createNewWorkflow(buildStarterTemplate('push_chain', drives, tasks))}
              className="w-full text-left rounded-md border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2.5 py-1.5 hover:border-blue-400"
            >
              <div className="font-medium">Push 后并行刷缓存 + 通知</div>
              <div className="text-[10px] text-slate-400">内部事件 + 延时 + 并行分支 + 汇合</div>
            </button>
          </div>
        )}

        <div className="flex-1 overflow-y-auto p-2 space-y-1">
          {workflows.length === 0 ? (
            <div className="py-10 px-3 text-center text-xs text-slate-400 space-y-2">
              <div>还没有工作流</div>
              <button
                type="button"
                onClick={() => createNewWorkflow(buildStarterTemplate('nightly_tree', drives, tasks))}
                className={btnSecondaryCls}
              >
                <Sparkles className="h-3.5 w-3.5" /> 导入示例模板
              </button>
            </div>
          ) : (
            workflows.map((w) => {
              const active = w.id === activeId;
              return (
                <button
                  key={w.id}
                  type="button"
                  aria-pressed={active}
                  onClick={() => selectWorkflow(w)}
                  className={`w-full text-left rounded-lg border px-2.5 py-2 cursor-pointer transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/50 ${
                    active
                      ? 'border-blue-500 bg-blue-50/70 dark:bg-blue-950/40'
                      : 'border-transparent hover:bg-slate-50 dark:hover:bg-zinc-800/70'
                  }`}
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="truncate text-xs font-semibold text-slate-900 dark:text-zinc-100">
                      {w.name}
                    </span>
                    <span
                      className={`h-2 w-2 rounded-full shrink-0 ${
                        w.enabled ? 'bg-emerald-500' : 'bg-slate-300 dark:bg-zinc-600'
                      }`}
                    />
                  </div>
                  <div className="mt-1 flex items-center justify-between text-[10px] text-slate-400">
                    <span>{w.nodes.length} 节点 · {w.edges.length} 连线</span>
                    <span className="truncate max-w-[110px]">{w.last_status || '未运行'}</span>
                  </div>
                </button>
              );
            })
          )}
        </div>
      </div>

      {/* Main Canvas + Inspector */}
      {!draft ? (
        <div className="flex-1 flex flex-col items-center justify-center rounded-xl border border-dashed border-slate-300 dark:border-zinc-700 bg-white/60 dark:bg-zinc-900/60 p-8 text-center space-y-3">
          <div className="text-sm font-semibold text-slate-800 dark:text-zinc-200">
            可视化 DAG 工作流编排
          </div>
          <p className="max-w-md text-xs text-slate-500">
            通过拖拽节点与连线，将定时任务、Webhook 回调、内部事件与全量拉树、树同步、重名整合、条件分支、并行刷缓存和通知自由串联。
          </p>
          <div className="flex items-center gap-2">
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
        <div className="flex-1 min-w-0 flex flex-col rounded-xl border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 overflow-hidden">
          {/* Top Canvas Toolbar */}
          <div className="shrink-0 px-3.5 py-2.5 border-b border-slate-200 dark:border-zinc-800 flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2.5 min-w-0">
              <input
                value={draft.name}
                onChange={(e) => {
                  setDraft({ ...draft, name: e.target.value });
                  setDirty(true);
                }}
                className="h-8 w-56 rounded-md border border-slate-200 dark:border-zinc-700 bg-slate-50 dark:bg-zinc-800 px-2.5 text-xs font-semibold text-slate-900 dark:text-zinc-100 focus:border-blue-500 focus:outline-none"
              />
              <Switch
                checked={draft.enabled}
                onChange={(v) => {
                  setDraft({ ...draft, enabled: v });
                  setDirty(true);
                }}
                label={draft.enabled ? '已启用' : '已停用'}
              />
              {dirty && (
                <span className="rounded bg-amber-50 dark:bg-amber-950/60 px-1.5 py-0.5 text-[11px] text-amber-700 dark:text-amber-300">
                  未保存
                </span>
              )}
            </div>

            <div className="flex flex-wrap items-center gap-1.5">
              {/* Add Node Popover (Portal fixed z-80 to prevent overflow clipping) */}
              <button
                ref={addNodeBtnRef}
                type="button"
                aria-haspopup="menu"
                aria-expanded={Boolean(addNodeAnchor)}
                onClick={(e) => {
                  if (addNodeAnchor) {
                    setAddNodeAnchor(null);
                    return;
                  }
                  const rect = e.currentTarget.getBoundingClientRect();
                  const menuW = 320;
                  const left = Math.max(8, Math.min(window.innerWidth - menuW - 8, rect.right - menuW));
                  const top = Math.min(window.innerHeight - 360, rect.bottom + 6);
                  setAddNodeAnchor({ top, left });
                }}
                className={btnSecondaryCls}
              >
                <Plus className="h-3.5 w-3.5" aria-hidden="true" /> 添加节点
              </button>
              <PopoverMenu
                open={Boolean(addNodeAnchor)}
                onClose={() => setAddNodeAnchor(null)}
                top={addNodeAnchor?.top ?? 0}
                left={addNodeAnchor?.left ?? 0}
                triggerRef={addNodeBtnRef}
                ariaLabel="添加工作流节点"
                className="w-80 max-h-[70vh] overflow-y-auto rounded-xl border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 p-2.5 shadow-2xl space-y-2.5"
              >
                {(['trigger', 'control', 'core', 'ext'] as const).map((cat) => {
                  const items = WORKFLOW_NODE_CATALOG.filter((m) => m.category === cat);
                  return (
                    <div key={cat}>
                      <div className="px-1.5 mb-1 text-[10px] font-semibold uppercase tracking-wider text-slate-400">
                        {items[0]?.categoryLabel}
                      </div>
                      <div className="grid grid-cols-2 gap-1">
                        {items.map((m) => {
                          const Icon = m.icon;
                          return (
                            <button
                              key={m.kind}
                              type="button"
                              role="menuitem"
                              onClick={() => addNodeToDraft(m.kind)}
                              className="flex items-center gap-1.5 rounded-lg border border-slate-200/80 dark:border-zinc-800 px-2 py-1.5 text-left text-xs hover:border-blue-400 hover:bg-blue-50/40 dark:hover:bg-blue-950/30 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/50"
                            >
                              <span className={`inline-flex h-5 w-5 shrink-0 items-center justify-center rounded ${m.badgeCls}`}>
                                <Icon className="h-3 w-3" aria-hidden="true" />
                              </span>
                              <span className="truncate text-[11px] font-medium text-slate-800 dark:text-zinc-200">
                                {m.label}
                              </span>
                            </button>
                          );
                        })}
                      </div>
                    </div>
                  );
                })}
              </PopoverMenu>

              <button
                type="button"
                onClick={() => setRightMode(rightMode === 'runs' ? 'inspector' : 'runs')}
                className={btnSecondaryCls}
              >
                <History className="h-3.5 w-3.5" /> 运行记录 ({runs.length})
              </button>

              <button
                type="button"
                disabled={saving}
                onClick={saveDraft}
                className={btnSecondaryCls}
              >
                <Save className="h-3.5 w-3.5" /> {saving ? '保存中...' : '保存'}
              </button>

              <button
                type="button"
                disabled={running}
                onClick={runCurrentWorkflow}
                className={btnPrimaryCls}
              >
                <Play className="h-3.5 w-3.5" /> {running ? '运行中...' : '立即运行'}
              </button>

              <button
                type="button"
                title="删除此工作流"
                onClick={async () => {
                  if (!confirm(`确认删除工作流「${draft.name}」？`)) return;
                  await api.deleteWorkflow(draft.id);
                  notify('info', '已删除工作流');
                  await loadWorkflows();
                }}
                className={btnDangerCls}
              >
                <Trash2 className="h-3.5 w-3.5" />
              </button>
            </div>
          </div>

          {/* Canvas + Right Side Panel */}
          <div className="flex-1 min-h-0 flex flex-col xl:flex-row">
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
                onMoveNode={(id, x, y) => {
                  setDraft((prev) =>
                    prev
                      ? {
                          ...prev,
                          nodes: prev.nodes.map((n) => (n.id === id ? { ...n, x, y } : n)),
                        }
                      : null
                  );
                  setDirty(true);
                }}
                onConnect={connectNodes}
                onDeleteNode={(id) => {
                  setDraft((prev) =>
                    prev
                      ? {
                          ...prev,
                          nodes: prev.nodes.filter((n) => n.id !== id),
                          edges: prev.edges.filter((e) => e.source !== id && e.target !== id),
                        }
                      : null
                  );
                  if (selectedNodeId === id) setSelectedNodeId(null);
                  setDirty(true);
                }}
                onDeleteEdge={deleteEdgeById}
                onAutoLayout={() => {
                  setDraft((prev) =>
                    prev ? { ...prev, nodes: autoLayoutGraph(prev.nodes, prev.edges) } : null
                  );
                  setDirty(true);
                }}
              />
            </div>

            {/* Right Inspector / Run History Panel */}
            <div className="w-full xl:w-80 shrink-0 border-t xl:border-t-0 xl:border-l border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 flex flex-col overflow-hidden">
              <div className="px-3 py-2 border-b border-slate-200 dark:border-zinc-800 flex items-center justify-between text-xs">
                <div className="flex items-center gap-1">
                  <button
                    type="button"
                    onClick={() => setRightMode('inspector')}
                    className={`rounded px-2 py-1 font-medium ${
                      rightMode === 'inspector'
                        ? 'bg-blue-50 text-blue-600 dark:bg-blue-950/60 dark:text-blue-300'
                        : 'text-slate-500 hover:bg-slate-100 dark:hover:bg-zinc-800'
                    }`}
                  >
                    节点配置
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      setRightMode('runs');
                      loadRuns(draft.id);
                    }}
                    className={`rounded px-2 py-1 font-medium ${
                      rightMode === 'runs'
                        ? 'bg-blue-50 text-blue-600 dark:bg-blue-950/60 dark:text-blue-300'
                        : 'text-slate-500 hover:bg-slate-100 dark:hover:bg-zinc-800'
                    }`}
                  >
                    运行记录 ({runs.length})
                  </button>
                </div>
                {rightMode === 'runs' && (
                  <button
                    type="button"
                    onClick={() => loadRuns(draft.id)}
                    className="p-1 text-slate-400 hover:text-slate-600"
                    title="刷新运行记录"
                  >
                    <RefreshCw className="h-3.5 w-3.5" />
                  </button>
                )}
              </div>

              <div className="flex-1 overflow-y-auto p-3.5 space-y-3 text-xs">
                {rightMode === 'runs' ? (
                  runs.length === 0 ? (
                    <div className="py-10 text-center text-slate-400">暂无运行记录</div>
                  ) : (
                    <div className="space-y-2.5">
                      <div className="space-y-1.5">
                        {runs.map((r) => (
                          <button
                            key={r.id}
                            type="button"
                            onClick={() => setActiveRunId(r.id)}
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
                              <span className="font-mono text-[10px] text-slate-400">
                                {r.duration_ms}ms
                              </span>
                            </div>
                            <div className="mt-0.5 text-[11px] text-slate-500">{r.summary}</div>
                            <div className="mt-0.5 font-mono text-[10px] text-slate-400">
                              {new Date(r.started_at).toLocaleString()}
                            </div>
                          </button>
                        ))}
                      </div>

                      {activeRun && (
                        <div className="pt-2 border-t border-slate-200 dark:border-zinc-800 space-y-1.5">
                          <div className="font-semibold text-slate-700 dark:text-zinc-200">
                            逐节点执行明细
                          </div>
                          {activeRun.node_runs.map((nr, i) => (
                            <button
                              key={`${nr.node_id}-${i}`}
                              type="button"
                              onClick={() => setSelectedNodeId(nr.node_id)}
                              className="w-full text-left rounded-md border border-slate-200/80 dark:border-zinc-800 bg-slate-50/60 dark:bg-zinc-950/60 p-2 cursor-pointer hover:border-blue-400 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/50 transition-colors"
                            >
                              <div className="flex items-center justify-between gap-2">
                                <span className="font-medium text-slate-800 dark:text-zinc-100">
                                  {nr.label}
                                </span>
                                <span
                                  className={`rounded px-1.5 py-0.5 font-mono text-[10px] ${
                                    nr.status === 'success'
                                      ? 'bg-emerald-50 text-emerald-700 dark:bg-emerald-950/60 dark:text-emerald-300'
                                      : nr.status === 'failed'
                                      ? 'bg-rose-50 text-rose-700 dark:bg-rose-950/60 dark:text-rose-300'
                                      : 'bg-slate-200/70 text-slate-500 dark:bg-zinc-800 dark:text-zinc-400'
                                  }`}
                                >
                                  {nr.status} · {nr.duration_ms}ms
                                </span>
                              </div>
                              <div className="mt-1 text-[11px] text-slate-500 dark:text-zinc-400 break-all">
                                {nr.summary}
                              </div>
                            </button>
                          ))}
                        </div>
                      )}
                    </div>
                  )
                ) : !selectedNode ? (
                  <div className="space-y-3">
                    <div className="text-slate-500">
                      点击画布上的任意节点即可编辑参数；也可在下方配置工作流说明与 Webhook 触发密钥。
                    </div>
                    <div>
                      <label className="block text-[11px] font-medium text-slate-500 mb-1">
                        工作流描述
                      </label>
                      <textarea
                        rows={2}
                        value={draft.description}
                        onChange={(e) => {
                          setDraft({ ...draft, description: e.target.value });
                          setDirty(true);
                        }}
                        placeholder="记录此工作流的用途..."
                        className={`${inputCls} h-auto py-1.5 text-xs`}
                      />
                    </div>
                    <div>
                      <label className="block text-[11px] font-medium text-slate-500 mb-1">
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
                            onClick={() => {
                              navigator.clipboard.writeText(webhookUrl);
                              notify('success', '已复制 Webhook 触发 URL');
                            }}
                            className={btnGhostCls}
                            title="复制 URL"
                          >
                            <Copy className="h-3.5 w-3.5" />
                          </button>
                        )}
                        <button
                          type="button"
                          disabled={rotatingToken}
                          onClick={rotateWebhookToken}
                          className={btnGhostCls}
                          title="重置 Webhook 密钥"
                        >
                          <RefreshCw
                            className={`h-3.5 w-3.5 ${rotatingToken ? 'animate-spin' : ''}`}
                          />
                        </button>
                      </div>
                      <p className="mt-1 text-[10px] text-slate-400">
                        {visibleWebhookToken
                          ? '此密钥仅在创建或重置后展示一次，请及时复制保存。'
                          : '出于安全原因，已有密钥不回显；保存工作流时将自动保留现有密钥，如需获取新地址请点击右侧重置按钮。'}
                      </p>
                    </div>
                  </div>
                ) : (
                  <div className="space-y-3">
                    <div className="flex items-center justify-between">
                      <span className={`rounded px-2 py-0.5 text-[11px] font-medium ${getNodeMeta(selectedNode.kind).badgeCls}`}>
                        {getNodeMeta(selectedNode.kind).label}
                      </span>
                      <span className="font-mono text-[10px] text-slate-400">{selectedNode.id}</span>
                    </div>

                    <div>
                      <label className="block text-[11px] font-medium text-slate-500 mb-1">
                        节点显示名称
                      </label>
                      <input
                        value={selectedNode.label}
                        onChange={(e) => updateSelectedNode({ label: e.target.value })}
                        className={inputCls}
                      />
                    </div>

                    {/* Node Position (X/Y inputs + directional nudge controls) */}
                    <div>
                      <label className="block text-[11px] font-medium text-slate-500 mb-1">
                        节点位置
                      </label>
                      <div className="flex items-center gap-1.5">
                        <div className="flex items-center gap-1 flex-1 min-w-0">
                          <span className="text-[11px] font-medium text-slate-400 shrink-0">X</span>
                          <input
                            type="number"
                            step={10}
                            aria-label="X 坐标"
                            value={selectedNode.x}
                            onChange={(e) => {
                              const val = Number(e.target.value);
                              if (!Number.isNaN(val)) {
                                updateSelectedNode({ x: Math.round(val) });
                              }
                            }}
                            className={`${inputCls} !h-8 !px-2 !text-xs font-mono [appearance:textfield] [&::-webkit-outer-spin-button]:appearance-none [&::-webkit-inner-spin-button]:appearance-none`}
                          />
                        </div>
                        <div className="flex items-center gap-1 flex-1 min-w-0">
                          <span className="text-[11px] font-medium text-slate-400 shrink-0">Y</span>
                          <input
                            type="number"
                            step={10}
                            aria-label="Y 坐标"
                            value={selectedNode.y}
                            onChange={(e) => {
                              const val = Number(e.target.value);
                              if (!Number.isNaN(val)) {
                                updateSelectedNode({ y: Math.round(val) });
                              }
                            }}
                            className={`${inputCls} !h-8 !px-2 !text-xs font-mono [appearance:textfield] [&::-webkit-outer-spin-button]:appearance-none [&::-webkit-inner-spin-button]:appearance-none`}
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
                              updateSelectedNode({ y: selectedNode.y - (e.shiftKey ? 50 : 10) })
                            }
                            className={`${btnGhostCls} !h-8 !px-1.5`}
                          >
                            <ChevronUp className="h-3.5 w-3.5" />
                          </button>
                          <button
                            type="button"
                            title="下移节点"
                            aria-label="下移节点"
                            onClick={(e) =>
                              updateSelectedNode({ y: selectedNode.y + (e.shiftKey ? 50 : 10) })
                            }
                            className={`${btnGhostCls} !h-8 !px-1.5`}
                          >
                            <ChevronDown className="h-3.5 w-3.5" />
                          </button>
                          <button
                            type="button"
                            title="左移节点"
                            aria-label="左移节点"
                            onClick={(e) =>
                              updateSelectedNode({ x: selectedNode.x - (e.shiftKey ? 50 : 10) })
                            }
                            className={`${btnGhostCls} !h-8 !px-1.5`}
                          >
                            <ChevronLeft className="h-3.5 w-3.5" />
                          </button>
                          <button
                            type="button"
                            title="右移节点"
                            aria-label="右移节点"
                            onClick={(e) =>
                              updateSelectedNode({ x: selectedNode.x + (e.shiftKey ? 50 : 10) })
                            }
                            className={`${btnGhostCls} !h-8 !px-1.5`}
                          >
                            <ChevronRight className="h-3.5 w-3.5" />
                          </button>
                        </div>
                      </div>
                    </div>

                    {/* Outgoing Connections */}
                    <div className="pt-2 border-t border-slate-200 dark:border-zinc-800 space-y-2">
                      <div className="text-[11px] font-medium text-slate-500">下游连线</div>
                      {selectedNodeOutgoingEdges.length === 0 ? (
                        <div className="text-[11px] text-slate-400">暂无下游连线</div>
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
                                  onClick={() => deleteEdgeById(edge.id)}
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
                            className={`${selectCls} h-8 text-xs`}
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
                            className={`${selectCls} h-8 text-xs flex-1 min-w-0`}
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
                              connectNodes(selectedNode.id, port, newConnTarget);
                              setNewConnTarget('');
                            }}
                            className={`${btnPrimaryCls} h-8 px-2.5 text-xs`}
                          >
                            添加连线
                          </button>
                        </div>
                      </div>
                    </div>

                    {/* Kind-specific config editors */}
                    {selectedNode.kind === 'trigger_cron' && (
                      <div className="space-y-2">
                        <div>
                          <label className="block text-[11px] font-medium text-slate-500 mb-1">
                            5 段 Cron 表达式（分 时 日 月 周，本地时区）
                          </label>
                          <input
                            value={selectedNode.config.cron || ''}
                            onChange={(e) => updateSelectedNodeConfig({ cron: e.target.value })}
                            placeholder="0 3 * * *"
                            className={`${inputCls} font-mono text-xs`}
                          />
                        </div>
                        <div className="flex flex-wrap gap-1">
                          {[
                            { label: '每晚 03:00', val: '0 3 * * *' },
                            { label: '每 6 小时', val: '0 */6 * * *' },
                            { label: '每周日 04:00', val: '0 4 * * 0' },
                            { label: '每 30 分钟', val: '*/30 * * * *' },
                          ].map((p) => (
                            <button
                              key={p.val}
                              type="button"
                              onClick={() => updateSelectedNodeConfig({ cron: p.val })}
                              className="rounded border border-slate-200 dark:border-zinc-700 px-2 py-0.5 text-[10px] text-slate-600 dark:text-zinc-300 hover:border-blue-400"
                            >
                              {p.label}
                            </button>
                          ))}
                        </div>
                      </div>
                    )}

                    {selectedNode.kind === 'trigger_webhook' && (
                      <div className="space-y-2">
                        <label className="block text-[11px] font-medium text-slate-500">
                          专属触发接口（无需登录 Cookie，凭 token 鉴权）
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
                              onClick={() => {
                                navigator.clipboard.writeText(webhookUrl);
                                notify('success', '已复制触发地址');
                              }}
                              className={btnGhostCls}
                              title="复制触发地址"
                            >
                              <Copy className="h-3.5 w-3.5" />
                            </button>
                          )}
                          <button
                            type="button"
                            disabled={rotatingToken}
                            onClick={rotateWebhookToken}
                            className={btnGhostCls}
                            title="重置 Webhook 密钥"
                          >
                            <RefreshCw
                              className={`h-3.5 w-3.5 ${rotatingToken ? 'animate-spin' : ''}`}
                            />
                          </button>
                        </div>
                        <p className="text-[11px] text-slate-400">
                          {visibleWebhookToken
                            ? '当前密钥仅展示一次，请及时复制保存。'
                            : '已有密钥已隐藏，留空保存不会清除；点击右侧按钮可重置生成新密钥。'}{' '}
                          支持 POST JSON 请求体，下游条件节点和通知模板可通过 <code>{'{{payload}}'}</code> 引用；加 <code>&amp;async=true</code> 可异步立即返回。
                        </p>
                      </div>
                    )}

                    {selectedNode.kind === 'trigger_event' && (
                      <div className="space-y-2.5">
                        <div>
                          <label className="block text-[11px] font-medium text-slate-500 mb-1">
                            监听内部事件
                          </label>
                          <select
                            value={selectedNode.config.event_type || 'drive_push_completed'}
                            onChange={(e) => updateSelectedNodeConfig({ event_type: e.target.value })}
                            className={selectCls}
                          >
                            <option value="drive_push_completed">网盘 Push / 增量同步完成</option>
                            <option value="task_completed">指定同步任务完成</option>
                            <option value="circuit_breaker_triggered">防炸库熔断告警触发</option>
                          </select>
                        </div>
                        <div>
                          <label className="block text-[11px] font-medium text-slate-500 mb-1">
                            限定网盘（留空不限）
                          </label>
                          <select
                            value={selectedNode.config.drive_id || ''}
                            onChange={(e) => updateSelectedNodeConfig({ drive_id: e.target.value })}
                            className={selectCls}
                          >
                            <option value="">任意网盘</option>
                            {drives.map((d) => (
                              <option key={d.drive_id} value={d.drive_id}>
                                {d.drive_name}
                              </option>
                            ))}
                          </select>
                        </div>
                        <div>
                          <label className="block text-[11px] font-medium text-slate-500 mb-1">
                            限定同步任务（留空不限）
                          </label>
                          <select
                            value={selectedNode.config.task_id || ''}
                            onChange={(e) => updateSelectedNodeConfig({ task_id: e.target.value })}
                            className={selectCls}
                          >
                            <option value="">任意任务</option>
                            {tasks.map((t) => (
                              <option key={t.id} value={t.id}>
                                {t.name}
                              </option>
                            ))}
                          </select>
                        </div>
                      </div>
                    )}

                    {selectedNode.kind === 'condition' && (
                      <div className="space-y-2.5">
                        <div>
                          <label className="block text-[11px] font-medium text-slate-500 mb-1">
                            分支条件规则（满足走绿 T，不满足走橙 F）
                          </label>
                          <select
                            value={selectedNode.config.rule || 'prev_has_changes'}
                            onChange={(e) => updateSelectedNodeConfig({ rule: e.target.value })}
                            className={selectCls}
                          >
                            <option value="prev_has_changes">上游产生了新增或删除变更</option>
                            <option value="prev_strm_created_gte">上游新建 STRM 数量 ≥ 阈值</option>
                            <option value="prev_dedupe_found">上游检测到重名/空项 ≥ 阈值</option>
                            <option value="prev_errors_empty">上游全部执行成功（无报错）</option>
                            <option value="payload_contains">Webhook 入参包含关键词</option>
                            <option value="always_true">恒为 True（调试）</option>
                          </select>
                        </div>
                        {(selectedNode.config.rule === 'prev_strm_created_gte' ||
                          selectedNode.config.rule === 'prev_dedupe_found') && (
                          <div>
                            <label className="block text-[11px] font-medium text-slate-500 mb-1">
                              数量阈值
                            </label>
                            <input
                              type="number"
                              min={1}
                              value={selectedNode.config.threshold ?? 1}
                              onChange={(e) =>
                                updateSelectedNodeConfig({ threshold: Number(e.target.value) || 1 })
                              }
                              className={inputCls}
                            />
                          </div>
                        )}
                        {selectedNode.config.rule === 'payload_contains' && (
                          <div>
                            <label className="block text-[11px] font-medium text-slate-500 mb-1">
                              匹配关键词
                            </label>
                            <input
                              value={selectedNode.config.keyword || ''}
                              onChange={(e) => updateSelectedNodeConfig({ keyword: e.target.value })}
                              placeholder="例如 anime"
                              className={inputCls}
                            />
                          </div>
                        )}
                      </div>
                    )}

                    {selectedNode.kind === 'delay' && (
                      <div>
                        <label className="block text-[11px] font-medium text-slate-500 mb-1">
                          等待秒数（0 ~ 3600）
                        </label>
                        <input
                          type="number"
                          min={0}
                          max={3600}
                          value={selectedNode.config.seconds ?? 5}
                          onChange={(e) =>
                            updateSelectedNodeConfig({ seconds: Number(e.target.value) || 0 })
                          }
                          className={inputCls}
                        />
                      </div>
                    )}

                    {(selectedNode.kind === 'drive_pull_tree' ||
                      selectedNode.kind === 'drive_incremental' ||
                      selectedNode.kind === 'drive_dedupe') && (
                      <div className="space-y-2.5">
                        <div>
                          <label className="block text-[11px] font-medium text-slate-500 mb-1">
                            目标网盘
                          </label>
                          <select
                            value={selectedNode.config.drive_id || ''}
                            onChange={(e) => updateSelectedNodeConfig({ drive_id: e.target.value })}
                            className={selectCls}
                          >
                            <option value="">请选择网盘</option>
                            {drives.map((d) => (
                              <option key={d.drive_id} value={d.drive_id}>
                                {d.drive_name}
                              </option>
                            ))}
                          </select>
                        </div>
                        {selectedNode.kind === 'drive_incremental' && (
                          <Switch
                            checked={Boolean(selectedNode.config.dry_run)}
                            onChange={(v) => updateSelectedNodeConfig({ dry_run: v })}
                            label="演练模式 (Dry-Run)"
                          />
                        )}
                        {selectedNode.kind === 'drive_dedupe' && (
                          <>
                            <div>
                              <label className="block text-[11px] font-medium text-slate-500 mb-1">
                                限定目录前缀（留空整盘）
                              </label>
                              <input
                                value={selectedNode.config.path_prefix || ''}
                                onChange={(e) =>
                                  updateSelectedNodeConfig({ path_prefix: e.target.value })
                                }
                                placeholder="例如 /_strmflow_e2e_test"
                                className={`${inputCls} font-mono text-xs`}
                              />
                            </div>
                            <div>
                              <label className="block text-[11px] font-medium text-slate-500 mb-1">
                                同名不同大小策略
                              </label>
                              <select
                                value={selectedNode.config.size_mismatch_policy || 'keep_largest'}
                                onChange={(e) =>
                                  updateSelectedNodeConfig({ size_mismatch_policy: e.target.value })
                                }
                                className={selectCls}
                              >
                                <option value="keep_largest">保留最大份（推荐）</option>
                                <option value="rename_keep_all">改名全部保留</option>
                                <option value="skip">跳过，暂不处理</option>
                              </select>
                            </div>
                            <Switch
                              checked={selectedNode.config.dry_run !== false}
                              onChange={(v) => updateSelectedNodeConfig({ dry_run: v })}
                              label="仅预览 (Dry-Run)"
                            />
                            <Switch
                              checked={selectedNode.config.clean_zero_byte_files !== false}
                              onChange={(v) => updateSelectedNodeConfig({ clean_zero_byte_files: v })}
                              label="清理 0 字节空文件"
                            />
                            <Switch
                              checked={selectedNode.config.clean_empty_dirs !== false}
                              onChange={(v) => updateSelectedNodeConfig({ clean_empty_dirs: v })}
                              label="清理空目录"
                            />
                          </>
                        )}
                      </div>
                    )}

                    {selectedNode.kind === 'task_sync' && (
                      <div className="space-y-2.5">
                        <div>
                          <label className="block text-[11px] font-medium text-slate-500 mb-1">
                            目标同步任务
                          </label>
                          <select
                            value={selectedNode.config.task_id || ''}
                            onChange={(e) => updateSelectedNodeConfig({ task_id: e.target.value })}
                            className={selectCls}
                          >
                            <option value="">请选择同步任务</option>
                            {tasks.map((t) => (
                              <option key={t.id} value={t.id}>
                                {t.name}
                              </option>
                            ))}
                          </select>
                        </div>
                        <div>
                          <label className="block text-[11px] font-medium text-slate-500 mb-1">
                            执行模式
                          </label>
                          <select
                            value={selectedNode.config.mode || 'full_tree'}
                            onChange={(e) => updateSelectedNodeConfig({ mode: e.target.value })}
                            className={selectCls}
                          >
                            <option value="full_tree">树同步（按本地目录树快照对账）</option>
                            <option value="incremental_api">增量同步（拉取云端最新变更）</option>
                            <option value="full_local">扫本地（遍历本地挂载目录）</option>
                          </select>
                        </div>
                        {(selectedNode.config.mode || 'full_tree') === 'full_tree' && (
                          <div>
                            <label className="block text-[11px] font-medium text-slate-500 mb-1">
                              重名目录 / 文件冲突策略
                            </label>
                            <select
                              value={selectedNode.config.duplicate_policy || 'skip'}
                              onChange={(e) =>
                                updateSelectedNodeConfig({ duplicate_policy: e.target.value })
                              }
                              className={selectCls}
                            >
                              <option value="skip">跳过重名冲突（推荐，避免坏 STRM）</option>
                              <option value="force_generate">忽视警告，强制生成</option>
                            </select>
                          </div>
                        )}
                        <Switch
                          checked={Boolean(selectedNode.config.dry_run)}
                          onChange={(v) => updateSelectedNodeConfig({ dry_run: v })}
                          label="演练模式 (Dry-Run)"
                        />
                      </div>
                    )}

                    {selectedNode.kind === 'rclone_refresh' && (
                      <div>
                        <label className="block text-[11px] font-medium text-slate-500 mb-1">
                          刷新目录路径（留空全盘刷新）
                        </label>
                        <input
                          value={selectedNode.config.path || ''}
                          onChange={(e) => updateSelectedNodeConfig({ path: e.target.value })}
                          placeholder="留空 = 全盘刷新，或填 /pilipili2/pilipili/动漫"
                          className={`${inputCls} font-mono text-xs`}
                        />
                      </div>
                    )}

                    {selectedNode.kind === 'emby_refresh' && (
                      <div className="space-y-2.5">
                        <div>
                          <label className="block text-[11px] font-medium text-slate-500 mb-1">
                            Emby 服务器
                          </label>
                          <select
                            value={selectedNode.config.server_id || ''}
                            onChange={(e) => updateSelectedNodeConfig({ server_id: e.target.value })}
                            className={selectCls}
                          >
                            <option value="">全部已启用服务器</option>
                            {config.emby_servers.map((s) => (
                              <option key={s.id} value={s.id}>
                                {s.name}
                              </option>
                            ))}
                          </select>
                        </div>
                        <div>
                          <label className="block text-[11px] font-medium text-slate-500 mb-1">
                            刷新目录或文件路径
                          </label>
                          <input
                            value={selectedNode.config.target_path || ''}
                            onChange={(e) => updateSelectedNodeConfig({ target_path: e.target.value })}
                            placeholder="/Media/strm/日本动画新番"
                            className={`${inputCls} font-mono text-xs`}
                          />
                        </div>
                        <Switch
                          checked={Boolean(selectedNode.config.replace_all_metadata)}
                          onChange={(v) => updateSelectedNodeConfig({ replace_all_metadata: v })}
                          label="覆盖元数据"
                        />
                        <Switch
                          checked={Boolean(selectedNode.config.replace_all_images)}
                          onChange={(v) => updateSelectedNodeConfig({ replace_all_images: v })}
                          label="重刷海报图"
                        />
                      </div>
                    )}

                    {selectedNode.kind === 'notify_message' && (
                      <div className="space-y-2.5">
                        <div>
                          <label className="block text-[11px] font-medium text-slate-500 mb-1">
                            通知标题
                          </label>
                          <input
                            value={selectedNode.config.title || ''}
                            onChange={(e) => updateSelectedNodeConfig({ title: e.target.value })}
                            className={inputCls}
                          />
                        </div>
                        <div>
                          <label className="block text-[11px] font-medium text-slate-500 mb-1">
                            通知正文（可用变量：{'{{workflow_name}} {{summary}} {{strm_created}} {{strm_deleted}}'}）
                          </label>
                          <textarea
                            rows={4}
                            value={selectedNode.config.body || ''}
                            onChange={(e) => updateSelectedNodeConfig({ body: e.target.value })}
                            className={`${inputCls} h-auto py-1.5 text-xs`}
                          />
                        </div>
                      </div>
                    )}

                    {selectedNode.kind === 'http_request' && (
                      <div className="space-y-2.5">
                        <div className="grid grid-cols-[90px_1fr] gap-1.5">
                          <select
                            value={selectedNode.config.method || 'POST'}
                            onChange={(e) => updateSelectedNodeConfig({ method: e.target.value })}
                            className={selectCls}
                          >
                            <option value="POST">POST</option>
                            <option value="GET">GET</option>
                            <option value="PUT">PUT</option>
                          </select>
                          <input
                            value={selectedNode.config.url || ''}
                            onChange={(e) => updateSelectedNodeConfig({ url: e.target.value })}
                            placeholder="https://example.com/hook"
                            className={`${inputCls} font-mono text-xs`}
                          />
                        </div>
                        <div>
                          <label className="block text-[11px] font-medium text-slate-500 mb-1">
                            JSON 请求体（支持模板变量）
                          </label>
                          <textarea
                            rows={4}
                            value={selectedNode.config.body || ''}
                            onChange={(e) => updateSelectedNodeConfig({ body: e.target.value })}
                            className={`${inputCls} h-auto py-1.5 font-mono text-[11px]`}
                          />
                        </div>
                      </div>
                    )}

                    {!selectedNode.kind.startsWith('trigger_') && (
                      <div className="pt-2 border-t border-slate-200 dark:border-zinc-800">
                        <label className="block text-[11px] font-medium text-slate-500 mb-1">
                          节点出错时策略
                        </label>
                        <select
                          value={selectedNode.on_error || 'stop'}
                          onChange={(e) =>
                            updateSelectedNode({ on_error: e.target.value as 'stop' | 'continue' })
                          }
                          className={selectCls}
                        >
                          <option value="stop">中止下游分支（默认）</option>
                          <option value="continue">记录错误并继续执行下游</option>
                        </select>
                      </div>
                    )}
                  </div>
                )}
              </div>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
