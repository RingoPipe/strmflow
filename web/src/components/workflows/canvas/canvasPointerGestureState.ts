import type { Dispatch, MutableRefObject, SetStateAction } from 'react';
import type { WorkflowNode } from '../../../types/workflows';
import type {
  ActiveDragState,
  ActivePanState,
  ActivePinchState,
  DragPreview,
  PendingViewportCommit,
  Point,
  WiringState,
} from './canvasViewportGeometry';

export interface PointerGestureRefs {
  containerRef: MutableRefObject<HTMLDivElement | null>;
  panRef: MutableRefObject<Point>;
  zoomRef: MutableRefObject<number>;
  pendingCommitRef: MutableRefObject<PendingViewportCommit>;
  onMoveNodeRef: MutableRefObject<(id: string, x: number, y: number) => void>;
  suppressNextPortClickRef: MutableRefObject<boolean>;
  suppressNextPortClickTimerRef: MutableRefObject<ReturnType<typeof setTimeout> | null>;
  draggingNodeRef: MutableRefObject<ActiveDragState | null>;
  panningRef: MutableRefObject<ActivePanState | null>;
  wiringRef: MutableRefObject<WiringState | null>;
  activePointersRef: MutableRefObject<Map<number, Point>>;
  pinchRef: MutableRefObject<ActivePinchState | null>;
  gestureRectRef: MutableRefObject<DOMRect | null>;
}

export interface PointerGestureCallbacks {
  setPan: Dispatch<SetStateAction<Point>>;
  setZoom: Dispatch<SetStateAction<number>>;
  setDragPreview: Dispatch<SetStateAction<DragPreview | null>>;
  setWiring: Dispatch<SetStateAction<WiringState | null>>;
  scheduleFrame: () => void;
  cancelScheduledFrame: () => void;
}

export interface PointerGestureSession {
  refs: PointerGestureRefs;
  callbacks: PointerGestureCallbacks;
}

export function createActiveDragState(
  node: WorkflowNode,
  clientX: number,
  clientY: number
): ActiveDragState {
  return {
    id: node.id,
    startClientX: clientX,
    startClientY: clientY,
    origX: node.x,
    origY: node.y,
    lastX: node.x,
    lastY: node.y,
    hasMoved: false,
  };
}

export function createActivePanState(clientX: number, clientY: number, pan: Point): ActivePanState {
  return {
    startClientX: clientX,
    startClientY: clientY,
    origPanX: pan.x,
    origPanY: pan.y,
  };
}

export function createPinchStateFromPointers(
  pointers: Map<number, Point>,
  zoom: number,
  pan: Point
): ActivePinchState | null {
  const pts = Array.from(pointers.values());
  if (pts.length < 2) return null;
  const dist = Math.hypot(pts[1].x - pts[0].x, pts[1].y - pts[0].y);
  if (dist <= 0) return null;
  return {
    startDist: dist,
    startZoom: zoom,
    startPanX: pan.x,
    startPanY: pan.y,
    startMidX: (pts[0].x + pts[1].x) / 2,
    startMidY: (pts[0].y + pts[1].y) / 2,
  };
}

export function resetPendingCommits(pending: PendingViewportCommit): void {
  pending.pan = false;
  pending.zoom = false;
  pending.drag = false;
  pending.wiring = false;
}

export function flushPendingViewportCommit(
  refs: Pick<
    PointerGestureRefs,
    'pendingCommitRef' | 'zoomRef' | 'panRef' | 'draggingNodeRef' | 'wiringRef'
  >,
  callbacks: Pick<PointerGestureCallbacks, 'setZoom' | 'setPan' | 'setDragPreview' | 'setWiring'>
): void {
  const pending = refs.pendingCommitRef.current;
  if (pending.zoom) {
    pending.zoom = false;
    callbacks.setZoom(refs.zoomRef.current);
  }
  if (pending.pan) {
    pending.pan = false;
    callbacks.setPan(refs.panRef.current);
  }
  if (pending.drag) {
    pending.drag = false;
    const activeDrag = refs.draggingNodeRef.current;
    if (activeDrag && activeDrag.hasMoved) {
      callbacks.setDragPreview({ id: activeDrag.id, x: activeDrag.lastX, y: activeDrag.lastY });
    }
  }
  if (pending.wiring) {
    pending.wiring = false;
    if (refs.wiringRef.current) {
      callbacks.setWiring(refs.wiringRef.current);
    }
  }
}

export function reconcilePendingViewportOnPointerEnd(
  commitDrag: boolean,
  refs: Pick<PointerGestureRefs, 'pendingCommitRef' | 'zoomRef' | 'panRef'>,
  callbacks: Pick<PointerGestureCallbacks, 'setZoom' | 'setPan'>
): void {
  const pending = refs.pendingCommitRef.current;
  pending.drag = false;
  pending.wiring = false;

  if (commitDrag) {
    if (pending.zoom) {
      pending.zoom = false;
      callbacks.setZoom(refs.zoomRef.current);
    }
    if (pending.pan) {
      pending.pan = false;
      callbacks.setPan(refs.panRef.current);
    }
    return;
  }

  if (pending.zoom) {
    pending.zoom = false;
    callbacks.setZoom((prev) => {
      refs.zoomRef.current = prev;
      return prev;
    });
  }
  if (pending.pan) {
    pending.pan = false;
    callbacks.setPan((prev) => {
      refs.panRef.current = prev;
      return prev;
    });
  }
}
