import {
  useCallback,
  useEffect,
  useRef,
  type Dispatch,
  type MutableRefObject,
  type SetStateAction,
} from 'react';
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
import {
  createActiveDragState,
  createActivePanState,
  createPinchStateFromPointers,
  flushPendingViewportCommit,
  resetPendingCommits,
  type PointerGestureSession,
} from './canvasPointerGestureState';
import { handleCanvasPointerEnd, handleCanvasPointerMove } from './canvasPointerEventHandlers';

interface UseCanvasPointerGesturesOptions {
  containerRef: MutableRefObject<HTMLDivElement | null>;
  panRef: MutableRefObject<Point>;
  zoomRef: MutableRefObject<number>;
  pendingCommitRef: MutableRefObject<PendingViewportCommit>;
  onMoveNodeRef: MutableRefObject<(id: string, x: number, y: number) => void>;
  setPan: Dispatch<SetStateAction<Point>>;
  setZoom: Dispatch<SetStateAction<number>>;
  setDragPreview: Dispatch<SetStateAction<DragPreview | null>>;
  setWiring: Dispatch<SetStateAction<WiringState | null>>;
}

export function useCanvasPointerGestures({
  containerRef,
  panRef,
  zoomRef,
  pendingCommitRef,
  onMoveNodeRef,
  setPan,
  setZoom,
  setDragPreview,
  setWiring,
}: UseCanvasPointerGesturesOptions) {
  const suppressNextPortClickRef = useRef(false);
  const draggingNodeRef = useRef<ActiveDragState | null>(null);
  const panningRef = useRef<ActivePanState | null>(null);
  const wiringRef = useRef<WiringState | null>(null);
  const activePointersRef = useRef<Map<number, Point>>(new Map());
  const pinchRef = useRef<ActivePinchState | null>(null);
  const gestureRectRef = useRef<DOMRect | null>(null);
  const rafIdRef = useRef<number | null>(null);

  const cancelScheduledFrame = useCallback(() => {
    if (rafIdRef.current !== null) {
      cancelAnimationFrame(rafIdRef.current);
      rafIdRef.current = null;
    }
  }, []);

  const scheduleFrame = useCallback(() => {
    if (rafIdRef.current !== null) return;
    rafIdRef.current = requestAnimationFrame(() => {
      rafIdRef.current = null;
      flushPendingViewportCommit(
        { pendingCommitRef, zoomRef, panRef, draggingNodeRef, wiringRef },
        { setZoom, setPan, setDragPreview, setWiring }
      );
    });
  }, [panRef, pendingCommitRef, setDragPreview, setPan, setWiring, setZoom, zoomRef]);

  const updateWiring = useCallback(
    (next: WiringState | null) => {
      pendingCommitRef.current.wiring = false;
      if (next) {
        gestureRectRef.current = containerRef.current?.getBoundingClientRect() ?? null;
      } else if (!pinchRef.current) {
        gestureRectRef.current = null;
      }
      wiringRef.current = next;
      setWiring(next);
    },
    [containerRef, pendingCommitRef, setWiring]
  );

  const startNodeDrag = useCallback((node: WorkflowNode, clientX: number, clientY: number) => {
    if (activePointersRef.current.size >= 2) return;
    draggingNodeRef.current = createActiveDragState(node, clientX, clientY);
  }, []);

  const startPan = useCallback(
    (clientX: number, clientY: number) => {
      if (activePointersRef.current.size >= 2) return;
      panningRef.current = createActivePanState(clientX, clientY, panRef.current);
    },
    [panRef]
  );

  const trackPointerDown = useCallback(
    (pointerId: number, clientX: number, clientY: number) => {
      const pointers = activePointersRef.current;
      pointers.set(pointerId, { x: clientX, y: clientY });

      if (pointers.size === 2) {
        // Transition into two-pointer pinch zoom; cancel single-pointer drag/pan
        if (draggingNodeRef.current) {
          draggingNodeRef.current = null;
          pendingCommitRef.current.drag = false;
          setDragPreview(null);
        }
        panningRef.current = null;

        const nextPinch = createPinchStateFromPointers(pointers, zoomRef.current, panRef.current);
        if (nextPinch) {
          gestureRectRef.current = containerRef.current?.getBoundingClientRect() ?? null;
          pinchRef.current = nextPinch;
        }
      }
    },
    [containerRef, panRef, pendingCommitRef, setDragPreview, zoomRef]
  );

  // Single stable window listener pair for drag, pan, wiring, and pinch zoom
  useEffect(() => {
    const pendingCommit = pendingCommitRef.current;
    const session: PointerGestureSession = {
      refs: {
        containerRef,
        panRef,
        zoomRef,
        pendingCommitRef,
        onMoveNodeRef,
        suppressNextPortClickRef,
        draggingNodeRef,
        panningRef,
        wiringRef,
        activePointersRef,
        pinchRef,
        gestureRectRef,
      },
      callbacks: {
        setPan,
        setZoom,
        setDragPreview,
        setWiring,
        scheduleFrame,
        cancelScheduledFrame,
      },
    };

    const onMove = (e: PointerEvent) => handleCanvasPointerMove(e, session);
    const onUp = (e: PointerEvent) => handleCanvasPointerEnd(e, true, session);
    const onCancel = (e: PointerEvent) => handleCanvasPointerEnd(e, false, session);

    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
    window.addEventListener('pointercancel', onCancel);
    return () => {
      cancelScheduledFrame();
      resetPendingCommits(pendingCommit);
      gestureRectRef.current = null;
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
      window.removeEventListener('pointercancel', onCancel);
    };
  }, [
    cancelScheduledFrame,
    containerRef,
    onMoveNodeRef,
    panRef,
    pendingCommitRef,
    scheduleFrame,
    setDragPreview,
    setPan,
    setWiring,
    setZoom,
    zoomRef,
  ]);

  return {
    suppressNextPortClickRef,
    updateWiring,
    startNodeDrag,
    startPan,
    trackPointerDown,
  };
}
