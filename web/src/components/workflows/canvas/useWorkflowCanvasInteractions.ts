import {
  useCallback,
  useEffect,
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
import { isTriggerNode } from './nodeCatalog';
import type { WorkflowCanvasContextValue } from './workflowCanvasContext';

export interface PendingConnection {
  sourceId: string;
  sourcePort: string;
}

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

function formatPortLabel(port: string): string {
  if (port === 'true') return 'True 分支';
  if (port === 'false') return 'False 分支';
  return '输出端口';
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
  const [pendingConnection, setPendingConnection] = useState<PendingConnection | null>(null);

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

  const cancelPendingConnection = useCallback(() => {
    setPendingConnection(null);
    announce('已取消连线');
  }, [announce]);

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

  const pendingSourceNode = pendingConnection ? displayNodeById[pendingConnection.sourceId] : null;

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
