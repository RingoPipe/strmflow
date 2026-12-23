import {
  MAX_ZOOM,
  MIN_ZOOM,
  type ActivePanState,
  type ActivePinchState,
  type Point,
  type ViewportRect,
} from './types';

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
