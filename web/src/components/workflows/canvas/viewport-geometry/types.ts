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
