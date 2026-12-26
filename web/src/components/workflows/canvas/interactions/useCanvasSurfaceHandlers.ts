import { useCallback, type KeyboardEvent, type PointerEvent as ReactPointerEvent } from 'react';
import { handleCanvasKeyDownEvent } from '../canvasKeyboardNavigation';

export function isCanvasBackgroundTarget(
  target: EventTarget | null,
  currentTarget: EventTarget | null
): boolean {
  if (target === currentTarget) return true;
  if (target instanceof HTMLElement) {
    return target.dataset.canvasBg === '1';
  }
  return false;
}

interface UseCanvasSurfaceHandlersOptions {
  hasPendingConnection: boolean;
  cancelPendingConnection: () => void;
  onSelectNode: (id: string | null) => void;
  onSelectEdge: (id: string | null) => void;
  onAutoLayout: () => void;
  startPan: (clientX: number, clientY: number) => void;
  panBy: (dx: number, dy: number, directionLabel: string) => void;
  zoomBy: (delta: number) => void;
  fitView: () => void;
  scheduleFitViewAfterLayout: () => void;
}

export function useCanvasSurfaceHandlers({
  hasPendingConnection,
  cancelPendingConnection,
  onSelectNode,
  onSelectEdge,
  onAutoLayout,
  startPan,
  panBy,
  zoomBy,
  fitView,
  scheduleFitViewAfterLayout,
}: UseCanvasSurfaceHandlersOptions) {
  const handleAutoLayout = useCallback(() => {
    onAutoLayout();
    scheduleFitViewAfterLayout();
  }, [onAutoLayout, scheduleFitViewAfterLayout]);

  const handleCanvasKeyDown = useCallback(
    (e: KeyboardEvent<HTMLDivElement>) => {
      handleCanvasKeyDownEvent(e, {
        hasPendingConnection,
        onCancelPendingConnection: cancelPendingConnection,
        onPanBy: panBy,
        onZoomBy: zoomBy,
        onFitView: fitView,
      });
    },
    [hasPendingConnection, cancelPendingConnection, panBy, zoomBy, fitView]
  );

  const handleCanvasPointerDown = useCallback(
    (e: ReactPointerEvent<HTMLDivElement>) => {
      if (typeof e.button === 'number' && e.button !== 0) return;
      if (isCanvasBackgroundTarget(e.target, e.currentTarget)) {
        onSelectNode(null);
        onSelectEdge(null);
        startPan(e.clientX, e.clientY);
      }
    },
    [onSelectNode, onSelectEdge, startPan]
  );

  return {
    handleAutoLayout,
    handleCanvasKeyDown,
    handleCanvasPointerDown,
  };
}
