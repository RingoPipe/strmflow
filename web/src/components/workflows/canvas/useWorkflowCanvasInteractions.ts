import {
  useCallback,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type MutableRefObject,
  type PointerEvent as ReactPointerEvent,
} from 'react';
import type { WorkflowEdge, WorkflowNode } from '../../../types/workflows';
import { handleCanvasKeyDownEvent } from './canvasKeyboardNavigation';
import type { WiringState } from './canvasViewportGeometry';
import { useCanvasConnections, type PendingConnection } from './interactions/useCanvasConnections';
import { useCanvasDeletionHandlers } from './interactions/useCanvasDeletionHandlers';
import type { WorkflowCanvasContextValue } from './workflowCanvasContext';

export type { PendingConnection };

interface UseWorkflowCanvasInteractionsOptions {
  nodes: WorkflowNode[];
  edges: WorkflowEdge[];
  displayNodes: WorkflowNode[];
  wiring: WiringState | null;
  containerRef: MutableRefObject<HTMLDivElement | null>;
  suppressNextPortClickRef: MutableRefObject<boolean>;
  driveNameById: Record<string, string>;
  taskNameById: Record<string, string>;
  onSelectNode: (id: string | null) => void;
  onSelectEdge: (id: string | null) => void;
  onMoveNode: (id: string, x: number, y: number) => void;
  onConnect: (source: string, sourcePort: string, target: string) => void;
  onDeleteNode: (id: string) => void;
  onDeleteEdge: (id: string) => void;
  onAutoLayout: () => void;
  setWiring: (next: WiringState | null) => void;
  startNodeDrag: (node: WorkflowNode, clientX: number, clientY: number) => void;
  startPan: (clientX: number, clientY: number) => void;
  panBy: (dx: number, dy: number, directionLabel: string) => void;
  zoomBy: (delta: number) => void;
  fitView: () => void;
  scheduleFitViewAfterLayout: () => void;
  announce: (msg: string) => void;
}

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
    nodeRefs.current[id] = el;
  }, []);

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

  const handleAutoLayout = useCallback(() => {
    onAutoLayout();
    scheduleFitViewAfterLayout();
  }, [onAutoLayout, scheduleFitViewAfterLayout]);

  const handleCanvasKeyDown = useCallback(
    (e: KeyboardEvent<HTMLDivElement>) => {
      handleCanvasKeyDownEvent(e, {
        hasPendingConnection: pendingConnection !== null,
        onCancelPendingConnection: cancelPendingConnection,
        onPanBy: panBy,
        onZoomBy: zoomBy,
        onFitView: fitView,
      });
    },
    [pendingConnection, cancelPendingConnection, panBy, zoomBy, fitView]
  );

  const handleCanvasPointerDown = useCallback(
    (e: ReactPointerEvent<HTMLDivElement>) => {
      if (e.target === e.currentTarget || (e.target as HTMLElement).dataset.canvasBg === '1') {
        onSelectNode(null);
        onSelectEdge(null);
        startPan(e.clientX, e.clientY);
      }
    },
    [onSelectNode, onSelectEdge, startPan]
  );

  const canvasContextValue = useMemo<WorkflowCanvasContextValue>(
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

  return {
    displayNodeById,
    edgeRefs,
    focusedEdgeId,
    setFocusedEdgeId,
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
