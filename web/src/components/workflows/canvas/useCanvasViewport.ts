import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { WorkflowNode } from '../../../types/workflows';
import { NODE_H, NODE_W } from './nodeCatalog';

export interface WiringState {
  sourceId: string;
  sourcePort: string;
  startClientX: number;
  startClientY: number;
  startX: number;
  startY: number;
  curX: number;
  curY: number;
  hasDragged: boolean;
}

interface DragPreview {
  id: string;
  x: number;
  y: number;
}

interface ActiveDragState {
  id: string;
  startClientX: number;
  startClientY: number;
  origX: number;
  origY: number;
  lastX: number;
  lastY: number;
  hasMoved: boolean;
}

interface ActivePanState {
  startClientX: number;
  startClientY: number;
  origPanX: number;
  origPanY: number;
}

interface ActivePinchState {
  startDist: number;
  startZoom: number;
  startPanX: number;
  startPanY: number;
  startMidX: number;
  startMidY: number;
}

const MIN_ZOOM = 0.45;
const MAX_ZOOM = 1.6;

function clampZoom(z: number): number {
  return Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, Number(z.toFixed(2))));
}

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
  const suppressNextPortClickRef = useRef(false);

  const [pan, setPan] = useState({ x: 48, y: 48 });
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

  const draggingNodeRef = useRef<ActiveDragState | null>(null);
  const panningRef = useRef<ActivePanState | null>(null);
  const wiringRef = useRef<WiringState | null>(null);
  const activePointersRef = useRef<Map<number, { x: number; y: number }>>(new Map());
  const pinchRef = useRef<ActivePinchState | null>(null);
  const gestureRectRef = useRef<DOMRect | null>(null);
  const rafIdRef = useRef<number | null>(null);
  const pendingCommitRef = useRef({
    pan: false,
    zoom: false,
    drag: false,
    wiring: false,
  });
  const lastFittedVersionRef = useRef(0);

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
  }, []);

  const updateWiring = useCallback((next: WiringState | null) => {
    pendingCommitRef.current.wiring = false;
    if (next) {
      gestureRectRef.current = containerRef.current?.getBoundingClientRect() ?? null;
    } else if (!pinchRef.current) {
      gestureRectRef.current = null;
    }
    wiringRef.current = next;
    setWiring(next);
  }, []);

  const toCanvasCoords = useCallback((clientX: number, clientY: number) => {
    const rect = gestureRectRef.current ?? containerRef.current?.getBoundingClientRect();
    if (!rect) return { x: 0, y: 0 };
    return {
      x: (clientX - rect.left - panRef.current.x) / zoomRef.current,
      y: (clientY - rect.top - panRef.current.y) / zoomRef.current,
    };
  }, []);

  const zoomAtClientPoint = useCallback((nextZoomRaw: number, clientX: number, clientY: number) => {
    const curZoom = zoomRef.current;
    const curPan = panRef.current;
    const nextZoom = clampZoom(nextZoomRaw);
    const rect = containerRef.current?.getBoundingClientRect();

    if (!rect || nextZoom === curZoom) {
      pendingCommitRef.current.zoom = false;
      zoomRef.current = nextZoom;
      setZoom(nextZoom);
      return nextZoom;
    }

    const px = clientX - rect.left;
    const py = clientY - rect.top;
    const worldX = (px - curPan.x) / curZoom;
    const worldY = (py - curPan.y) / curZoom;
    const nextPan = {
      x: px - worldX * nextZoom,
      y: py - worldY * nextZoom,
    };

    pendingCommitRef.current.zoom = false;
    pendingCommitRef.current.pan = false;
    zoomRef.current = nextZoom;
    panRef.current = nextPan;
    setZoom(nextZoom);
    setPan(nextPan);
    return nextZoom;
  }, []);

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

  const startPan = useCallback((clientX: number, clientY: number) => {
    if (activePointersRef.current.size >= 2) return;
    panningRef.current = {
      startClientX: clientX,
      startClientY: clientY,
      origPanX: panRef.current.x,
      origPanY: panRef.current.y,
    };
  }, []);

  const trackPointerDown = useCallback((pointerId: number, clientX: number, clientY: number) => {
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
  }, []);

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
        const curDist = Math.hypot(pts[1].x - pts[0].x, pts[1].y - pts[0].y);
        if (curDist > 0 && pinchRef.current.startDist > 0) {
          const pinch = pinchRef.current;
          const nextZoom = clampZoom(pinch.startZoom * (curDist / pinch.startDist));
          const curMidX = (pts[0].x + pts[1].x) / 2;
          const curMidY = (pts[0].y + pts[1].y) / 2;
          const rect = gestureRectRef.current ?? containerRef.current?.getBoundingClientRect();
          if (rect) {
            const sx = pinch.startMidX - rect.left;
            const sy = pinch.startMidY - rect.top;
            const cx = curMidX - rect.left;
            const cy = curMidY - rect.top;
            const worldX = (sx - pinch.startPanX) / pinch.startZoom;
            const worldY = (sy - pinch.startPanY) / pinch.startZoom;
            const nextPan = {
              x: cx - worldX * nextZoom,
              y: cy - worldY * nextZoom,
            };
            zoomRef.current = nextZoom;
            panRef.current = nextPan;
            pendingCommitRef.current.zoom = true;
            pendingCommitRef.current.pan = true;
            scheduleFrame();
          } else {
            zoomRef.current = nextZoom;
            pendingCommitRef.current.zoom = true;
            scheduleFrame();
          }
        }
        return;
      }

      const activeDrag = draggingNodeRef.current;
      if (activeDrag) {
        const dx = (e.clientX - activeDrag.startClientX) / zoomRef.current;
        const dy = (e.clientY - activeDrag.startClientY) / zoomRef.current;
        const nx = Math.round((activeDrag.origX + dx) / 10) * 10;
        const ny = Math.round((activeDrag.origY + dy) / 10) * 10;
        if (nx !== activeDrag.lastX || ny !== activeDrag.lastY) {
          activeDrag.lastX = nx;
          activeDrag.lastY = ny;
          activeDrag.hasMoved = true;
          pendingCommitRef.current.drag = true;
          scheduleFrame();
        }
        return;
      }

      const activePan = panningRef.current;
      if (activePan) {
        const nextPan = {
          x: activePan.origPanX + (e.clientX - activePan.startClientX),
          y: activePan.origPanY + (e.clientY - activePan.startClientY),
        };
        panRef.current = nextPan;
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
        if (activeWire.hasDragged || dist > 4) {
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
  }, [toCanvasCoords, scheduleFrame, cancelScheduledFrame]);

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
    const currentNodes = nodesRef.current;
    const rect = containerRef.current?.getBoundingClientRect();
    pendingCommitRef.current.pan = false;
    pendingCommitRef.current.zoom = false;
    if (!rect || currentNodes.length === 0) {
      const resetPan = { x: 48, y: 48 };
      panRef.current = resetPan;
      zoomRef.current = 1;
      setPan(resetPan);
      setZoom(1);
      announce('已重置画布视野');
      return;
    }
    const minX = Math.min(...currentNodes.map((n) => n.x));
    const minY = Math.min(...currentNodes.map((n) => n.y));
    const maxX = Math.max(...currentNodes.map((n) => n.x + NODE_W));
    const maxY = Math.max(...currentNodes.map((n) => n.y + NODE_H));
    const w = Math.max(1, maxX - minX + 120);
    const h = Math.max(1, maxY - minY + 120);
    const nextZoom = Math.max(0.55, Math.min(1.05, Math.min(rect.width / w, rect.height / h)));
    const roundedZoom = Number(nextZoom.toFixed(2));
    const nextPan = {
      x: Math.round((rect.width - (maxX - minX) * nextZoom) / 2 - minX * nextZoom),
      y: Math.round((rect.height - (maxY - minY) * nextZoom) / 2 - minY * nextZoom),
    };
    zoomRef.current = roundedZoom;
    panRef.current = nextPan;
    setZoom(roundedZoom);
    setPan(nextPan);
    announce(`已适配画布视野，缩放 ${Math.round(nextZoom * 100)}%`);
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

  const displayNodes = useMemo(() => {
    if (!dragPreview) return nodes;
    return nodes.map((n) =>
      n.id === dragPreview.id ? { ...n, x: dragPreview.x, y: dragPreview.y } : n
    );
  }, [nodes, dragPreview]);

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
