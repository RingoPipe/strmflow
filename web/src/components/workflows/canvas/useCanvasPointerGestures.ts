import {
  useCallback,
  useEffect,
  useRef,
  type Dispatch,
  type MutableRefObject,
  type SetStateAction,
} from 'react';
import type { WorkflowNode } from '../../../types/workflows';
import {
  clientToCanvasPoint,
  computePanPosition,
  computePinchTransform,
  computeSnappedNodePosition,
  WIRING_DRAG_THRESHOLD,
  type ActiveDragState,
  type ActivePanState,
  type ActivePinchState,
  type DragPreview,
  type PendingViewportCommit,
  type Point,
  type WiringState,
} from './canvasViewportGeometry';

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
      const pending = pendingCommitRef.current;
      if (pending.zoom) {
        pending.zoom = false;
        setZoom(zoomRef.current);
      }
      if (pending.pan) {
        pending.pan = false;
        setPan(panRef.current);
      }
      if (pending.drag) {
        pending.drag = false;
        const activeDrag = draggingNodeRef.current;
        if (activeDrag && activeDrag.hasMoved) {
          setDragPreview({ id: activeDrag.id, x: activeDrag.lastX, y: activeDrag.lastY });
        }
      }
      if (pending.wiring) {
        pending.wiring = false;
        if (wiringRef.current) {
          setWiring(wiringRef.current);
        }
      }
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

  const toCanvasCoords = useCallback(
    (clientX: number, clientY: number) => {
      const rect = gestureRectRef.current ?? containerRef.current?.getBoundingClientRect();
      return clientToCanvasPoint(clientX, clientY, rect, panRef.current, zoomRef.current);
    },
    [containerRef, panRef, zoomRef]
  );

  const startNodeDrag = useCallback((node: WorkflowNode, clientX: number, clientY: number) => {
    if (activePointersRef.current.size >= 2) return;
    draggingNodeRef.current = {
      id: node.id,
      startClientX: clientX,
      startClientY: clientY,
      origX: node.x,
      origY: node.y,
      lastX: node.x,
      lastY: node.y,
      hasMoved: false,
    };
  }, []);

  const startPan = useCallback(
    (clientX: number, clientY: number) => {
      if (activePointersRef.current.size >= 2) return;
      panningRef.current = {
        startClientX: clientX,
        startClientY: clientY,
        origPanX: panRef.current.x,
        origPanY: panRef.current.y,
      };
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

        const pts = Array.from(pointers.values());
        const dist = Math.hypot(pts[1].x - pts[0].x, pts[1].y - pts[0].y);
        if (dist > 0) {
          gestureRectRef.current = containerRef.current?.getBoundingClientRect() ?? null;
          pinchRef.current = {
            startDist: dist,
            startZoom: zoomRef.current,
            startPanX: panRef.current.x,
            startPanY: panRef.current.y,
            startMidX: (pts[0].x + pts[1].x) / 2,
            startMidY: (pts[0].y + pts[1].y) / 2,
          };
        }
      }
    },
    [containerRef, panRef, pendingCommitRef, setDragPreview, zoomRef]
  );

  // Single stable window listener pair for drag, pan, wiring, and pinch zoom
  useEffect(() => {
    const pendingCommit = pendingCommitRef.current;

    const onMove = (e: PointerEvent) => {
      const pointers = activePointersRef.current;
      if (pointers.has(e.pointerId)) {
        pointers.set(e.pointerId, { x: e.clientX, y: e.clientY });
      }

      if (pinchRef.current && pointers.size >= 2) {
        const pts = Array.from(pointers.values());
        const rect = gestureRectRef.current ?? containerRef.current?.getBoundingClientRect();
        const transform = computePinchTransform(pinchRef.current, pts[0], pts[1], rect);
        if (transform) {
          zoomRef.current = transform.zoom;
          pendingCommitRef.current.zoom = true;
          if (transform.pan) {
            panRef.current = transform.pan;
            pendingCommitRef.current.pan = true;
          }
          scheduleFrame();
        }
        return;
      }

      const activeDrag = draggingNodeRef.current;
      if (activeDrag) {
        const nextPos = computeSnappedNodePosition(
          activeDrag,
          e.clientX,
          e.clientY,
          zoomRef.current
        );
        if (nextPos.x !== activeDrag.lastX || nextPos.y !== activeDrag.lastY) {
          activeDrag.lastX = nextPos.x;
          activeDrag.lastY = nextPos.y;
          activeDrag.hasMoved = true;
          pendingCommitRef.current.drag = true;
          scheduleFrame();
        }
        return;
      }

      const activePan = panningRef.current;
      if (activePan) {
        panRef.current = computePanPosition(activePan, e.clientX, e.clientY);
        pendingCommitRef.current.pan = true;
        scheduleFrame();
        return;
      }

      const activeWire = wiringRef.current;
      if (activeWire) {
        const dist = Math.hypot(
          e.clientX - activeWire.startClientX,
          e.clientY - activeWire.startClientY
        );
        if (activeWire.hasDragged || dist > WIRING_DRAG_THRESHOLD) {
          const pt = toCanvasCoords(e.clientX, e.clientY);
          const nextWire: WiringState = {
            ...activeWire,
            curX: pt.x,
            curY: pt.y,
            hasDragged: true,
          };
          wiringRef.current = nextWire;
          if (!activeWire.hasDragged) {
            pendingCommitRef.current.wiring = false;
            setWiring(nextWire);
          } else {
            pendingCommitRef.current.wiring = true;
            scheduleFrame();
          }
        }
      }
    };

    const cleanupPointer = (e: PointerEvent, commitDrag: boolean) => {
      cancelScheduledFrame();
      const pending = pendingCommitRef.current;
      pending.drag = false;
      pending.wiring = false;

      if (commitDrag) {
        if (pending.zoom) {
          pending.zoom = false;
          setZoom(zoomRef.current);
        }
        if (pending.pan) {
          pending.pan = false;
          setPan(panRef.current);
        }
      } else {
        if (pending.zoom) {
          pending.zoom = false;
          setZoom((prev) => {
            zoomRef.current = prev;
            return prev;
          });
        }
        if (pending.pan) {
          pending.pan = false;
          setPan((prev) => {
            panRef.current = prev;
            return prev;
          });
        }
      }

      const pointers = activePointersRef.current;
      pointers.delete(e.pointerId);
      if (pointers.size < 2) {
        pinchRef.current = null;
      }

      const activeDrag = draggingNodeRef.current;
      if (activeDrag) {
        draggingNodeRef.current = null;
        setDragPreview(null);
        if (
          commitDrag &&
          activeDrag.hasMoved &&
          (activeDrag.lastX !== activeDrag.origX || activeDrag.lastY !== activeDrag.origY)
        ) {
          onMoveNodeRef.current(activeDrag.id, activeDrag.lastX, activeDrag.lastY);
        }
      }

      if (panningRef.current) {
        panningRef.current = null;
      }

      const activeWire = wiringRef.current;
      if (activeWire) {
        if (commitDrag && activeWire.hasDragged) {
          suppressNextPortClickRef.current = true;
          setTimeout(() => {
            suppressNextPortClickRef.current = false;
          }, 0);
        }
        wiringRef.current = null;
        setWiring(null);
      }

      if (!pinchRef.current) {
        gestureRectRef.current = null;
      }
    };

    const onUp = (e: PointerEvent) => cleanupPointer(e, true);
    const onCancel = (e: PointerEvent) => cleanupPointer(e, false);

    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
    window.addEventListener('pointercancel', onCancel);
    return () => {
      cancelScheduledFrame();
      pendingCommit.pan = false;
      pendingCommit.zoom = false;
      pendingCommit.drag = false;
      pendingCommit.wiring = false;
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
    toCanvasCoords,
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
