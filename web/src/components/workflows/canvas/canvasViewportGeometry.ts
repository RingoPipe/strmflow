import type { WorkflowNode } from '../../../types/workflows';
import { NODE_H, NODE_W } from './nodeCatalog';

export interface WiringState {
  sourceId: string;
  sourcePort: string;
  startClientX: number;
  startClientY: number;
  startX: number;
  startY: number;
  curX: number;
  curY: number;
  hasDragged: boolean;
}

export interface Point {
  x: number;
  y: number;
}

export interface ViewportRect {
  left: number;
  top: number;
  width: number;
  height: number;
}

export interface DragPreview {
  id: string;
  x: number;
  y: number;
}

export interface ActiveDragState {
  id: string;
  startClientX: number;
  startClientY: number;
  origX: number;
  origY: number;
  lastX: number;
  lastY: number;
  hasMoved: boolean;
}

export interface ActivePanState {
  startClientX: number;
  startClientY: number;
  origPanX: number;
  origPanY: number;
}

export interface ActivePinchState {
  startDist: number;
  startZoom: number;
  startPanX: number;
  startPanY: number;
  startMidX: number;
  startMidY: number;
}

export interface PendingViewportCommit {
  pan: boolean;
  zoom: boolean;
  drag: boolean;
  wiring: boolean;
}

export const DEFAULT_PAN: Point = { x: 48, y: 48 };
export const MIN_ZOOM = 0.45;
export const MAX_ZOOM = 1.6;
export const NODE_GRID_SIZE = 10;
export const WIRING_DRAG_THRESHOLD = 4;
const FIT_VIEW_MIN_ZOOM = 0.55;
const FIT_VIEW_MAX_ZOOM = 1.05;
const FIT_VIEW_PADDING = 120;

export function clampZoom(z: number): number {
  return Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, Number(z.toFixed(2))));
}

export function clientToCanvasPoint(
  clientX: number,
  clientY: number,
  rect: Pick<ViewportRect, 'left' | 'top'> | null | undefined,
  pan: Point,
  zoom: number
): Point {
  if (!rect) return { x: 0, y: 0 };
  return {
    x: (clientX - rect.left - pan.x) / zoom,
    y: (clientY - rect.top - pan.y) / zoom,
  };
}

export function computeZoomAtClientPoint(
  curZoom: number,
  curPan: Point,
  nextZoomRaw: number,
  clientX: number,
  clientY: number,
  rect: Pick<ViewportRect, 'left' | 'top'> | null | undefined
): { zoom: number; pan: Point; anchored: boolean } {
  const nextZoom = clampZoom(nextZoomRaw);
  if (!rect || nextZoom === curZoom) {
    return { zoom: nextZoom, pan: curPan, anchored: false };
  }
  const px = clientX - rect.left;
  const py = clientY - rect.top;
  const worldX = (px - curPan.x) / curZoom;
  const worldY = (py - curPan.y) / curZoom;
  return {
    zoom: nextZoom,
    pan: {
      x: px - worldX * nextZoom,
      y: py - worldY * nextZoom,
    },
    anchored: true,
  };
}

export function computePinchTransform(
  pinch: ActivePinchState,
  p0: Point,
  p1: Point,
  rect: Pick<ViewportRect, 'left' | 'top'> | null | undefined
): { zoom: number; pan: Point | null } | null {
  const curDist = Math.hypot(p1.x - p0.x, p1.y - p0.y);
  if (curDist <= 0 || pinch.startDist <= 0) return null;
  const nextZoom = clampZoom(pinch.startZoom * (curDist / pinch.startDist));
  if (!rect) {
    return { zoom: nextZoom, pan: null };
  }
  const curMidX = (p0.x + p1.x) / 2;
  const curMidY = (p0.y + p1.y) / 2;
  const sx = pinch.startMidX - rect.left;
  const sy = pinch.startMidY - rect.top;
  const cx = curMidX - rect.left;
  const cy = curMidY - rect.top;
  const worldX = (sx - pinch.startPanX) / pinch.startZoom;
  const worldY = (sy - pinch.startPanY) / pinch.startZoom;
  return {
    zoom: nextZoom,
    pan: {
      x: cx - worldX * nextZoom,
      y: cy - worldY * nextZoom,
    },
  };
}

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

export function computePanPosition(
  panState: ActivePanState,
  clientX: number,
  clientY: number
): Point {
  return {
    x: panState.origPanX + (clientX - panState.startClientX),
    y: panState.origPanY + (clientY - panState.startClientY),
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
