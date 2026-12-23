import type { WorkflowEdge, WorkflowNode } from '../../../../types/workflows';
import { getOutputPortOffset } from '../../../../utils/workflowHelpers';
import { NODE_H } from '../nodeCatalog';
import type { WiringState } from '../useCanvasViewport';

export const EDGE_DELETE_HIT_SIZE = 'max(24px, calc(24px / var(--canvas-zoom, 1)))';

export interface EdgeEndpoints {
  x1: number;
  y1: number;
  x2: number;
  y2: number;
  mx: number;
  my: number;
}

export interface SelectedEdgeMeta {
  edge: WorkflowEdge;
  src: WorkflowNode;
  dst: WorkflowNode;
  mx: number;
  my: number;
}

export interface EdgeVisualStyle {
  stroke: string;
  marker: string;
  strokeDasharray: string | undefined;
}

export function getEdgeHitStrokeWidth(zoom: number): number {
  const safeZoom = Number.isFinite(zoom) && zoom > 0 ? zoom : 1;
  return Math.max(24, Math.ceil(24 / safeZoom));
}

export function makeBezier(x1: number, y1: number, x2: number, y2: number): string {
  const delta = Math.max(55, Math.abs(x2 - x1) * 0.45);
  return `M ${x1} ${y1} C ${x1 + delta} ${y1}, ${x2 - delta} ${y2}, ${x2} ${y2}`;
}

export function getEdgeEndpoints(
  edge: WorkflowEdge,
  src: WorkflowNode,
  dst: WorkflowNode
): EdgeEndpoints {
  const outOff = getOutputPortOffset(src.kind, edge.source_port);
  const x1 = src.x + outOff.dx;
  const y1 = src.y + outOff.dy;
  const x2 = dst.x;
  const y2 = dst.y + NODE_H * 0.5;
  return {
    x1,
    y1,
    x2,
    y2,
    mx: (x1 + x2) / 2,
    my: (y1 + y2) / 2,
  };
}

export function getEdgeVisualStyle(
  sourcePort: WorkflowEdge['source_port'],
  highlighted: boolean
): EdgeVisualStyle {
  const stroke = highlighted
    ? 'var(--focus-ring-color)'
    : sourcePort === 'true'
      ? 'var(--edge-true)'
      : sourcePort === 'false'
        ? 'var(--edge-false)'
        : 'var(--edge-default)';
  const marker = highlighted
    ? 'url(#wf-arrow-blue)'
    : sourcePort === 'true'
      ? 'url(#wf-arrow-green)'
      : sourcePort === 'false'
        ? 'url(#wf-arrow-amber)'
        : 'url(#wf-arrow-slate)';
  return {
    stroke,
    marker,
    strokeDasharray: sourcePort === 'false' ? '5 3' : undefined,
  };
}

export function getWiringPreviewStroke(sourcePort: WiringState['sourcePort']): string {
  if (sourcePort === 'true') {
    return 'var(--edge-true)';
  }
  if (sourcePort === 'false') {
    return 'var(--edge-false)';
  }
  return 'var(--edge-active)';
}

export function getEdgeBranchSuffix(sourcePort: WorkflowEdge['source_port']): string {
  if (sourcePort === 'true') {
    return ' (True 分支)';
  }
  if (sourcePort === 'false') {
    return ' (False 分支)';
  }
  return '';
}

export function getEdgeAriaLabel(
  srcLabel: string,
  dstLabel: string,
  sourcePort: WorkflowEdge['source_port']
): string {
  const branchSuffix = getEdgeBranchSuffix(sourcePort);
  return `连线：${srcLabel}${branchSuffix} 到 ${dstLabel}，按 Delete 删除`;
}

export function getEdgeSelectedAnnouncement(
  srcLabel: string,
  dstLabel: string,
  sourcePort: WorkflowEdge['source_port']
): string {
  const branchSuffix = getEdgeBranchSuffix(sourcePort);
  return `已选中连线：${srcLabel}${branchSuffix} 到 ${dstLabel}`;
}

export function computeSelectedEdgeMeta(
  selectedEdgeId: string | null,
  edges: WorkflowEdge[],
  nodeById: Record<string, WorkflowNode>
): SelectedEdgeMeta | null {
  if (!selectedEdgeId) return null;
  const edge = edges.find((e) => e.id === selectedEdgeId);
  if (!edge) return null;
  const src = nodeById[edge.source];
  const dst = nodeById[edge.target];
  if (!src || !dst) return null;
  const { mx, my } = getEdgeEndpoints(edge, src, dst);
  return {
    edge,
    src,
    dst,
    mx,
    my,
  };
}
