import type { WorkflowNode } from '../../../types/workflows';
import type { WiringState } from './canvasViewportGeometry';
import {
  createActiveDragState,
  createActivePanState,
  createPinchStateFromPointers,
  type PointerGestureCallbacks,
  type PointerGestureRefs,
} from './canvasPointerGestureState';

export function applyWiringUpdate(
  next: WiringState | null,
  refs: Pick<
    PointerGestureRefs,
    'containerRef' | 'pendingCommitRef' | 'gestureRectRef' | 'pinchRef' | 'wiringRef'
  >,
  setWiring: PointerGestureCallbacks['setWiring']
): void {
  refs.pendingCommitRef.current.wiring = false;
  if (next) {
    refs.gestureRectRef.current = refs.containerRef.current?.getBoundingClientRect() ?? null;
  } else if (!refs.pinchRef.current) {
    refs.gestureRectRef.current = null;
  }
  refs.wiringRef.current = next;
  setWiring(next);
}

export function beginNodeDrag(
  node: WorkflowNode,
  clientX: number,
  clientY: number,
  refs: Pick<PointerGestureRefs, 'activePointersRef' | 'draggingNodeRef'>
): void {
  if (refs.activePointersRef.current.size >= 2) return;
  refs.draggingNodeRef.current = createActiveDragState(node, clientX, clientY);
}

export function beginCanvasPan(
  clientX: number,
  clientY: number,
  refs: Pick<PointerGestureRefs, 'activePointersRef' | 'panRef' | 'panningRef'>
): void {
  if (refs.activePointersRef.current.size >= 2) return;
  refs.panningRef.current = createActivePanState(clientX, clientY, refs.panRef.current);
}

export function registerPointerDown(
  pointerId: number,
  clientX: number,
  clientY: number,
  refs: Pick<
    PointerGestureRefs,
    | 'containerRef'
    | 'activePointersRef'
    | 'draggingNodeRef'
    | 'pendingCommitRef'
    | 'panningRef'
    | 'zoomRef'
    | 'panRef'
    | 'gestureRectRef'
    | 'pinchRef'
  >,
  setDragPreview: PointerGestureCallbacks['setDragPreview']
): void {
  const pointers = refs.activePointersRef.current;
  pointers.set(pointerId, { x: clientX, y: clientY });

  if (pointers.size === 2) {
    // Transition into two-pointer pinch zoom; cancel single-pointer drag/pan
    if (refs.draggingNodeRef.current) {
      refs.draggingNodeRef.current = null;
      refs.pendingCommitRef.current.drag = false;
      setDragPreview(null);
    }
    refs.panningRef.current = null;

    const nextPinch = createPinchStateFromPointers(
      pointers,
      refs.zoomRef.current,
      refs.panRef.current
    );
    if (nextPinch) {
      refs.gestureRectRef.current = refs.containerRef.current?.getBoundingClientRect() ?? null;
      refs.pinchRef.current = nextPinch;
    }
  }
}
