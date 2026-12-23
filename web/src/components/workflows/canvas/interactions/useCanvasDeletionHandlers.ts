import { useCallback, type MutableRefObject } from 'react';
import type { WorkflowEdge, WorkflowNode } from '../../../../types/workflows';

interface UseCanvasDeletionHandlersOptions {
  nodes: WorkflowNode[];
  edges: WorkflowEdge[];
  displayNodeByIdRef: MutableRefObject<Record<string, WorkflowNode>>;
  nodeRefs: MutableRefObject<Record<string, HTMLElement | null>>;
  edgeRefs: MutableRefObject<Record<string, SVGGElement | null>>;
  containerRef: MutableRefObject<HTMLDivElement | null>;
  pendingConnectionSourceId: string | null;
  clearPendingConnection: () => void;
  onDeleteNode: (id: string) => void;
  onDeleteEdge: (id: string) => void;
  announce: (msg: string) => void;
}

export function useCanvasDeletionHandlers({
  nodes,
  edges,
  displayNodeByIdRef,
  nodeRefs,
  edgeRefs,
  containerRef,
  pendingConnectionSourceId,
  clearPendingConnection,
  onDeleteNode,
  onDeleteEdge,
  announce,
}: UseCanvasDeletionHandlersOptions) {
  const handleDeleteNode = useCallback(
    (id: string) => {
      const idx = nodes.findIndex((n) => n.id === id);
      const label = displayNodeByIdRef.current[id]?.label || id;
      const nextFocusNode = nodes[idx + 1] || nodes[idx - 1] || null;
      if (pendingConnectionSourceId === id) {
        clearPendingConnection();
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
    [
      nodes,
      displayNodeByIdRef,
      nodeRefs,
      containerRef,
      pendingConnectionSourceId,
      clearPendingConnection,
      onDeleteNode,
      announce,
    ]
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
    [edges, displayNodeByIdRef, edgeRefs, containerRef, onDeleteEdge, announce]
  );

  return {
    handleDeleteNode,
    handleDeleteEdge,
  };
}
