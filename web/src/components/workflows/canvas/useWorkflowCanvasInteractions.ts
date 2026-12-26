import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { WorkflowNode } from '../../../types/workflows';
import type { UseWorkflowCanvasInteractionsOptions } from './interactions/types';
import { useCanvasConnections, type PendingConnection } from './interactions/useCanvasConnections';
import { useCanvasDeletionHandlers } from './interactions/useCanvasDeletionHandlers';
import { useCanvasSurfaceHandlers } from './interactions/useCanvasSurfaceHandlers';
import { useWorkflowCanvasContextValue } from './interactions/useWorkflowCanvasContextValue';

export type { PendingConnection };

export function useWorkflowCanvasInteractions({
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
}: UseWorkflowCanvasInteractionsOptions) {
  const nodeRefs = useRef<Record<string, HTMLElement | null>>({});
  const edgeRefs = useRef<Record<string, SVGGElement | null>>({});
  const [focusedEdgeId, setFocusedEdgeId] = useState<string | null>(null);

  const displayNodeById = useMemo(() => {
    const m: Record<string, WorkflowNode> = {};
    for (const n of displayNodes) m[n.id] = n;
    return m;
  }, [displayNodes]);

  const displayNodeByIdRef = useRef(displayNodeById);
  displayNodeByIdRef.current = displayNodeById;

  const registerNodeRef = useCallback((id: string, el: HTMLElement | null) => {
    if (el) {
      nodeRefs.current[id] = el;
    } else {
      delete nodeRefs.current[id];
    }
  }, []);

  const handleBlurEdge = useCallback((id: string) => {
    setFocusedEdgeId((prev) => (prev === id ? null : prev));
  }, []);

  useEffect(() => {
    if (focusedEdgeId && !edges.some((e) => e.id === focusedEdgeId)) {
      setFocusedEdgeId(null);
    }
  }, [edges, focusedEdgeId]);

  const {
    pendingConnection,
    pendingSourceNode,
    activeWire,
    clearWiring,
    clearPendingConnection,
    cancelPendingConnection,
    togglePendingConnection,
    completeConnection,
  } = useCanvasConnections({
    edges,
    displayNodeById,
    displayNodeByIdRef,
    wiring,
    setWiring,
    onConnect,
    announce,
  });

  const { handleDeleteNode, handleDeleteEdge } = useCanvasDeletionHandlers({
    nodes,
    edges,
    displayNodeByIdRef,
    nodeRefs,
    edgeRefs,
    containerRef,
    pendingConnectionSourceId: pendingConnection?.sourceId ?? null,
    clearPendingConnection,
    onDeleteNode,
    onDeleteEdge,
    announce,
  });

  const { handleAutoLayout, handleCanvasKeyDown, handleCanvasPointerDown } =
    useCanvasSurfaceHandlers({
      hasPendingConnection: pendingConnection !== null,
      cancelPendingConnection,
      onSelectNode,
      onSelectEdge,
      onAutoLayout,
      startPan,
      panBy,
      zoomBy,
      fitView,
      scheduleFitViewAfterLayout,
    });

  const canvasContextValue = useWorkflowCanvasContextValue({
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
  });

  return {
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
  };
}
