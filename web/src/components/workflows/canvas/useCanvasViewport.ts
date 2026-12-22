import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { WorkflowNode } from '../../../types/workflows';
import {
  applyDragPreviewToNodes,
  clampZoom,
  computeFitViewTransform,
  computeZoomAtClientPoint,
  DEFAULT_PAN,
  type DragPreview,
  type PendingViewportCommit,
  type WiringState,
} from './canvasViewportGeometry';
import { useCanvasPointerGestures } from './useCanvasPointerGestures';

export type { WiringState } from './canvasViewportGeometry';

export function useCanvasViewport({
  nodes,
  onMoveNode,
  announce,
}: {
  nodes: WorkflowNode[];
  onMoveNode: (id: string, x: number, y: number) => void;
  announce: (msg: string) => void;
}) {
  const containerRef = useRef<HTMLDivElement | null>(null);

  const [pan, setPan] = useState(DEFAULT_PAN);
  const [zoom, setZoom] = useState(1);
  const [dragPreview, setDragPreview] = useState<DragPreview | null>(null);
  const [wiring, setWiring] = useState<WiringState | null>(null);
  const [pendingFitVersion, setPendingFitVersion] = useState(0);

  // Refs keeping mutable interaction state out of window listener dependencies
  const panRef = useRef(pan);
  const zoomRef = useRef(zoom);
  const onMoveNodeRef = useRef(onMoveNode);
  onMoveNodeRef.current = onMoveNode;
  const nodesRef = useRef(nodes);
  nodesRef.current = nodes;
  const pendingCommitRef = useRef<PendingViewportCommit>({
    pan: false,
    zoom: false,
    drag: false,
    wiring: false,
  });
  const lastFittedVersionRef = useRef(0);

  const { suppressNextPortClickRef, updateWiring, startNodeDrag, startPan, trackPointerDown } =
    useCanvasPointerGestures({
      containerRef,
      panRef,
      zoomRef,
      pendingCommitRef,
      onMoveNodeRef,
      setPan,
      setZoom,
      setDragPreview,
      setWiring,
    });

  const zoomAtClientPoint = useCallback((nextZoomRaw: number, clientX: number, clientY: number) => {
    const rect = containerRef.current?.getBoundingClientRect();
    const result = computeZoomAtClientPoint(
      zoomRef.current,
      panRef.current,
      nextZoomRaw,
      clientX,
      clientY,
      rect
    );

    if (!result.anchored) {
      pendingCommitRef.current.zoom = false;
      zoomRef.current = result.zoom;
      setZoom(result.zoom);
      return result.zoom;
    }

    pendingCommitRef.current.zoom = false;
    pendingCommitRef.current.pan = false;
    zoomRef.current = result.zoom;
    panRef.current = result.pan;
    setZoom(result.zoom);
    setPan(result.pan);
    return result.zoom;
  }, []);

  const panBy = useCallback(
    (dx: number, dy: number, directionLabel: string) => {
      const next = { x: panRef.current.x + dx, y: panRef.current.y + dy };
      pendingCommitRef.current.pan = false;
      panRef.current = next;
      setPan(next);
      announce(`${directionLabel}，当前偏移 (${Math.round(next.x)}, ${Math.round(next.y)})`);
    },
    [announce]
  );

  const zoomBy = useCallback(
    (delta: number) => {
      const next = clampZoom(zoomRef.current + delta);
      pendingCommitRef.current.zoom = false;
      zoomRef.current = next;
      setZoom(next);
      announce(`画布缩放 ${Math.round(next * 100)}%`);
    },
    [announce]
  );

  const fitView = useCallback(() => {
    const rect = containerRef.current?.getBoundingClientRect();
    pendingCommitRef.current.pan = false;
    pendingCommitRef.current.zoom = false;
    const result = computeFitViewTransform(nodesRef.current, rect);
    zoomRef.current = result.zoom;
    panRef.current = result.pan;
    setZoom(result.zoom);
    setPan(result.pan);
    if (result.isReset) {
      announce('已重置画布视野');
    } else {
      announce(`已适配画布视野，缩放 ${Math.round(result.rawZoom * 100)}%`);
    }
  }, [announce]);

  const scheduleFitViewAfterLayout = useCallback(() => {
    setPendingFitVersion((v) => v + 1);
  }, []);

  useEffect(() => {
    if (pendingFitVersion > lastFittedVersionRef.current) {
      lastFittedVersionRef.current = pendingFitVersion;
      fitView();
    }
  }, [pendingFitVersion, nodes, fitView]);

  useEffect(() => {
    const container = containerRef.current;
    if (!container) return;

    const onWheel = (e: WheelEvent) => {
      if (e.ctrlKey || e.metaKey) {
        e.preventDefault();
        const factor = e.deltaY < 0 ? 1.08 : 0.92;
        zoomAtClientPoint(zoomRef.current * factor, e.clientX, e.clientY);
      }
    };

    container.addEventListener('wheel', onWheel, { passive: false });
    return () => {
      container.removeEventListener('wheel', onWheel);
    };
  }, [zoomAtClientPoint]);

  const displayNodes = useMemo(
    () => applyDragPreviewToNodes(nodes, dragPreview),
    [nodes, dragPreview]
  );

  return {
    containerRef,
    suppressNextPortClickRef,
    pan,
    zoom,
    wiring,
    displayNodes,
    setWiring: updateWiring,
    startNodeDrag,
    startPan,
    trackPointerDown,
    panBy,
    zoomBy,
    fitView,
    scheduleFitViewAfterLayout,
  };
}
