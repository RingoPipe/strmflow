import React, { useMemo } from 'react';
import { X } from 'lucide-react';
import type { WorkflowEdge, WorkflowNode } from '../../../types/workflows';
import { getOutputPortOffset } from '../../../utils/workflowHelpers';
import { NODE_H } from './nodeCatalog';
import type { WiringState } from './useCanvasViewport';

const EDGE_DELETE_HIT_SIZE = 'max(24px, calc(24px / var(--canvas-zoom, 1)))';

function getEdgeHitStrokeWidth(zoom: number): number {
  const safeZoom = Number.isFinite(zoom) && zoom > 0 ? zoom : 1;
  return Math.max(24, Math.ceil(24 / safeZoom));
}

function makeBezier(x1: number, y1: number, x2: number, y2: number): string {
  const delta = Math.max(55, Math.abs(x2 - x1) * 0.45);
  return `M ${x1} ${y1} C ${x1 + delta} ${y1}, ${x2 - delta} ${y2}, ${x2} ${y2}`;
}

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
  onDeleteEdge,
  announce,
}: CanvasEdgesLayerProps) {
  const hitStrokeWidth = getEdgeHitStrokeWidth(zoom);
  const selectedEdgeMeta = useMemo(() => {
    if (!selectedEdgeId) return null;
    const edge = edges.find((e) => e.id === selectedEdgeId);
    if (!edge) return null;
    const src = nodeById[edge.source];
    const dst = nodeById[edge.target];
    if (!src || !dst) return null;
    const outOff = getOutputPortOffset(src.kind, edge.source_port);
    const x1 = src.x + outOff.dx;
    const y1 = src.y + outOff.dy;
    const x2 = dst.x;
    const y2 = dst.y + NODE_H * 0.5;
    return {
      edge,
      src,
      dst,
      mx: (x1 + x2) / 2,
      my: (y1 + y2) / 2,
    };
  }, [selectedEdgeId, edges, nodeById]);

  const staticEdgeElements = useMemo(
    () =>
      edges.map((e) => {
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
        const focused = focusedEdgeId === e.id;
        const highlighted = selected || focused;
        const stroke = highlighted
          ? 'var(--focus-ring-color)'
          : e.source_port === 'true'
            ? 'var(--edge-true)'
            : e.source_port === 'false'
              ? 'var(--edge-false)'
              : 'var(--edge-default)';
        const marker = highlighted
          ? 'url(#wf-arrow-blue)'
          : e.source_port === 'true'
            ? 'url(#wf-arrow-green)'
            : e.source_port === 'false'
              ? 'url(#wf-arrow-amber)'
              : 'url(#wf-arrow-slate)';
        const branchSuffix =
          e.source_port === 'true'
            ? ' (True 分支)'
            : e.source_port === 'false'
              ? ' (False 分支)'
              : '';
        return (
          <g
            key={e.id}
            ref={(el) => {
              edgeRefs.current[e.id] = el;
            }}
            tabIndex={0}
            role="button"
            aria-pressed={selected}
            aria-label={`连线：${src.label}${branchSuffix} 到 ${dst.label}，按 Delete 删除`}
            onFocus={() => onFocusEdge(e.id)}
            onBlur={() => onFocusEdge(focusedEdgeId === e.id ? null : focusedEdgeId)}
            onKeyDown={(ev) => {
              if (ev.key === 'Enter' || ev.key === ' ') {
                ev.preventDefault();
                ev.stopPropagation();
                onSelectNode(null);
                onSelectEdge(e.id);
                announce(`已选中连线：${src.label}${branchSuffix} 到 ${dst.label}`);
              } else if (ev.key === 'Delete' || ev.key === 'Backspace') {
                ev.preventDefault();
                ev.stopPropagation();
                onDeleteEdge(e.id);
              }
            }}
            className="pointer-events-auto cursor-pointer"
          >
            {highlighted && (
              <path
                d={d}
                fill="none"
                stroke="var(--focus-ring-color)"
                strokeWidth={4.5}
                strokeLinecap="round"
                className="pointer-events-none"
              />
            )}
            <path
              d={d}
              fill="none"
              stroke="transparent"
              strokeWidth={hitStrokeWidth}
              onClick={(ev) => {
                ev.stopPropagation();
                onSelectNode(null);
                onSelectEdge(e.id);
                announce(`已选中连线：${src.label}${branchSuffix} 到 ${dst.label}`);
              }}
            />
            <path
              d={d}
              fill="none"
              stroke={stroke}
              strokeWidth={highlighted ? 2.6 : 2}
              strokeDasharray={e.source_port === 'false' ? '5 3' : undefined}
              markerEnd={marker}
              onClick={(ev) => {
                ev.stopPropagation();
                onSelectNode(null);
                onSelectEdge(e.id);
                announce(`已选中连线：${src.label}${branchSuffix} 到 ${dst.label}`);
              }}
            />
          </g>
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
      onSelectNode,
      onSelectEdge,
      onDeleteEdge,
      announce,
    ]
  );

  return (
    <>
      <svg className="overflow-visible absolute inset-0 pointer-events-none" width="1" height="1">
        <defs>
          <marker
            id="wf-arrow-slate"
            markerWidth="8"
            markerHeight="8"
            refX="7"
            refY="4"
            orient="auto"
          >
            <path d="M0,1 L7,4 L0,7 Z" fill="var(--edge-default)" />
          </marker>
          <marker
            id="wf-arrow-blue"
            markerWidth="8"
            markerHeight="8"
            refX="7"
            refY="4"
            orient="auto"
          >
            <path d="M0,1 L7,4 L0,7 Z" fill="var(--focus-ring-color)" />
          </marker>
          <marker
            id="wf-arrow-green"
            markerWidth="8"
            markerHeight="8"
            refX="7"
            refY="4"
            orient="auto"
          >
            <path d="M0,1 L7,4 L0,7 Z" fill="var(--edge-true)" />
          </marker>
          <marker
            id="wf-arrow-amber"
            markerWidth="8"
            markerHeight="8"
            refX="7"
            refY="4"
            orient="auto"
          >
            <path d="M0,1 L7,4 L0,7 Z" fill="var(--edge-false)" />
          </marker>
        </defs>

        {staticEdgeElements}

        {wiring && wiring.hasDragged && (
          <path
            d={makeBezier(wiring.startX, wiring.startY, wiring.curX, wiring.curY)}
            fill="none"
            stroke={
              wiring.sourcePort === 'true'
                ? 'var(--edge-true)'
                : wiring.sourcePort === 'false'
                  ? 'var(--edge-false)'
                  : 'var(--edge-active)'
            }
            strokeWidth={2}
            strokeDasharray="6 4"
          />
        )}
      </svg>

      {selectedEdgeMeta && (
        <button
          type="button"
          title="删除连线"
          aria-label={`删除连线：${selectedEdgeMeta.src.label} 到 ${selectedEdgeMeta.dst.label}`}
          style={{
            left: selectedEdgeMeta.mx,
            top: selectedEdgeMeta.my,
            minWidth: EDGE_DELETE_HIT_SIZE,
            minHeight: EDGE_DELETE_HIT_SIZE,
          }}
          onPointerDown={(e) => e.stopPropagation()}
          onClick={(e) => {
            e.stopPropagation();
            onDeleteEdge(selectedEdgeMeta.edge.id);
          }}
          className="group absolute z-10 -translate-x-1/2 -translate-y-1/2 inline-flex items-center justify-center rounded-full focus-visible:outline-focus-ring-danger"
        >
          <span
            aria-hidden="true"
            className="flex h-6 w-6 items-center justify-center rounded-full bg-rose-500 group-hover:bg-rose-600 text-white shadow-sm transition-colors"
          >
            <X className="h-3.5 w-3.5" />
          </span>
        </button>
      )}
    </>
  );
}, areCanvasEdgesLayerPropsEqual);
