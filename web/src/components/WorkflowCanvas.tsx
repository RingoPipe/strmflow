import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { WorkflowEdge, WorkflowNode, WorkflowNodeRun } from '../types';
import { CanvasControls } from './workflows/canvas/CanvasControls';
import { CanvasEdgesLayer } from './workflows/canvas/CanvasEdgesLayer';
import { CanvasNodeCard } from './workflows/canvas/CanvasNodeCard';
import { WorkflowCanvasProvider } from './workflows/canvas/WorkflowCanvasProvider';
import {
  NODE_H,
  NODE_W,
  WORKFLOW_NODE_CATALOG,
  getNodeMeta,
  isTriggerNode,
} from './workflows/canvas/nodeCatalog';
import type { NodeMeta } from './workflows/canvas/nodeCatalog';
import { useCanvasViewport } from './workflows/canvas/useCanvasViewport';

export { NODE_H, NODE_W, WORKFLOW_NODE_CATALOG, getNodeMeta, isTriggerNode };
export type { NodeMeta };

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
  const nodeRefs = useRef<Record<string, HTMLElement | null>>({});
  const edgeRefs = useRef<Record<string, SVGGElement | null>>({});

  const [liveMessage, setLiveMessage] = useState('');
  const [focusedEdgeId, setFocusedEdgeId] = useState<string | null>(null);
  const [pendingConnection, setPendingConnection] = useState<{
    sourceId: string;
    sourcePort: string;
  } | null>(null);

  const announce = useCallback((msg: string) => {
    setLiveMessage('');
    requestAnimationFrame(() => setLiveMessage(msg));
  }, []);

  const {
    containerRef,
    suppressNextPortClickRef,
    pan,
    zoom,
    wiring,
    displayNodes,
    setWiring,
    startNodeDrag,
    startPan,
    trackPointerDown,
    panBy,
    zoomBy,
    fitView,
    scheduleFitViewAfterLayout,
  } = useCanvasViewport({ nodes, onMoveNode, announce });

  const displayNodeById = useMemo(() => {
    const m: Record<string, WorkflowNode> = {};
    for (const n of displayNodes) m[n.id] = n;
    return m;
  }, [displayNodes]);

  const displayNodeByIdRef = useRef(displayNodeById);
  displayNodeByIdRef.current = displayNodeById;

  const registerNodeRef = useCallback((id: string, el: HTMLElement | null) => {
    nodeRefs.current[id] = el;
  }, []);

  const clearWiring = useCallback(() => {
    setWiring(null);
  }, [setWiring]);

  const activeWireSourceId = wiring?.hasDragged ? wiring.sourceId : null;
  const activeWireSourcePort = wiring?.hasDragged ? wiring.sourcePort : null;
  const activeWire = useMemo(
    () =>
      activeWireSourceId && activeWireSourcePort
        ? { sourceId: activeWireSourceId, sourcePort: activeWireSourcePort }
        : null,
    [activeWireSourceId, activeWireSourcePort]
  );

  useEffect(() => {
    if (pendingConnection && !displayNodeById[pendingConnection.sourceId]) {
      setPendingConnection(null);
    }
  }, [pendingConnection, displayNodeById]);

  const formatPortLabel = (port: string) => {
    if (port === 'true') return 'True 分支';
    if (port === 'false') return 'False 分支';
    return '输出端口';
  };

  const togglePendingConnection = useCallback(
    (sourceNode: WorkflowNode, sourcePort: string) => {
      if (
        pendingConnection &&
        pendingConnection.sourceId === sourceNode.id &&
        pendingConnection.sourcePort === sourcePort
      ) {
        setPendingConnection(null);
        announce(`已取消从「${sourceNode.label}」连线`);
        return;
      }
      setPendingConnection({ sourceId: sourceNode.id, sourcePort });
      announce(
        `正在从「${sourceNode.label}」${formatPortLabel(sourcePort)}连线，请选择目标节点左侧输入端口或按 Esc 取消`
      );
    },
    [pendingConnection, announce]
  );

  const completeConnection = useCallback(
    (sourceId: string, sourcePort: string, targetNode: WorkflowNode) => {
      if (sourceId === targetNode.id) {
        announce('不能将节点连接到自身');
        return false;
      }
      if (isTriggerNode(targetNode.kind)) {
        announce('不能将连线指向触发器节点');
        return false;
      }
      const exists = edges.some(
        (e) => e.source === sourceId && e.source_port === sourcePort && e.target === targetNode.id
      );
      if (exists) {
        announce('该连线已存在');
        return false;
      }
      const srcLabel = displayNodeByIdRef.current[sourceId]?.label || sourceId;
      onConnect(sourceId, sourcePort, targetNode.id);
      setPendingConnection(null);
      announce(`已连接「${srcLabel}」到「${targetNode.label}」`);
      return true;
    },
    [edges, onConnect, announce]
  );

  const handleDeleteNode = useCallback(
    (id: string) => {
      const idx = nodes.findIndex((n) => n.id === id);
      const label = displayNodeByIdRef.current[id]?.label || id;
      const nextFocusNode = nodes[idx + 1] || nodes[idx - 1] || null;
      if (pendingConnection?.sourceId === id) {
        setPendingConnection(null);
      }
      onDeleteNode(id);
      announce(`已删除节点「${label}」`);
      requestAnimationFrame(() => {
        if (nextFocusNode && nodeRefs.current[nextFocusNode.id]) {
          nodeRefs.current[nextFocusNode.id]?.focus();
        } else {
          containerRef.current?.focus();
        }
      });
    },
    [nodes, pendingConnection, onDeleteNode, announce, containerRef]
  );

  const handleDeleteEdge = useCallback(
    (id: string) => {
      const idx = edges.findIndex((e) => e.id === id);
      const edge = edges[idx];
      const nextFocusEdge = edges[idx + 1] || edges[idx - 1] || null;
      const srcLabel = edge ? displayNodeByIdRef.current[edge.source]?.label || edge.source : '';
      const dstLabel = edge ? displayNodeByIdRef.current[edge.target]?.label || edge.target : '';
      onDeleteEdge(id);
      announce(
        srcLabel && dstLabel ? `已删除「${srcLabel}」到「${dstLabel}」的连线` : '已删除连线'
      );
      requestAnimationFrame(() => {
        if (nextFocusEdge && edgeRefs.current[nextFocusEdge.id]) {
          edgeRefs.current[nextFocusEdge.id]?.focus();
        } else {
          containerRef.current?.focus();
        }
      });
    },
    [edges, onDeleteEdge, announce, containerRef]
  );

  const handleAutoLayout = useCallback(() => {
    onAutoLayout();
    scheduleFitViewAfterLayout();
  }, [onAutoLayout, scheduleFitViewAfterLayout]);

  const pendingSourceNode = pendingConnection ? displayNodeById[pendingConnection.sourceId] : null;

  const canvasContextValue = useMemo(
    () => ({
      driveNameById,
      taskNameById,
      pendingConnection,
      activeWire,
      suppressNextPortClickRef,
      nodeRef: registerNodeRef,
      onSelectNode,
      onSelectEdge,
      onStartDrag: startNodeDrag,
      onMoveNode,
      onDeleteNode: handleDeleteNode,
      onStartWiring: setWiring,
      onClearWiring: clearWiring,
      onTogglePendingConnection: togglePendingConnection,
      onCompleteConnection: completeConnection,
      announce,
    }),
    [
      driveNameById,
      taskNameById,
      pendingConnection,
      activeWire,
      suppressNextPortClickRef,
      registerNodeRef,
      onSelectNode,
      onSelectEdge,
      startNodeDrag,
      onMoveNode,
      handleDeleteNode,
      setWiring,
      clearWiring,
      togglePendingConnection,
      completeConnection,
      announce,
    ]
  );

  return (
    <div
      ref={containerRef}
      tabIndex={0}
      role="region"
      aria-label="工作流画布"
      onKeyDown={(e) => {
        if (e.key === 'Escape' && pendingConnection) {
          e.preventDefault();
          e.stopPropagation();
          setPendingConnection(null);
          announce('已取消连线');
          return;
        }
        if (e.target !== e.currentTarget) return;
        const step = e.shiftKey ? 120 : 40;
        if (e.key === 'ArrowUp') {
          e.preventDefault();
          panBy(0, step, '向上平移画布');
        } else if (e.key === 'ArrowDown') {
          e.preventDefault();
          panBy(0, -step, '向下平移画布');
        } else if (e.key === 'ArrowLeft') {
          e.preventDefault();
          panBy(step, 0, '向左平移画布');
        } else if (e.key === 'ArrowRight') {
          e.preventDefault();
          panBy(-step, 0, '向右平移画布');
        } else if (e.key === '+' || e.key === '=') {
          e.preventDefault();
          zoomBy(0.1);
        } else if (e.key === '-' || e.key === '_') {
          e.preventDefault();
          zoomBy(-0.1);
        } else if (e.key === '0') {
          e.preventDefault();
          fitView();
        }
      }}
      onPointerDownCapture={(e) => {
        trackPointerDown(e.pointerId, e.clientX, e.clientY);
      }}
      onPointerDown={(e) => {
        if (e.target === e.currentTarget || (e.target as HTMLElement).dataset.canvasBg === '1') {
          onSelectNode(null);
          onSelectEdge(null);
          startPan(e.clientX, e.clientY);
        }
      }}
      className="relative h-full w-full overflow-hidden select-none touch-none sf-workflow-canvas cursor-grab active:cursor-grabbing focus-visible:outline-offset-[-2px]"
      style={{
        backgroundImage:
          'radial-gradient(circle, rgba(16,185,129,0.22) 1.05px, transparent 1.05px)',
        backgroundSize: `${20 * zoom}px ${20 * zoom}px`,
        backgroundPosition: `${pan.x}px ${pan.y}px`,
      }}
    >
      <div role="status" aria-live="polite" aria-atomic="true" className="sr-only">
        {liveMessage}
      </div>

      <CanvasControls
        zoom={zoom}
        onZoomBy={zoomBy}
        onFitView={fitView}
        onAutoLayout={handleAutoLayout}
        onPanBy={panBy}
      />

      {pendingConnection && pendingSourceNode && (
        <div
          onPointerDown={(e) => e.stopPropagation()}
          className="absolute bottom-3 left-3 sm:bottom-auto sm:top-14 z-20 max-w-[calc(100%-1.5rem)] flex flex-wrap items-center gap-2 rounded-lg border border-border-default bg-surface-card/95 px-3 py-1.5 text-xs text-ink-primary shadow-sm backdrop-blur-sm"
        >
          <span
            aria-hidden="true"
            className="h-2 w-2 rounded-full bg-indicator-good animate-pulse shrink-0"
          />
          <span>
            正在从「{pendingSourceNode.label}」
            {pendingConnection.sourcePort === 'true'
              ? ' (True 分支)'
              : pendingConnection.sourcePort === 'false'
                ? ' (False 分支)'
                : ''}
            连线 · 请点击目标节点左侧端口或按 Esc 取消
          </span>
          <button
            type="button"
            onClick={() => {
              setPendingConnection(null);
              announce('已取消连线');
            }}
            className="rounded border border-border-default bg-surface-subtle px-2 py-0.5 text-[11px] font-medium text-ink-secondary hover:text-ink-primary"
          >
            取消
          </button>
        </div>
      )}

      <div className="hidden sm:block pointer-events-none absolute bottom-3 left-3 z-20 max-w-[calc(100%-1.5rem)] rounded-md bg-surface-elevated/90 border border-border-default px-2.5 py-1 text-[11px] text-ink-muted shadow-sm backdrop-blur-sm">
        方向键平移画布或微调节点 · 点击或拖拽端口连线 · Delete 删除选中项
      </div>

      <div
        data-canvas-bg="1"
        data-testid="workflow-canvas-transform"
        style={
          {
            transform: `translate(${pan.x}px, ${pan.y}px) scale(${zoom})`,
            transformOrigin: '0 0',
            '--canvas-zoom': zoom,
          } as React.CSSProperties
        }
        className="absolute inset-0"
      >
        <CanvasEdgesLayer
          edges={edges}
          nodeById={displayNodeById}
          selectedEdgeId={selectedEdgeId}
          focusedEdgeId={focusedEdgeId}
          wiring={wiring}
          zoom={zoom}
          edgeRefs={edgeRefs}
          onSelectNode={onSelectNode}
          onSelectEdge={onSelectEdge}
          onFocusEdge={setFocusedEdgeId}
          onDeleteEdge={handleDeleteEdge}
          announce={announce}
        />

        <WorkflowCanvasProvider value={canvasContextValue}>
          {displayNodes.map((node) => (
            <CanvasNodeCard
              key={node.id}
              node={node}
              isSelected={selectedNodeId === node.id}
              run={nodeRunMap[node.id]}
            />
          ))}
        </WorkflowCanvasProvider>
      </div>
    </div>
  );
}
