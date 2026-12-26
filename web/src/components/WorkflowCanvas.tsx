import { useCallback, useEffect, useRef, useState, type CSSProperties } from 'react';
import type { WorkflowEdge, WorkflowNode, WorkflowNodeRun } from '../types/workflows';
import { CanvasControls } from './workflows/canvas/CanvasControls';
import { CanvasEdgesLayer } from './workflows/canvas/CanvasEdgesLayer';
import { CanvasNodeCard } from './workflows/canvas/CanvasNodeCard';
import { CanvasPendingConnectionBanner } from './workflows/canvas/CanvasPendingConnectionBanner';
import { WorkflowCanvasProvider } from './workflows/canvas/WorkflowCanvasProvider';
import type { NodeMeta } from './workflows/canvas/nodeCatalog';
import { useCanvasViewport } from './workflows/canvas/useCanvasViewport';
import { useWorkflowCanvasInteractions } from './workflows/canvas/useWorkflowCanvasInteractions';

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
  const [liveMessage, setLiveMessage] = useState('');
  const announceRafRef = useRef<number | null>(null);

  const announce = useCallback((msg: string) => {
    if (announceRafRef.current !== null) {
      cancelAnimationFrame(announceRafRef.current);
      announceRafRef.current = null;
    }
    setLiveMessage('');
    announceRafRef.current = requestAnimationFrame(() => {
      announceRafRef.current = null;
      setLiveMessage(msg);
    });
  }, []);

  useEffect(() => {
    return () => {
      if (announceRafRef.current !== null) {
        cancelAnimationFrame(announceRafRef.current);
        announceRafRef.current = null;
      }
    };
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

  const {
    displayNodeById,
    edgeRefs,
    focusedEdgeId,
    setFocusedEdgeId,
    handleBlurEdge,
    pendingConnection,
    pendingSourceNode,
    cancelPendingConnection,
    handleDeleteEdge,
    handleAutoLayout,
    handleCanvasKeyDown,
    handleCanvasPointerDown,
    canvasContextValue,
  } = useWorkflowCanvasInteractions({
    nodes,
    edges,
    displayNodes,
    wiring,
    containerRef,
    suppressNextPortClickRef,
    driveNameById,
    taskNameById,
    onSelectNode,
    onSelectEdge,
    onMoveNode,
    onConnect,
    onDeleteNode,
    onDeleteEdge,
    onAutoLayout,
    setWiring,
    startNodeDrag,
    startPan,
    panBy,
    zoomBy,
    fitView,
    scheduleFitViewAfterLayout,
    announce,
  });

  const canvasTransformStyle: CSSProperties & { '--canvas-zoom': number } = {
    transform: `translate(${pan.x}px, ${pan.y}px) scale(${zoom})`,
    transformOrigin: '0 0',
    '--canvas-zoom': zoom,
  };

  return (
    <div
      ref={containerRef}
      tabIndex={0}
      role="region"
      aria-label="工作流画布"
      onKeyDown={handleCanvasKeyDown}
      onPointerDownCapture={(e) => {
        if (typeof e.button === 'number' && e.button !== 0) return;
        trackPointerDown(e.pointerId, e.clientX, e.clientY);
      }}
      onPointerDown={handleCanvasPointerDown}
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
        <CanvasPendingConnectionBanner
          sourceLabel={pendingSourceNode.label}
          sourcePort={pendingConnection.sourcePort}
          onCancel={cancelPendingConnection}
        />
      )}

      <div className="hidden sm:block pointer-events-none absolute bottom-3 left-3 z-20 max-w-[calc(100%-1.5rem)] rounded-md bg-surface-elevated/90 border border-border-default px-2.5 py-1 text-[11px] text-ink-muted shadow-sm backdrop-blur-sm">
        方向键平移画布或微调节点 · 点击或拖拽端口连线 · Delete 删除选中项
      </div>

      <div
        data-canvas-bg="1"
        data-testid="workflow-canvas-transform"
        style={canvasTransformStyle}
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
          onBlurEdge={handleBlurEdge}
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
