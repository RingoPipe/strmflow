import React, { useMemo } from 'react';
import type { WorkflowEdge, WorkflowNode } from '../../../types/workflows';
import { CanvasEdgeDeleteButton } from './edges/CanvasEdgeDeleteButton';
import { CanvasEdgeItem } from './edges/CanvasEdgeItem';
import { CanvasEdgeMarkers } from './edges/CanvasEdgeMarkers';
import {
  computeSelectedEdgeMeta,
  getEdgeEndpoints,
  getEdgeHitStrokeWidth,
  getWiringPreviewStroke,
  makeBezier,
} from './edges/edgeGeometry';
import type { WiringState } from './useCanvasViewport';

interface CanvasEdgesLayerProps {
  edges: WorkflowEdge[];
  nodeById: Record<string, WorkflowNode>;
  selectedEdgeId: string | null;
  focusedEdgeId: string | null;
  wiring: WiringState | null;
  zoom?: number;
  edgeRefs: React.MutableRefObject<Record<string, SVGGElement | null>>;
  onSelectNode: (id: string | null) => void;
  onSelectEdge: (id: string | null) => void;
  onFocusEdge: (id: string | null) => void;
  onBlurEdge?: (id: string) => void;
  onDeleteEdge: (id: string) => void;
  announce: (msg: string) => void;
}

function areCanvasEdgesLayerPropsEqual(
  prev: CanvasEdgesLayerProps,
  next: CanvasEdgesLayerProps
): boolean {
  return (
    prev.edges === next.edges &&
    prev.nodeById === next.nodeById &&
    prev.selectedEdgeId === next.selectedEdgeId &&
    prev.focusedEdgeId === next.focusedEdgeId &&
    prev.wiring === next.wiring &&
    prev.edgeRefs === next.edgeRefs &&
    prev.onSelectNode === next.onSelectNode &&
    prev.onSelectEdge === next.onSelectEdge &&
    prev.onFocusEdge === next.onFocusEdge &&
    prev.onBlurEdge === next.onBlurEdge &&
    prev.onDeleteEdge === next.onDeleteEdge &&
    prev.announce === next.announce &&
    getEdgeHitStrokeWidth(prev.zoom ?? 1) === getEdgeHitStrokeWidth(next.zoom ?? 1)
  );
}

export const CanvasEdgesLayer = React.memo(function CanvasEdgesLayer({
  edges,
  nodeById,
  selectedEdgeId,
  focusedEdgeId,
  wiring,
  zoom = 1,
  edgeRefs,
  onSelectNode,
  onSelectEdge,
  onFocusEdge,
  onBlurEdge,
  onDeleteEdge,
  announce,
}: CanvasEdgesLayerProps) {
  const hitStrokeWidth = getEdgeHitStrokeWidth(zoom);
  const selectedEdgeMeta = useMemo(
    () => computeSelectedEdgeMeta(selectedEdgeId, edges, nodeById),
    [selectedEdgeId, edges, nodeById]
  );

  const staticEdgeElements = useMemo(
    () =>
      edges.map((e) => {
        const src = nodeById[e.source];
        const dst = nodeById[e.target];
        if (!src || !dst) return null;
        const { x1, y1, x2, y2 } = getEdgeEndpoints(e, src, dst);
        return (
          <CanvasEdgeItem
            key={e.id}
            edge={e}
            srcLabel={src.label}
            dstLabel={dst.label}
            pathData={makeBezier(x1, y1, x2, y2)}
            isSelected={selectedEdgeId === e.id}
            isFocused={focusedEdgeId === e.id}
            hitStrokeWidth={hitStrokeWidth}
            edgeRefs={edgeRefs}
            onSelectNode={onSelectNode}
            onSelectEdge={onSelectEdge}
            onFocusEdge={onFocusEdge}
            onBlurEdge={onBlurEdge}
            onDeleteEdge={onDeleteEdge}
            announce={announce}
          />
        );
      }),
    [
      edges,
      nodeById,
      selectedEdgeId,
      focusedEdgeId,
      hitStrokeWidth,
      edgeRefs,
      onFocusEdge,
      onBlurEdge,
      onSelectNode,
      onSelectEdge,
      onDeleteEdge,
      announce,
    ]
  );

  return (
    <>
      <svg className="overflow-visible absolute inset-0 pointer-events-none" width="1" height="1">
        <CanvasEdgeMarkers />

        {staticEdgeElements}

        {wiring && wiring.hasDragged && (
          <path
            d={makeBezier(wiring.startX, wiring.startY, wiring.curX, wiring.curY)}
            fill="none"
            stroke={getWiringPreviewStroke(wiring.sourcePort)}
            strokeWidth={2}
            strokeDasharray="6 4"
          />
        )}
      </svg>

      {selectedEdgeMeta && (
        <CanvasEdgeDeleteButton selectedEdge={selectedEdgeMeta} onDeleteEdge={onDeleteEdge} />
      )}
    </>
  );
}, areCanvasEdgesLayerPropsEqual);
