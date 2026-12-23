import type { WorkflowNode } from '../../../../types/workflows';
import { NODE_H, NODE_W } from '../nodeCatalog';
import {
  DEFAULT_PAN,
  NODE_GRID_SIZE,
  type ActiveDragState,
  type DragPreview,
  type Point,
  type ViewportRect,
} from './types';

const FIT_VIEW_MIN_ZOOM = 0.55;
const FIT_VIEW_MAX_ZOOM = 1.05;
const FIT_VIEW_PADDING = 120;

export function computeSnappedNodePosition(
  drag: ActiveDragState,
  clientX: number,
  clientY: number,
  zoom: number
): Point {
  const dx = (clientX - drag.startClientX) / zoom;
  const dy = (clientY - drag.startClientY) / zoom;
  return {
    x: Math.round((drag.origX + dx) / NODE_GRID_SIZE) * NODE_GRID_SIZE,
    y: Math.round((drag.origY + dy) / NODE_GRID_SIZE) * NODE_GRID_SIZE,
  };
}

export function computeFitViewTransform(
  nodes: WorkflowNode[],
  rect: Pick<ViewportRect, 'width' | 'height'> | null | undefined
): { pan: Point; zoom: number; rawZoom: number; isReset: boolean } {
  if (!rect || nodes.length === 0) {
    return {
      pan: { ...DEFAULT_PAN },
      zoom: 1,
      rawZoom: 1,
      isReset: true,
    };
  }
  const minX = Math.min(...nodes.map((n) => n.x));
  const minY = Math.min(...nodes.map((n) => n.y));
  const maxX = Math.max(...nodes.map((n) => n.x + NODE_W));
  const maxY = Math.max(...nodes.map((n) => n.y + NODE_H));
  const w = Math.max(1, maxX - minX + FIT_VIEW_PADDING);
  const h = Math.max(1, maxY - minY + FIT_VIEW_PADDING);
  const nextZoom = Math.max(
    FIT_VIEW_MIN_ZOOM,
    Math.min(FIT_VIEW_MAX_ZOOM, Math.min(rect.width / w, rect.height / h))
  );
  const roundedZoom = Number(nextZoom.toFixed(2));
  const nextPan = {
    x: Math.round((rect.width - (maxX - minX) * nextZoom) / 2 - minX * nextZoom),
    y: Math.round((rect.height - (maxY - minY) * nextZoom) / 2 - minY * nextZoom),
  };
  return {
    pan: nextPan,
    zoom: roundedZoom,
    rawZoom: nextZoom,
    isReset: false,
  };
}

export function applyDragPreviewToNodes(
  nodes: WorkflowNode[],
  dragPreview: DragPreview | null
): WorkflowNode[] {
  if (!dragPreview) return nodes;
  return nodes.map((n) =>
    n.id === dragPreview.id ? { ...n, x: dragPreview.x, y: dragPreview.y } : n
  );
}
