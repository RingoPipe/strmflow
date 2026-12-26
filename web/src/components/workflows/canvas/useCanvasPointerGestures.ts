import {
  useCallback,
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
  applyWiringUpdate,
  beginCanvasPan,
  beginNodeDrag,
  registerPointerDown,
} from './canvasPointerGestureActions';
import { useCanvasPointerListeners } from './useCanvasPointerListeners';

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
  const suppressNextPortClickTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const draggingNodeRef = useRef<ActiveDragState | null>(null);
  const panningRef = useRef<ActivePanState | null>(null);
  const wiringRef = useRef<WiringState | null>(null);
  const activePointersRef = useRef<Map<number, Point>>(new Map());
  const pinchRef = useRef<ActivePinchState | null>(null);
  const gestureRectRef = useRef<DOMRect | null>(null);

  useCanvasPointerListeners(
    {
      containerRef,
      panRef,
      zoomRef,
      pendingCommitRef,
      onMoveNodeRef,
      suppressNextPortClickRef,
      suppressNextPortClickTimerRef,
      draggingNodeRef,
      panningRef,
      wiringRef,
      activePointersRef,
      pinchRef,
      gestureRectRef,
    },
    { setPan, setZoom, setDragPreview, setWiring }
  );

  const updateWiring = useCallback(
    (next: WiringState | null) => {
      applyWiringUpdate(
        next,
        { containerRef, pendingCommitRef, gestureRectRef, pinchRef, wiringRef },
        setWiring
      );
    },
    [containerRef, pendingCommitRef, setWiring]
  );

  const startNodeDrag = useCallback((node: WorkflowNode, clientX: number, clientY: number) => {
    beginNodeDrag(node, clientX, clientY, { activePointersRef, draggingNodeRef });
  }, []);

  const startPan = useCallback(
    (clientX: number, clientY: number) => {
      beginCanvasPan(clientX, clientY, { activePointersRef, panRef, panningRef });
    },
    [panRef]
  );

  const trackPointerDown = useCallback(
    (pointerId: number, clientX: number, clientY: number) => {
      registerPointerDown(
        pointerId,
        clientX,
        clientY,
        {
          containerRef,
          activePointersRef,
          draggingNodeRef,
          pendingCommitRef,
          panningRef,
          zoomRef,
          panRef,
          gestureRectRef,
          pinchRef,
        },
        setDragPreview
      );
    },
    [containerRef, panRef, pendingCommitRef, setDragPreview, zoomRef]
  );

  return {
    suppressNextPortClickRef,
    updateWiring,
    startNodeDrag,
    startPan,
    trackPointerDown,
  };
}
