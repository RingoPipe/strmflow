import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  Bell,
  Clock,
  FolderSync,
  FolderTree,
  GitBranch,
  GitMerge,
  Globe,
  HardDrive,
  Layers,
  LayoutGrid,
  Maximize2,
  Play,
  RefreshCw,
  Timer,
  Tv,
  Webhook,
  X,
  Zap,
  ZoomIn,
  ZoomOut,
} from 'lucide-react';
import type { WorkflowEdge, WorkflowNode, WorkflowNodeRun } from '../types';

export const NODE_W = 228;
export const NODE_H = 76;

export interface NodeMeta {
  kind: string;
  label: string;
  category: 'trigger' | 'control' | 'core' | 'ext';
  categoryLabel: string;
  accent: string;
  badgeCls: string;
  icon: React.ComponentType<{ className?: string }>;
  defaultConfig: Record<string, any>;
}

export const WORKFLOW_NODE_CATALOG: NodeMeta[] = [
  // Triggers
  {
    kind: 'trigger_manual',
    label: '手动触发',
    category: 'trigger',
    categoryLabel: '触发器',
    accent: 'bg-emerald-500',
    badgeCls: 'bg-emerald-50 text-emerald-700 dark:bg-emerald-950/60 dark:text-emerald-300',
    icon: Play,
    defaultConfig: {},
  },
  {
    kind: 'trigger_cron',
    label: '定时触发 (Cron)',
    category: 'trigger',
    categoryLabel: '触发器',
    accent: 'bg-teal-500',
    badgeCls: 'bg-teal-50 text-teal-700 dark:bg-teal-950/60 dark:text-teal-300',
    icon: Clock,
    defaultConfig: { cron: '0 3 * * *' },
  },
  {
    kind: 'trigger_webhook',
    label: 'Webhook 接口触发',
    category: 'trigger',
    categoryLabel: '触发器',
    accent: 'bg-cyan-500',
    badgeCls: 'bg-cyan-50 text-cyan-700 dark:bg-cyan-950/60 dark:text-cyan-300',
    icon: Webhook,
    defaultConfig: {},
  },
  {
    kind: 'trigger_event',
    label: '内部事件触发',
    category: 'trigger',
    categoryLabel: '触发器',
    accent: 'bg-amber-500',
    badgeCls: 'bg-amber-50 text-amber-700 dark:bg-amber-950/60 dark:text-amber-300',
    icon: Zap,
    defaultConfig: { event_type: 'drive_push_completed', drive_id: '', task_id: '' },
  },
  // Control
  {
    kind: 'condition',
    label: '条件分支 (IF)',
    category: 'control',
    categoryLabel: '流程控制',
    accent: 'bg-violet-500',
    badgeCls: 'bg-violet-50 text-violet-700 dark:bg-violet-950/60 dark:text-violet-300',
    icon: GitBranch,
    defaultConfig: { rule: 'prev_has_changes', threshold: 1, keyword: '' },
  },
  {
    kind: 'delay',
    label: '延时等待',
    category: 'control',
    categoryLabel: '流程控制',
    accent: 'bg-purple-500',
    badgeCls: 'bg-purple-50 text-purple-700 dark:bg-purple-950/60 dark:text-purple-300',
    icon: Timer,
    defaultConfig: { seconds: 5 },
  },
  {
    kind: 'merge',
    label: '多路汇合',
    category: 'control',
    categoryLabel: '流程控制',
    accent: 'bg-fuchsia-500',
    badgeCls: 'bg-fuchsia-50 text-fuchsia-700 dark:bg-fuchsia-950/60 dark:text-fuchsia-300',
    icon: GitMerge,
    defaultConfig: {},
  },
  // Core
  {
    kind: 'drive_pull_tree',
    label: '全量拉取目录树',
    category: 'core',
    categoryLabel: '核心同步',
    accent: 'bg-blue-600',
    badgeCls: 'bg-blue-50 text-blue-700 dark:bg-blue-950/60 dark:text-blue-300',
    icon: FolderTree,
    defaultConfig: { drive_id: '' },
  },
  {
    kind: 'drive_incremental',
    label: '网盘增量同步',
    category: 'core',
    categoryLabel: '核心同步',
    accent: 'bg-blue-500',
    badgeCls: 'bg-blue-50 text-blue-700 dark:bg-blue-950/60 dark:text-blue-300',
    icon: RefreshCw,
    defaultConfig: { drive_id: '', dry_run: false },
  },
  {
    kind: 'drive_dedupe',
    label: '重名一键整合',
    category: 'core',
    categoryLabel: '核心同步',
    accent: 'bg-sky-500',
    badgeCls: 'bg-sky-50 text-sky-700 dark:bg-sky-950/60 dark:text-sky-300',
    icon: Layers,
    defaultConfig: {
      drive_id: '',
      dry_run: true,
      path_prefix: '',
      merge_duplicate_dirs: true,
      dedupe_identical_files: true,
      size_mismatch_policy: 'keep_largest',
      clean_zero_byte_files: true,
      clean_empty_dirs: true,
    },
  },
  {
    kind: 'task_sync',
    label: '执行同步任务',
    category: 'core',
    categoryLabel: '核心同步',
    accent: 'bg-indigo-600',
    badgeCls: 'bg-indigo-50 text-indigo-700 dark:bg-indigo-950/60 dark:text-indigo-300',
    icon: FolderSync,
    defaultConfig: { task_id: '', mode: 'full_tree', dry_run: false },
  },
  // Integrations
  {
    kind: 'rclone_refresh',
    label: 'Rclone 缓存刷新',
    category: 'ext',
    categoryLabel: '联动服务',
    accent: 'bg-slate-600',
    badgeCls: 'bg-slate-100 text-slate-700 dark:bg-zinc-800 dark:text-zinc-200',
    icon: HardDrive,
    defaultConfig: { path: '' },
  },
  {
    kind: 'emby_refresh',
    label: 'Emby 强制刷新',
    category: 'ext',
    categoryLabel: '联动服务',
    accent: 'bg-green-600',
    badgeCls: 'bg-green-50 text-green-700 dark:bg-green-950/60 dark:text-green-300',
    icon: Tv,
    defaultConfig: {
      server_id: '',
      target_path: '',
      replace_all_metadata: false,
      replace_all_images: false,
    },
  },
  {
    kind: 'notify_message',
    label: '发送消息通知',
    category: 'ext',
    categoryLabel: '联动服务',
    accent: 'bg-rose-500',
    badgeCls: 'bg-rose-50 text-rose-700 dark:bg-rose-950/60 dark:text-rose-300',
    icon: Bell,
    defaultConfig: {
      title: 'StrmFlow 工作流：{{workflow_name}}',
      body: '触发：{{trigger_source}} | 摘要：{{summary}}',
    },
  },
  {
    kind: 'http_request',
    label: '自定义 HTTP 请求',
    category: 'ext',
    categoryLabel: '联动服务',
    accent: 'bg-orange-500',
    badgeCls: 'bg-orange-50 text-orange-700 dark:bg-orange-950/60 dark:text-orange-300',
    icon: Globe,
    defaultConfig: { method: 'POST', url: '', body: '{"workflow":"{{workflow_name}}"}' },
  },
];

export function getNodeMeta(kind: string): NodeMeta {
  return WORKFLOW_NODE_CATALOG.find((m) => m.kind === kind) || WORKFLOW_NODE_CATALOG[0];
}

export function isTriggerNode(kind: string): boolean {
  return kind.startsWith('trigger_');
}

function getOutputPortOffset(kind: string, port: string): { dx: number; dy: number } {
  if (kind === 'condition') {
    if (port === 'true') return { dx: NODE_W, dy: NODE_H * 0.3 };
    if (port === 'false') return { dx: NODE_W, dy: NODE_H * 0.72 };
  }
  return { dx: NODE_W, dy: NODE_H * 0.5 };
}

function summarizeNodeConfig(
  n: WorkflowNode,
  driveNameById: Record<string, string>,
  taskNameById: Record<string, string>
): string {
  const c = n.config || {};
  switch (n.kind) {
    case 'trigger_manual':
      return '点击运行按钮立即触发';
    case 'trigger_cron':
      return `Cron: ${c.cron || '未设置'}`;
    case 'trigger_webhook':
      return 'POST /api/workflows/:id/trigger';
    case 'trigger_event':
      return `事件: ${c.event_type || 'drive_push_completed'}`;
    case 'condition': {
      const ruleMap: Record<string, string> = {
        prev_has_changes: '上游存在变更',
        prev_strm_created_gte: `新建 STRM >= ${c.threshold ?? 1}`,
        prev_errors_empty: '上游全部成功',
        prev_dedupe_found: `检测到重名/空项 >= ${c.threshold ?? 1}`,
        payload_contains: `入参含 "${c.keyword || ''}"`,
        always_true: '恒为 True',
        always_false: '恒为 False',
      };
      return ruleMap[c.rule] || c.rule || '条件判断';
    }
    case 'delay':
      return `等待 ${c.seconds ?? 5} 秒`;
    case 'merge':
      return '等待上游并行分支汇合';
    case 'drive_pull_tree':
      return c.drive_id ? `网盘: ${driveNameById[c.drive_id] || c.drive_id}` : '请选择网盘';
    case 'drive_incremental':
      return `${c.drive_id ? driveNameById[c.drive_id] || c.drive_id : '未选网盘'}${c.dry_run ? ' [演练]' : ''}`;
    case 'drive_dedupe':
      return `${c.drive_id ? driveNameById[c.drive_id] || c.drive_id : '未选网盘'} · ${c.dry_run ? '预览' : '执行'}`;
    case 'task_sync': {
      const mLabel =
        c.mode === 'full_local' ? '扫本地' : c.mode === 'incremental_api' ? '增量' : '树同步';
      return `${c.task_id ? taskNameById[c.task_id] || c.task_id : '未选任务'} · ${mLabel}${c.dry_run ? ' [演练]' : ''}`;
    }
    case 'rclone_refresh':
      return c.path ? `目录: ${c.path}` : '全盘缓存刷新';
    case 'emby_refresh':
      return c.target_path ? `路径: ${c.target_path}` : '未填路径';
    case 'notify_message':
      return c.title || '发送消息通知';
    case 'http_request':
      return c.url ? `${c.method || 'POST'} ${c.url}` : '未填 URL';
    default:
      return '';
  }
}

export function WorkflowCanvas({
  nodes,
  edges,
  selectedNodeId,
  selectedEdgeId,
  nodeRunMap,
  driveNameById,
  taskNameById,
  onSelectNode,
  onSelectEdge,
  onMoveNode,
  onConnect,
  onDeleteNode,
  onDeleteEdge,
  onAutoLayout,
}: {
  nodes: WorkflowNode[];
  edges: WorkflowEdge[];
  selectedNodeId: string | null;
  selectedEdgeId: string | null;
  nodeRunMap: Record<string, WorkflowNodeRun>;
  driveNameById: Record<string, string>;
  taskNameById: Record<string, string>;
  onSelectNode: (id: string | null) => void;
  onSelectEdge: (id: string | null) => void;
  onMoveNode: (id: string, x: number, y: number) => void;
  onConnect: (source: string, sourcePort: string, target: string) => void;
  onDeleteNode: (id: string) => void;
  onDeleteEdge: (id: string) => void;
  onAutoLayout: () => void;
}) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const [pan, setPan] = useState({ x: 48, y: 48 });
  const [zoom, setZoom] = useState(1);

  const [draggingNode, setDraggingNode] = useState<{
    id: string;
    startClientX: number;
    startClientY: number;
    origX: number;
    origY: number;
  } | null>(null);

  const [panning, setPanning] = useState<{
    startClientX: number;
    startClientY: number;
    origPanX: number;
    origPanY: number;
  } | null>(null);

  const [wiring, setWiring] = useState<{
    sourceId: string;
    sourcePort: string;
    startX: number;
    startY: number;
    curX: number;
    curY: number;
  } | null>(null);

  const nodeById = useMemo(() => {
    const m: Record<string, WorkflowNode> = {};
    for (const n of nodes) m[n.id] = n;
    return m;
  }, [nodes]);

  const toCanvasCoords = (clientX: number, clientY: number) => {
    const rect = containerRef.current?.getBoundingClientRect();
    if (!rect) return { x: 0, y: 0 };
    return {
      x: (clientX - rect.left - pan.x) / zoom,
      y: (clientY - rect.top - pan.y) / zoom,
    };
  };

  useEffect(() => {
    const onMove = (e: PointerEvent) => {
      if (draggingNode) {
        const dx = (e.clientX - draggingNode.startClientX) / zoom;
        const dy = (e.clientY - draggingNode.startClientY) / zoom;
        const nx = Math.round((draggingNode.origX + dx) / 10) * 10;
        const ny = Math.round((draggingNode.origY + dy) / 10) * 10;
        onMoveNode(draggingNode.id, nx, ny);
      } else if (panning) {
        setPan({
          x: panning.origPanX + (e.clientX - panning.startClientX),
          y: panning.origPanY + (e.clientY - panning.startClientY),
        });
      } else if (wiring) {
        const pt = toCanvasCoords(e.clientX, e.clientY);
        setWiring((prev) => (prev ? { ...prev, curX: pt.x, curY: pt.y } : null));
      }
    };

    const onUp = () => {
      if (draggingNode) setDraggingNode(null);
      if (panning) setPanning(null);
      if (wiring) setWiring(null);
    };

    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
    return () => {
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
    };
  }, [draggingNode, panning, wiring, zoom, pan, onMoveNode]);

  const fitView = () => {
    const rect = containerRef.current?.getBoundingClientRect();
    if (!rect || nodes.length === 0) {
      setPan({ x: 48, y: 48 });
      setZoom(1);
      return;
    }
    const minX = Math.min(...nodes.map((n) => n.x));
    const minY = Math.min(...nodes.map((n) => n.y));
    const maxX = Math.max(...nodes.map((n) => n.x + NODE_W));
    const maxY = Math.max(...nodes.map((n) => n.y + NODE_H));
    const w = Math.max(1, maxX - minX + 120);
    const h = Math.max(1, maxY - minY + 120);
    const nextZoom = Math.max(0.55, Math.min(1.05, Math.min(rect.width / w, rect.height / h)));
    setZoom(Number(nextZoom.toFixed(2)));
    setPan({
      x: Math.round((rect.width - (maxX - minX) * nextZoom) / 2 - minX * nextZoom),
      y: Math.round((rect.height - (maxY - minY) * nextZoom) / 2 - minY * nextZoom),
    });
  };

  const makeBezier = (x1: number, y1: number, x2: number, y2: number) => {
    const delta = Math.max(55, Math.abs(x2 - x1) * 0.45);
    return `M ${x1} ${y1} C ${x1 + delta} ${y1}, ${x2 - delta} ${y2}, ${x2} ${y2}`;
  };

  return (
    <div
      ref={containerRef}
      onPointerDown={(e) => {
        if (e.target === e.currentTarget || (e.target as HTMLElement).dataset.canvasBg === '1') {
          onSelectNode(null);
          onSelectEdge(null);
          setPanning({
            startClientX: e.clientX,
            startClientY: e.clientY,
            origPanX: pan.x,
            origPanY: pan.y,
          });
        }
      }}
      onWheel={(e) => {
        if (e.ctrlKey || e.metaKey) {
          e.preventDefault();
          const factor = e.deltaY < 0 ? 1.08 : 0.92;
          setZoom((z) => Math.max(0.45, Math.min(1.6, Number((z * factor).toFixed(2)))));
        }
      }}
      className="relative h-full w-full overflow-hidden select-none bg-slate-50 dark:bg-zinc-950 cursor-grab active:cursor-grabbing"
      style={{
        backgroundImage:
          'radial-gradient(circle, rgba(148,163,184,0.32) 1px, transparent 1px)',
        backgroundSize: `${20 * zoom}px ${20 * zoom}px`,
        backgroundPosition: `${pan.x}px ${pan.y}px`,
      }}
    >
      {/* Top-right floating canvas controls */}
      <div className="absolute top-3 right-3 z-20 flex items-center gap-1 rounded-lg border border-slate-200 dark:border-zinc-800 bg-white/95 dark:bg-zinc-900/95 px-1.5 py-1 shadow-sm text-xs">
        <button
          type="button"
          title="缩小"
          onClick={() => setZoom((z) => Math.max(0.45, Number((z - 0.1).toFixed(2))))}
          className="p-1 rounded hover:bg-slate-100 dark:hover:bg-zinc-800 text-slate-600 dark:text-zinc-300"
        >
          <ZoomOut className="h-3.5 w-3.5" />
        </button>
        <span className="font-mono text-[11px] w-10 text-center text-slate-600 dark:text-zinc-300">
          {Math.round(zoom * 100)}%
        </span>
        <button
          type="button"
          title="放大"
          onClick={() => setZoom((z) => Math.min(1.6, Number((z + 0.1).toFixed(2))))}
          className="p-1 rounded hover:bg-slate-100 dark:hover:bg-zinc-800 text-slate-600 dark:text-zinc-300"
        >
          <ZoomIn className="h-3.5 w-3.5" />
        </button>
        <span className="h-3.5 w-px bg-slate-200 dark:bg-zinc-700 mx-0.5" />
        <button
          type="button"
          title="适配画布视野"
          onClick={fitView}
          className="p-1 rounded hover:bg-slate-100 dark:hover:bg-zinc-800 text-slate-600 dark:text-zinc-300"
        >
          <Maximize2 className="h-3.5 w-3.5" />
        </button>
        <button
          type="button"
          title="自动排版"
          onClick={() => {
            onAutoLayout();
            setTimeout(fitView, 40);
          }}
          className="inline-flex items-center gap-1 px-1.5 py-1 rounded hover:bg-slate-100 dark:hover:bg-zinc-800 text-slate-600 dark:text-zinc-300"
        >
          <LayoutGrid className="h-3.5 w-3.5" />
          <span>排版</span>
        </button>
      </div>

      {/* Bottom-left quick usage hint */}
      <div className="pointer-events-none absolute bottom-3 left-3 z-20 rounded-md bg-white/85 dark:bg-zinc-900/85 border border-slate-200/80 dark:border-zinc-800 px-2.5 py-1 text-[11px] text-slate-500 dark:text-zinc-400">
        拖拽节点移动 · 从右侧圆点拖线连接到目标节点左侧圆点 · 点击连线可删除
      </div>

      {/* Transformed infinite layer */}
      <div
        data-canvas-bg="1"
        style={{
          transform: `translate(${pan.x}px, ${pan.y}px) scale(${zoom})`,
          transformOrigin: '0 0',
        }}
        className="absolute inset-0"
      >
        {/* SVG Edges Layer */}
        <svg className="overflow-visible absolute inset-0 pointer-events-none" width="1" height="1">
          <defs>
            <marker id="wf-arrow-slate" markerWidth="8" markerHeight="8" refX="7" refY="4" orient="auto">
              <path d="M0,1 L7,4 L0,7 Z" fill="#94a3b8" />
            </marker>
            <marker id="wf-arrow-blue" markerWidth="8" markerHeight="8" refX="7" refY="4" orient="auto">
              <path d="M0,1 L7,4 L0,7 Z" fill="#2563eb" />
            </marker>
            <marker id="wf-arrow-green" markerWidth="8" markerHeight="8" refX="7" refY="4" orient="auto">
              <path d="M0,1 L7,4 L0,7 Z" fill="#10b981" />
            </marker>
            <marker id="wf-arrow-amber" markerWidth="8" markerHeight="8" refX="7" refY="4" orient="auto">
              <path d="M0,1 L7,4 L0,7 Z" fill="#f59e0b" />
            </marker>
          </defs>

          {edges.map((e) => {
            const src = nodeById[e.source];
            const dst = nodeById[e.target];
            if (!src || !dst) return null;
            const outOff = getOutputPortOffset(src.kind, e.source_port);
            const x1 = src.x + outOff.dx;
            const y1 = src.y + outOff.dy;
            const x2 = dst.x;
            const y2 = dst.y + NODE_H * 0.5;
            const d = makeBezier(x1, y1, x2, y2);
            const selected = selectedEdgeId === e.id;
            const stroke = selected
              ? '#2563eb'
              : e.source_port === 'true'
              ? '#10b981'
              : e.source_port === 'false'
              ? '#f59e0b'
              : '#94a3b8';
            const marker = selected
              ? 'url(#wf-arrow-blue)'
              : e.source_port === 'true'
              ? 'url(#wf-arrow-green)'
              : e.source_port === 'false'
              ? 'url(#wf-arrow-amber)'
              : 'url(#wf-arrow-slate)';
            const mx = (x1 + x2) / 2;
            const my = (y1 + y2) / 2;
            return (
              <g key={e.id} className="pointer-events-auto cursor-pointer">
                {/* Wide transparent hit area */}
                <path
                  d={d}
                  fill="none"
                  stroke="transparent"
                  strokeWidth={14}
                  onClick={(ev) => {
                    ev.stopPropagation();
                    onSelectNode(null);
                    onSelectEdge(e.id);
                  }}
                />
                <path
                  d={d}
                  fill="none"
                  stroke={stroke}
                  strokeWidth={selected ? 2.6 : 2}
                  markerEnd={marker}
                  onClick={(ev) => {
                    ev.stopPropagation();
                    onSelectNode(null);
                    onSelectEdge(e.id);
                  }}
                />
                {selected && (
                  <g
                    transform={`translate(${mx}, ${my})`}
                    onClick={(ev) => {
                      ev.stopPropagation();
                      onDeleteEdge(e.id);
                    }}
                  >
                    <circle r={10} fill="#ef4444" />
                    <path d="M-3.5,-3.5 L3.5,3.5 M3.5,-3.5 L-3.5,3.5" stroke="#fff" strokeWidth={1.8} />
                  </g>
                )}
              </g>
            );
          })}

          {wiring && (
            <path
              d={makeBezier(wiring.startX, wiring.startY, wiring.curX, wiring.curY)}
              fill="none"
              stroke={
                wiring.sourcePort === 'true'
                  ? '#10b981'
                  : wiring.sourcePort === 'false'
                  ? '#f59e0b'
                  : '#2563eb'
              }
              strokeWidth={2}
              strokeDasharray="6 4"
            />
          )}
        </svg>

        {/* HTML Nodes Layer */}
        {nodes.map((node) => {
          const meta = getNodeMeta(node.kind);
          const Icon = meta.icon;
          const isSelected = selectedNodeId === node.id;
          const run = nodeRunMap[node.id];
          const isTrigger = isTriggerNode(node.kind);
          const isCond = node.kind === 'condition';

          const runRing =
            run?.status === 'success'
              ? 'ring-2 ring-emerald-500/70'
              : run?.status === 'failed'
              ? 'ring-2 ring-rose-500/80'
              : run?.status === 'skipped'
              ? 'opacity-65'
              : '';

          return (
            <div
              key={node.id}
              style={{
                left: node.x,
                top: node.y,
                width: NODE_W,
                height: NODE_H,
              }}
              onPointerDown={(e) => {
                e.stopPropagation();
                onSelectEdge(null);
                onSelectNode(node.id);
                setDraggingNode({
                  id: node.id,
                  startClientX: e.clientX,
                  startClientY: e.clientY,
                  origX: node.x,
                  origY: node.y,
                });
              }}
              onPointerUp={(e) => {
                if (wiring && !isTrigger && wiring.sourceId !== node.id) {
                  e.stopPropagation();
                  onConnect(wiring.sourceId, wiring.sourcePort, node.id);
                  setWiring(null);
                }
              }}
              className={`group absolute rounded-xl border bg-white dark:bg-zinc-900 shadow-sm transition-shadow cursor-move ${
                isSelected
                  ? 'border-blue-500 ring-2 ring-blue-500/30 shadow-md'
                  : 'border-slate-200 dark:border-zinc-700 hover:border-blue-400'
              } ${runRing}`}
            >
              {/* Left color bar */}
              <div className={`absolute left-0 top-2 bottom-2 w-1 rounded-r ${meta.accent}`} />

              {/* Input port (left) */}
              {!isTrigger && (
                <div
                  title="拖入连线到此节点"
                  onPointerUp={(e) => {
                    if (wiring && wiring.sourceId !== node.id) {
                      e.stopPropagation();
                      onConnect(wiring.sourceId, wiring.sourcePort, node.id);
                      setWiring(null);
                    }
                  }}
                  className={`absolute -left-2 top-1/2 -translate-y-1/2 h-4 w-4 rounded-full border-2 border-white dark:border-zinc-900 flex items-center justify-center transition-transform ${
                    wiring && wiring.sourceId !== node.id
                      ? 'bg-blue-500 scale-125'
                      : 'bg-slate-400 dark:bg-zinc-500 group-hover:bg-blue-500'
                  }`}
                />
              )}

              {/* Content */}
              <div className="h-full flex flex-col justify-between pl-3.5 pr-4 py-2.5">
                <div className="flex items-center justify-between gap-1.5">
                  <div className="flex items-center gap-1.5 min-w-0">
                    <span className={`inline-flex h-5 w-5 shrink-0 items-center justify-center rounded-md ${meta.badgeCls}`}>
                      <Icon className="h-3 w-3" />
                    </span>
                    <span className="truncate text-xs font-semibold text-slate-900 dark:text-zinc-100">
                      {node.label}
                    </span>
                  </div>
                  <button
                    type="button"
                    title="删除节点"
                    onPointerDown={(e) => e.stopPropagation()}
                    onClick={(e) => {
                      e.stopPropagation();
                      onDeleteNode(node.id);
                    }}
                    className="opacity-0 group-hover:opacity-100 rounded p-0.5 text-slate-400 hover:bg-rose-50 hover:text-rose-600 transition-opacity"
                  >
                    <X className="h-3 w-3" />
                  </button>
                </div>

                <div className="flex items-center justify-between gap-2">
                  <span className="truncate text-[11px] text-slate-500 dark:text-zinc-400">
                    {summarizeNodeConfig(node, driveNameById, taskNameById)}
                  </span>
                  {run && (
                    <span
                      title={run.summary}
                      className={`shrink-0 rounded px-1 py-0.5 font-mono text-[10px] font-medium ${
                        run.status === 'success'
                          ? 'bg-emerald-50 text-emerald-700 dark:bg-emerald-950/60 dark:text-emerald-300'
                          : run.status === 'failed'
                          ? 'bg-rose-50 text-rose-700 dark:bg-rose-950/60 dark:text-rose-300'
                          : 'bg-slate-100 text-slate-500 dark:bg-zinc-800 dark:text-zinc-400'
                      }`}
                    >
                      {run.status === 'success'
                        ? `✓ ${run.duration_ms}ms`
                        : run.status === 'failed'
                        ? '✗ 失败'
                        : '跳过'}
                    </span>
                  )}
                </div>
              </div>

              {/* Output port(s) (right) */}
              {isCond ? (
                <>
                  <button
                    type="button"
                    title="拖拽 True 分支连线"
                    onPointerDown={(e) => {
                      e.stopPropagation();
                      const off = getOutputPortOffset(node.kind, 'true');
                      setWiring({
                        sourceId: node.id,
                        sourcePort: 'true',
                        startX: node.x + off.dx,
                        startY: node.y + off.dy,
                        curX: node.x + off.dx,
                        curY: node.y + off.dy,
                      });
                    }}
                    style={{ top: '30%' }}
                    className="absolute -right-2.5 -translate-y-1/2 h-5 w-5 rounded-full border-2 border-white dark:border-zinc-900 bg-emerald-500 text-[9px] font-bold text-white flex items-center justify-center hover:scale-125 transition-transform cursor-crosshair"
                  >
                    T
                  </button>
                  <button
                    type="button"
                    title="拖拽 False 分支连线"
                    onPointerDown={(e) => {
                      e.stopPropagation();
                      const off = getOutputPortOffset(node.kind, 'false');
                      setWiring({
                        sourceId: node.id,
                        sourcePort: 'false',
                        startX: node.x + off.dx,
                        startY: node.y + off.dy,
                        curX: node.x + off.dx,
                        curY: node.y + off.dy,
                      });
                    }}
                    style={{ top: '72%' }}
                    className="absolute -right-2.5 -translate-y-1/2 h-5 w-5 rounded-full border-2 border-white dark:border-zinc-900 bg-amber-500 text-[9px] font-bold text-white flex items-center justify-center hover:scale-125 transition-transform cursor-crosshair"
                  >
                    F
                  </button>
                </>
              ) : (
                <button
                  type="button"
                  title="拖拽输出连线"
                  onPointerDown={(e) => {
                    e.stopPropagation();
                    const off = getOutputPortOffset(node.kind, 'out');
                    setWiring({
                      sourceId: node.id,
                      sourcePort: 'out',
                      startX: node.x + off.dx,
                      startY: node.y + off.dy,
                      curX: node.x + off.dx,
                      curY: node.y + off.dy,
                    });
                  }}
                  className="absolute -right-2 top-1/2 -translate-y-1/2 h-4 w-4 rounded-full border-2 border-white dark:border-zinc-900 bg-blue-600 hover:scale-125 transition-transform cursor-crosshair"
                />
              )}
            </div>
          );
        })}
      </div>
    </div>
  );
}
