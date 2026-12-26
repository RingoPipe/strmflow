import { useCallback, useEffect, useMemo, useState, type MutableRefObject } from 'react';
import type { WorkflowEdge, WorkflowNode } from '../../../../types/workflows';
import type { WiringState } from '../canvasViewportGeometry';
import { isTriggerNode } from '../nodeCatalog';

export interface PendingConnection {
  sourceId: string;
  sourcePort: string;
}

export function formatPortLabel(port: string): string {
  if (port === 'true') return 'True 分支';
  if (port === 'false') return 'False 分支';
  return '输出端口';
}

interface UseCanvasConnectionsOptions {
  edges: WorkflowEdge[];
  displayNodeById: Record<string, WorkflowNode>;
  displayNodeByIdRef: MutableRefObject<Record<string, WorkflowNode>>;
  wiring: WiringState | null;
  setWiring: (next: WiringState | null) => void;
  onConnect: (source: string, sourcePort: string, target: string) => void;
  announce: (msg: string) => void;
}

export function useCanvasConnections({
  edges,
  displayNodeById,
  displayNodeByIdRef,
  wiring,
  setWiring,
  onConnect,
  announce,
}: UseCanvasConnectionsOptions) {
  const [pendingConnection, setPendingConnection] = useState<PendingConnection | null>(null);

  const clearWiring = useCallback(() => {
    setWiring(null);
  }, [setWiring]);

  const clearPendingConnection = useCallback(() => {
    setPendingConnection(null);
  }, []);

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
      announce('连线源节点已移除，已取消连线');
    }
  }, [pendingConnection, displayNodeById, announce]);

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
    [edges, displayNodeByIdRef, onConnect, announce]
  );

  const pendingSourceNode = pendingConnection ? displayNodeById[pendingConnection.sourceId] : null;

  return {
    pendingConnection,
    pendingSourceNode,
    activeWire,
    clearWiring,
    clearPendingConnection,
    cancelPendingConnection,
    togglePendingConnection,
    completeConnection,
  };
}
