import {
  clientToCanvasPoint,
  computePanPosition,
  computePinchTransform,
  computeSnappedNodePosition,
  WIRING_DRAG_THRESHOLD,
  type WiringState,
} from './canvasViewportGeometry';
import {
  reconcilePendingViewportOnPointerEnd,
  type PointerGestureSession,
} from './canvasPointerGestureState';

function applyPinchMove(session: PointerGestureSession): boolean {
  const { refs, callbacks } = session;
  const pointers = refs.activePointersRef.current;
  if (!refs.pinchRef.current || pointers.size < 2) return false;

  const pts = Array.from(pointers.values());
  const rect = refs.gestureRectRef.current ?? refs.containerRef.current?.getBoundingClientRect();
  const transform = computePinchTransform(refs.pinchRef.current, pts[0], pts[1], rect);
  if (transform) {
    refs.zoomRef.current = transform.zoom;
    refs.pendingCommitRef.current.zoom = true;
    if (transform.pan) {
      refs.panRef.current = transform.pan;
      refs.pendingCommitRef.current.pan = true;
    }
    callbacks.scheduleFrame();
  }
  return true;
}

function applyNodeDragMove(e: PointerEvent, session: PointerGestureSession): boolean {
  const { refs, callbacks } = session;
  const activeDrag = refs.draggingNodeRef.current;
  if (!activeDrag) return false;

  const nextPos = computeSnappedNodePosition(
    activeDrag,
    e.clientX,
    e.clientY,
    refs.zoomRef.current
  );
  if (nextPos.x !== activeDrag.lastX || nextPos.y !== activeDrag.lastY) {
    activeDrag.lastX = nextPos.x;
    activeDrag.lastY = nextPos.y;
    activeDrag.hasMoved = true;
    refs.pendingCommitRef.current.drag = true;
    callbacks.scheduleFrame();
  }
  return true;
}

function applyPanMove(e: PointerEvent, session: PointerGestureSession): boolean {
  const { refs, callbacks } = session;
  const activePan = refs.panningRef.current;
  if (!activePan) return false;

  refs.panRef.current = computePanPosition(activePan, e.clientX, e.clientY);
  refs.pendingCommitRef.current.pan = true;
  callbacks.scheduleFrame();
  return true;
}

function applyWiringMove(e: PointerEvent, session: PointerGestureSession): void {
  const { refs, callbacks } = session;
  const activeWire = refs.wiringRef.current;
  if (!activeWire) return;

  const dist = Math.hypot(e.clientX - activeWire.startClientX, e.clientY - activeWire.startClientY);
  if (!activeWire.hasDragged && dist <= WIRING_DRAG_THRESHOLD) return;

  const rect = refs.gestureRectRef.current ?? refs.containerRef.current?.getBoundingClientRect();
  const pt = clientToCanvasPoint(
    e.clientX,
    e.clientY,
    rect,
    refs.panRef.current,
    refs.zoomRef.current
  );
  const nextWire: WiringState = {
    ...activeWire,
    curX: pt.x,
    curY: pt.y,
    hasDragged: true,
  };
  refs.wiringRef.current = nextWire;
  if (!activeWire.hasDragged) {
    refs.pendingCommitRef.current.wiring = false;
    callbacks.setWiring(nextWire);
  } else {
    refs.pendingCommitRef.current.wiring = true;
    callbacks.scheduleFrame();
  }
}

export function handleCanvasPointerMove(e: PointerEvent, session: PointerGestureSession): void {
  const pointers = session.refs.activePointersRef.current;
  if (pointers.has(e.pointerId)) {
    pointers.set(e.pointerId, { x: e.clientX, y: e.clientY });
  }

  if (applyPinchMove(session)) return;
  if (applyNodeDragMove(e, session)) return;
  if (applyPanMove(e, session)) return;
  applyWiringMove(e, session);
}

export function handleCanvasPointerEnd(
  e: PointerEvent,
  commitDrag: boolean,
  session: PointerGestureSession
): void {
  const { refs, callbacks } = session;
  callbacks.cancelScheduledFrame();
  reconcilePendingViewportOnPointerEnd(commitDrag, refs, callbacks);

  const pointers = refs.activePointersRef.current;
  pointers.delete(e.pointerId);
  if (pointers.size < 2) {
    refs.pinchRef.current = null;
  }

  const activeDrag = refs.draggingNodeRef.current;
  if (activeDrag) {
    refs.draggingNodeRef.current = null;
    callbacks.setDragPreview(null);
    if (
      commitDrag &&
      activeDrag.hasMoved &&
      (activeDrag.lastX !== activeDrag.origX || activeDrag.lastY !== activeDrag.origY)
    ) {
      refs.onMoveNodeRef.current(activeDrag.id, activeDrag.lastX, activeDrag.lastY);
    }
  }

  if (refs.panningRef.current) {
    refs.panningRef.current = null;
  }

  const activeWire = refs.wiringRef.current;
  if (activeWire) {
    if (commitDrag && activeWire.hasDragged) {
      refs.suppressNextPortClickRef.current = true;
      setTimeout(() => {
        refs.suppressNextPortClickRef.current = false;
      }, 0);
    }
    refs.wiringRef.current = null;
    callbacks.setWiring(null);
  }

  if (!refs.pinchRef.current) {
    refs.gestureRectRef.current = null;
  }
}
