import { useCallback, useEffect, useRef } from 'react';
import {
  flushPendingViewportCommit,
  resetPendingCommits,
  type PointerGestureCallbacks,
  type PointerGestureRefs,
  type PointerGestureSession,
} from './canvasPointerGestureState';
import { handleCanvasPointerEnd, handleCanvasPointerMove } from './canvasPointerEventHandlers';

type StateCallbacks = Pick<
  PointerGestureCallbacks,
  'setPan' | 'setZoom' | 'setDragPreview' | 'setWiring'
>;

export function useCanvasPointerListeners(
  refs: PointerGestureRefs,
  { setPan, setZoom, setDragPreview, setWiring }: StateCallbacks
): void {
  const {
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
  } = refs;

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
  }, [
    draggingNodeRef,
    panRef,
    pendingCommitRef,
    setDragPreview,
    setPan,
    setWiring,
    setZoom,
    wiringRef,
    zoomRef,
  ]);

  // Single stable window listener group for drag, pan, wiring, and pinch zoom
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
    activePointersRef,
    cancelScheduledFrame,
    containerRef,
    draggingNodeRef,
    gestureRectRef,
    onMoveNodeRef,
    panRef,
    panningRef,
    pendingCommitRef,
    pinchRef,
    scheduleFrame,
    setDragPreview,
    setPan,
    setWiring,
    setZoom,
    suppressNextPortClickRef,
    wiringRef,
    zoomRef,
  ]);
}
